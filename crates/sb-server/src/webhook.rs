//! CRM webhook: POST every stored calculation to `settings.webhookUrl`.
//!
//! Non-blocking (spawned), up to 4 attempts (1 + 3 retries, backoff x4), 10 s timeout per
//! attempt. Headers: `X-SB-Event`, `X-SB-Delivery` (unique per event, same across retries),
//! and `X-SB-Signature: sha256=<hex HMAC of the body>` when `webhookSecret` is set.
//!
//! Destinations: loopback, link-local (cloud metadata such as 169.254.169.254), unspecified,
//! multicast and broadcast addresses are refused, unless `SB_WEBHOOK_ALLOW_LOCAL=1` is set
//! (e.g. a CRM on the same machine). The host is resolved and checked again before every
//! delivery, and redirects are not followed. Private LAN addresses are allowed: on-premise
//! CRMs live there.

use crate::store::Calculation;
use hmac::{Hmac, KeyInit, Mac};
use serde_json::json;
use sha2::Sha256;
use std::net::{IpAddr, ToSocketAddrs};
use std::time::Duration;

pub const EVENT_CREATED: &str = "calculation.created";
/// Test event sent by `POST /api/v1/webhooks/test`.
pub const EVENT_PING: &str = "ping";
const ATTEMPTS: u32 = 4;
/// Environment variable that allows webhooks to loopback / link-local addresses.
pub const ALLOW_LOCAL_ENV: &str = "SB_WEBHOOK_ALLOW_LOCAL";

/// Why a delivery failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SendError {
    /// The URL or its destination is not allowed (not retried).
    Refused(String),
    /// The receiver answered with a non-2xx status.
    Status(u16),
    /// No answer (DNS, connection, TLS, timeout). Details are logged, not returned to clients.
    Transport(String),
}

impl std::fmt::Display for SendError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SendError::Refused(m) | SendError::Transport(m) => f.write_str(m),
            SendError::Status(c) => write!(f, "HTTP {c}"),
        }
    }
}

fn blocked_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            v4.is_loopback()
                || v4.is_link_local()
                // 0.0.0.0/8 ("this host"; Linux connects 0.x.x.x to the local machine)
                || v4.octets()[0] == 0
                || v4.is_multicast()
                || v4.is_broadcast()
        }
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return blocked_ip(IpAddr::V4(v4));
            }
            v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                // fe80::/10 link-local
                || (v6.segments()[0] & 0xffc0) == 0xfe80
        }
    }
}

/// Scheme, host and port of a webhook URL.
fn parse_url(url: &str) -> Result<(String, u16), SendError> {
    let uri: axum::http::Uri = url
        .parse()
        .map_err(|_| SendError::Refused(format!("webhook url '{url}' is not a valid URL")))?;
    let port = match uri.scheme_str() {
        Some("http") => 80,
        Some("https") => 443,
        _ => {
            return Err(SendError::Refused(format!(
                "webhook url '{url}' must start with http:// or https://"
            )));
        }
    };
    let host = uri
        .host()
        .filter(|h| !h.is_empty())
        .ok_or_else(|| SendError::Refused(format!("webhook url '{url}' has no host")))?;
    let host = host
        .trim_start_matches('[')
        .trim_end_matches(']')
        .to_string();
    Ok((host, uri.port_u16().unwrap_or(port)))
}

/// Check the destination of a webhook URL. `resolve`: also look up a host name (a name that
/// does not resolve passes; delivery checks again). Loopback names are refused without a lookup.
pub fn check_destination(url: &str, allow_local: bool, resolve: bool) -> Result<(), SendError> {
    let (host, port) = parse_url(url)?;
    if allow_local {
        return Ok(());
    }
    let refused = || {
        SendError::Refused(format!(
            "webhook url '{url}' points to a local or link-local address; set {ALLOW_LOCAL_ENV}=1 on the server to allow that"
        ))
    };
    let lower = host.to_ascii_lowercase();
    let name = lower.strip_suffix('.').unwrap_or(&lower);
    if name == "localhost" || name.ends_with(".localhost") {
        return Err(refused());
    }
    if let Ok(ip) = host.parse::<IpAddr>() {
        return if blocked_ip(ip) {
            Err(refused())
        } else {
            Ok(())
        };
    }
    if resolve {
        if let Ok(addrs) = (host.as_str(), port).to_socket_addrs() {
            if addrs.into_iter().any(|a| blocked_ip(a.ip())) {
                return Err(refused());
            }
        }
    }
    Ok(())
}

pub fn signature(secret: &str, body: &[u8]) -> String {
    let Ok(mut mac) = <Hmac<Sha256> as KeyInit>::new_from_slice(secret.as_bytes()) else {
        return String::new();
    };
    mac.update(body);
    let bytes = mac.finalize().into_bytes();
    let mut hex = String::with_capacity(64);
    for b in bytes.iter() {
        hex.push_str(&format!("{b:02x}"));
    }
    format!("sha256={hex}")
}

/// The JSON body sent to the webhook.
pub fn payload(event: &str, delivery: &str, calc: &Calculation) -> Vec<u8> {
    serde_json::to_vec(&json!({
        "event": event,
        "deliveryId": delivery,
        "sentAt": crate::store::now_iso(),
        "calculation": calc,
    }))
    .unwrap_or_default()
}

fn post_once(
    url: &str,
    body: &[u8],
    event: &str,
    delivery: &str,
    secret: Option<&str>,
    allow_local: bool,
) -> Result<u16, SendError> {
    check_destination(url, allow_local, true)?;
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(10)))
        .http_status_as_error(false)
        // a redirect could lead to an address the check above refuses
        .max_redirects(0)
        .user_agent(concat!(
            "StackBuilderRS-Webhook/",
            env!("CARGO_PKG_VERSION")
        ))
        .build()
        .into();
    let mut rq = agent
        .post(url)
        .header("Content-Type", "application/json")
        .header("X-SB-Event", event)
        .header("X-SB-Delivery", delivery);
    if let Some(s) = secret.filter(|s| !s.is_empty()) {
        rq = rq.header("X-SB-Signature", signature(s, body).as_str());
    }
    match rq.send(body) {
        Ok(resp) => {
            let code = resp.status().as_u16();
            if (200..300).contains(&code) {
                Ok(code)
            } else {
                Err(SendError::Status(code))
            }
        }
        Err(e) => Err(SendError::Transport(e.to_string())),
    }
}

/// Send one `ping` event now (no retries). Ok = HTTP status of the receiver (2xx).
pub fn send_ping(url: &str, secret: Option<&str>, allow_local: bool) -> Result<u16, SendError> {
    let delivery = uuid::Uuid::new_v4().to_string();
    let body = serde_json::to_vec(
        &json!({ "event": EVENT_PING, "deliveryId": delivery, "sentAt": crate::store::now_iso() }),
    )
    .unwrap_or_default();
    post_once(url, &body, EVENT_PING, &delivery, secret, allow_local)
}

/// Fire and forget (with retries).
pub fn spawn(
    url: String,
    secret: Option<String>,
    calc: Calculation,
    backoff: Duration,
    allow_local: bool,
) {
    if let Err(e) = check_destination(&url, allow_local, false) {
        tracing::warn!("webhook ignored: {e}");
        return;
    }
    let delivery = uuid::Uuid::new_v4().to_string();
    let body = payload(EVENT_CREATED, &delivery, &calc);
    tokio::spawn(async move {
        let mut wait = backoff;
        for attempt in 1..=ATTEMPTS {
            let (u, b, d, s) = (url.clone(), body.clone(), delivery.clone(), secret.clone());
            let res = tokio::task::spawn_blocking(move || {
                post_once(&u, &b, EVENT_CREATED, &d, s.as_deref(), allow_local)
            })
            .await;
            match res {
                Ok(Ok(code)) => {
                    tracing::info!("webhook {delivery} delivered (HTTP {code}, attempt {attempt})");
                    return;
                }
                Ok(Err(SendError::Refused(e))) => {
                    tracing::warn!("webhook {delivery} not sent: {e}");
                    return;
                }
                Ok(Err(e)) => {
                    tracing::warn!("webhook {delivery} attempt {attempt}/{ATTEMPTS} failed: {e}")
                }
                Err(e) => tracing::warn!("webhook {delivery} attempt {attempt} panicked: {e}"),
            }
            if attempt < ATTEMPTS {
                tokio::time::sleep(wait).await;
                wait *= 4;
            }
        }
        tracing::error!(
            "webhook {delivery} for calculation {} given up after {ATTEMPTS} attempts",
            calc.id
        );
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hmac_signature() {
        // RFC 4231 test case 2
        let s = signature("Jefe", b"what do ya want for nothing?");
        assert_eq!(
            s,
            "sha256=5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
    }

    #[test]
    fn local_destinations_are_refused() {
        for url in [
            "http://127.0.0.1:7878/api/v1/calculations",
            "http://localhost:7878/",
            "http://app.localhost/",
            "http://169.254.169.254/latest/meta-data/",
            "http://[::1]:7878/",
            "http://[fe80::1]/",
            "http://[::ffff:127.0.0.1]/",
            "http://0.0.0.0:7878/",
            "http://0.1.2.3/",
            "http://LOCALHOST./",
        ] {
            let e = check_destination(url, false, true).unwrap_err();
            assert!(matches!(e, SendError::Refused(_)), "{url}: {e:?}");
            assert!(
                check_destination(url, true, true).is_ok(),
                "{url} with allow flag"
            );
        }
        for url in [
            "https://crm.example.com/hooks/stackbuilder",
            "http://192.168.1.20:8080/hook",
            "http://10.0.0.5/hook",
        ] {
            assert!(check_destination(url, false, false).is_ok(), "{url}");
        }
        assert!(check_destination("ftp://x/", true, false).is_err());
        assert!(check_destination("http:///nohost", false, false).is_err());
    }
}
