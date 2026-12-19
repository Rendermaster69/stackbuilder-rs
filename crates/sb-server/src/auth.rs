//! API authentication: API keys / local token, plus a Host check on loopback.

use crate::AppState;
use crate::api::ApiError;
use axum::extract::{Request, State};
use axum::http::{Method, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use std::net::IpAddr;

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

/// Percent-decode a query value (`k%2Fey%2B1%3D` -> `k/ey+1=`, as the UI builds download links
/// with `encodeURIComponent`). A `+` stays a `+`. None when nothing is encoded or the result is
/// not UTF-8.
fn percent_decode(v: &str) -> Option<String> {
    if !v.contains('%') {
        return None;
    }
    let hex = |b: u8| (b as char).to_digit(16).map(|d| d as u8);
    let b = v.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match (
            b[i],
            b.get(i + 1).copied().and_then(hex),
            b.get(i + 2).copied().and_then(hex),
        ) {
            (b'%', Some(h), Some(l)) => {
                out.push(h * 16 + l);
                i += 3;
            }
            (c, _, _) => {
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8(out).ok()
}

/// The host part of a `Host` header value (`name`, `name:port`, `[v6]:port` or a bare v6 address).
fn host_part(host: &str) -> &str {
    if let Some(rest) = host.strip_prefix('[') {
        return rest.split(']').next().unwrap_or("");
    }
    if host.parse::<IpAddr>().is_ok() {
        return host;
    }
    match host.rsplit_once(':') {
        Some((h, p)) if p.chars().all(|c| c.is_ascii_digit()) => h,
        _ => host,
    }
}

/// Host names accepted on a loopback bind: loopback IP addresses and `localhost` /
/// `*.localhost` (which always resolve to loopback). Any other name, even one that starts with
/// "127.", can be a DNS name an attacker rebinds to 127.0.0.1 (DNS rebinding).
fn local_host(host: &str) -> bool {
    let h = host_part(host.trim()).to_ascii_lowercase();
    if let Ok(ip) = h.parse::<IpAddr>() {
        return match ip {
            IpAddr::V4(v4) => v4.is_loopback(),
            IpAddr::V6(v6) => {
                v6.is_loopback() || v6.to_ipv4_mapped().is_some_and(|v4| v4.is_loopback())
            }
        };
    }
    let name = h.strip_suffix('.').unwrap_or(&h);
    name == "localhost" || name.ends_with(".localhost")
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
                out.extend(percent_decode(v));
            }
        }
    }
    out
}

pub async fn require_auth(State(st): State<AppState>, req: Request, next: Next) -> Response {
    let sec = &st.inner.security;
    if sec.loopback {
        // HTTP/1 sends `Host`; HTTP/2 the URI authority. Browsers always send one of them.
        let host = req
            .headers()
            .get(header::HOST)
            .and_then(|v| v.to_str().ok())
            .map(str::to_string)
            .or_else(|| req.uri().authority().map(|a| a.to_string()));
        let refuse = match &host {
            Some(h) if local_host(h) => None,
            Some(h) => Some(format!("host '{h}' is not allowed on a local server")),
            None => Some("a Host header is required on a local server".to_string()),
        };
        if let Some(msg) = refuse {
            return ApiError::new(StatusCode::FORBIDDEN, "forbiddenHost", msg).into_response();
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
    fn rebinding_names_are_not_local() {
        // DNS names that merely start with "127." can point anywhere (DNS rebinding)
        assert!(!local_host("127.attacker.example:7891"));
        assert!(!local_host("127.0.0.1.attacker.example:7891"));
        assert!(!local_host("127.0.0.1.nip.io"));
        assert!(!local_host("localhost.attacker.example"));
        assert!(!local_host("[::ffff:192.168.1.1]:80"));
        assert!(!local_host(""));
        assert!(!local_origin("http://127.0.0.1.attacker.example:7891"));
        assert!(!local_origin("http://127.attacker.example"));
        // loopback addresses and localhost names stay allowed
        assert!(local_host("127.0.0.2:7878"));
        assert!(local_host("::1"));
        assert!(local_host("[::1]"));
        assert!(local_host("[::ffff:127.0.0.1]:7878"));
        assert!(local_host("LOCALHOST:7878"));
        assert!(local_host("localhost."));
        assert!(local_host("app.localhost:7878"));
    }

    #[test]
    fn compare() {
        assert!(ct_eq(b"abc", b"abc"));
        assert!(!ct_eq(b"abc", b"abd"));
        assert!(!ct_eq(b"abc", b"ab"));
        assert_eq!(query_param("a=1&token=xyz", "token"), Some("xyz"));
        assert_eq!(percent_decode("k%2Fey%2B1%3D").as_deref(), Some("k/ey+1="));
        assert_eq!(percent_decode("k/ey+1="), None);
        assert_eq!(percent_decode("50%").as_deref(), Some("50%"));
        assert_eq!(percent_decode("%zz%4").as_deref(), Some("%zz%4"));
    }
}
