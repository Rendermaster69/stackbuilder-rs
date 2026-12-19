//! Integration-style tests: the full router (auth, limits, routes) driven with `oneshot`.

use crate::{AppState, ServerConfig, router};
use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::time::Duration;
use tower::ServiceExt;

const TOKEN: &str = "test-token-123";

/// Temporary data folder, removed on drop.
struct TempDir(PathBuf);

impl TempDir {
    fn new() -> TempDir {
        let p =
            std::env::temp_dir().join(format!("sb-server-test-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&p).unwrap();
        TempDir(p)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn state(dir: &TempDir) -> AppState {
    AppState::new(&ServerConfig {
        data_dir: Some(dir.0.clone()),
        local_token: Some(TOKEN.into()),
        ..Default::default()
    })
    .unwrap()
}

fn app() -> (Router, TempDir) {
    let dir = TempDir::new();
    (router(state(&dir)), dir)
}

fn get(uri: &str) -> Request<Body> {
    Request::builder()
        .uri(uri)
        .header(header::HOST, "127.0.0.1:7878")
        .header("x-sb-token", TOKEN)
        .body(Body::empty())
        .unwrap()
}

fn send_json(method: &str, uri: &str, body: &Value) -> Request<Body> {
    Request::builder()
        .method(method)
        .uri(uri)
        .header(header::HOST, "127.0.0.1:7878")
        .header("x-sb-token", TOKEN)
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(serde_json::to_vec(body).unwrap()))
        .unwrap()
}

async fn call(app: &Router, req: Request<Body>) -> (StatusCode, axum::http::HeaderMap, Vec<u8>) {
    let resp = app.clone().oneshot(req).await.unwrap();
    let status = resp.status();
    let headers = resp.headers().clone();
    let bytes = resp
        .into_body()
        .collect()
        .await
        .unwrap()
        .to_bytes()
        .to_vec();
    (status, headers, bytes)
}

async fn call_json(app: &Router, req: Request<Body>) -> (StatusCode, Value) {
    let (s, _, b) = call(app, req).await;
    let v = serde_json::from_slice(&b)
        .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&b).into_owned()));
    (s, v)
}

fn knuffel() -> Value {
    json!({ "product": { "name": "Knuffel beer", "sku": "RT-1001", "length": 385, "width": 285, "height": 230, "weight": 6.4 }, "pallet": "EUR" })
}

#[tokio::test]
async fn health_is_public() {
    let (app, _d) = app();
    let req = Request::builder()
        .uri("/api/v1/health")
        .header(header::HOST, "localhost:7878")
        .body(Body::empty())
        .unwrap();
    let (s, v) = call_json(&app, req).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["status"], "ok");
    assert!(v["engine"].as_str().unwrap().contains("stackbuilder"));
}

#[tokio::test]
async fn auth_is_required_and_accepts_every_credential_form() {
    let (app, _d) = app();
    let bare = || {
        Request::builder()
            .uri("/api/v1/presets")
            .header(header::HOST, "127.0.0.1")
    };
    let (s, v) = call_json(&app, bare().body(Body::empty()).unwrap()).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    assert_eq!(v["ok"], false);
    assert_eq!(v["error"]["code"], "unauthorized");
    let (s, _) = call_json(
        &app,
        bare()
            .header("x-sb-token", "wrong")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    for req in [
        bare()
            .header("x-sb-token", TOKEN)
            .body(Body::empty())
            .unwrap(),
        bare()
            .header("x-api-key", TOKEN)
            .body(Body::empty())
            .unwrap(),
        bare()
            .header(header::AUTHORIZATION, format!("Bearer {TOKEN}"))
            .body(Body::empty())
            .unwrap(),
        Request::builder()
            .uri(format!("/api/v1/presets?token={TOKEN}"))
            .header(header::HOST, "127.0.0.1")
            .body(Body::empty())
            .unwrap(),
    ] {
        let (s, _) = call_json(&app, req).await;
        assert_eq!(s, StatusCode::OK);
    }
    // DNS rebinding protection on a loopback bind
    let evil = Request::builder()
        .uri("/api/v1/presets")
        .header(header::HOST, "evil.example.com")
        .header("x-sb-token", TOKEN)
        .body(Body::empty())
        .unwrap();
    let (s, _) = call_json(&app, evil).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn open_local_server_refuses_cross_site_posts() {
    // no token: anyone local may call, but a foreign web page may not change data (CSRF)
    let dir = TempDir::new();
    let open = router(
        AppState::new(&ServerConfig {
            data_dir: Some(dir.0.clone()),
            ..Default::default()
        })
        .unwrap(),
    );
    let (s, _) = call_json(
        &open,
        Request::builder()
            .uri("/api/v1/presets")
            .header(header::HOST, "localhost")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    for (origin, expect) in [
        (Some("https://evil.example.com"), StatusCode::FORBIDDEN),
        (Some("null"), StatusCode::FORBIDDEN),
        (Some("http://127.0.0.1:7878"), StatusCode::OK),
        (Some("tauri://localhost"), StatusCode::OK),
        (None, StatusCode::OK),
    ] {
        let mut req = send_json("POST", "/api/v1/solve", &knuffel());
        if let Some(o) = origin {
            req.headers_mut().insert(header::ORIGIN, o.parse().unwrap());
        }
        let (s, v) = call_json(&open, req).await;
        assert_eq!(s, expect, "{origin:?}: {v}");
    }
    // with a token the Origin does not matter (a forged request cannot carry the token)
    let (app, _d) = app();
    let mut req = send_json("POST", "/api/v1/solve", &knuffel());
    req.headers_mut()
        .insert(header::ORIGIN, "https://crm.example.com".parse().unwrap());
    let (s, _) = call_json(&app, req).await;
    assert_eq!(s, StatusCode::OK);
}

#[tokio::test]
async fn presets_profiles_version_openapi() {
    let (app, _d) = app();
    let (s, v) = call_json(&app, get("/api/v1/presets")).await;
    assert_eq!(s, StatusCode::OK);
    assert!(!v["pallets"].as_array().unwrap().is_empty());
    assert!(!v["containers"].as_array().unwrap().is_empty());
    assert!(v["flutes"].is_array());
    let (s, v) = call_json(&app, get("/api/v1/profiles")).await;
    assert_eq!(s, StatusCode::OK);
    assert!(v["klanten"].get("Standaard").is_some());
    let (_, v) = call_json(&app, get("/api/v1/version")).await;
    assert_eq!(v["api"], "v1");
    assert_eq!(v["auth"]["required"], true);
    let req = Request::builder()
        .uri("/api/v1/openapi.json")
        .header(header::HOST, "127.0.0.1")
        .body(Body::empty())
        .unwrap();
    let (s, v) = call_json(&app, req).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["openapi"], "3.1.0");
    let (s, v) = call_json(&app, get("/api/v1/nope")).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    assert_eq!(v["error"]["code"], "notFound");
}

#[tokio::test]
async fn solve_round_trip_echoes_external_id() {
    let (app, _d) = app();
    let mut body = knuffel();
    body["extra"] = json!({ "externalId": "DEAL-1", "crmId": 42 });
    let (s, v) = call_json(&app, send_json("POST", "/api/v1/solve", &body)).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["ok"], true, "{v}");
    assert!(v["pallets"][0]["count"].as_u64().unwrap() > 0);
    assert!(!v["pallets"][0]["tiHi"].as_str().unwrap().is_empty());
    assert_eq!(v["extra"]["externalId"], "DEAL-1");
    assert_eq!(v["extra"]["crmId"], 42);

    // invalid input: engine answers ok=false (200), malformed JSON is a 400
    let (s, v) = call_json(
        &app,
        send_json(
            "POST",
            "/api/v1/solve",
            &json!({ "product": { "length": -1, "width": 10, "height": 10 } }),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["ok"], false);
    let bad = Request::builder()
        .method("POST")
        .uri("/api/v1/solve")
        .header(header::HOST, "127.0.0.1")
        .header("x-sb-token", TOKEN)
        .body(Body::from("{ not json"))
        .unwrap();
    let (s, v) = call_json(&app, bad).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert_eq!(v["error"]["code"], "invalidJson");
    assert_eq!(v["messages"][0]["level"], "error");
}

#[tokio::test]
async fn solve_many_keeps_order() {
    let (app, _d) = app();
    let a = knuffel();
    let b = json!({ "product": { "name": "Puzzel", "length": 310, "width": 230, "height": 240, "weight": 7.1 } });
    let (s, v) = call_json(
        &app,
        send_json("POST", "/api/v1/solve-many", &json!([a, b])),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    let arr = v.as_array().unwrap();
    assert_eq!(arr.len(), 2);
    assert_eq!(arr[0]["chain"][0]["name"], "Knuffel beer");
    assert_eq!(arr[1]["chain"][0]["name"], "Puzzel");
    let (s, v) = call_json(
        &app,
        send_json("POST", "/api/v1/solve-many", &json!({ "requests": [b] })),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v.as_array().unwrap().len(), 1);
}

fn multipart(boundary: &str, parts: &[(&str, Option<&str>, &str)]) -> Vec<u8> {
    let mut out = String::new();
    for (name, filename, content) in parts {
        out.push_str(&format!("--{boundary}\r\n"));
        match filename {
            Some(f) => out.push_str(&format!("Content-Disposition: form-data; name=\"{name}\"; filename=\"{f}\"\r\nContent-Type: text/csv\r\n\r\n")),
            None => out.push_str(&format!("Content-Disposition: form-data; name=\"{name}\"\r\n\r\n")),
        }
        out.push_str(content);
        out.push_str("\r\n");
    }
    out.push_str(&format!("--{boundary}--\r\n"));
    out.into_bytes()
}

#[tokio::test]
async fn batch_csv_with_download() {
    let (app, _d) = app();
    let csv = "naam;sku;lengte;breedte;hoogte;gewicht;aantal\nKnuffel beer;RT-1001;385;285;230;6,4;1200\nPuzzel 1000;RT-2040;310;230;240;7,1;800\n";
    let defaults = json!({ "pallet": "EUR", "constraints": { "maxHeight": 1800 } }).to_string();
    let boundary = "XsbBoundary42";
    let body = multipart(
        boundary,
        &[
            ("file", Some("lijst.csv"), csv),
            ("defaults", None, &defaults),
        ],
    );
    let req = Request::builder()
        .method("POST")
        .uri("/api/v1/batch")
        .header(header::HOST, "127.0.0.1")
        .header("x-sb-token", TOKEN)
        .header(
            header::CONTENT_TYPE,
            format!("multipart/form-data; boundary={boundary}"),
        )
        .body(Body::from(body))
        .unwrap();
    let (s, v) = call_json(&app, req).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let results = v["results"].as_array().unwrap();
    assert_eq!(results.len(), 2);
    assert!(results.iter().all(|r| r["ok"] == true));
    assert_eq!(v["requests"][1]["product"]["sku"], "RT-2040");
    let url = v["downloadUrl"].as_str().unwrap().to_string();
    assert!(url.starts_with("/api/v1/batch/") && url.ends_with("/results.xlsx"));

    // the UI appends ?token= to the download link
    let dl = Request::builder()
        .uri(format!("{url}?token={TOKEN}"))
        .header(header::HOST, "127.0.0.1")
        .body(Body::empty())
        .unwrap();
    let (s, h, bytes) = call(&app, dl).await;
    assert_eq!(s, StatusCode::OK);
    assert!(bytes.starts_with(b"PK"), "xlsx is a zip");
    assert!(
        h.get(header::CONTENT_DISPOSITION)
            .unwrap()
            .to_str()
            .unwrap()
            .starts_with("attachment")
    );
    let (s, _, csv_out) = call(&app, get(v["csvUrl"].as_str().unwrap())).await;
    assert_eq!(s, StatusCode::OK);
    assert!(String::from_utf8_lossy(&csv_out).contains("Knuffel beer"));
    let (s, _) = call_json(&app, get("/api/v1/batch/deadbeef/results.xlsx")).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _) = call_json(&app, get("/api/v1/batch/x/secret.txt")).await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    // raw CSV body works too (CRM friendly)
    let raw = Request::builder()
        .method("POST")
        .uri("/api/v1/batch?filename=lijst.csv")
        .header(header::HOST, "127.0.0.1")
        .header("x-api-key", TOKEN)
        .header(header::CONTENT_TYPE, "text/csv")
        .body(Body::from(csv))
        .unwrap();
    let (s, v) = call_json(&app, raw).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["count"], 2);
}

#[tokio::test]
async fn calculations_are_idempotent_by_external_id_and_key() {
    let (app, _d) = app();
    let body = json!({ "externalId": "DEAL-7", "name": "Offerte 7", "meta": { "owner": "verkoop" }, "request": knuffel() });
    let (s, h, b) = call(&app, send_json("POST", "/api/v1/calculations", &body)).await;
    assert_eq!(s, StatusCode::CREATED);
    let first: Value = serde_json::from_slice(&b).unwrap();
    let id = first["id"].as_str().unwrap().to_string();
    assert_eq!(
        h.get(header::LOCATION).unwrap(),
        &format!("/api/v1/calculations/{id}")
    );
    assert_eq!(first["externalId"], "DEAL-7");
    assert_eq!(first["response"]["extra"]["externalId"], "DEAL-7");

    // same externalId + same request: replay
    let (s, h, b) = call(&app, send_json("POST", "/api/v1/calculations", &body)).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(h.get("idempotent-replayed").unwrap(), "true");
    assert_eq!(
        serde_json::from_slice::<Value>(&b).unwrap()["id"],
        id.as_str()
    );

    // same externalId, changed request: new calculation (history kept)
    let mut changed = body.clone();
    changed["request"]["product"]["weight"] = json!(6.9);
    let (s, v) = call_json(&app, send_json("POST", "/api/v1/calculations", &changed)).await;
    assert_eq!(s, StatusCode::CREATED);
    assert_ne!(v["id"], id.as_str());

    // Idempotency-Key header
    let mut req = send_json("POST", "/api/v1/calculations", &knuffel());
    req.headers_mut()
        .insert("idempotency-key", "key-1".parse().unwrap());
    let (s, v1) = call_json(&app, req).await;
    assert_eq!(s, StatusCode::CREATED);
    let mut req = send_json("POST", "/api/v1/calculations", &knuffel());
    req.headers_mut()
        .insert("idempotency-key", "key-1".parse().unwrap());
    let (s, v2) = call_json(&app, req).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v1["id"], v2["id"]);

    let (_, list) = call_json(&app, get("/api/v1/calculations?externalId=DEAL-7")).await;
    assert_eq!(list["count"], 2);
    assert_eq!(list["items"][0]["externalId"], "DEAL-7");
    let (s, v) = call_json(&app, get(&format!("/api/v1/calculations/{id}"))).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["meta"]["owner"], "verkoop");

    // exports of a stored calculation
    let (s, h, b) = call(&app, get(&format!("/api/v1/calculations/{id}/export/xlsx"))).await;
    assert_eq!(s, StatusCode::OK);
    assert!(b.starts_with(b"PK"));
    assert!(
        h.get(header::CONTENT_TYPE)
            .unwrap()
            .to_str()
            .unwrap()
            .contains("spreadsheetml")
    );
    let (s, v) = call_json(
        &app,
        get(&format!("/api/v1/calculations/{id}/export/sbcli")),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["ok"], true, "{v}");

    let del = Request::builder()
        .method("DELETE")
        .uri(format!("/api/v1/calculations/{id}"))
        .header(header::HOST, "127.0.0.1")
        .header("x-sb-token", TOKEN)
        .body(Body::empty())
        .unwrap();
    let (s, _, _) = call(&app, del).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (s, _) = call_json(&app, get(&format!("/api/v1/calculations/{id}"))).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn exports_render_files() {
    let (app, _d) = app();
    let mut body = knuffel();
    body["container"] = json!("40HC");
    let (s, h, b) = call(
        &app,
        send_json("POST", "/api/v1/export/svg?view=top", &body),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(h.get(header::CONTENT_TYPE).unwrap(), "image/svg+xml");
    assert!(String::from_utf8_lossy(&b).contains("<svg"));
    let (s, h, b) = call(
        &app,
        send_json("POST", "/api/v1/export/png?scale=0.5", &body),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(h.get(header::CONTENT_TYPE).unwrap(), "image/png");
    assert!(b.starts_with(&[0x89, b'P', b'N', b'G']));
    let (s, _, b) = call(
        &app,
        send_json("POST", "/api/v1/export/svg?target=containerPallets", &body),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{}", String::from_utf8_lossy(&b));
    let (s, _, b) = call(&app, send_json("POST", "/api/v1/export/html", &body)).await;
    assert_eq!(s, StatusCode::OK);
    assert!(String::from_utf8_lossy(&b).contains("<html"));
    let (s, _, b) = call(
        &app,
        send_json("POST", "/api/v1/export/csv", &json!([knuffel(), knuffel()])),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    assert!(b.starts_with("\u{feff}".as_bytes()));
    let (s, v) = call_json(
        &app,
        send_json(
            "POST",
            "/api/v1/export/html",
            &json!([knuffel(), knuffel()]),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert_eq!(v["error"]["code"], "oneItem");
    let (s, _) = call_json(&app, send_json("POST", "/api/v1/export/docx", &body)).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _) = call_json(
        &app,
        send_json("POST", "/api/v1/export/svg?option=99", &body),
    )
    .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn settings_merge_and_mask_secret() {
    let dir = TempDir::new();
    let st = state(&dir);
    let app = router(st.clone());
    let (s, v) = call_json(
        &app,
        send_json(
            "PUT",
            "/api/v1/settings",
            &json!({ "companyName": "Ruby Toys", "webhookSecret": "s3cret", "uiTheme": "dark" }),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["webhookSecret"], crate::store::MASK);
    assert_eq!(v["language"], "nl", "untouched fields keep their value");
    assert_eq!(v["uiTheme"], "dark", "unknown fields are kept for the UI");
    let (_, v) = call_json(
        &app,
        send_json(
            "PUT",
            "/api/v1/settings",
            &json!({ "webhookSecret": crate::store::MASK, "language": "en" }),
        ),
    )
    .await;
    assert_eq!(v["companyName"], "Ruby Toys");
    assert_eq!(
        st.store().settings().webhook_secret.as_deref(),
        Some("s3cret")
    );
    let (s, _) = call_json(
        &app,
        send_json(
            "PUT",
            "/api/v1/settings",
            &json!({ "webhookUrl": "ftp://x" }),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    // persisted on disk
    let again = crate::store::Store::open(&dir.0, false).unwrap();
    assert_eq!(again.settings().company_name, "Ruby Toys");
    assert_eq!(again.settings().language, "en");
}

#[tokio::test]
async fn profiles_and_products_crud() {
    let (app, _d) = app();
    let book = json!({ "klanten": { "Standaard": { "pallet": "EUR", "maxHeight": 1800 }, "Action": { "notes": ["TODO: eisen invullen"] }, "Test": { "maxHeight": 1500 } } });
    let (s, v) = call_json(&app, send_json("PUT", "/api/v1/profiles", &book)).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["klanten"]["Test"]["maxHeight"], 1500.0);
    let (s, _) = call_json(
        &app,
        send_json("PUT", "/api/v1/profiles", &json!({ "foo": 1 })),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);

    let p = json!({ "name": "Puzzel 1000", "sku": "RT-2040", "product": { "length": 310, "width": 230, "height": 240, "weight": 7.1 }, "customer": "Test" });
    let (s, v) = call_json(&app, send_json("POST", "/api/v1/products", &p)).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    assert_eq!(v["id"], "RT-2040");
    let (s, _) = call_json(
        &app,
        send_json(
            "POST",
            "/api/v1/products",
            &json!({ "id": "RT-2040", "product": { "length": 1, "width": 1, "height": 1 } }),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::CONFLICT);
    let (_, v) = call_json(&app, get("/api/v1/products?q=puzzel")).await;
    assert_eq!(v.as_array().unwrap().len(), 1);
    let (s, v) = call_json(
        &app,
        send_json(
            "POST",
            "/api/v1/products/RT-2040/solve",
            &json!({ "quantity": 800 }),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["ok"], true, "{v}");
    assert_eq!(
        v["resolved"]["maxHeight"], 1500.0,
        "customer profile applied"
    );
    assert_eq!(v["extra"]["productId"], "RT-2040");
    let (s, _) = call_json(&app, send_json("PUT", "/api/v1/products/RT-2040", &json!({ "name": "Puzzel 500", "product": { "length": 300, "width": 220, "height": 200 } }))).await;
    assert_eq!(s, StatusCode::OK);
    let (_, v) = call_json(&app, get("/api/v1/products/RT-2040")).await;
    assert_eq!(v["name"], "Puzzel 500");
    let del = Request::builder()
        .method("DELETE")
        .uri("/api/v1/products/RT-2040")
        .header(header::HOST, "127.0.0.1")
        .header("x-sb-token", TOKEN)
        .body(Body::empty())
        .unwrap();
    let (s, _, _) = call(&app, del).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (s, _) = call_json(&app, get("/api/v1/products/RT-2040")).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn sbcli_legacy_request() {
    let (app, _d) = app();
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../docs/compat/sbcli_pallet_request.json");
    let req: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let (s, v) = call_json(&app, send_json("POST", "/api/v1/sbcli?files=false", &req)).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["ok"], true, "{v}");
    assert_eq!(v["mode"], "pallet");
    let (_, v) = call_json(
        &app,
        send_json("POST", "/api/v1/sbcli", &json!({ "mode": "profiles" })),
    )
    .await;
    assert!(v["klanten"].get("Standaard").is_some());
    let (_, v) = call_json(
        &app,
        send_json(
            "POST",
            "/api/v1/sbcli?files=false",
            &json!({ "mode": "nope" }),
        ),
    )
    .await;
    assert_eq!(v["ok"], false);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn webhook_is_signed_and_retried() {
    use std::sync::{Arc, Mutex};
    type Hits = Arc<Mutex<Vec<(String, String, Vec<u8>)>>>;
    let hits: Hits = Arc::default();
    let h2 = hits.clone();
    let receiver = Router::new().route(
        "/hook",
        axum::routing::post(
            move |headers: axum::http::HeaderMap, body: axum::body::Bytes| {
                let hits = h2.clone();
                async move {
                    let mut g = hits.lock().unwrap();
                    let hv = |k: &str| {
                        headers
                            .get(k)
                            .and_then(|v| v.to_str().ok())
                            .unwrap_or("")
                            .to_string()
                    };
                    g.push((hv("x-sb-signature"), hv("x-sb-delivery"), body.to_vec()));
                    // first attempt fails -> retried
                    if g.len() == 1 {
                        StatusCode::INTERNAL_SERVER_ERROR
                    } else {
                        StatusCode::OK
                    }
                }
            },
        ),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, receiver).await.unwrap() });

    let dir = TempDir::new();
    // without the allow flag a receiver on 127.0.0.1 is refused
    let (s, v) = call_json(
        &router(state(&dir)),
        send_json(
            "PUT",
            "/api/v1/webhooks",
            &json!({ "url": format!("http://{addr}/hook") }),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{v}");
    assert_eq!(v["error"]["code"], "webhookUrlNotAllowed");
    let dir = TempDir::new();
    let st = state(&dir)
        .with_webhook_backoff(Duration::from_millis(20))
        .with_local_webhooks();
    let app = router(st);
    let url = format!("http://{addr}/hook");
    let (s, v) = call_json(
        &app,
        send_json(
            "PUT",
            "/api/v1/webhooks",
            &json!({ "url": url, "secret": "geheim" }),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["secretSet"], true);
    let (s, v) = call_json(
        &app,
        send_json(
            "POST",
            "/api/v1/calculations",
            &json!({ "externalId": "DEAL-9", "request": knuffel() }),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED);
    let id = v["id"].as_str().unwrap().to_string();

    let mut waited = 0;
    while hits.lock().unwrap().len() < 2 && waited < 100 {
        tokio::time::sleep(Duration::from_millis(50)).await;
        waited += 1;
    }
    let g = hits.lock().unwrap().clone();
    assert_eq!(g.len(), 2, "one failure + one retry");
    let (sig, delivery, body) = &g[1];
    assert_eq!(delivery, &g[0].1, "same delivery id across retries");
    assert_eq!(sig, &crate::webhook::signature("geheim", body));
    let payload: Value = serde_json::from_slice(body).unwrap();
    assert_eq!(payload["event"], "calculation.created");
    assert_eq!(payload["calculation"]["id"], id.as_str());
    assert_eq!(payload["calculation"]["externalId"], "DEAL-9");

    let (s, v) = call_json(&app, send_json("POST", "/api/v1/webhooks/test", &json!({}))).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["ok"], true, "{v}");
}

#[tokio::test]
async fn start_and_stop_on_a_random_port() {
    let dir = TempDir::new();
    let cfg = ServerConfig {
        bind: "127.0.0.1:0".parse().unwrap(),
        data_dir: Some(dir.0.clone()),
        local_token: Some(String::new()),
        ..Default::default()
    };
    let running = crate::start(cfg).await.unwrap();
    assert_ne!(running.addr.port(), 0);
    let token = running.token.clone().expect("a random token is generated");
    assert!(token.len() >= 16);
    assert!(running.ui_url().ends_with(&format!("/?token={token}")));
    running.stop().await.unwrap();

    // off loopback without keys: refused
    let cfg = ServerConfig {
        bind: "0.0.0.0:0".parse().unwrap(),
        data_dir: Some(dir.0.clone()),
        ..Default::default()
    };
    assert!(crate::start(cfg).await.is_err());
}

fn open_local(dir: &TempDir) -> Router {
    router(
        AppState::new(&ServerConfig {
            data_dir: Some(dir.0.clone()),
            ..Default::default()
        })
        .unwrap(),
    )
}

#[tokio::test]
async fn rebinding_host_names_are_refused() {
    // an open local server (no token): a DNS name that resolves to 127.0.0.1 must not pass
    let dir = TempDir::new();
    let open = open_local(&dir);
    let with_host = |method: &str, uri: &str, host: Option<&str>| {
        let mut b = Request::builder().method(method).uri(uri);
        if let Some(h) = host {
            b = b.header(header::HOST, h);
        }
        b
    };
    for host in [
        "127.attacker.example:7891",
        "127.0.0.1.attacker.example:7891",
        "localhost.attacker.example",
    ] {
        let req = with_host("GET", "/api/v1/settings", Some(host))
            .body(Body::empty())
            .unwrap();
        let (s, v) = call_json(&open, req).await;
        assert_eq!(s, StatusCode::FORBIDDEN, "{host}: {v}");
        assert_eq!(v["error"]["code"], "forbiddenHost");
        let origin = format!("http://{host}");
        let req = with_host("PUT", "/api/v1/settings", Some(host))
            .header(header::ORIGIN, origin)
            .body(Body::from(r#"{"companyName":"probe"}"#))
            .unwrap();
        let (s, _) = call_json(&open, req).await;
        assert_eq!(s, StatusCode::FORBIDDEN, "{host}");
    }
    // no Host at all (only possible outside a browser) is refused too
    let req = with_host("GET", "/api/v1/settings", None)
        .body(Body::empty())
        .unwrap();
    let (s, _) = call_json(&open, req).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    for host in [
        "127.0.0.1:7878",
        "localhost:7878",
        "[::1]:7878",
        "127.0.0.2",
    ] {
        let req = with_host("GET", "/api/v1/settings", Some(host))
            .body(Body::empty())
            .unwrap();
        let (s, _) = call_json(&open, req).await;
        assert_eq!(s, StatusCode::OK, "{host}");
    }
    let (_, v) = call_json(
        &open,
        with_host("GET", "/api/v1/settings", Some("127.0.0.1"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_ne!(v["companyName"], "probe");
}

#[tokio::test]
async fn percent_encoded_query_tokens_are_accepted() {
    // the UI builds download links with encodeURIComponent(token)
    let dir = TempDir::new();
    let app = router(
        AppState::new(&ServerConfig {
            data_dir: Some(dir.0.clone()),
            api_keys: vec!["k/ey+1=".into()],
            ..Default::default()
        })
        .unwrap(),
    );
    for (q, expect) in [
        ("token=k%2Fey%2B1%3D", StatusCode::OK),
        ("token=k/ey+1=", StatusCode::OK),
        ("apiKey=k%2fey%2b1%3d", StatusCode::OK),
        ("token=k%2Fey%2B1", StatusCode::UNAUTHORIZED),
    ] {
        let req = Request::builder()
            .uri(format!("/api/v1/presets?{q}"))
            .header(header::HOST, "127.0.0.1")
            .body(Body::empty())
            .unwrap();
        let (s, _) = call_json(&app, req).await;
        assert_eq!(s, expect, "{q}");
    }
}

#[tokio::test]
async fn exports_do_not_trust_client_counts() {
    // a client-supplied response is rendered without re-solving: its counts must not size
    // allocations or loops (count = u32::MAX used to abort the whole process)
    let (app, _d) = app();
    let mut body = knuffel();
    body["container"] = json!("40HC");
    let (s, resp) = call_json(&app, send_json("POST", "/api/v1/solve", &body)).await;
    assert_eq!(s, StatusCode::OK);
    let mut forged = resp.clone();
    forged["pallets"][0]["count"] = json!(u32::MAX);
    forged["pallets"][0]["layers"] = json!(u32::MAX);
    forged["container"]["viaPallets"]["tiers"] = json!(u32::MAX);
    forged["container"]["viaPallets"]["count"] = json!(u32::MAX);
    let t0 = std::time::Instant::now();
    for target in ["pallet", "containerPallets"] {
        let (s, _, b) = call(
            &app,
            send_json(
                "POST",
                &format!("/api/v1/export/svg?target={target}"),
                &json!({ "request": body, "response": forged }),
            ),
        )
        .await;
        assert_eq!(s, StatusCode::OK, "{target}");
        assert!(b.len() < 20_000_000, "{target}: {} bytes", b.len());
    }
    let (s, _, _) = call(
        &app,
        send_json(
            "POST",
            "/api/v1/export/html",
            &json!({ "request": body, "response": forged }),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    assert!(t0.elapsed() < Duration::from_secs(30), "{:?}", t0.elapsed());
}

#[tokio::test]
async fn tiny_cases_render_in_bounded_time() {
    // a 10 mm cube gives over a million cases per pallet: drawn as layer blocks, not one by one
    let (app, _d) = app();
    for size in [10, 5] {
        let body = json!({ "product": { "length": size, "width": size, "height": size }, "top": 1, "suggest": { "enabled": false } });
        let t0 = std::time::Instant::now();
        let (s, _, b) = call(&app, send_json("POST", "/api/v1/export/svg", &body)).await;
        assert_eq!(s, StatusCode::OK);
        assert!(b.len() < 5_000_000, "{size} mm: {} bytes", b.len());
        let (s, _, _) = call(
            &app,
            send_json("POST", "/api/v1/export/png?view=iso", &body),
        )
        .await;
        assert_eq!(s, StatusCode::OK);
        assert!(
            t0.elapsed() < Duration::from_secs(30),
            "{size} mm: {:?}",
            t0.elapsed()
        );
    }
}

#[tokio::test]
async fn png_size_is_capped() {
    let (app, _d) = app();
    let (s, _, png) = call(
        &app,
        send_json(
            "POST",
            "/api/v1/export/png?view=thumb&w=4000&h=4000&scale=4",
            &knuffel(),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    let w = u32::from_be_bytes(png[16..20].try_into().unwrap()) as f64;
    let h = u32::from_be_bytes(png[20..24].try_into().unwrap()) as f64;
    assert!(
        w * h <= sb_io::render::MAX_PNG_PIXELS * 1.01,
        "{w} x {h} (16000 x 16000 = 1 GB before)"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn concurrent_duplicates_store_one_calculation() {
    // a CRM that retries before the first call finished must not create duplicates
    let (app, _d) = app();
    let body = json!({ "externalId": "DEAL-RACE", "request": knuffel() });
    let calls: Vec<_> = (0..8)
        .map(|_| {
            let app = app.clone();
            let body = body.clone();
            tokio::spawn(async move {
                call_json(&app, send_json("POST", "/api/v1/calculations", &body)).await
            })
        })
        .collect();
    let mut created = 0;
    let mut ids = std::collections::BTreeSet::new();
    for c in calls {
        let (s, v) = c.await.unwrap();
        assert!(s == StatusCode::CREATED || s == StatusCode::OK, "{s}: {v}");
        if s == StatusCode::CREATED {
            created += 1;
        }
        ids.insert(v["id"].as_str().unwrap().to_string());
    }
    assert_eq!(created, 1);
    assert_eq!(ids.len(), 1, "every call answers with the same calculation");
    let (_, list) = call_json(&app, get("/api/v1/calculations?externalId=DEAL-RACE")).await;
    assert_eq!(list["count"], 1);
}

#[tokio::test]
async fn webhook_messages_are_not_stored_as_calculations() {
    // a webhook pointed at the server itself must not loop
    let (app, _d) = app();
    let payload = json!({ "event": "calculation.created", "deliveryId": "x", "sentAt": "2026-12-18T10:00:00Z",
        "calculation": { "id": "abc", "request": knuffel(), "response": {} } });
    let (s, v) = call_json(&app, send_json("POST", "/api/v1/calculations", &payload)).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{v}");
    assert_eq!(v["error"]["code"], "webhookPayload");
    let (s, _) = call_json(&app, send_json("POST", "/api/v1/calculations", &json!({}))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (_, list) = call_json(&app, get("/api/v1/calculations")).await;
    assert_eq!(list["count"], 0);
    // a bare SolveRequest still works
    let (s, _) = call_json(&app, send_json("POST", "/api/v1/calculations", &knuffel())).await;
    assert_eq!(s, StatusCode::CREATED);

    // the test route gives a coarse answer, not the network error (no port scanning)
    let dir = TempDir::new();
    let app = router(state(&dir).with_local_webhooks());
    let (s, _) = call_json(
        &app,
        send_json(
            "PUT",
            "/api/v1/webhooks",
            &json!({ "url": "http://127.0.0.1:1/hook" }),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    let (s, v) = call_json(&app, send_json("POST", "/api/v1/webhooks/test", &json!({}))).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["ok"], false);
    let text = v.to_string();
    assert!(
        !text.contains("os error") && !text.contains("io:"),
        "{text}"
    );
    assert!(v.get("elapsedMs").is_none(), "no timing oracle: {v}");
}

#[tokio::test]
async fn sbcli_on_a_shared_server() {
    // off loopback: item limit, no files unless asked, and no absolute server paths
    let dir = TempDir::new();
    let app = router(
        AppState::new(&ServerConfig {
            bind: "0.0.0.0:7878".parse().unwrap(),
            data_dir: Some(dir.0.clone()),
            api_keys: vec![TOKEN.into()],
            ..Default::default()
        })
        .unwrap(),
    );
    let item = json!({ "name": "Doos", "length": 385, "width": 285, "height": 230 });
    let items: Vec<Value> = (0..crate::api::MAX_ITEMS + 1)
        .map(|_| item.clone())
        .collect();
    let (s, v) = call_json(
        &app,
        send_json(
            "POST",
            "/api/v1/sbcli",
            &json!({ "mode": "batch", "items": items, "images": false }),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["ok"], false, "{}", v["error"]);
    assert!(v["error"].as_str().unwrap().contains("maximaal"));

    let req = json!({ "mode": "pallet", "product": item, "images": false });
    let (_, v) = call_json(&app, send_json("POST", "/api/v1/sbcli", &req)).await;
    assert_eq!(v["ok"], true, "{v}");
    assert!(v.get("outputDir").is_none(), "no files by default: {v}");

    let (_, v) = call_json(&app, send_json("POST", "/api/v1/sbcli?files=true", &req)).await;
    assert_eq!(v["ok"], true, "{v}");
    let out = v["outputDir"].as_str().unwrap();
    let report = v["report"].as_str().unwrap();
    assert!(
        !out.is_empty() && report.starts_with(out),
        "{out} / {report}"
    );
    assert!(report.ends_with("/rapport.html"), "{report}");
    let data = dir.0.display().to_string();
    assert!(!v.to_string().contains(&data.replace('\\', "\\\\")), "{v}");
    assert!(
        dir.0
            .join("sbcli-resultaten")
            .join(out)
            .join("rapport.html")
            .is_file()
    );
    let (_, v) = call_json(
        &app,
        send_json("POST", "/api/v1/sbcli", &json!({ "mode": "profiles" })),
    )
    .await;
    assert_eq!(v["file"], "klanten.json");
}
