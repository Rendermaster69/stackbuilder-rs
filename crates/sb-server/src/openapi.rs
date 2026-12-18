//! `GET /api/v1/openapi.json`: a hand-written OpenAPI 3.1 description (`openapi.json` next to
//! this file), with the crate version filled in.

use serde_json::Value;
use std::sync::OnceLock;

const SPEC: &str = include_str!("openapi.json");

/// The OpenAPI document (parsed once).
pub fn document() -> Value {
    static DOC: OnceLock<Value> = OnceLock::new();
    DOC.get_or_init(|| {
        let mut v: Value = serde_json::from_str(SPEC).unwrap_or_else(|e| {
            tracing::error!("openapi.json is invalid: {e}");
            serde_json::json!({ "openapi": "3.1.0", "info": { "title": "StackBuilder RS API" }, "paths": {} })
        });
        if let Some(info) = v.get_mut("info").and_then(Value::as_object_mut) {
            info.insert("version".into(), Value::String(env!("CARGO_PKG_VERSION").into()));
        }
        v
    })
    .clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spec_is_valid_json_with_all_routes() {
        let v: Value = serde_json::from_str(SPEC).expect("openapi.json parses");
        assert_eq!(v["openapi"], "3.1.0");
        let paths = v["paths"].as_object().unwrap();
        for p in [
            "/api/v1/health",
            "/api/v1/version",
            "/api/v1/solve",
            "/api/v1/solve-many",
            "/api/v1/presets",
            "/api/v1/profiles",
            "/api/v1/settings",
            "/api/v1/products",
            "/api/v1/products/{id}",
            "/api/v1/products/{id}/solve",
            "/api/v1/calculations",
            "/api/v1/calculations/{id}",
            "/api/v1/calculations/{id}/export/{format}",
            "/api/v1/batch",
            "/api/v1/batch/{id}/{file}",
            "/api/v1/export/{format}",
            "/api/v1/sbcli",
            "/api/v1/webhooks",
            "/api/v1/webhooks/test",
        ] {
            assert!(paths.contains_key(p), "missing {p}");
        }
        // every $ref points at an existing component
        let text = SPEC;
        for part in text.split("\"$ref\": \"#/components/").skip(1) {
            let r = part.split('"').next().unwrap();
            let mut node = &v["components"];
            for seg in r.split('/') {
                node = &node[seg];
            }
            assert!(!node.is_null(), "dangling $ref {r}");
        }
        assert_eq!(document()["info"]["version"], env!("CARGO_PKG_VERSION"));
    }
}
