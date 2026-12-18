//! # sb-core — the StackBuilder RS engine
//!
//! Pure Rust, no I/O, deterministic, panic-free on bad input. Everything the UI, CLI, server
//! and CRM integration need goes through the functions below. See [`model`] for the JSON
//! contract.
//!
//! PUBLIC API CONTRACT (other crates depend on these exact signatures):
//! * [`solve`] — one request -> one response (never panics; `ok=false` + messages on bad input)
//! * [`solve_many`] — many requests in parallel (rayon)
//! * [`presets`] — pallet / container / truck / flute reference data
//! * [`default_customer_book`] — built-in customer profiles (Standaard, Action)

pub mod model;

pub use model::*;

use serde::{Deserialize, Serialize};

/// Engine version string reported in every response.
pub const ENGINE: &str = concat!("stackbuilder-rs ", env!("CARGO_PKG_VERSION"));

/// Reference data for the UI pickers and for resolving preset names.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Presets {
    pub pallets: Vec<PalletDef>,
    pub containers: Vec<ContainerDef>,
    pub flutes: Vec<FluteInfo>,
}

/// Corrugated board reference values.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FluteInfo {
    pub flute: Flute,
    pub name: String,
    /// Wall thickness (mm).
    pub thickness: Mm,
    /// Typical edge crush test (kN/m).
    pub ect: f64,
    /// Board weight (kg/m2).
    pub grammage: f64,
}

/// Solve one request. Never panics: invalid input gives `ok = false` with messages.
pub fn solve(req: &SolveRequest, book: &CustomerBook) -> SolveResponse {
    let _ = (req, book);
    // PLACEHOLDER — replaced by the real engine.
    SolveResponse {
        ok: false,
        engine: ENGINE.to_string(),
        chain: vec![],
        pallets: vec![],
        container: None,
        totals: Totals::default(),
        alternatives: vec![],
        suggestions: vec![],
        messages: vec![Message {
            level: "error".into(),
            code: "notImplemented".into(),
            text: "engine not implemented yet".into(),
        }],
        resolved: ResolvedSettings::default(),
        elapsed_ms: 0.0,
        extra: Default::default(),
    }
}

/// Solve many requests in parallel.
pub fn solve_many(reqs: &[SolveRequest], book: &CustomerBook) -> Vec<SolveResponse> {
    reqs.iter().map(|r| solve(r, book)).collect()
}

/// Pallets, containers, trucks and board grades.
pub fn presets() -> Presets {
    Presets::default()
}

/// Built-in customer profiles (same content as the plugin's klanten.json).
pub fn default_customer_book() -> CustomerBook {
    CustomerBook::default()
}
