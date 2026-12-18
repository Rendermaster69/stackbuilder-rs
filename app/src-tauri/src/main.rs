//! StackBuilder RS desktop app (Tauri 2).
//!
//! On startup the embedded `sb-server` listens on `127.0.0.1:<port>` with a random token; the
//! main window then opens `http://127.0.0.1:<port>/?token=<token>`. The web UI only talks to
//! that server over HTTP, so the window gets no Tauri IPC permissions (see `capabilities/`).
//! The server is stopped when the app exits.
//!
//! The port is picked by the OS (`127.0.0.1:0`) on the first start and then reused while it is
//! free: the web UI keeps its preferences in `localStorage`, which belongs to the origin
//! (including the port), so a new port on every start would forget them.
//!
//! Environment (optional, mainly for development):
//! * `SB_DATA_DIR` – data folder (default: the per-user data folder of sb-server).
//! * `SB_WEB_DIR`  – serve the web UI from this folder instead of the embedded copy.
//! * `RUST_LOG`    – log filter (default `info`).
//!
//! Logs go to stderr and to `stackbuilder-desktop.log` in the app log folder
//! (Windows: `%LOCALAPPDATA%\com.stackbuilder-rs.desktop\logs`).

// No console window next to the app in release builds on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::net::{Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use sb_server::{RunningServer, ServerConfig};
use tauri::webview::WebviewWindowBuilder;
use tauri::window::Color;
use tauri::{AppHandle, Manager, RunEvent, Url, WebviewUrl};

const MAIN_WINDOW: &str = "main";
const TITLE: &str = "StackBuilder RS";
/// Same as `--bg` in `web/css/app.css`, so there is no white flash while the page loads.
const BACKGROUND: Color = Color(0x0a, 0x0c, 0x12, 0xff);
/// Preferred and minimum window size (logical pixels).
const PREFERRED_SIZE: (f64, f64) = (1440.0, 900.0);
const MIN_SIZE: (f64, f64) = (1024.0, 640.0);
/// How long in-flight requests may take to finish when the app closes.
const SHUTDOWN_GRACE: Duration = Duration::from_secs(3);
/// The log file is started afresh above this size.
const LOG_MAX_BYTES: u64 = 5 * 1024 * 1024;
/// File (in the app's local data folder) with the port of the previous start.
const PORT_FILE: &str = "local-port.txt";

/// The running local server (taken out on exit).
struct LocalServer(Mutex<Option<RunningServer>>);

fn main() {
    let app = tauri::Builder::default()
        // A second start focuses the existing window instead of starting a second server.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            focus_main_window(app)
        }))
        .manage(LocalServer(Mutex::new(None)))
        .setup(|app| {
            init_logging(app.path().app_log_dir().ok());
            let port_file = app
                .path()
                .app_local_data_dir()
                .ok()
                .map(|d| d.join(PORT_FILE));
            let dirs = (env_path("SB_DATA_DIR"), env_path("SB_WEB_DIR"));
            let url = match start_local_server(port_file.as_deref(), dirs) {
                Ok(server) => {
                    tracing::info!("local server on {}", server.url());
                    let url: Url = server.ui_url().parse()?;
                    *app.state::<LocalServer>()
                        .0
                        .lock()
                        .unwrap_or_else(|e| e.into_inner()) = Some(server);
                    url
                }
                Err(err) => {
                    tracing::error!("cannot start the local server: {err:#}");
                    error_page_url(&format!("{err:#}"))
                }
            };
            open_main_window(app.handle(), url)?;
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("StackBuilder RS kon niet starten");

    app.run(|app, event| {
        if let RunEvent::Exit = event {
            stop_local_server(app);
        }
    });
}

/// Log to stderr and, when possible, to a log file (a release build on Windows has no console).
/// The file is started afresh once it grows beyond [`LOG_MAX_BYTES`].
fn init_logging(log_dir: Option<PathBuf>) {
    use tracing_subscriber::fmt::writer::{BoxMakeWriter, MakeWriterExt};

    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info"));
    let file = log_dir.and_then(|dir| {
        std::fs::create_dir_all(&dir).ok()?;
        let path = dir.join("stackbuilder-desktop.log");
        let append = std::fs::metadata(&path).is_ok_and(|m| m.len() < LOG_MAX_BYTES);
        std::fs::OpenOptions::new()
            .create(true)
            .write(true)
            .append(append)
            .truncate(!append)
            .open(path)
            .ok()
    });
    let writer = match file {
        Some(file) => BoxMakeWriter::new(std::io::stderr.and(Mutex::new(file))),
        None => BoxMakeWriter::new(std::io::stderr),
    };
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_ansi(false)
        .with_writer(writer)
        .try_init();
}

/// Start sb-server on loopback with a freshly generated token: on the port of the previous start
/// when that is still free, otherwise on a port chosen by the OS (which is then remembered).
/// `dirs` = (data folder, web UI folder); `None` = the defaults of sb-server.
fn start_local_server(
    port_file: Option<&Path>,
    (data_dir, web_dir): (Option<PathBuf>, Option<PathBuf>),
) -> anyhow::Result<RunningServer> {
    let previous = port_file.and_then(read_port);
    let mut last_err = None;
    for port in previous.into_iter().chain([0]) {
        let cfg = ServerConfig {
            bind: SocketAddr::from((Ipv4Addr::LOCALHOST, port)),
            data_dir: data_dir.clone(),
            api_keys: vec![],
            // Empty string = let sb-server generate a random token.
            local_token: Some(String::new()),
            web_dir: web_dir.clone(),
            cors_origins: vec![],
        };
        // Tauri's async runtime is a multi-threaded Tokio runtime; the server keeps running on it.
        match tauri::async_runtime::block_on(sb_server::start(cfg)) {
            Ok(server) => {
                if previous != Some(server.addr.port())
                    && let Some(file) = port_file
                {
                    write_port(file, server.addr.port());
                }
                return Ok(server);
            }
            Err(err) => {
                tracing::warn!("local server on port {port}: {err:#}");
                last_err = Some(err);
            }
        }
    }
    Err(last_err.unwrap_or_else(|| anyhow::anyhow!("no port to listen on")))
}

fn read_port(file: &Path) -> Option<u16> {
    let port = std::fs::read_to_string(file)
        .ok()?
        .trim()
        .parse::<u16>()
        .ok()?;
    (port >= 1024).then_some(port)
}

fn write_port(file: &Path, port: u16) {
    let written = file
        .parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|()| std::fs::write(file, format!("{port}\n")));
    if let Err(err) = written {
        tracing::warn!("cannot remember the port in {}: {err}", file.display());
    }
}

fn stop_local_server(app: &AppHandle) {
    let server = app
        .try_state::<LocalServer>()
        .and_then(|s| s.0.lock().ok()?.take());
    if let Some(server) = server {
        tracing::info!("stopping local server");
        let stopped = tauri::async_runtime::block_on(async {
            tokio::time::timeout(SHUTDOWN_GRACE, server.stop()).await
        });
        match stopped {
            Ok(Ok(())) => {}
            Ok(Err(err)) => tracing::warn!("local server stopped with an error: {err:#}"),
            Err(_) => tracing::warn!("local server did not stop within {SHUTDOWN_GRACE:?}"),
        }
    }
}

fn env_path(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

fn open_main_window(app: &AppHandle, url: Url) -> tauri::Result<()> {
    let (width, height) = window_size(app);
    let app_origin = url.origin();
    let builder = WebviewWindowBuilder::new(app, MAIN_WINDOW, WebviewUrl::External(url))
        .title(TITLE)
        .inner_size(width, height)
        .min_inner_size(MIN_SIZE.0, MIN_SIZE.1)
        .center()
        .theme(Some(tauri::Theme::Dark))
        .background_color(BACKGROUND)
        // Links to other sites open in the default browser instead of replacing the app.
        .on_navigation(move |target| {
            let internal = target.origin() == app_origin
                || matches!(target.scheme(), "data" | "about" | "blob");
            let external = matches!(target.scheme(), "http" | "https" | "mailto");
            if !internal
                && external
                && let Err(err) = open::that_detached(target.as_str())
            {
                tracing::warn!("cannot open {target}: {err}");
            }
            internal
        });
    // WebView2 (Windows) has its own download bar; WKWebView/WebKitGTK need a handler.
    #[cfg(not(windows))]
    let builder = builder.on_download(handle_download);
    builder.build()?;
    Ok(())
}

/// Preferred size, shrunk to fit small screens.
fn window_size(app: &AppHandle) -> (f64, f64) {
    let (mut w, mut h) = PREFERRED_SIZE;
    if let Ok(Some(monitor)) = app.primary_monitor() {
        let size = monitor.size().to_logical::<f64>(monitor.scale_factor());
        w = w.min(size.width * 0.94).max(MIN_SIZE.0);
        h = h.min(size.height * 0.9).max(MIN_SIZE.1);
    }
    (w, h)
}

/// Save downloads (exports, batch results, screenshots) in the user's Downloads folder.
#[cfg(not(windows))]
fn handle_download(webview: tauri::Webview, event: tauri::webview::DownloadEvent<'_>) -> bool {
    use tauri::webview::DownloadEvent;
    match event {
        DownloadEvent::Requested { url, destination } => {
            if !destination.is_absolute() {
                let name = destination
                    .file_name()
                    .map(|n| n.to_os_string())
                    .unwrap_or_else(|| "download".into());
                let dir = webview
                    .app_handle()
                    .path()
                    .download_dir()
                    .unwrap_or_else(|_| std::env::temp_dir());
                *destination = dir.join(name);
            }
            tracing::info!("download {url} -> {}", destination.display());
            true
        }
        DownloadEvent::Finished { url, path, success } => {
            tracing::info!("download finished {url} ({path:?}, success: {success})");
            true
        }
        _ => true,
    }
}

fn focus_main_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(MAIN_WINDOW) {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

/// A self-contained Dutch error page (data: URL) for when the local server cannot start.
fn error_page_url(message: &str) -> Url {
    let html = format!(
        r#"<!doctype html><html lang="nl"><head><meta charset="utf-8"><title>{TITLE}</title>
<style>html,body{{margin:0;height:100%;background:#0a0c12;color:#eef1f8;font:14px/1.5 "Segoe UI",system-ui,-apple-system,sans-serif}}
main{{max-width:640px;margin:12vh auto;padding:0 24px}}h1{{font-size:20px;color:#ff5a6a}}
pre{{white-space:pre-wrap;background:#12151f;border:1px solid rgba(255,255,255,.14);border-radius:11px;padding:12px;color:#c9cfdd}}</style></head>
<body><main><h1>De rekenserver kon niet starten</h1>
<p>StackBuilder RS start een lokale server op deze computer. Dat is niet gelukt:</p>
<pre>{}</pre>
<p>Sluit het programma en probeer het opnieuw. Blijft dit gebeuren, geef deze melding dan door aan de beheerder.</p>
<p lang="en" style="color:#8b94a9">The local calculation server could not be started. Close the app and try again.</p>
</main></body></html>"#,
        html_escape(message)
    );
    let url = format!("data:text/html;charset=utf-8,{}", percent_encode(&html));
    url.parse()
        .unwrap_or_else(|_| "about:blank".parse().expect("valid URL"))
}

fn html_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(c),
        }
    }
    out
}

fn percent_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 3);
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_page_is_a_valid_data_url() {
        let url = error_page_url("poort <bezet> & \"fout\"");
        assert_eq!(url.scheme(), "data");
        assert!(!url.as_str().contains('<'));
    }

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("sb-desktop-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn remembers_the_port() {
        let dir = temp_dir("port");
        let file = dir.join(PORT_FILE);
        assert_eq!(read_port(&file), None);
        write_port(&file, 48123);
        assert_eq!(read_port(&file), Some(48123));
        write_port(&file, 80);
        assert_eq!(read_port(&file), None, "privileged ports are ignored");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// GET a path from the local server; returns the raw HTTP response.
    fn http_get(addr: SocketAddr, path: &str) -> String {
        use std::io::{Read, Write};
        let mut s = std::net::TcpStream::connect(addr).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        write!(
            s,
            "GET {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n"
        )
        .unwrap();
        let mut out = String::new();
        let _ = s.read_to_string(&mut out);
        out
    }

    #[test]
    fn local_server_starts_needs_the_token_and_keeps_its_port() {
        let dir = temp_dir("server");
        let port_file = dir.join(PORT_FILE);
        let dirs = || (Some(dir.join("data")), None);

        let server = start_local_server(Some(&port_file), dirs()).unwrap();
        let addr = server.addr;
        assert!(addr.ip().is_loopback() && addr.port() != 0);
        assert_eq!(read_port(&port_file), Some(addr.port()));
        let token = server.token.clone().expect("random token");
        assert!(server.ui_url().ends_with(&format!("/?token={token}")));

        assert!(http_get(addr, "/api/v1/presets").starts_with("HTTP/1.1 401"));
        let ok = http_get(addr, &format!("/api/v1/presets?token={token}"));
        assert!(ok.starts_with("HTTP/1.1 200"), "{ok}");
        tauri::async_runtime::block_on(server.stop()).unwrap();

        // The next start reuses the port and gets a new token.
        let again = start_local_server(Some(&port_file), dirs()).unwrap();
        assert_eq!(again.addr.port(), addr.port());
        assert_ne!(again.token.as_deref(), Some(token.as_str()));
        tauri::async_runtime::block_on(again.stop()).unwrap();
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn escapes_html() {
        assert_eq!(
            html_escape("<a href='x'>&</a>"),
            "&lt;a href=&#39;x&#39;&gt;&amp;&lt;/a&gt;"
        );
    }
}
