//! The `/api/v1` routes. JSON in and out (camelCase, mm / kg); errors as [`ApiError`].
//!
//! CPU work (solving, Excel, PNG) runs on the blocking pool so the async runtime stays responsive.
//! See `docs/API.md` for examples and [`crate::openapi`] for the machine-readable description.

use crate::store::{Calculation, MASK, ProductRecord, Settings, now_iso, valid_id};
use crate::{AppState, BODY_LIMIT, REQUEST_TIMEOUT, webhook};
use axum::Router;
use axum::body::{Body, Bytes};
use axum::extract::{FromRequest, Multipart, Path, Query, Request, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use sb_core::{CustomerBook, PalletInput, SolveRequest, SolveResponse, SuggestOptions};
use sb_io::svg::{View, Visual};
use sb_io::{ImportOptions, ResultRow, Units};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};
use std::time::{Duration, Instant};

/// Most requests / rows in one call (`solve-many`, `batch`, exports).
pub const MAX_ITEMS: usize = 10_000;
/// Batch folders older than this are removed when a new batch is stored.
const BATCH_KEEP: Duration = Duration::from_secs(7 * 24 * 3600);
/// Files of a batch that can be downloaded.
const BATCH_FILES: [&str; 3] = ["results.xlsx", "results.csv", "results.json"];
/// Export formats of `/export/{format}` and `/calculations/{id}/export/{format}`.
pub const EXPORT_FORMATS: [&str; 7] = ["xlsx", "csv", "json", "html", "svg", "png", "sbcli"];

const XLSX: &str = "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet";

type Q = Query<HashMap<String, String>>;

// ---------------------------------------------------------------------------------------------
// Errors
// ---------------------------------------------------------------------------------------------

/// Error body of every failed call:
/// `{"ok": false, "error": {"status", "code", "message"}, "messages": [{"level": "error", "code", "text"}]}`.
/// (`messages` mirrors the shape of a failed `SolveResponse`, so the UI can show it as-is.)
#[derive(Debug, Clone)]
pub struct ApiError {
    pub status: StatusCode,
    pub code: String,
    pub message: String,
}

impl ApiError {
    pub fn new(status: StatusCode, code: &str, message: impl Into<String>) -> Self {
        ApiError {
            status,
            code: code.to_string(),
            message: message.into(),
        }
    }
    pub fn bad_request(code: &str, message: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, code, message)
    }
    pub fn not_found(message: impl Into<String>) -> Self {
        Self::new(StatusCode::NOT_FOUND, "notFound", message)
    }
    pub fn internal(message: impl Into<String>) -> Self {
        Self::new(StatusCode::INTERNAL_SERVER_ERROR, "internal", message)
    }
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} {}: {}",
            self.status.as_u16(),
            self.code,
            self.message
        )
    }
}

impl From<std::io::Error> for ApiError {
    fn from(e: std::io::Error) -> Self {
        ApiError::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "storage",
            format!("opslag: {e}"),
        )
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        if self.status.is_server_error() {
            tracing::error!("{self}");
        }
        let body = json!({
            "ok": false,
            "error": { "status": self.status.as_u16(), "code": self.code, "message": self.message },
            "messages": [{ "level": "error", "code": self.code, "text": self.message }],
        });
        (self.status, axum::Json(body)).into_response()
    }
}

type ApiResult = Result<Response, ApiError>;

// ---------------------------------------------------------------------------------------------
// Routes
// ---------------------------------------------------------------------------------------------

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1", get(version))
        .route("/api/v1/health", get(health))
        .route("/api/v1/version", get(version))
        .route("/api/v1/openapi.json", get(openapi))
        .route("/api/v1/solve", post(solve))
        .route("/api/v1/solve-many", post(solve_many))
        .route("/api/v1/presets", get(presets))
        .route("/api/v1/profiles", get(get_profiles).put(put_profiles))
        .route("/api/v1/settings", get(get_settings).put(put_settings))
        .route("/api/v1/products", get(list_products).post(create_product))
        .route(
            "/api/v1/products/{id}",
            get(get_product).put(put_product).delete(delete_product),
        )
        .route("/api/v1/products/{id}/solve", post(solve_product))
        .route("/api/v1/calculations", get(list_calcs).post(create_calc))
        .route(
            "/api/v1/calculations/{id}",
            get(get_calc).delete(delete_calc),
        )
        .route(
            "/api/v1/calculations/{id}/export/{format}",
            get(export_calc),
        )
        .route("/api/v1/batch", post(batch))
        .route("/api/v1/batch/{id}/{file}", get(batch_file))
        .route("/api/v1/export/{format}", post(export))
        .route("/api/v1/sbcli", post(sbcli))
        .route("/api/v1/webhooks", get(get_webhook).put(put_webhook))
        .route("/api/v1/webhooks/test", post(test_webhook))
}

// ---------------------------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------------------------

fn ok_json<T: serde::Serialize>(v: &T) -> Response {
    axum::Json(v).into_response()
}

/// Parse a JSON body (any content type; a UTF-8 BOM is ignored).
fn parse_json<T: DeserializeOwned>(body: &[u8], what: &str) -> Result<T, ApiError> {
    let body = body.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(body);
    if body.iter().all(u8::is_ascii_whitespace) {
        return Err(ApiError::bad_request(
            "emptyBody",
            format!("{what}: lege body, stuur JSON"),
        ));
    }
    serde_json::from_slice(body)
        .map_err(|e| ApiError::bad_request("invalidJson", format!("{what}: {e}")))
}

fn from_value<T: DeserializeOwned>(v: Value, what: &str) -> Result<T, ApiError> {
    serde_json::from_value(v)
        .map_err(|e| ApiError::bad_request("invalidJson", format!("{what}: {e}")))
}

/// Run CPU / file work on the blocking pool.
async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> T + Send + 'static,
) -> Result<T, ApiError> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| ApiError::internal(format!("worker: {e}")))
}

fn new_id() -> String {
    uuid::Uuid::now_v7().simple().to_string()
}

fn query_bool(q: &HashMap<String, String>, key: &str, default: bool) -> bool {
    q.get(key)
        .and_then(|v| sb_io::num::parse_bool(v))
        .unwrap_or(default)
}

/// ASCII-only file name for `Content-Disposition`.
fn ascii_name(s: &str) -> String {
    let n: String = sb_io::paths::safe_name(s)
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || "-_.".contains(c) {
                c
            } else {
                '_'
            }
        })
        .collect();
    if n.is_empty() {
        "stackbuilder".into()
    } else {
        n
    }
}

fn file_response(
    bytes: Vec<u8>,
    content_type: &str,
    filename: Option<&str>,
    attachment: bool,
) -> Response {
    let mut r = (StatusCode::OK, Body::from(bytes)).into_response();
    let h = r.headers_mut();
    h.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_str(content_type)
            .unwrap_or(HeaderValue::from_static("application/octet-stream")),
    );
    if let Some(name) = filename {
        let kind = if attachment { "attachment" } else { "inline" };
        if let Ok(v) = HeaderValue::from_str(&format!("{kind}; filename=\"{name}\"")) {
            h.insert(header::CONTENT_DISPOSITION, v);
        }
    }
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    r
}

/// First non-empty string among `keys` in a free `extra` map.
fn extra_str(extra: &BTreeMap<String, Value>, keys: &[&str]) -> Option<String> {
    keys.iter().find_map(|k| match extra.get(*k) {
        Some(Value::String(s)) if !s.trim().is_empty() => Some(s.trim().to_string()),
        Some(Value::Number(n)) => Some(n.to_string()),
        _ => None,
    })
}

const EXTERNAL_KEYS: [&str; 4] = ["externalId", "crmId", "external_id", "crm_id"];

/// Server defaults (settings) for what neither the request nor its customer profile sets:
/// pallet, max height, margins and cost inputs. The request always wins.
pub(crate) fn prepare(
    mut req: SolveRequest,
    settings: &Settings,
    book: &CustomerBook,
) -> SolveRequest {
    let profile = req
        .customer
        .as_deref()
        .and_then(|c| sb_core::profiles::find(book, c))
        .map(|(_, p)| p);
    if req.pallet.is_none() && profile.is_none_or(|p| p.pallet.is_none()) {
        if let Some(p) = settings
            .default_pallet
            .as_ref()
            .filter(|p| !p.trim().is_empty())
        {
            req.pallet = Some(PalletInput::Preset(p.trim().to_string()));
        }
    }
    if req.constraints.max_height.is_none() && profile.is_none_or(|p| p.max_height.is_none()) {
        if let Some(h) = settings.default_max_height.filter(|h| *h > 0.0) {
            req.constraints.max_height = Some(h);
        }
    }
    if req.margins.is_none()
        && profile.is_none_or(|p| p.margins.is_none())
        && serde_json::to_value(&settings.margins).ok()
            != serde_json::to_value(sb_core::Margins::default()).ok()
    {
        req.margins = Some(settings.margins.clone());
    }
    let (c, d) = (&mut req.costs, &settings.costs);
    c.container_freight = c.container_freight.or(d.container_freight);
    c.per_pallet = c.per_pallet.or(d.per_pallet);
    c.board_per_m2 = c.board_per_m2.or(d.board_per_m2);
    c.co2_per_container = c.co2_per_container.or(d.co2_per_container);
    req
}

/// Make sure every `extra` field of the request (CRM ids) comes back in the response.
fn echo_extra(req: &SolveRequest, resp: &mut SolveResponse) {
    for (k, v) in &req.extra {
        resp.extra.entry(k.clone()).or_insert_with(|| v.clone());
    }
}

/// Apply defaults, solve in parallel on the blocking pool, echo extras.
async fn solve_all(
    st: &AppState,
    reqs: Vec<SolveRequest>,
) -> Result<(Vec<SolveRequest>, Vec<SolveResponse>), ApiError> {
    let settings = st.store().settings();
    let book = st.store().profiles();
    blocking(move || {
        let reqs: Vec<SolveRequest> = reqs
            .into_iter()
            .map(|r| prepare(r, &settings, &book))
            .collect();
        let mut resps = sb_core::solve_many(&reqs, &book);
        for (q, r) in reqs.iter().zip(resps.iter_mut()) {
            echo_extra(q, r);
        }
        (reqs, resps)
    })
    .await
}

async fn solve_one(
    st: &AppState,
    req: SolveRequest,
) -> Result<(SolveRequest, SolveResponse), ApiError> {
    let (mut q, mut r) = solve_all(st, vec![req]).await?;
    match (q.pop(), r.pop()) {
        (Some(q), Some(r)) => Ok((q, r)),
        _ => Err(ApiError::internal("geen resultaat van de rekenmotor")),
    }
}

/// Shallow merge of JSON objects: keys of `over` replace those of `base`.
fn merge_objects(base: Value, over: Value) -> Value {
    match (base, over) {
        (Value::Object(mut b), Value::Object(o)) => {
            for (k, v) in o {
                b.insert(k, v);
            }
            Value::Object(b)
        }
        (b, Value::Null) => b,
        (_, o) => o,
    }
}

// ---------------------------------------------------------------------------------------------
// Info
// ---------------------------------------------------------------------------------------------

async fn health(State(st): State<AppState>) -> Response {
    ok_json(&json!({
        "ok": true,
        "status": "ok",
        "engine": sb_core::ENGINE,
        "version": env!("CARGO_PKG_VERSION"),
        "uptimeS": st.inner.started.elapsed().as_secs(),
    }))
}

async fn version(State(st): State<AppState>) -> Response {
    let sec = &st.inner.security;
    ok_json(&json!({
        "name": "StackBuilder RS",
        "version": env!("CARGO_PKG_VERSION"),
        "engine": sb_core::ENGINE,
        "api": "v1",
        "openapi": "/api/v1/openapi.json",
        "auth": {
            "required": !sec.credentials.is_empty(),
            "loopback": sec.loopback,
            "headers": ["x-api-key", "Authorization: Bearer", "x-sb-token"],
        },
        "limits": { "bodyBytes": BODY_LIMIT, "timeoutS": REQUEST_TIMEOUT.as_secs(), "maxItems": MAX_ITEMS },
        "import": ["xlsx", "xlsm", "xlsb", "xls", "ods", "csv", "tsv", "txt"],
        "export": EXPORT_FORMATS,
        "webhookEvents": [webhook::EVENT_CREATED, webhook::EVENT_PING],
        "units": { "length": "mm", "weight": "kg" },
    }))
}

async fn openapi() -> Response {
    ok_json(&crate::openapi::document())
}

async fn presets() -> Response {
    ok_json(&sb_core::presets())
}

// ---------------------------------------------------------------------------------------------
// Solve
// ---------------------------------------------------------------------------------------------

async fn solve(State(st): State<AppState>, body: Bytes) -> ApiResult {
    let req: SolveRequest = parse_json(&body, "SolveRequest")?;
    let (_, resp) = solve_one(&st, req).await?;
    Ok(ok_json(&resp))
}

/// Body: `[SolveRequest, ...]` or `{"requests": [...]}`. Answer: `[SolveResponse, ...]` (same order).
async fn solve_many(State(st): State<AppState>, body: Bytes) -> ApiResult {
    let v: Value = parse_json(&body, "solve-many")?;
    let list = match v {
        Value::Array(a) => a,
        Value::Object(mut m) => match m.remove("requests") {
            Some(Value::Array(a)) => a,
            _ => {
                return Err(ApiError::bad_request(
                    "invalidJson",
                    "stuur een array van SolveRequests of {\"requests\": [...]}",
                ));
            }
        },
        _ => {
            return Err(ApiError::bad_request(
                "invalidJson",
                "stuur een array van SolveRequests",
            ));
        }
    };
    if list.len() > MAX_ITEMS {
        return Err(ApiError::new(
            StatusCode::PAYLOAD_TOO_LARGE,
            "tooMany",
            format!("maximaal {MAX_ITEMS} verzoeken per keer"),
        ));
    }
    let reqs = list
        .into_iter()
        .enumerate()
        .map(|(i, v)| from_value(v, &format!("requests[{i}]")))
        .collect::<Result<Vec<SolveRequest>, _>>()?;
    let (_, resps) = solve_all(&st, reqs).await?;
    Ok(ok_json(&resps))
}

// ---------------------------------------------------------------------------------------------
// Profiles and settings
// ---------------------------------------------------------------------------------------------

async fn get_profiles(State(st): State<AppState>) -> Response {
    ok_json(&*st.store().profiles())
}

async fn put_profiles(State(st): State<AppState>, body: Bytes) -> ApiResult {
    let v: Value = parse_json(&body, "CustomerBook")?;
    if !v.get("klanten").is_some_and(Value::is_object) {
        return Err(ApiError::bad_request(
            "invalidProfiles",
            "verwacht {\"klanten\": {\"Naam\": {...}}} (formaat van klanten.json)",
        ));
    }
    let text = String::from_utf8_lossy(&body).into_owned();
    let book = sb_io::paths::parse_customer_book(text.trim_start_matches('\u{feff}'))
        .map_err(|e| ApiError::bad_request("invalidProfiles", format!("klanten.json: {e}")))?;
    let st2 = st.clone();
    let saved = blocking(move || st2.store().set_profiles(book)).await??;
    Ok(ok_json(&*saved))
}

async fn get_settings(State(st): State<AppState>) -> Response {
    ok_json(&st.store().settings().public())
}

/// Normalise and check a webhook URL: http(s) only, and no loopback / link-local destination
/// (see [`webhook::check_destination`]). `resolve` also looks up the host name (blocking).
fn check_webhook_url(
    url: Option<&str>,
    allow_local: bool,
    resolve: bool,
) -> Result<Option<String>, ApiError> {
    let u = match url.map(str::trim) {
        None | Some("") => return Ok(None),
        Some(u) => u,
    };
    if !(u.starts_with("http://") || u.starts_with("https://")) {
        return Err(ApiError::bad_request(
            "invalidWebhookUrl",
            format!("webhookUrl '{u}' moet met http:// of https:// beginnen"),
        ));
    }
    match webhook::check_destination(u, allow_local, resolve) {
        Ok(()) => Ok(Some(u.to_string())),
        Err(webhook::SendError::Refused(_)) if u.parse::<axum::http::Uri>().is_ok() => {
            Err(ApiError::bad_request(
                "webhookUrlNotAllowed",
                format!(
                    "webhookUrl '{u}' wijst naar een lokaal of link-local adres; zet {}=1 op de server om dat toe te staan",
                    webhook::ALLOW_LOCAL_ENV
                ),
            ))
        }
        Err(_) => Err(ApiError::bad_request(
            "invalidWebhookUrl",
            format!("webhookUrl '{u}' is geen geldige URL"),
        )),
    }
}

async fn save_settings(st: &AppState, patch: Value) -> Result<Settings, ApiError> {
    let Value::Object(_) = patch else {
        return Err(ApiError::bad_request(
            "invalidSettings",
            "settings moet een JSON-object zijn",
        ));
    };
    let st2 = st.clone();
    blocking(move || {
        let allow_local = st2.inner.webhook_allow_local;
        // a new URL is checked (with a DNS lookup) before the settings are locked
        if let Some(u) = patch.get("webhookUrl").and_then(Value::as_str) {
            check_webhook_url(Some(u), allow_local, true)?;
        }
        // read-merge-write under the settings lock: concurrent PUTs do not lose each other's fields
        st2.store().update_settings(|current| {
            let base =
                serde_json::to_value(current).map_err(|e| ApiError::internal(e.to_string()))?;
            let mut s: Settings = from_value(merge_objects(base, patch), "Settings")?;
            if s.webhook_secret.as_deref() == Some(MASK) {
                s.webhook_secret = current.webhook_secret.clone();
            }
            if s.webhook_secret
                .as_deref()
                .is_some_and(|x| x.trim().is_empty())
            {
                s.webhook_secret = None;
            }
            s.webhook_url = check_webhook_url(s.webhook_url.as_deref(), allow_local, false)?;
            Ok(s)
        })
    })
    .await?
}

/// PUT merges: fields that are left out keep their value. `webhookSecret: "********"` keeps the secret.
async fn put_settings(State(st): State<AppState>, body: Bytes) -> ApiResult {
    let patch: Value = parse_json(&body, "Settings")?;
    let saved = save_settings(&st, patch).await?;
    Ok(ok_json(&saved.public()))
}

// ---------------------------------------------------------------------------------------------
// Webhooks
// ---------------------------------------------------------------------------------------------

fn webhook_view(s: &Settings) -> Value {
    json!({
        "url": s.webhook_url,
        "secretSet": s.webhook_secret.as_deref().is_some_and(|x| !x.is_empty()),
        "secret": s.public().webhook_secret,
        "events": [webhook::EVENT_CREATED],
        "signature": "X-SB-Signature: sha256=<hex HMAC-SHA256 van de body met webhookSecret>",
    })
}

async fn get_webhook(State(st): State<AppState>) -> Response {
    ok_json(&webhook_view(&st.store().settings()))
}

/// Body `{"url": "...", "secret": "..."}` (url null/"" switches the webhook off).
async fn put_webhook(State(st): State<AppState>, body: Bytes) -> ApiResult {
    let v: Value = parse_json(&body, "webhook")?;
    let mut patch = serde_json::Map::new();
    if let Some(u) = v.get("url").or_else(|| v.get("webhookUrl")) {
        patch.insert("webhookUrl".into(), u.clone());
    }
    if let Some(s) = v.get("secret").or_else(|| v.get("webhookSecret")) {
        patch.insert("webhookSecret".into(), s.clone());
    }
    let saved = save_settings(&st, Value::Object(patch)).await?;
    Ok(ok_json(&webhook_view(&saved)))
}

/// Send a `ping` event to the configured URL and report the outcome (no retries). Only a coarse
/// outcome is returned (the receiver's HTTP status, or "no connection"); network details go to
/// the server log, so the route cannot be used to probe ports on internal hosts.
async fn test_webhook(State(st): State<AppState>) -> ApiResult {
    let s = st.store().settings();
    let Some(url) = s.webhook_url.clone().filter(|u| !u.trim().is_empty()) else {
        return Err(ApiError::bad_request(
            "noWebhook",
            "er is geen webhookUrl ingesteld",
        ));
    };
    let secret = s.webhook_secret.clone();
    let allow_local = st.inner.webhook_allow_local;
    let t0 = Instant::now();
    let res = blocking(move || webhook::send_ping(&url, secret.as_deref(), allow_local)).await?;
    let ms = t0.elapsed().as_secs_f64() * 1000.0;
    Ok(ok_json(&match res {
        Ok(code) => json!({ "ok": true, "status": code, "elapsedMs": ms }),
        Err(webhook::SendError::Status(code)) => {
            json!({ "ok": false, "status": code, "error": format!("de ontvanger antwoordde met HTTP {code}") })
        }
        Err(webhook::SendError::Refused(e)) => {
            tracing::warn!("webhook test: {e}");
            json!({ "ok": false, "error": "deze webhookUrl is niet toegestaan" })
        }
        Err(webhook::SendError::Transport(e)) => {
            tracing::warn!("webhook test: {e}");
            json!({ "ok": false, "error": "geen verbinding met de ontvanger (details in het serverlog)" })
        }
    }))
}

// ---------------------------------------------------------------------------------------------
// Products
// ---------------------------------------------------------------------------------------------

async fn list_products(State(st): State<AppState>, Query(q): Q) -> Response {
    let needle = q
        .get("q")
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty());
    let customer = q
        .get("customer")
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty());
    let items: Vec<ProductRecord> = st
        .store()
        .products()
        .into_iter()
        .filter(|p| {
            needle.as_ref().is_none_or(|n| {
                p.name.to_lowercase().contains(n)
                    || p.id.to_lowercase().contains(n)
                    || p.sku
                        .as_deref()
                        .is_some_and(|s| s.to_lowercase().contains(n))
                    || p.product.name.to_lowercase().contains(n)
            })
        })
        .filter(|p| {
            customer.as_ref().is_none_or(|c| {
                p.customer
                    .as_deref()
                    .is_some_and(|pc| pc.to_lowercase() == *c)
            })
        })
        .collect();
    ok_json(&items)
}

fn parse_product(body: &[u8]) -> Result<ProductRecord, ApiError> {
    let v: Value = parse_json(body, "ProductRecord")?;
    if v.get("product").is_none() {
        return Err(ApiError::bad_request(
            "invalidProduct",
            "veld 'product' ontbreekt (maten in mm, bv. {\"length\":385,\"width\":285,\"height\":230})",
        ));
    }
    let mut p: ProductRecord = from_value(v, "ProductRecord")?;
    if p.name.trim().is_empty() {
        p.name = p.product.name.clone();
    }
    if !p.product.dims.is_valid() {
        return Err(ApiError::bad_request(
            "invalidProduct",
            "product: lengte, breedte en hoogte moeten groter dan 0 zijn (mm)",
        ));
    }
    Ok(p)
}

async fn create_product(State(st): State<AppState>, body: Bytes) -> ApiResult {
    let mut p = parse_product(&body)?;
    if p.id.trim().is_empty() {
        p.id = match p
            .sku
            .as_deref()
            .map(ascii_name)
            .filter(|s| valid_id(s) && s != "stackbuilder")
        {
            Some(s) if st.store().product(&s).is_none() => s,
            _ => new_id(),
        };
    }
    if !valid_id(&p.id) {
        return Err(ApiError::bad_request(
            "invalidId",
            "id: alleen letters, cijfers, '-', '_' en '.' (max 128 tekens)",
        ));
    }
    if st.store().product(&p.id).is_some() {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "exists",
            format!(
                "product '{}' bestaat al; gebruik PUT /api/v1/products/{}",
                p.id, p.id
            ),
        ));
    }
    let st2 = st.clone();
    let saved = blocking(move || st2.store().put_product(p)).await??;
    let mut r = (StatusCode::CREATED, axum::Json(&saved)).into_response();
    if let Ok(v) = HeaderValue::from_str(&format!("/api/v1/products/{}", saved.id)) {
        r.headers_mut().insert(header::LOCATION, v);
    }
    Ok(r)
}

async fn get_product(State(st): State<AppState>, Path(id): Path<String>) -> ApiResult {
    st.store()
        .product(&id)
        .map(|p| ok_json(&p))
        .ok_or_else(|| ApiError::not_found(format!("product '{id}' niet gevonden")))
}

async fn put_product(State(st): State<AppState>, Path(id): Path<String>, body: Bytes) -> ApiResult {
    if !valid_id(&id) {
        return Err(ApiError::bad_request(
            "invalidId",
            "id: alleen letters, cijfers, '-', '_' en '.' (max 128 tekens)",
        ));
    }
    let mut p = parse_product(&body)?;
    p.id = id;
    let existed = st.store().product(&p.id).is_some();
    let st2 = st.clone();
    let saved = blocking(move || st2.store().put_product(p)).await??;
    let status = if existed {
        StatusCode::OK
    } else {
        StatusCode::CREATED
    };
    Ok((status, axum::Json(saved)).into_response())
}

async fn delete_product(State(st): State<AppState>, Path(id): Path<String>) -> ApiResult {
    let st2 = st.clone();
    let id2 = id.clone();
    if blocking(move || st2.store().delete_product(&id2)).await?? {
        Ok(StatusCode::NO_CONTENT.into_response())
    } else {
        Err(ApiError::not_found(format!("product '{id}' niet gevonden")))
    }
}

/// Solve a stored product. Optional body: fields that override the product's request
/// (e.g. `{"container": "40HC", "quantity": 1200}`).
async fn solve_product(
    State(st): State<AppState>,
    Path(id): Path<String>,
    body: Bytes,
) -> ApiResult {
    let p = st
        .store()
        .product(&id)
        .ok_or_else(|| ApiError::not_found(format!("product '{id}' niet gevonden")))?;
    let mut req = p.to_request();
    if !body.iter().all(u8::is_ascii_whitespace) {
        let over: Value = parse_json(&body, "overrides")?;
        let base = serde_json::to_value(&req).map_err(|e| ApiError::internal(e.to_string()))?;
        req = from_value(merge_objects(base, over), "SolveRequest")?;
    }
    req.extra
        .entry("productId".into())
        .or_insert_with(|| json!(p.id));
    let (_, resp) = solve_one(&st, req).await?;
    Ok(ok_json(&resp))
}

// ---------------------------------------------------------------------------------------------
// Calculations (stored, CRM)
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct CalcBody {
    request: Option<SolveRequest>,
    product_id: Option<String>,
    external_id: Option<Value>,
    crm_id: Option<Value>,
    name: Option<String>,
    idempotency_key: Option<String>,
    meta: BTreeMap<String, Value>,
}

fn value_str(v: &Option<Value>) -> Option<String> {
    match v {
        Some(Value::String(s)) if !s.trim().is_empty() => Some(s.trim().to_string()),
        Some(Value::Number(n)) => Some(n.to_string()),
        _ => None,
    }
}

static SAVE_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// The stored calculation a new one would duplicate: the same Idempotency-Key, or (when
/// `request` is given) the newest calculation of `external_id` with exactly this request.
fn replay_of(
    store: &crate::store::Store,
    idem: Option<&str>,
    external_id: Option<&str>,
    request: Option<&SolveRequest>,
) -> Option<Calculation> {
    if let Some(c) = idem
        .and_then(|k| store.calc_by_idempotency_key(k))
        .and_then(|id| store.calc(&id))
    {
        return Some(c);
    }
    let (e, req) = (external_id?, request?);
    let prev = store
        .calc_summaries(Some(e), 1)
        .first()
        .and_then(|s| store.calc(&s.id))?;
    (serde_json::to_value(&prev.request).ok() == serde_json::to_value(req).ok()).then_some(prev)
}

fn calc_response(c: &Calculation, status: StatusCode, replayed: bool) -> Response {
    let mut r = (status, axum::Json(c)).into_response();
    let h = r.headers_mut();
    if let Ok(v) = HeaderValue::from_str(&format!("/api/v1/calculations/{}", c.id)) {
        h.insert(header::LOCATION, v);
    }
    if replayed {
        h.insert("idempotent-replayed", HeaderValue::from_static("true"));
    }
    r
}

/// Solve and store. Body: `{"request": SolveRequest, "externalId", "name", "meta", "idempotencyKey"}`,
/// `{"productId": "...", ...}` or a bare `SolveRequest`. Idempotent: the same `Idempotency-Key`
/// (header or body), or the same `externalId` with an identical request, returns the stored
/// calculation (200, header `idempotent-replayed: true`) instead of a new one (201).
async fn create_calc(State(st): State<AppState>, headers: HeaderMap, body: Bytes) -> ApiResult {
    let v: Value = parse_json(&body, "calculation")?;
    let wrapped = v.get("request").is_some() || v.get("productId").is_some();
    let (b, req) = if wrapped {
        let b: CalcBody = from_value(v, "calculation")?;
        let req = match (&b.request, &b.product_id) {
            (Some(r), _) => r.clone(),
            (None, Some(pid)) => st
                .store()
                .product(pid)
                .ok_or_else(|| ApiError::not_found(format!("product '{pid}' niet gevonden")))?
                .to_request(),
            (None, None) => {
                return Err(ApiError::bad_request(
                    "invalidJson",
                    "veld 'request' of 'productId' ontbreekt",
                ));
            }
        };
        (b, req)
    } else {
        // A webhook pointed at this server would otherwise store every webhook message as a new
        // (empty) calculation and trigger the next webhook: a loop.
        if v.get("event").is_some() && v.get("calculation").is_some() {
            return Err(ApiError::bad_request(
                "webhookPayload",
                "dit is een webhookbericht van StackBuilder, geen berekening; laat de webhook niet naar deze server wijzen",
            ));
        }
        if v.get("product").is_none() {
            return Err(ApiError::bad_request(
                "invalidJson",
                "veld 'request', 'productId' of 'product' ontbreekt",
            ));
        }
        (
            CalcBody::default(),
            from_value::<SolveRequest>(v, "SolveRequest")?,
        )
    };
    let mut req = req;
    let external_id = value_str(&b.external_id)
        .or_else(|| value_str(&b.crm_id))
        .or_else(|| extra_str(&req.extra, &EXTERNAL_KEYS));
    if let Some(e) = &external_id {
        if e.len() > 200 {
            return Err(ApiError::bad_request(
                "invalidExternalId",
                "externalId is te lang (max 200 tekens)",
            ));
        }
        req.extra
            .entry("externalId".into())
            .or_insert_with(|| json!(e));
    }
    if let Some(pid) = &b.product_id {
        req.extra
            .entry("productId".into())
            .or_insert_with(|| json!(pid));
    }
    let idem = headers
        .get("idempotency-key")
        .and_then(|h| h.to_str().ok())
        .map(|s| s.trim().to_string())
        .or(b.idempotency_key.clone())
        .filter(|s| !s.is_empty());
    if idem.as_ref().is_some_and(|k| k.len() > 200) {
        return Err(ApiError::bad_request(
            "invalidIdempotencyKey",
            "Idempotency-Key is te lang (max 200 tekens)",
        ));
    }
    let store = st.store();
    // Cheap replay checks before solving; repeated under SAVE_LOCK below, because concurrent
    // duplicates (a CRM retrying before the first call finished) all pass these.
    if let Some(c) = replay_of(store, idem.as_deref(), external_id.as_deref(), None) {
        return Ok(calc_response(&c, StatusCode::OK, true));
    }
    let prepared = prepare(req, &store.settings(), &store.profiles());
    if let Some(c) = replay_of(store, None, external_id.as_deref(), Some(&prepared)) {
        return Ok(calc_response(&c, StatusCode::OK, true));
    }
    let (request, response) = solve_one(&st, prepared).await?;
    let name = b
        .name
        .clone()
        .filter(|n| !n.trim().is_empty())
        .or_else(|| Some(request.product.name.clone()).filter(|n| !n.is_empty()));
    let calc = Calculation {
        id: new_id(),
        external_id,
        idempotency_key: idem,
        name,
        created_at: now_iso(),
        request,
        response,
        meta: b.meta,
    };
    let st2 = st.clone();
    let (calc, replayed) = blocking(move || -> Result<(Calculation, bool), ApiError> {
        let _g = SAVE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let store = st2.store();
        if let Some(c) = replay_of(
            store,
            calc.idempotency_key.as_deref(),
            calc.external_id.as_deref(),
            Some(&calc.request),
        ) {
            return Ok((c, true));
        }
        store.insert_calc(&calc)?;
        Ok((calc, false))
    })
    .await??;
    if replayed {
        return Ok(calc_response(&calc, StatusCode::OK, true));
    }
    let s = st.store().settings();
    if let Some(url) = s.webhook_url.filter(|u| !u.trim().is_empty()) {
        webhook::spawn(
            url,
            s.webhook_secret,
            calc.clone(),
            st.inner.webhook_backoff,
            st.inner.webhook_allow_local,
        );
    }
    Ok(calc_response(&calc, StatusCode::CREATED, false))
}

/// `?externalId=` (or `crmId`) filters, `?limit=` (default 100, max 1000). Newest first.
async fn list_calcs(State(st): State<AppState>, Query(q): Q) -> Response {
    let ext = q
        .get("externalId")
        .or_else(|| q.get("crmId"))
        .map(|s| s.trim())
        .filter(|s| !s.is_empty());
    let limit = q
        .get("limit")
        .and_then(|l| l.parse::<usize>().ok())
        .unwrap_or(100)
        .clamp(1, 1000);
    let items = st.store().calc_summaries(ext, limit);
    ok_json(&json!({ "count": items.len(), "items": items }))
}

async fn get_calc(State(st): State<AppState>, Path(id): Path<String>) -> ApiResult {
    st.store()
        .calc(&id)
        .map(|c| ok_json(&c))
        .ok_or_else(|| ApiError::not_found(format!("berekening '{id}' niet gevonden")))
}

async fn delete_calc(State(st): State<AppState>, Path(id): Path<String>) -> ApiResult {
    let st2 = st.clone();
    let id2 = id.clone();
    if blocking(move || st2.store().delete_calc(&id2)).await?? {
        Ok(StatusCode::NO_CONTENT.into_response())
    } else {
        Err(ApiError::not_found(format!(
            "berekening '{id}' niet gevonden"
        )))
    }
}

async fn export_calc(
    State(st): State<AppState>,
    Path((id, format)): Path<(String, String)>,
    Query(q): Q,
) -> ApiResult {
    let c = st
        .store()
        .calc(&id)
        .ok_or_else(|| ApiError::not_found(format!("berekening '{id}' niet gevonden")))?;
    let book = st.store().profiles();
    let name = c.name.clone().unwrap_or_else(|| c.id.clone());
    blocking(move || render_export(&format, &[(c.request, c.response)], &q, &book, &name)).await?
}

// ---------------------------------------------------------------------------------------------
// Exports
// ---------------------------------------------------------------------------------------------

/// Body: a `SolveRequest`, an array of them, `{"items": [...]}`, or items of the form
/// `{"request": ..., "response": ...}` (no re-solve when the response is given).
async fn export(
    State(st): State<AppState>,
    Path(format): Path<String>,
    Query(q): Q,
    body: Bytes,
) -> ApiResult {
    let fmt = format.to_ascii_lowercase();
    if !EXPORT_FORMATS.contains(&fmt.as_str()) && fmt != "report" {
        return Err(ApiError::not_found(format!(
            "onbekend exportformaat '{format}' (kies uit {})",
            EXPORT_FORMATS.join(", ")
        )));
    }
    let v: Value = parse_json(&body, "export")?;
    let list = match v {
        Value::Array(a) => a,
        Value::Object(mut m) if m.get("items").is_some_and(Value::is_array) => {
            match m.remove("items") {
                Some(Value::Array(a)) => a,
                _ => vec![],
            }
        }
        other => vec![other],
    };
    if list.is_empty() {
        return Err(ApiError::bad_request("empty", "niets om te exporteren"));
    }
    if list.len() > MAX_ITEMS {
        return Err(ApiError::new(
            StatusCode::PAYLOAD_TOO_LARGE,
            "tooMany",
            format!("maximaal {MAX_ITEMS} items per export"),
        ));
    }
    let mut pairs: Vec<(Option<SolveRequest>, Option<SolveResponse>)> =
        Vec::with_capacity(list.len());
    for (i, item) in list.into_iter().enumerate() {
        let what = format!("items[{i}]");
        if let Value::Object(mut m) = item {
            if m.contains_key("request") {
                let req: SolveRequest = from_value(
                    m.remove("request").unwrap_or(Value::Null),
                    &format!("{what}.request"),
                )?;
                let resp = match m.remove("response") {
                    Some(Value::Null) | None => None,
                    Some(r) => Some(from_value::<SolveResponse>(r, &format!("{what}.response"))?),
                };
                pairs.push((Some(req), resp));
            } else {
                pairs.push((Some(from_value(Value::Object(m), &what)?), None));
            }
        } else {
            return Err(ApiError::bad_request(
                "invalidJson",
                format!("{what}: verwacht een object"),
            ));
        }
    }
    // Solve what has no response yet (one parallel run).
    let todo: Vec<SolveRequest> = pairs
        .iter()
        .filter(|(_, r)| r.is_none())
        .filter_map(|(q, _)| q.clone())
        .collect();
    let (mut solved_q, mut solved_r) = if todo.is_empty() {
        (vec![], vec![])
    } else {
        solve_all(&st, todo).await?
    };
    solved_q.reverse();
    solved_r.reverse();
    let mut items = Vec::with_capacity(pairs.len());
    for (q0, r) in pairs {
        match r {
            Some(r) => items.push((q0.unwrap_or_default(), r)),
            None => match (solved_q.pop(), solved_r.pop()) {
                (Some(q1), Some(r1)) => items.push((q1, r1)),
                _ => return Err(ApiError::internal("export: resultaat ontbreekt")),
            },
        }
    }
    let book = st.store().profiles();
    let name = items
        .first()
        .map(|(q, _)| q.product.name.clone())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| "berekening".into());
    blocking(move || render_export(&fmt, &items, &q, &book, &name)).await?
}

fn single<'a>(
    items: &'a [(SolveRequest, SolveResponse)],
    fmt: &str,
) -> Result<&'a (SolveRequest, SolveResponse), ApiError> {
    match items {
        [one] => Ok(one),
        _ => Err(ApiError::bad_request(
            "oneItem",
            format!("formaat '{fmt}' werkt met precies één berekening"),
        )),
    }
}

fn render_export(
    fmt: &str,
    items: &[(SolveRequest, SolveResponse)],
    q: &HashMap<String, String>,
    book: &CustomerBook,
    name: &str,
) -> ApiResult {
    let base = format!("stackbuilder_{}", ascii_name(name));
    let attach = query_bool(q, "download", false);
    let rows: Vec<ResultRow> = items
        .iter()
        .map(|(rq, rs)| ResultRow {
            row: None,
            request: rq,
            response: rs,
        })
        .collect();
    match fmt {
        "xlsx" => {
            let bytes =
                sb_io::to_xlsx(&rows).map_err(|e| ApiError::internal(format!("xlsx: {e}")))?;
            Ok(file_response(
                bytes,
                XLSX,
                Some(&format!("{base}.xlsx")),
                true,
            ))
        }
        "csv" => Ok(file_response(
            sb_io::to_csv(&rows).into_bytes(),
            "text/csv; charset=utf-8",
            Some(&format!("{base}.csv")),
            true,
        )),
        "json" => {
            let resps: Vec<&SolveResponse> = items.iter().map(|(_, r)| r).collect();
            Ok(if resps.len() == 1 {
                ok_json(resps[0])
            } else {
                ok_json(&resps)
            })
        }
        "html" | "report" => {
            let (rq, rs) = single(items, fmt)?;
            let html = sb_io::report::solve_report(rq, rs);
            Ok(file_response(
                html.into_bytes(),
                "text/html; charset=utf-8",
                Some(&format!("{base}.html")),
                attach,
            ))
        }
        "svg" | "png" => {
            let (_, rs) = single(items, fmt)?;
            let (svg, suffix) = visual_svg(rs, q)?;
            if fmt == "svg" {
                return Ok(file_response(
                    svg.into_bytes(),
                    "image/svg+xml",
                    Some(&format!("{base}_{suffix}.svg")),
                    attach,
                ));
            }
            let scale = q
                .get("scale")
                .and_then(|s| sb_io::num::parse_number(s))
                .unwrap_or(1.0)
                .clamp(0.25, 4.0) as f32;
            let png = sb_io::render::svg_to_png_scaled(&svg, scale)
                .map_err(|e| ApiError::internal(format!("png: {e}")))?;
            Ok(file_response(
                png,
                "image/png",
                Some(&format!("{base}_{suffix}.png")),
                attach,
            ))
        }
        "sbcli" => {
            let (rq, rs) = single(items, fmt)?;
            let legacy = legacy_request_for(rq, rs);
            Ok(ok_json(&sb_io::legacy::to_legacy_response(
                &legacy, rs, book,
            )))
        }
        other => Err(ApiError::not_found(format!(
            "onbekend exportformaat '{other}' (kies uit {})",
            EXPORT_FORMATS.join(", ")
        ))),
    }
}

/// `?target=pallet|containerPallets|containerCases`, `?option=1` (pallet option, 1-based),
/// `?view=plate|iso|front|side|top|thumb` (Dutch: overzicht, voor, zij, boven), `?w=&h=` for thumbs.
fn visual_svg(
    resp: &SolveResponse,
    q: &HashMap<String, String>,
) -> Result<(String, String), ApiError> {
    let target = q
        .get("target")
        .map(|s| s.to_ascii_lowercase().replace(['-', '_'], ""))
        .unwrap_or_else(|| "pallet".into());
    let option = q
        .get("option")
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(1)
        .max(1);
    let (visual, tag): (Visual, String) = match target.as_str() {
        "pallet" | "pallets" => {
            let sol = resp.pallets.get(option - 1).ok_or_else(|| {
                ApiError::not_found(format!("geen palletoptie {option} in dit resultaat"))
            })?;
            (
                Visual::pallet(sol, &format!("Optie {option}")),
                format!("optie{option}"),
            )
        }
        "container" | "containerpallets" | "viapallets" => {
            let c = resp.container.as_ref().ok_or_else(|| {
                ApiError::not_found("geen containerresultaat (geef een container mee)")
            })?;
            let stack = c
                .via_pallets
                .as_ref()
                .and_then(|l| l.stack.as_ref())
                .or(resp.pallets.first());
            let v = Visual::container_pallets(c, stack)
                .ok_or_else(|| ApiError::not_found("geen pallets in de container"))?;
            (v, "container_pallets".into())
        }
        "containercases" | "loose" | "loosecases" | "cases" => {
            let c = resp.container.as_ref().ok_or_else(|| {
                ApiError::not_found("geen containerresultaat (geef een container mee)")
            })?;
            let v = Visual::container_cases(c)
                .ok_or_else(|| ApiError::not_found("geen losse dozen in de container"))?;
            (v, "container_dozen".into())
        }
        other => {
            return Err(ApiError::bad_request(
                "invalidTarget",
                format!("target '{other}': kies pallet, containerPallets of containerCases"),
            ));
        }
    };
    let view = q
        .get("view")
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_else(|| "plate".into());
    let svg = match view.as_str() {
        "plate" | "overzicht" | "overview" | "all" => {
            return Ok((visual.plate_svg(), format!("{tag}_overzicht")));
        }
        "thumb" | "thumbnail" => {
            let w = q
                .get("w")
                .and_then(|s| sb_io::num::parse_number(s))
                .unwrap_or(240.0)
                .clamp(16.0, 4000.0);
            let h = q
                .get("h")
                .and_then(|s| sb_io::num::parse_number(s))
                .unwrap_or(160.0)
                .clamp(16.0, 4000.0);
            return Ok((visual.thumb_svg(w, h), format!("{tag}_thumb")));
        }
        "iso" | "3d" => View::Iso,
        "front" | "voor" => View::Front,
        "side" | "zij" => View::Side,
        "top" | "boven" => View::Top,
        other => {
            return Err(ApiError::bad_request(
                "invalidView",
                format!("view '{other}': kies plate, iso, front, side, top of thumb"),
            ));
        }
    };
    Ok((visual.view_svg(svg), format!("{tag}_{}", svg.suffix())))
}

/// A plugin-style request describing an already solved new-format calculation: the shipping
/// case (top of the chain) is the "product", with the effective pallet / height / container.
fn legacy_request_for(req: &SolveRequest, resp: &SolveResponse) -> Value {
    let top = resp.chain.last();
    let dims = top.map(|l| l.dims).unwrap_or(req.product.dims);
    let weight = top
        .map(|l| l.weight)
        .filter(|w| *w > 0.0)
        .or(req.product.weight);
    let name = if req.product.name.is_empty() {
        "berekening".to_string()
    } else {
        req.product.name.clone()
    };
    let res = &resp.resolved;
    let pallet = match &res.pallet {
        Some(p) if !p.id.is_empty() && sb_core::presets::find_pallet(&p.id).is_some() => {
            json!(p.id)
        }
        Some(p) => serde_json::to_value(p).unwrap_or(Value::Null),
        None => json!("EUR"),
    };
    let container = match &res.container {
        Some(c) if !c.id.is_empty() && sb_core::presets::find_container(&c.id).is_some() => {
            json!(c.id)
        }
        Some(c) => serde_json::to_value(c).unwrap_or(Value::Null),
        None => Value::Null,
    };
    json!({
        "mode": if resp.container.is_some() { "container" } else { "pallet" },
        "name": name,
        "product": {
            "name": name,
            "sku": req.product.sku,
            "length": dims.length,
            "width": dims.width,
            "height": dims.height,
            "weight": weight,
            "quantity": req.quantity,
        },
        "customer": req.customer,
        "pallet": pallet,
        "maxHeight": res.max_height,
        "maxWeight": res.max_weight,
        "overhang": [res.overhang.length, res.overhang.width],
        "uprightOnly": res.upright_only,
        "top": resp.pallets.len().max(1),
        "container": container,
        "images": false,
    })
}

// ---------------------------------------------------------------------------------------------
// Batch (Excel / CSV)
// ---------------------------------------------------------------------------------------------

fn multipart_err(e: impl std::fmt::Display) -> ApiError {
    ApiError::bad_request("invalidMultipart", format!("multipart: {e}"))
}

fn prune_batches(dir: &std::path::Path) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let old = e
            .metadata()
            .ok()
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age > BATCH_KEEP);
        if old && e.path().is_dir() {
            let _ = std::fs::remove_dir_all(e.path());
        }
    }
}

/// `multipart/form-data` with `file` (xlsx/xls/ods/csv) and optional `defaults` (JSON
/// `SolveRequest` without product), `sheet`, `units` (auto/mm/cm/m), `columns` (JSON map).
/// A raw body (CSV / xlsx bytes, `?filename=lijst.xlsx`) works too; options may be query parameters.
async fn batch(State(st): State<AppState>, Query(q): Q, req: Request) -> ApiResult {
    let ct = req
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_ascii_lowercase();
    let mut file: Option<(String, Vec<u8>)> = None;
    let mut opts: HashMap<String, String> = HashMap::new();
    if ct.starts_with("multipart/") {
        let mut mp = Multipart::from_request(req, &())
            .await
            .map_err(|e| multipart_err(e.body_text()))?;
        while let Some(field) = mp
            .next_field()
            .await
            .map_err(|e| multipart_err(e.body_text()))?
        {
            let name = field.name().unwrap_or("").to_string();
            if matches!(name.as_str(), "file" | "upload" | "excel" | "csv")
                || (field.file_name().is_some() && file.is_none())
            {
                let fname = field.file_name().unwrap_or("upload").to_string();
                let bytes = field
                    .bytes()
                    .await
                    .map_err(|e| multipart_err(e.body_text()))?;
                file = Some((fname, bytes.to_vec()));
            } else {
                let text = field
                    .text()
                    .await
                    .map_err(|e| multipart_err(e.body_text()))?;
                opts.insert(name, text);
            }
        }
    } else {
        let fname = q.get("filename").cloned().unwrap_or_else(|| {
            if ct.contains("csv") || ct.starts_with("text/") {
                "upload.csv".into()
            } else {
                "upload".into()
            }
        });
        let bytes = axum::body::to_bytes(req.into_body(), BODY_LIMIT)
            .await
            .map_err(|e| ApiError::bad_request("invalidBody", e.to_string()))?;
        file = Some((fname, bytes.to_vec()));
    }
    for (k, v) in &q {
        opts.entry(k.clone()).or_insert_with(|| v.clone());
    }
    let Some((fname, bytes)) = file.filter(|(_, b)| !b.is_empty()) else {
        return Err(ApiError::bad_request(
            "missingFile",
            "stuur een Excel- of CSV-bestand in formulierveld 'file'",
        ));
    };
    let mut template: SolveRequest = match opts
        .get("defaults")
        .map(|s| s.trim())
        .filter(|s| !s.is_empty() && *s != "null")
    {
        Some(t) => parse_json(t.as_bytes(), "defaults")?,
        None => SolveRequest::default(),
    };
    if template.suggest.is_none() {
        template.suggest = Some(SuggestOptions {
            enabled: false,
            ..Default::default()
        });
    }
    let columns: BTreeMap<String, String> = match opts
        .get("columns")
        .map(|s| s.trim())
        .filter(|s| !s.is_empty() && *s != "null")
    {
        Some(c) => parse_json(c.as_bytes(), "columns")?,
        None => BTreeMap::new(),
    };
    let import = ImportOptions {
        sheet: opts
            .get("sheet")
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty() && s != "null"),
        units: opts
            .get("units")
            .map(|u| Units::parse(u))
            .unwrap_or_default(),
        columns,
        template,
    };
    let settings = st.store().settings();
    let book = st.store().profiles();
    let st2 = st.clone();
    let out = blocking(move || -> Result<Value, ApiError> {
        let t0 = Instant::now();
        let imp = sb_io::import_bytes(&bytes, &fname, &import).map_err(|e| {
            ApiError::new(
                StatusCode::UNPROCESSABLE_ENTITY,
                "importFailed",
                e.to_string(),
            )
        })?;
        if imp.requests.is_empty() {
            let first: Vec<String> = imp
                .errors
                .iter()
                .take(5)
                .map(|e| format!("rij {}: {}", e.row, e.message))
                .collect();
            let msg = if first.is_empty() {
                "geen bruikbare regels gevonden (controleer de kolomkoppen)".to_string()
            } else {
                first.join("; ")
            };
            return Err(ApiError::new(
                StatusCode::UNPROCESSABLE_ENTITY,
                "noRows",
                msg,
            ));
        }
        if imp.requests.len() > MAX_ITEMS {
            return Err(ApiError::new(
                StatusCode::PAYLOAD_TOO_LARGE,
                "tooMany",
                format!("maximaal {MAX_ITEMS} regels per batch"),
            ));
        }
        let reqs: Vec<SolveRequest> = imp
            .requests
            .into_iter()
            .map(|r| prepare(r, &settings, &book))
            .collect();
        let mut resps = sb_core::solve_many(&reqs, &book);
        for (q, r) in reqs.iter().zip(resps.iter_mut()) {
            echo_extra(q, r);
        }
        let rows: Vec<ResultRow> = reqs
            .iter()
            .zip(&resps)
            .enumerate()
            .map(|(i, (rq, rs))| ResultRow {
                row: imp.rows.get(i).copied(),
                request: rq,
                response: rs,
            })
            .collect();
        let xlsx = sb_io::to_xlsx(&rows).map_err(|e| ApiError::internal(format!("xlsx: {e}")))?;
        let csv = sb_io::to_csv(&rows);
        let id = new_id();
        let store = st2.store();
        let dir = store
            .batch_dir(&id)
            .ok_or_else(|| ApiError::internal("batch id"))?;
        if let Some(parent) = dir.parent() {
            prune_batches(parent);
        }
        std::fs::create_dir_all(&dir)?;
        std::fs::write(dir.join("results.xlsx"), &xlsx)?;
        std::fs::write(dir.join("results.csv"), csv.as_bytes())?;
        let elapsed = t0.elapsed().as_secs_f64() * 1000.0;
        let ok = resps.iter().filter(|r| r.ok).count();
        let doc = json!({
            "id": id,
            "file": fname,
            "count": resps.len(),
            "okCount": ok,
            "createdAt": now_iso(),
            "sheet": imp.sheet,
            "units": imp.units,
            "headerRow": imp.header_row,
            "columns": imp.columns,
            "extraColumns": imp.extra_columns,
            "rows": imp.rows,
            "errors": imp.errors,
            "warnings": imp.warnings,
            "elapsedMs": elapsed,
            "downloadUrl": format!("/api/v1/batch/{id}/results.xlsx"),
            "csvUrl": format!("/api/v1/batch/{id}/results.csv"),
            "jsonUrl": format!("/api/v1/batch/{id}/results.json"),
            "requests": reqs,
            "results": resps,
        });
        let bytes = serde_json::to_vec(&doc).map_err(|e| ApiError::internal(e.to_string()))?;
        std::fs::write(dir.join("results.json"), bytes)?;
        Ok(doc)
    })
    .await??;
    Ok(ok_json(&out))
}

async fn batch_file(
    State(st): State<AppState>,
    Path((id, file)): Path<(String, String)>,
) -> ApiResult {
    let file = file.to_ascii_lowercase();
    let dir = st
        .store()
        .batch_dir(&id)
        .ok_or_else(|| ApiError::not_found("batch niet gevonden"))?;
    if !BATCH_FILES.contains(&file.as_str()) {
        return Err(ApiError::not_found(format!(
            "bestand '{file}' bestaat niet (kies uit {})",
            BATCH_FILES.join(", ")
        )));
    }
    let path = dir.join(&file);
    let bytes = tokio::fs::read(&path)
        .await
        .map_err(|_| ApiError::not_found(format!("batch '{id}' niet gevonden (verlopen?)")))?;
    let short: String = id.chars().take(8).collect();
    let (ct, ext) = match file.rsplit('.').next().unwrap_or("") {
        "xlsx" => (XLSX, "xlsx"),
        "csv" => ("text/csv; charset=utf-8", "csv"),
        _ => ("application/json", "json"),
    };
    Ok(file_response(
        bytes,
        ct,
        Some(&format!("stackbuilder-batch-{short}.{ext}")),
        true,
    ))
}

// ---------------------------------------------------------------------------------------------
// Legacy sbcli
// ---------------------------------------------------------------------------------------------

/// Paths under one of `roots` become relative to it (`<folder>/rapport.html`), with `/`.
/// Off loopback the client cannot open server folders, and absolute paths would only tell it how
/// the server is laid out.
fn relative_paths(v: &mut Value, roots: &[String]) {
    match v {
        Value::String(s) => {
            let under = |r: &String| {
                s.strip_prefix(r.as_str())
                    .filter(|rest| rest.is_empty() || rest.starts_with(['/', '\\']))
            };
            if let Some(rest) = roots.iter().find_map(under) {
                *s = rest.trim_start_matches(['/', '\\']).replace('\\', "/");
            }
        }
        Value::Array(a) => a.iter_mut().for_each(|x| relative_paths(x, roots)),
        Value::Object(m) => m.values_mut().for_each(|x| relative_paths(x, roots)),
        _ => {}
    }
}

/// The old plugin's `sbcli` JSON in, the same JSON out. `?files=false` skips the output folder
/// (images, report); off loopback that is the default, since remote clients cannot open server
/// folders, and paths in the answer are relative to the server's output folder. Excel paths
/// (`excel`) are only accepted on a local (loopback) server. A batch takes at most
/// [`MAX_ITEMS`] articles; output folders the server owns are removed after 7 days.
async fn sbcli(State(st): State<AppState>, Query(q): Q, body: Bytes) -> ApiResult {
    let v: Value = parse_json(&body, "sbcli-verzoek")?;
    if !v.is_object() {
        return Err(ApiError::bad_request(
            "invalidJson",
            "sbcli-verzoek moet een JSON-object zijn",
        ));
    }
    if !st.inner.security.loopback && v.get("excel").is_some_and(|e| !e.is_null()) {
        return Err(ApiError::new(
            StatusCode::FORBIDDEN,
            "excelPathNotAllowed",
            "'excel' (een pad op de server) mag alleen op een lokale server; stuur 'items' of gebruik POST /api/v1/batch",
        ));
    }
    let write_files = query_bool(&q, "files", st.inner.security.loopback);
    let book = (*st.store().profiles()).clone();
    let book_path = Some(st.store().dir.join(sb_io::paths::CUSTOMER_BOOK_FILE));
    let st2 = st.clone();
    let out = blocking(move || {
        if write_files && st2.inner.sbcli_prune {
            prune_batches(&st2.inner.sbcli_root);
        }
        let ctx = sb_io::LegacyContext {
            book,
            book_path,
            output_root: st2.inner.sbcli_root.clone(),
            allow_output_dir: st2.inner.sbcli_allow_output_dir,
            write_files,
            progress: None,
            max_items: Some(MAX_ITEMS),
        };
        sb_io::run_legacy(&v, &ctx)
    })
    .await?;
    let mut out = out;
    if !st.inner.security.loopback {
        // the output root first: it lies inside the data folder
        let roots = [&st.inner.sbcli_root, &st.store().dir]
            .map(|p| p.display().to_string())
            .to_vec();
        relative_paths(&mut out, &roots);
    }
    Ok(ok_json(&out))
}
