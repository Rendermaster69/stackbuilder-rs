//! CRM webhook: POST every stored calculation to `settings.webhookUrl`.
//!
//! Non-blocking (spawned), up to 4 attempts (1 + 3 retries, backoff x4), 10 s timeout per
//! attempt. Headers: `X-SB-Event`, `X-SB-Delivery` (unique per event, same across retries),
//! and `X-SB-Signature: sha256=<hex HMAC of the body>` when `webhookSecret` is set.

use crate::store::Calculation;
use hmac::{Hmac, KeyInit, Mac};
use serde_json::json;
use sha2::Sha256;
use std::time::Duration;

pub const EVENT_CREATED: &str = "calculation.created";
/// Test event sent by `POST /api/v1/webhooks/test`.
pub const EVENT_PING: &str = "ping";
const ATTEMPTS: u32 = 4;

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
) -> Result<u16, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(10)))
        .http_status_as_error(false)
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
                Err(format!("HTTP {code}"))
            }
        }
        Err(e) => Err(e.to_string()),
    }
}

/// Send one `ping` event now (no retries). Ok = HTTP status of the receiver (2xx).
pub fn send_ping(url: &str, secret: Option<&str>) -> Result<u16, String> {
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return Err(format!(
            "webhook url '{url}' must start with http:// or https://"
        ));
    }
    let delivery = uuid::Uuid::new_v4().to_string();
    let body = serde_json::to_vec(
        &json!({ "event": EVENT_PING, "deliveryId": delivery, "sentAt": crate::store::now_iso() }),
    )
    .unwrap_or_default();
    post_once(url, &body, EVENT_PING, &delivery, secret)
}

/// Fire and forget (with retries).
pub fn spawn(url: String, secret: Option<String>, calc: Calculation, backoff: Duration) {
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        tracing::warn!("webhook url '{url}' ignored: must start with http:// or https://");
        return;
    }
    let delivery = uuid::Uuid::new_v4().to_string();
    let body = payload(EVENT_CREATED, &delivery, &calc);
    tokio::spawn(async move {
        let mut wait = backoff;
        for attempt in 1..=ATTEMPTS {
            let (u, b, d, s) = (url.clone(), body.clone(), delivery.clone(), secret.clone());
            let res = tokio::task::spawn_blocking(move || {
                post_once(&u, &b, EVENT_CREATED, &d, s.as_deref())
            })
            .await;
            match res {
                Ok(Ok(code)) => {
                    tracing::info!("webhook {delivery} delivered (HTTP {code}, attempt {attempt})");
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
}
