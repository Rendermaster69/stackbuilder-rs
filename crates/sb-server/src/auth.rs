//! API authentication: API keys / local token, plus a Host check on loopback.

use crate::AppState;
use crate::api::ApiError;
use axum::extract::{Request, State};
use axum::http::{Method, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};

/// Paths that never need credentials.
fn is_public(path: &str) -> bool {
    matches!(path, "/api/v1/health" | "/api/v1/openapi.json")
}

fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

fn query_param<'a>(query: &'a str, name: &str) -> Option<&'a str> {
    query.split('&').find_map(|kv| {
        let (k, v) = kv.split_once('=')?;
        (k == name).then_some(v)
    })
}

/// Local host names accepted on a loopback bind.
fn local_host(host: &str) -> bool {
    let h = if let Some(rest) = host.strip_prefix('[') {
        rest.split(']').next().unwrap_or("")
    } else {
        host.rsplit_once(':')
            .map(|(h, p)| {
                if p.chars().all(|c| c.is_ascii_digit()) {
                    h
                } else {
                    host
                }
            })
            .unwrap_or(host)
    };
    let h = h.to_ascii_lowercase();
    h == "localhost"
        || h == "127.0.0.1"
        || h == "::1"
        || h.ends_with(".localhost")
        || h.starts_with("127.")
}

/// Origin of a browser request that may change data on an open loopback server: the page
/// itself, another local page, or the desktop webview. Blocks cross-site form posts (CSRF) to a
/// local server that runs without a token.
fn local_origin(origin: &str) -> bool {
    let Some((scheme, rest)) = origin.split_once("://") else {
        return false;
    };
    if !matches!(scheme, "http" | "https" | "tauri") {
        return false;
    }
    local_host(rest.split('/').next().unwrap_or(""))
}

fn credentials_of(req: &Request) -> Vec<String> {
    let mut out = Vec::new();
    let h = req.headers();
    for name in ["x-api-key", "x-sb-token"] {
        if let Some(v) = h.get(name).and_then(|v| v.to_str().ok()) {
            out.push(v.trim().to_string());
        }
    }
    if let Some(v) = h.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()) {
        if let Some(t) = v
            .strip_prefix("Bearer ")
            .or_else(|| v.strip_prefix("bearer "))
        {
            out.push(t.trim().to_string());
        }
    }
    if let Some(q) = req.uri().query() {
        for name in ["token", "api_key", "apiKey"] {
            if let Some(v) = query_param(q, name) {
                out.push(v.to_string());
            }
        }
    }
    out
}

pub async fn require_auth(State(st): State<AppState>, req: Request, next: Next) -> Response {
    let sec = &st.inner.security;
    if sec.loopback {
        if let Some(host) = req
            .headers()
            .get(header::HOST)
            .and_then(|v| v.to_str().ok())
        {
            if !local_host(host) {
                return ApiError::new(
                    StatusCode::FORBIDDEN,
                    "forbiddenHost",
                    format!("host '{host}' is not allowed on a local server"),
                )
                .into_response();
            }
        }
    }
    // Without credentials nothing stops a foreign web page from posting to a local server, so
    // only then the Origin is checked (with a token or API key a forged request cannot pass).
    let open_local = sec.loopback && sec.credentials.is_empty();
    if open_local && !matches!(*req.method(), Method::GET | Method::HEAD | Method::OPTIONS) {
        if let Some(origin) = req
            .headers()
            .get(header::ORIGIN)
            .and_then(|v| v.to_str().ok())
        {
            let configured = sec
                .allowed_origins
                .iter()
                .any(|o| o == "*" || o == origin.trim_end_matches('/'));
            if !local_origin(origin) && !configured {
                return ApiError::new(
                    StatusCode::FORBIDDEN,
                    "forbiddenOrigin",
                    format!("origin '{origin}' may not change data on a local server"),
                )
                .into_response();
            }
        }
    }
    if req.method() == Method::OPTIONS || is_public(req.uri().path()) || sec.credentials.is_empty()
    {
        return next.run(req).await;
    }
    let given = credentials_of(&req);
    let ok = given.iter().any(|g| {
        sec.credentials
            .iter()
            .any(|c| ct_eq(g.as_bytes(), c.as_bytes()))
    });
    if ok {
        next.run(req).await
    } else {
        let msg = if given.is_empty() {
            "missing credentials: send the header x-api-key (or x-sb-token for the local app)"
        } else {
            "invalid API key or token"
        };
        let mut r = ApiError::new(StatusCode::UNAUTHORIZED, "unauthorized", msg).into_response();
        r.headers_mut().insert(
            header::WWW_AUTHENTICATE,
            header::HeaderValue::from_static("Bearer"),
        );
        r
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hosts() {
        assert!(local_host("127.0.0.1:7878"));
        assert!(local_host("localhost"));
        assert!(local_host("[::1]:80"));
        assert!(local_host("tauri.localhost"));
        assert!(!local_host("evil.example.com"));
        assert!(!local_host("192.168.1.10:7878"));
        assert!(local_origin("http://127.0.0.1:7878"));
        assert!(local_origin("tauri://localhost"));
        assert!(local_origin("http://tauri.localhost"));
        assert!(!local_origin("https://evil.example.com"));
        assert!(!local_origin("null"));
    }

    #[test]
    fn compare() {
        assert!(ct_eq(b"abc", b"abc"));
        assert!(!ct_eq(b"abc", b"abd"));
        assert!(!ct_eq(b"abc", b"ab"));
        assert_eq!(query_param("a=1&token=xyz", "token"), Some("xyz"));
    }
}
