//! # sb-server — the StackBuilder RS HTTP API and web UI host
//!
//! Used by the desktop shell (loopback + random token), by `stackbuilder serve` and by the CRM
//! integration (non-loopback + API keys). See `docs/API.md` and `GET /api/v1/openapi.json`.
//!
//! Security model:
//! * Loopback bind: if a `local_token` (or API keys) is configured, every `/api` call needs it
//!   (`x-sb-token` header, `x-api-key`, `Authorization: Bearer`, or `?token=`). The `Host` header
//!   must be a local name (DNS-rebinding protection).
//! * Non-loopback bind: API keys are required for `/api` (except health and the OpenAPI document);
//!   [`start`] refuses to listen without keys unless [`ServeOptions::insecure`] is set.
//! * Bodies are limited to 20 MB; requests time out after 5 minutes.

mod api;
mod auth;
mod openapi;
pub mod store;
mod web;
mod webhook;

#[cfg(test)]
mod tests;

use axum::Router;
use axum::extract::DefaultBodyLimit;
use axum::http::{HeaderName, HeaderValue, Method, StatusCode};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tower_http::compression::CompressionLayer;
use tower_http::cors::{AllowOrigin, Any, CorsLayer};
use tower_http::limit::RequestBodyLimitLayer;
use tower_http::timeout::TimeoutLayer;
use tower_http::trace::TraceLayer;

pub use store::{CalcSummary, Calculation, ProductRecord, Settings, Store};

/// Maximum request body (bytes).
pub const BODY_LIMIT: usize = 20 * 1024 * 1024;
/// Request timeout.
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(300);

/// How to run the server. Construct with a struct literal or `ServerConfig::default()`.
#[derive(Debug, Clone)]
pub struct ServerConfig {
    /// Address to listen on; port 0 picks a free port.
    pub bind: SocketAddr,
    /// Data folder (default: `ProjectDirs("com","stackbuilder-rs","StackBuilderRS")` data dir).
    pub data_dir: Option<PathBuf>,
    /// Accepted API keys (`x-api-key` / `Authorization: Bearer`). Required off loopback.
    pub api_keys: Vec<String>,
    /// Token for the local UI (`x-sb-token` or `?token=`). `Some("")` = generate a random one.
    pub local_token: Option<String>,
    /// Serve the web UI from this folder instead of the embedded copy (development).
    pub web_dir: Option<PathBuf>,
    /// Extra CORS origins (`"*"` = any).
    pub cors_origins: Vec<String>,
}

impl Default for ServerConfig {
    fn default() -> Self {
        ServerConfig {
            bind: SocketAddr::from(([127, 0, 0, 1], 7878)),
            data_dir: None,
            api_keys: vec![],
            local_token: None,
            web_dir: None,
            cors_origins: vec![],
        }
    }
}

/// Options that are not part of [`ServerConfig`].
#[derive(Debug, Clone, Copy, Default)]
pub struct ServeOptions {
    /// Allow a non-loopback bind without API keys (everyone on the network can use the API).
    pub insecure: bool,
}

/// A server running in the background (see [`start`]).
pub struct RunningServer {
    pub addr: SocketAddr,
    /// The local UI token in effect (None = no token needed).
    pub token: Option<String>,
    shutdown: Option<tokio::sync::oneshot::Sender<()>>,
    task: Option<tokio::task::JoinHandle<std::io::Result<()>>>,
}

impl RunningServer {
    /// Base URL, e.g. `http://127.0.0.1:7878`.
    pub fn url(&self) -> String {
        format!("http://{}", self.addr)
    }
    /// URL for the browser / webview, including `?token=` when a token is required.
    pub fn ui_url(&self) -> String {
        match &self.token {
            Some(t) => format!("{}/?token={t}", self.url()),
            None => format!("{}/", self.url()),
        }
    }
    /// Stop accepting connections and finish in-flight requests (non-blocking).
    pub fn shutdown(mut self) {
        if let Some(tx) = self.shutdown.take() {
            let _ = tx.send(());
        }
    }
    /// Wait until the server stops (after [`RunningServer::shutdown`] from elsewhere or an error).
    pub async fn wait(mut self) -> anyhow::Result<()> {
        if let Some(t) = self.task.take() {
            t.await??;
        }
        Ok(())
    }
    /// Shut down and wait for the server task to end.
    pub async fn stop(mut self) -> anyhow::Result<()> {
        if let Some(tx) = self.shutdown.take() {
            let _ = tx.send(());
        }
        if let Some(t) = self.task.take() {
            t.await??;
        }
        Ok(())
    }
}

/// Who may call the API.
#[derive(Debug, Clone)]
pub(crate) struct Security {
    pub loopback: bool,
    /// Accepted credentials (API keys + local token). Empty = open.
    pub credentials: Vec<String>,
    /// Extra browser origins (CORS config) that may change data on a loopback server.
    pub allowed_origins: Vec<String>,
}

pub(crate) struct Inner {
    pub store: Store,
    pub security: Security,
    pub web_dir: Option<PathBuf>,
    pub started: Instant,
    /// Root for `/api/v1/sbcli` output folders, and whether a request may pick its own folder.
    pub sbcli_root: PathBuf,
    pub sbcli_allow_output_dir: bool,
    /// `sbcli_root` belongs to the server (inside the data folder): old output folders are
    /// removed, like batches. Never true for the user's own results folder.
    pub sbcli_prune: bool,
    /// Delay before the first webhook retry (grows x4 per retry).
    pub webhook_backoff: Duration,
    /// Webhooks may go to loopback / link-local addresses (`SB_WEBHOOK_ALLOW_LOCAL=1`).
    pub webhook_allow_local: bool,
}

/// Shared state of the API.
#[derive(Clone)]
pub struct AppState {
    pub(crate) inner: Arc<Inner>,
}

fn generate_token() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

impl AppState {
    /// Open the data folder and set up security from the config.
    pub fn new(cfg: &ServerConfig) -> anyhow::Result<AppState> {
        let explicit_dir = cfg.data_dir.is_some();
        let dir = cfg
            .data_dir
            .clone()
            .unwrap_or_else(sb_io::paths::default_data_dir);
        let store = Store::open(
            &dir,
            !explicit_dir || std::env::var_os("SB_IMPORT_PLUGIN_PROFILES").is_some(),
        )?;
        let loopback = cfg.bind.ip().is_loopback();
        let mut credentials: Vec<String> = cfg
            .api_keys
            .iter()
            .filter(|k| !k.trim().is_empty())
            .cloned()
            .collect();
        if let Some(t) = cfg.local_token.as_ref().filter(|t| !t.is_empty()) {
            credentials.push(t.clone());
        }
        let (sbcli_root, allow, prune) = if loopback && !explicit_dir {
            (sb_io::paths::results_root(), true, false)
        } else {
            (dir.join("sbcli-resultaten"), loopback, true)
        };
        let webhook_allow_local = std::env::var(webhook::ALLOW_LOCAL_ENV)
            .ok()
            .and_then(|v| sb_io::num::parse_bool(&v))
            .unwrap_or(false);
        // TLS for webhooks: ring provider (pure Rust + asm, builds everywhere without cmake/nasm).
        // rustls 0.23.48 deprecated it only for lacking post-quantum key exchange, which plain
        // webhook POSTs do not need.
        #[allow(deprecated)]
        let _ = rustls::crypto::ring::default_provider().install_default();
        Ok(AppState {
            inner: Arc::new(Inner {
                store,
                security: Security {
                    loopback,
                    credentials,
                    allowed_origins: cfg
                        .cors_origins
                        .iter()
                        .map(|o| o.trim_end_matches('/').to_string())
                        .collect(),
                },
                web_dir: cfg.web_dir.clone(),
                started: Instant::now(),
                sbcli_root,
                sbcli_allow_output_dir: allow,
                sbcli_prune: prune,
                webhook_backoff: Duration::from_secs(1),
                webhook_allow_local,
            }),
        })
    }

    /// The store (profiles, settings, products, calculations).
    pub fn store(&self) -> &Store {
        &self.inner.store
    }

    #[cfg(test)]
    pub(crate) fn with_webhook_backoff(self, d: Duration) -> AppState {
        let inner = Arc::try_unwrap(self.inner).unwrap_or_else(|_| panic!("state shared"));
        AppState {
            inner: Arc::new(Inner {
                webhook_backoff: d,
                ..inner
            }),
        }
    }

    /// Allow webhooks to the test receiver on 127.0.0.1.
    #[cfg(test)]
    pub(crate) fn with_local_webhooks(self) -> AppState {
        let inner = Arc::try_unwrap(self.inner).unwrap_or_else(|_| panic!("state shared"));
        AppState {
            inner: Arc::new(Inner {
                webhook_allow_local: true,
                ..inner
            }),
        }
    }
}

fn cors_layer(cfg: &ServerConfig, loopback: bool) -> Option<CorsLayer> {
    let mut origins: Vec<String> = cfg.cors_origins.clone();
    if loopback {
        origins.extend(
            [
                "tauri://localhost",
                "http://tauri.localhost",
                "https://tauri.localhost",
            ]
            .map(String::from),
        );
    }
    if origins.is_empty() {
        return None;
    }
    let allow = if origins.iter().any(|o| o == "*") {
        AllowOrigin::from(Any)
    } else {
        AllowOrigin::list(
            origins
                .iter()
                .filter_map(|o| HeaderValue::from_str(o.trim_end_matches('/')).ok()),
        )
    };
    Some(
        CorsLayer::new()
            .allow_origin(allow)
            .allow_methods([
                Method::GET,
                Method::POST,
                Method::PUT,
                Method::PATCH,
                Method::DELETE,
                Method::OPTIONS,
            ])
            .allow_headers([
                axum::http::header::CONTENT_TYPE,
                axum::http::header::AUTHORIZATION,
                HeaderName::from_static("x-api-key"),
                HeaderName::from_static("x-sb-token"),
                HeaderName::from_static("idempotency-key"),
            ])
            .expose_headers([
                HeaderName::from_static("idempotent-replayed"),
                axum::http::header::LOCATION,
            ])
            .max_age(Duration::from_secs(3600)),
    )
}

/// The complete app: API, static web UI, middleware (auth, limits, timeout, compression, tracing).
/// CORS is added by [`start`] (it depends on the config).
pub fn router(state: AppState) -> Router {
    let api = api::routes()
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            auth::require_auth,
        ))
        .layer(DefaultBodyLimit::max(BODY_LIMIT));
    Router::new()
        .merge(api)
        .fallback(web::static_handler)
        .with_state(state)
        .layer(RequestBodyLimitLayer::new(BODY_LIMIT))
        .layer(TimeoutLayer::with_status_code(
            StatusCode::REQUEST_TIMEOUT,
            REQUEST_TIMEOUT,
        ))
        .layer(CompressionLayer::new())
        .layer(TraceLayer::new_for_http())
}

/// Bind, spawn and return immediately.
pub async fn start(cfg: ServerConfig) -> anyhow::Result<RunningServer> {
    start_with(cfg, ServeOptions::default()).await
}

/// [`start`] with extra options (e.g. `insecure`).
pub async fn start_with(
    mut cfg: ServerConfig,
    opts: ServeOptions,
) -> anyhow::Result<RunningServer> {
    let loopback = cfg.bind.ip().is_loopback();
    if cfg.local_token.as_deref() == Some("") {
        cfg.local_token = Some(generate_token());
    }
    let has_keys = cfg.api_keys.iter().any(|k| !k.trim().is_empty());
    if !loopback && !has_keys && !opts.insecure {
        anyhow::bail!(
            "refusing to listen on {} without an API key: pass --api-key <key> (or --insecure to allow anyone on the network)",
            cfg.bind
        );
    }
    let state = AppState::new(&cfg)?;
    let mut app = router(state);
    if let Some(cors) = cors_layer(&cfg, loopback) {
        app = app.layer(cors);
    }
    let listener = tokio::net::TcpListener::bind(cfg.bind)
        .await
        .map_err(|e| anyhow::anyhow!("cannot listen on {}: {e}", cfg.bind))?;
    let addr = listener.local_addr()?;
    let (tx, rx) = tokio::sync::oneshot::channel::<()>();
    let task = tokio::spawn(async move {
        axum::serve(listener, app)
            .with_graceful_shutdown(async move {
                // Dropping the RunningServer must not stop the server; only shutdown() does.
                if rx.await.is_err() {
                    std::future::pending::<()>().await;
                }
            })
            .await
    });
    sb_io::render::warm_up();
    tracing::info!("StackBuilder RS listening on http://{addr}");
    Ok(RunningServer {
        addr,
        token: cfg.local_token.clone().filter(|t| !t.is_empty()),
        shutdown: Some(tx),
        task: Some(task),
    })
}

/// Run until Ctrl-C.
pub async fn serve(cfg: ServerConfig) -> anyhow::Result<()> {
    serve_with(cfg, ServeOptions::default()).await
}

/// [`serve`] with extra options.
pub async fn serve_with(cfg: ServerConfig, opts: ServeOptions) -> anyhow::Result<()> {
    let running = start_with(cfg, opts).await?;
    tokio::signal::ctrl_c().await?;
    tracing::info!("shutting down");
    running.stop().await
}
