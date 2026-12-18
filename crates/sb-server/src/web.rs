//! The web UI: embedded at compile time (`web/`), or served from disk when `web_dir` is set.
//! Unknown paths without a file extension fall back to `index.html` (single-page app).

use crate::AppState;
use crate::api::ApiError;
use axum::extract::{Request, State};
use axum::http::{HeaderValue, Method, StatusCode, header};
use axum::response::{IntoResponse, Response};
use rust_embed::RustEmbed;
use std::path::{Component, Path};

#[derive(RustEmbed)]
#[folder = "../../web"]
#[allow_missing = true]
#[exclude = "node_modules/*"]
#[exclude = "**/.DS_Store"]
struct WebAssets;

const PLACEHOLDER: &str = r#"<!DOCTYPE html><html lang="nl"><head><meta charset="utf-8"><title>StackBuilder RS</title>
<style>body{font-family:'Segoe UI',system-ui,sans-serif;background:#0f172a;color:#e2e8f0;display:grid;place-items:center;height:100vh;margin:0}
main{max-width:560px}a{color:#7dd3fc}code{background:#1e293b;padding:2px 6px;border-radius:4px}</style></head>
<body><main><h1>StackBuilder RS</h1><p>De API draait. De web-interface is niet meegebouwd in deze versie.</p>
<p>API: <a href="/api/v1/health">/api/v1/health</a> &middot; <a href="/api/v1/openapi.json">/api/v1/openapi.json</a></p></main></body></html>"#;

fn content_type(path: &str) -> HeaderValue {
    let mime = mime_guess::from_path(path).first_or_octet_stream();
    let s = if mime.type_() == "text" || mime.essence_str() == "application/javascript" {
        format!("{}; charset=utf-8", mime.essence_str())
    } else {
        mime.essence_str().to_string()
    };
    HeaderValue::from_str(&s).unwrap_or(HeaderValue::from_static("application/octet-stream"))
}

fn respond(path: &str, bytes: Vec<u8>, dev: bool) -> Response {
    let mut r = (StatusCode::OK, bytes).into_response();
    r.headers_mut()
        .insert(header::CONTENT_TYPE, content_type(path));
    let cache = if dev || path.ends_with(".html") {
        "no-cache"
    } else {
        "public, max-age=300"
    };
    r.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static(cache));
    r.headers_mut().insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    r.headers_mut().insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    r
}

/// Safe relative path (no `..`, no absolute paths).
fn clean(path: &str) -> Option<String> {
    let p = Path::new(path);
    let mut parts = Vec::new();
    for c in p.components() {
        match c {
            Component::Normal(s) => parts.push(s.to_str()?.to_string()),
            Component::CurDir => {}
            _ => return None,
        }
    }
    Some(parts.join("/"))
}

fn load(st: &AppState, rel: &str) -> Option<Vec<u8>> {
    match &st.inner.web_dir {
        Some(dir) => {
            let full = dir.join(rel);
            if full.is_file() {
                std::fs::read(full).ok()
            } else {
                None
            }
        }
        None => WebAssets::get(rel).map(|f| f.data.into_owned()),
    }
}

pub async fn static_handler(State(st): State<AppState>, req: Request) -> Response {
    let path = req.uri().path().to_string();
    if path.starts_with("/api/") || path == "/api" {
        return ApiError::new(
            StatusCode::NOT_FOUND,
            "notFound",
            format!("no API route {} {path}", req.method()),
        )
        .into_response();
    }
    if req.method() != Method::GET && req.method() != Method::HEAD {
        return ApiError::new(
            StatusCode::METHOD_NOT_ALLOWED,
            "methodNotAllowed",
            "only GET is supported here",
        )
        .into_response();
    }
    let decoded = percent_decode(path.trim_start_matches('/'));
    let Some(rel) = clean(&decoded) else {
        return ApiError::new(StatusCode::BAD_REQUEST, "badPath", "invalid path").into_response();
    };
    let rel = if rel.is_empty() {
        "index.html".to_string()
    } else {
        rel
    };
    let dev = st.inner.web_dir.is_some();
    if let Some(bytes) = load(&st, &rel) {
        return respond(&rel, bytes, dev);
    }
    // directory index
    if let Some(bytes) = load(&st, &format!("{rel}/index.html")) {
        return respond("index.html", bytes, dev);
    }
    // SPA fallback for routes without an extension
    let last = rel.rsplit('/').next().unwrap_or("");
    if !last.contains('.') {
        let bytes = load(&st, "index.html").unwrap_or_else(|| PLACEHOLDER.as_bytes().to_vec());
        return respond("index.html", bytes, dev);
    }
    ApiError::new(
        StatusCode::NOT_FOUND,
        "notFound",
        format!("{rel} not found"),
    )
    .into_response()
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) =
                u8::from_str_radix(std::str::from_utf8(&b[i + 1..i + 3]).unwrap_or("zz"), 16)
            {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleans_paths() {
        assert_eq!(clean("css/app.css").as_deref(), Some("css/app.css"));
        assert_eq!(clean("./a/b.js").as_deref(), Some("a/b.js"));
        assert_eq!(clean("../secret"), None);
        assert_eq!(clean("a/../../b"), None);
        assert_eq!(percent_decode("a%20b%2"), "a b%2");
    }
}
