//! Drop-in compatibility with the old StackBuilder plugin (`sbcli.exe`).
//!
//! Same request modes (`pallet`, `container`, `optimize`, `batch`, `profiles`), the same field
//! names in and out (see `docs/compat/*.json`), the same output folder
//! (`Documents/StackBuilder-resultaten/<yyyy-mm-dd_HHMMSS>_<naam>`) with `resultaat.json`,
//! `rapport.html` and the overview plates (`optieN_overzicht.png` + `_iso/_voor/_zij/_boven`,
//! `pallet_overzicht.png`, `container_pallets_overzicht.png`, `container_dozen_overzicht.png`).
//!
//! In the plugin the "product" is the shipping case itself, so a legacy request maps to a new
//! [`SolveRequest`] without blister/inner/outer levels.

use crate::export::{ResultRow, to_csv, to_xlsx};
use crate::import::{ImportOptions, Units, import_path};
use crate::num::{nl, nl_auto, nl_signed, round, round1, round2};
use crate::paths::{self, find_profile};
use crate::report::{Block, Report, options_table};
use crate::svg::{View, Visual};
use rayon::prelude::*;
use sb_core::*;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

/// Where and how a legacy request runs.
pub struct LegacyContext<'a> {
    pub book: CustomerBook,
    /// File the customer book came from (reported by `profiles`).
    pub book_path: Option<PathBuf>,
    /// Root for new output folders (default `Documents/StackBuilder-resultaten`).
    pub output_root: PathBuf,
    /// Honour `outputDir` from the request (false on a shared server).
    pub allow_output_dir: bool,
    /// Write output files at all (false: JSON only).
    pub write_files: bool,
    /// Progress messages (the CLI prints them on stderr).
    pub progress: Option<&'a (dyn Fn(&str) + Sync)>,
    /// Most articles in one batch (`items` or rows of `excel`); None = no limit (local CLI).
    pub max_items: Option<usize>,
}

impl<'a> LegacyContext<'a> {
    pub fn new(book: CustomerBook) -> Self {
        LegacyContext {
            book,
            book_path: None,
            output_root: paths::results_root(),
            allow_output_dir: true,
            write_files: true,
            progress: None,
            max_items: None,
        }
    }
    fn say(&self, msg: &str) {
        if let Some(p) = self.progress {
            p(msg);
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct LegacyProduct {
    pub name: Option<String>,
    pub sku: Option<String>,
    #[serde(alias = "l", alias = "L", alias = "lengte")]
    pub length: Option<f64>,
    #[serde(alias = "w", alias = "W", alias = "b", alias = "breedte")]
    pub width: Option<f64>,
    #[serde(alias = "h", alias = "H", alias = "hoogte")]
    pub height: Option<f64>,
    #[serde(alias = "gewicht")]
    pub weight: Option<f64>,
    #[serde(alias = "aantal")]
    pub quantity: Option<f64>,
    pub orientations: Option<Orientations>,
    #[serde(alias = "klant")]
    pub customer: Option<String>,
    pub upright_only: Option<bool>,
    pub color: Option<String>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct LegacyOptimize {
    pub tolerance: Option<Value>,
    pub step: Option<f64>,
    pub direction: Option<String>,
    pub suggestions: Option<f64>,
    pub keep_volume: Option<bool>,
}

/// The plugin's request (all fields optional; numbers may be integers or decimals).
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct LegacyRequest {
    pub mode: Option<String>,
    pub name: Option<String>,
    pub product: Option<LegacyProduct>,
    pub customer: Option<String>,
    pub pallet: Option<Value>,
    pub max_height: Option<f64>,
    pub max_weight: Option<f64>,
    pub overhang: Option<Value>,
    pub upright_only: Option<bool>,
    pub max_layers: Option<f64>,
    pub max_count: Option<f64>,
    pub all_patterns: Option<bool>,
    pub priority: Option<Value>,
    pub top: Option<f64>,
    pub container: Option<Value>,
    pub pallets_stackable: Option<bool>,
    pub load: Option<String>,
    pub optimize: Option<LegacyOptimize>,
    pub excel: Option<String>,
    pub sheet: Option<Value>,
    pub units: Option<String>,
    pub columns: Option<BTreeMap<String, String>>,
    pub items: Option<Vec<Value>>,
    pub optimize_each: Option<bool>,
    pub output_dir: Option<String>,
    pub pdf: Option<bool>,
    pub images: Option<bool>,
    // New-engine extras that may be passed along.
    pub margins: Option<Margins>,
    pub costs: Option<Costs>,
}

fn err(mode: &str, error: impl Into<String>, hint: impl Into<String>) -> Value {
    json!({ "ok": false, "mode": mode, "error": error.into(), "hint": hint.into() })
}

/// Run one plugin request. Never panics; failures come back as `{ok:false, error, hint}`.
pub fn run_legacy(req: &Value, ctx: &LegacyContext) -> Value {
    let mode = req
        .get("mode")
        .and_then(Value::as_str)
        .unwrap_or("pallet")
        .trim()
        .to_ascii_lowercase();
    let lr: LegacyRequest = match serde_json::from_value(req.clone()) {
        Ok(r) => r,
        Err(e) => {
            return err(
                &mode,
                format!("Ongeldig verzoek: {e}"),
                "Controleer de JSON-velden (maten in mm, gewichten in kg).",
            );
        }
    };
    let t0 = Instant::now();
    match mode.as_str() {
        "profiles" | "profielen" | "klanten" => profiles(ctx),
        "pallet" | "container" | "optimize" | "optimise" => single(&lr, &mode, ctx, t0),
        "batch" => batch(&lr, ctx, t0),
        other => err(
            other,
            format!("Onbekende mode '{other}'"),
            "Gebruik pallet, container, optimize, batch of profiles.",
        ),
    }
}

fn profiles(ctx: &LegacyContext) -> Value {
    let mut out = Map::new();
    out.insert("ok".into(), true.into());
    out.insert("mode".into(), "profiles".into());
    out.insert(
        "file".into(),
        ctx.book_path
            .as_ref()
            .map(|p| p.display().to_string())
            .into(),
    );
    if let Some(u) = &ctx.book.uitleg {
        out.insert("_uitleg".into(), u.clone().into());
    }
    out.insert(
        "klanten".into(),
        serde_json::to_value(&ctx.book.klanten).unwrap_or(Value::Null),
    );
    Value::Object(out)
}

// ------------------------------------------------------------------------------------------
// Request mapping
// ------------------------------------------------------------------------------------------

fn value_to_pallet(v: &Value) -> Option<PalletInput> {
    match v {
        Value::String(s) if !s.trim().is_empty() => Some(PalletInput::Preset(s.trim().to_string())),
        Value::Object(_) => serde_json::from_value::<PalletDef>(v.clone())
            .ok()
            .map(PalletInput::Custom),
        _ => None,
    }
}

fn value_to_container(v: &Value) -> Option<ContainerInput> {
    match v {
        Value::String(s) if !s.trim().is_empty() => {
            Some(ContainerInput::Preset(s.trim().to_string()))
        }
        Value::Object(_) => serde_json::from_value::<ContainerDef>(v.clone())
            .ok()
            .map(ContainerInput::Custom),
        _ => None,
    }
}

/// Effective requirements: request <- customer profile <- defaults (what the request says wins).
#[derive(Debug, Clone)]
struct Effective {
    customer: Option<String>,
    notes: Vec<String>,
    pallet: Value,
    max_height: f64,
    max_weight: Option<f64>,
    overhang: Overhang,
    upright_only: Option<bool>,
    max_layers: Option<u32>,
    max_count: Option<u32>,
    priority: Value,
    container: Option<Value>,
    stackable: bool,
    load: String,
}

fn effective(
    lr: &LegacyRequest,
    product: Option<&LegacyProduct>,
    book: &CustomerBook,
) -> Effective {
    let customer = product
        .and_then(|p| p.customer.clone())
        .or_else(|| lr.customer.clone())
        .filter(|c| !c.trim().is_empty());
    let mut notes = Vec::new();
    let prof = match customer.as_deref() {
        Some(c) => match find_profile(book, c) {
            Some((_, p)) => {
                notes.extend(p.notes.iter().cloned());
                Some(p.clone())
            }
            None => {
                notes.push(format!(
                    "Klant '{c}' staat niet in klanten.json; de standaard eisen zijn gebruikt."
                ));
                None
            }
        },
        None => None,
    };
    let prof = prof.unwrap_or_default();
    let overhang = lr
        .overhang
        .as_ref()
        .and_then(|v| serde_json::from_value::<Overhang>(v.clone()).ok())
        .or(prof.overhang)
        .unwrap_or_default();
    Effective {
        customer,
        notes,
        pallet: lr
            .pallet
            .clone()
            .filter(|v| !v.is_null())
            .or_else(|| prof.pallet.clone().map(Value::String))
            .unwrap_or_else(|| json!("EUR")),
        max_height: lr
            .max_height
            .or(prof.max_height)
            .filter(|h| *h > 0.0)
            .unwrap_or(1800.0),
        max_weight: lr.max_weight.or(prof.max_weight).filter(|w| *w > 0.0),
        overhang,
        upright_only: product
            .and_then(|p| p.upright_only)
            .or(lr.upright_only)
            .or(prof.upright_only),
        max_layers: lr
            .max_layers
            .map(|v| v.round() as u32)
            .or(prof.max_layers)
            .filter(|v| *v > 0),
        max_count: lr.max_count.map(|v| v.round() as u32).filter(|v| *v > 0),
        priority: lr
            .priority
            .clone()
            .filter(|v| !v.is_null())
            .unwrap_or_else(|| json!("count")),
        container: lr
            .container
            .clone()
            .filter(|v| !v.is_null())
            .or_else(|| prof.container.clone().map(Value::String)),
        stackable: lr.pallets_stackable.unwrap_or(false),
        load: lr.load.clone().unwrap_or_else(|| "pallets".into()),
    }
}

fn base_request(lr: &LegacyRequest, eff: &Effective) -> SolveRequest {
    let mut req = SolveRequest {
        pallet: value_to_pallet(&eff.pallet),
        container: eff.container.as_ref().and_then(value_to_container),
        customer: eff.customer.clone(),
        margins: lr.margins.clone(),
        costs: lr.costs.clone().unwrap_or_default(),
        top: Some(lr.top.map(|t| t.round().max(1.0) as usize).unwrap_or(5)),
        ..Default::default()
    };
    req.constraints.max_height = Some(eff.max_height);
    req.constraints.max_weight = eff.max_weight;
    req.constraints.overhang = Some(eff.overhang);
    req.constraints.upright_only = eff.upright_only;
    req.constraints.max_layers = eff.max_layers;
    req.constraints.max_count = eff.max_count;
    req.constraints.pallets_stackable = eff.stackable;
    req.priority = serde_json::from_value(eff.priority.clone()).unwrap_or_default();
    req.extra.insert("source".into(), json!("sbcli"));
    req
}

fn product_spec(p: &LegacyProduct, fallback_name: &str) -> Result<ProductSpec, (String, String)> {
    let dims = [p.length, p.width, p.height];
    let names = ["length", "width", "height"];
    for (v, n) in dims.iter().zip(names) {
        match v {
            Some(x) if *x > 0.0 && x.is_finite() => {}
            Some(x) => {
                return Err((
                    format!("product.{n} is {x}; moet groter dan 0 zijn"),
                    "Maten in mm, groter dan 0.".into(),
                ));
            }
            None => {
                return Err((
                    format!("product.{n} ontbreekt"),
                    "Geef de maten van de doos in mm, bijv. \"product\": {\"length\": 385, \"width\": 285, \"height\": 230, \"weight\": 6.4}".into(),
                ));
            }
        }
    }
    let mut extra = BTreeMap::new();
    for (k, v) in &p.extra {
        if !v.is_null() {
            extra.insert(k.clone(), v.clone());
        }
    }
    let mut orientations = p.orientations.unwrap_or_default();
    if p.upright_only == Some(true) {
        orientations = Orientations::UPRIGHT;
    }
    Ok(ProductSpec {
        name: p
            .name
            .clone()
            .filter(|n| !n.trim().is_empty())
            .unwrap_or_else(|| fallback_name.to_string()),
        sku: p.sku.clone(),
        dims: Dims::new(
            dims[0].unwrap_or(0.0),
            dims[1].unwrap_or(0.0),
            dims[2].unwrap_or(0.0),
        ),
        weight: p.weight.filter(|w| *w > 0.0),
        orientations,
        shape: Shape::Box,
        color: p.color.clone(),
        extra,
    })
}

fn suggest_options(lr: &LegacyRequest) -> SuggestOptions {
    let o = lr.optimize.clone().unwrap_or_default();
    let tol = match &o.tolerance {
        Some(Value::Number(n)) => {
            let t = n.as_f64().unwrap_or(10.0);
            [t, t, t]
        }
        Some(Value::Array(a)) if a.len() == 3 => {
            let g = |i: usize| a[i].as_f64().unwrap_or(10.0);
            [g(0), g(1), g(2)]
        }
        _ => [10.0, 10.0, 10.0],
    };
    SuggestOptions {
        enabled: true,
        levels: vec![Level::Product],
        tolerance: tol,
        step: o.step.unwrap_or(2.0).max(0.0),
        direction: o.direction.unwrap_or_else(|| "both".into()),
        max_suggestions: o
            .suggestions
            .map(|s| s.round().max(1.0) as usize)
            .unwrap_or(6),
        min_volume_ratio: if o.keep_volume == Some(true) {
            Some(0.98)
        } else {
            None
        },
    }
}

fn no_suggestions() -> SuggestOptions {
    SuggestOptions {
        enabled: false,
        ..Default::default()
    }
}

/// Grid steps per side the engine evaluates before it keeps only the nearest ones (see
/// `sb_core::suggest`): a finer grid is searched by breakpoints instead.
const GRID_STEPS_PER_SIDE: u64 = 12;

/// Grid steps per side of one axis (at most 40, like the engine) and the number of sides.
fn grid_axis(so: &SuggestOptions, tol: f64) -> (u64, u64) {
    let dir = so.direction.trim().to_ascii_lowercase();
    let sides = match dir.as_str() {
        "shrink" | "kleiner" | "smaller" | "grow" | "groter" | "larger" => 1,
        _ => 2,
    };
    let step = if so.step > 0.0 && so.step.is_finite() {
        so.step
    } else {
        1.0
    };
    let tol = if tol.is_finite() {
        tol.clamp(0.0, 200.0)
    } else {
        0.0
    };
    let mut n = (tol / step + 1e-9).floor() as u64;
    if so.step > 0.0 {
        n = n.min(40);
    }
    (n, sides)
}

/// Size changes of the plugin's grid search: every L/W/H combination at `step` mm (whole mm for
/// the breakpoint search, `step` 0) within the tolerance, without the unchanged size.
fn grid_variants(so: &SuggestOptions) -> u64 {
    so.tolerance
        .iter()
        .map(|t| {
            let (n, sides) = grid_axis(so, *t);
            1 + n * sides
        })
        .product::<u64>()
        .saturating_sub(1)
}

/// Whether the engine can evaluate the whole grid of `so`. A larger grid is cut to the nearest
/// steps per side and the smallest total changes, which misses the real gains of a fine grid
/// (step 1 mm, tolerance 15 mm: nothing beyond about 8 mm).
fn grid_fits_engine(so: &SuggestOptions) -> bool {
    so.step > 0.0
        && grid_variants(so) <= sb_core::suggest::MAX_VARIANTS as u64
        && so
            .tolerance
            .iter()
            .all(|t| grid_axis(so, *t).0 <= GRID_STEPS_PER_SIDE)
}

/// Move suggestions of the breakpoint search onto the plugin's grid of `so.step` mm. A shrink
/// goes to the grid point at or beyond it (a smaller case never holds fewer per pallet), a
/// growth to the grid point at or below it. Suggestions that leave the tolerance or the volume
/// limit are dropped and duplicates merged; `optimize_mode` re-solves what is left.
fn snap_to_grid(sugs: &mut Vec<Suggestion>, so: &SuggestOptions) {
    let step = so.step;
    let mut seen: Vec<Dims> = Vec::new();
    sugs.retain_mut(|s| {
        let from = s.from.as_array();
        let to = s.to.as_array();
        let mut out = from;
        let mut change = 0.0;
        for k in 0..3 {
            let d = to[k] - from[k];
            let g = if d < -1e-9 {
                -((-d / step - 1e-6).ceil()) * step
            } else if d > 1e-9 {
                (d / step + 1e-6).floor() * step
            } else {
                0.0
            };
            let (n, _) = grid_axis(so, so.tolerance[k]);
            if g.abs() > n as f64 * step + 1e-6 || from[k] + g <= 0.5 {
                return false;
            }
            out[k] = from[k] + g;
            change += g.abs();
        }
        let nd = Dims::from_array(out);
        if out == from || seen.contains(&nd) {
            return false;
        }
        if let Some(r) = so.min_volume_ratio.filter(|r| r.is_finite()) {
            if nd.volume() < r * s.from.volume() - 1e-6 {
                return false;
            }
        }
        seen.push(nd);
        s.to = nd;
        s.change_mm = change;
        // the engine's sentence describes the size before snapping
        s.text.clear();
        s.text_en.clear();
        true
    });
    sugs.sort_by(|a, b| a.change_mm.total_cmp(&b.change_mm));
}

// ------------------------------------------------------------------------------------------
// Response mapping
// ------------------------------------------------------------------------------------------

fn find_pallet_def(v: &Value, resolved: Option<&PalletDef>) -> Option<PalletDef> {
    if let Some(r) = resolved {
        return Some(r.clone());
    }
    match v {
        Value::Object(_) => serde_json::from_value(v.clone()).ok(),
        Value::String(s) => {
            let key = s.trim().to_ascii_uppercase();
            let p = sb_core::presets();
            p.pallets
                .iter()
                .find(|d| d.id.eq_ignore_ascii_case(&key) || d.name.eq_ignore_ascii_case(s.trim()))
                .cloned()
                .or_else(|| fallback_pallet(&key))
        }
        _ => None,
    }
}

/// Last-resort reference values (the engine's presets normally answer first).
fn fallback_pallet(id: &str) -> Option<PalletDef> {
    let (l, w, h, wt, ml) = match id {
        "EUR" | "EUR1" | "EPAL" => (1200.0, 800.0, 144.0, 25.0, 1500.0),
        "EUR2" | "BLOK" | "INDUSTRIE" => (1200.0, 1000.0, 144.0, 33.0, 1500.0),
        "EUR6" | "HALF" => (800.0, 600.0, 144.0, 9.5, 500.0),
        "KWART" => (600.0, 400.0, 144.0, 5.0, 250.0),
        "UK" => (1200.0, 1000.0, 150.0, 30.0, 1500.0),
        "US" => (1219.0, 1016.0, 150.0, 25.0, 1500.0),
        "CHEP" => (1200.0, 800.0, 150.0, 25.0, 1500.0),
        _ => return None,
    };
    Some(PalletDef {
        id: id.into(),
        name: id.into(),
        length: l,
        width: w,
        height: h,
        weight: wt,
        max_load: Some(ml),
    })
}

fn find_container_def(v: &Value, resolved: Option<&ContainerDef>) -> Option<ContainerDef> {
    if let Some(r) = resolved {
        return Some(r.clone());
    }
    match v {
        Value::Object(_) => serde_json::from_value(v.clone()).ok(),
        Value::String(s) => {
            let p = sb_core::presets();
            p.containers
                .iter()
                .find(|d| {
                    d.id.eq_ignore_ascii_case(s.trim()) || d.name.eq_ignore_ascii_case(s.trim())
                })
                .cloned()
        }
        _ => None,
    }
}

fn label_of(v: &Value, def: Option<&str>) -> Value {
    match v {
        Value::String(s) => json!(s),
        _ => def.map(|d| json!(d)).unwrap_or(json!("custom")),
    }
}

fn requirements_json(eff: &Effective, resp: &SolveResponse) -> Value {
    let pallet = find_pallet_def(&eff.pallet, resp.resolved.pallet.as_ref());
    let pallet_json = match &pallet {
        Some(p) => json!({
            "name": label_of(&eff.pallet, Some(&p.id)),
            "length": p.length, "width": p.width, "height": p.height, "weight": p.weight, "maxLoad": p.max_load,
        }),
        None => json!({ "name": label_of(&eff.pallet, None) }),
    };
    let container_json = eff.container.as_ref().map(|cv| {
        let c = find_container_def(cv, resp.resolved.container.as_ref().or(resp.container.as_ref().map(|c| &c.container)));
        match c {
            Some(c) => json!({
                "name": label_of(cv, Some(&c.id)),
                "length": c.length, "width": c.width, "height": c.height, "maxLoad": c.max_payload,
                "load": eff.load, "palletsStackable": eff.stackable,
            }),
            None => json!({ "name": label_of(cv, None), "load": eff.load, "palletsStackable": eff.stackable }),
        }
    });
    json!({
        "customer": eff.customer,
        "pallet": pallet_json,
        "maxHeight": eff.max_height,
        "maxWeight": eff.max_weight,
        "overhang": [eff.overhang.length, eff.overhang.width],
        "maxLayers": eff.max_layers,
        "maxCount": eff.max_count,
        "uprightOnly": eff.upright_only,
        "priority": eff.priority,
        "container": container_json,
    })
}

fn product_json(p: &ProductSpec, quantity: Option<u64>) -> Value {
    let mut m = Map::new();
    m.insert("name".into(), p.name.clone().into());
    if let Some(s) = &p.sku {
        m.insert("sku".into(), s.clone().into());
    }
    m.insert("length".into(), json!(p.dims.length));
    m.insert("width".into(), json!(p.dims.width));
    m.insert("height".into(), json!(p.dims.height));
    m.insert("weight".into(), json!(p.weight));
    m.insert("orientations".into(), json!(p.orientations.0));
    m.insert("quantity".into(), json!(quantity));
    Value::Object(m)
}

fn axis_letter(a: Axis) -> char {
    match a {
        Axis::Length => 'X',
        Axis::Width => 'Y',
        Axis::Height => 'Z',
    }
}

fn kind_name(k: PatternKind) -> &'static str {
    match k {
        PatternKind::Column => "Column",
        PatternKind::Block => "Block",
        PatternKind::TwoBlock => "TwoBlock",
        PatternKind::Guillotine => "Guillotine",
        PatternKind::FiveBlock => "FiveBlock",
        PatternKind::Pinwheel => "Pinwheel",
        PatternKind::Spiral => "Spiral",
    }
}

/// `Kind|<vertical axis><P|N>|<t|f>` per distinct layer pattern, like the plugin's `layerPatterns`.
fn layer_patterns(sol: &PalletSolution) -> String {
    let mut seen: Vec<u32> = Vec::new();
    for l in &sol.stack {
        if !seen.contains(&l.pattern) {
            seen.push(l.pattern);
        }
    }
    seen.iter()
        .filter_map(|i| {
            let p = sol.patterns.get(*i as usize)?;
            let flipped = sol
                .stack
                .iter()
                .any(|l| l.pattern == *i && (l.flip_x || l.flip_y));
            Some(format!(
                "{}|{}{}|{}",
                kind_name(p.kind),
                axis_letter(p.orient.vertical),
                if p.orient.swapped { 'N' } else { 'P' },
                if flipped { 't' } else { 'f' }
            ))
        })
        .collect::<Vec<_>>()
        .join(" / ")
}

fn per_layer(sol: &PalletSolution) -> u32 {
    sol.stack
        .iter()
        .filter_map(|l| sol.patterns.get(l.pattern as usize).map(|p| p.count))
        .max()
        .unwrap_or_else(|| sol.count.checked_div(sol.layers).unwrap_or(sol.count))
}

fn option_json(sol: &PalletSolution, rank: u32) -> Map<String, Value> {
    let mut m = Map::new();
    m.insert("rank".into(), json!(rank));
    m.insert("count".into(), json!(sol.count));
    m.insert("layers".into(), json!(sol.layers));
    m.insert("perLayer".into(), json!(per_layer(sol)));
    m.insert("tiHi".into(), json!(sol.ti_hi));
    m.insert("layerPatterns".into(), json!(layer_patterns(sol)));
    m.insert("layerTypes".into(), json!(sol.layer_types));
    m.insert("mixedOrientation".into(), json!(sol.mixed_orientation));
    m.insert("totalHeightMm".into(), json!(round1(sol.total_height)));
    m.insert("loadHeightMm".into(), json!(round1(sol.load_dims.height)));
    m.insert("totalWeightKg".into(), json!(round2(sol.total_weight)));
    m.insert("loadWeightKg".into(), json!(round2(sol.load_weight)));
    m.insert(
        "volumeEfficiencyPct".into(),
        json!(round1(sol.volume_eff_pct)),
    );
    m.insert("airPct".into(), json!(round1(sol.air_pct)));
    m.insert(
        "fillOfStackPct".into(),
        json!(round1(sol.fill_of_stack_pct)),
    );
    m.insert("areaEfficiencyPct".into(), json!(round1(sol.area_eff_pct)));
    m.insert(
        "stability".into(),
        json!(round(sol.stability_pct / 100.0, 3)),
    );
    m.insert("score".into(), json!(round(sol.score, 4)));
    // new engine extras
    m.insert("stabilityPct".into(), json!(round1(sol.stability_pct)));
    m.insert("limit".into(), json!(sol.limit));
    if !sol.tags.is_empty() {
        m.insert("tags".into(), json!(sol.tags));
    }
    if let Some(b) = &sol.bct {
        m.insert("bct".into(), serde_json::to_value(b).unwrap_or(Value::Null));
    }
    m
}

fn loaded_pallet_dims(sol: &PalletSolution) -> String {
    let l = sol.pallet.length.max(sol.load_dims.length);
    let w = sol.pallet.width.max(sol.load_dims.width);
    format!(
        "{} x {} x {} mm",
        nl_auto(l, 0).replace('.', ""),
        nl_auto(w, 0).replace('.', ""),
        nl_auto(sol.total_height, 0).replace('.', "")
    )
}

fn container_id(c: &ContainerSolution, eff: &Effective) -> Value {
    match &eff.container {
        Some(Value::String(s)) => json!(s),
        _ => json!(if c.container.id.is_empty() {
            c.container.name.clone()
        } else {
            c.container.id.clone()
        }),
    }
}

fn container_pallets_json(
    c: &ContainerSolution,
    best: &PalletSolution,
    eff: &Effective,
) -> Option<Map<String, Value>> {
    let v = c.via_pallets.as_ref()?;
    let mut m = Map::new();
    m.insert("container".into(), container_id(c, eff));
    m.insert("load".into(), json!("pallets"));
    m.insert("loadedPalletDims".into(), json!(loaded_pallet_dims(best)));
    m.insert(
        "loadedPalletWeightKg".into(),
        json!(round1(best.total_weight)),
    );
    m.insert("palletsStackable".into(), json!(eff.stackable));
    m.insert("palletsPerContainer".into(), json!(v.count));
    m.insert("productsPerContainer".into(), json!(v.units));
    m.insert("totalWeightKg".into(), json!(round1(v.weight)));
    m.insert(
        "volumeEfficiencyPct".into(),
        json!(round1(v.volume_eff_pct)),
    );
    if v.tiers > 1 {
        m.insert("tiers".into(), json!(v.tiers));
    }
    Some(m)
}

fn loose_json(c: &ContainerSolution, eff: &Effective) -> Option<Map<String, Value>> {
    let v = c.loose.as_ref()?;
    let mut m = Map::new();
    m.insert("container".into(), container_id(c, eff));
    m.insert("load".into(), json!("cases"));
    m.insert("casesPerContainer".into(), json!(v.count));
    m.insert(
        "layers".into(),
        json!(v.stack.as_ref().map(|s| s.layers).unwrap_or(v.tiers)),
    );
    m.insert("totalWeightKg".into(), json!(round1(v.weight)));
    m.insert(
        "volumeEfficiencyPct".into(),
        json!(round1(v.volume_eff_pct)),
    );
    Some(m)
}

fn engine_error(mode: &str, resp: &SolveResponse) -> Value {
    let msgs: Vec<String> = resp
        .messages
        .iter()
        .filter(|m| m.level == "error")
        .map(|m| m.text.clone())
        .collect();
    let error = if msgs.is_empty() {
        "Geen stapeling gevonden binnen de eisen".to_string()
    } else {
        msgs.join("; ")
    };
    let mut v = err(
        mode,
        error,
        "Controleer maxHeight (inclusief pallet), maxWeight, overstek en de maten/het gewicht van de doos.",
    );
    v["messages"] = serde_json::to_value(&resp.messages).unwrap_or(Value::Null);
    v
}

// ------------------------------------------------------------------------------------------
// Output folder and visuals
// ------------------------------------------------------------------------------------------

fn output_dir(
    lr: &LegacyRequest,
    name: &str,
    suffix: Option<&str>,
    ctx: &LegacyContext,
) -> PathBuf {
    if ctx.allow_output_dir {
        if let Some(d) = lr.output_dir.as_deref().filter(|d| !d.trim().is_empty()) {
            return PathBuf::from(d);
        }
    }
    ctx.output_root
        .join(paths::output_dir_name(chrono::Local::now(), name, suffix))
}

/// Render jobs: (file, svg) pairs written in parallel.
#[derive(Default)]
struct Jobs(Vec<(PathBuf, String)>);

impl Jobs {
    /// Plate + the four separate views. Returns (overzicht, iso, boven).
    fn visual(
        &mut self,
        dir: &Path,
        base: &str,
        v: &Visual,
        views: bool,
    ) -> (PathBuf, PathBuf, PathBuf) {
        let plate = dir.join(format!("{base}_overzicht.png"));
        self.0.push((plate.clone(), v.plate_svg()));
        if views {
            for view in View::ALL {
                self.0.push((
                    dir.join(format!("{base}_{}.png", view.suffix())),
                    v.view_svg(view),
                ));
            }
        }
        (
            plate,
            dir.join(format!("{base}_iso.png")),
            dir.join(format!("{base}_boven.png")),
        )
    }
    fn run(self) -> Vec<String> {
        self.0
            .into_par_iter()
            .filter_map(|(path, svg)| {
                crate::render::write_png(&svg, &path)
                    .err()
                    .map(|e| e.to_string())
            })
            .collect()
    }
}

fn p2s(p: &Path) -> Value {
    Value::String(p.display().to_string())
}

fn finish(
    out: &mut Map<String, Value>,
    dir: Option<&Path>,
    report: Option<String>,
    ctx: &LegacyContext,
    pdf: bool,
) {
    if let Some(dir) = dir {
        if let Some(html) = report {
            let rp = dir.join("rapport.html");
            match std::fs::write(&rp, html) {
                Ok(()) => {
                    out.insert("report".into(), p2s(&rp));
                }
                Err(e) => {
                    out.insert("reportError".into(), json!(e.to_string()));
                }
            }
        }
        if pdf {
            out.insert("pdf".into(), Value::Null);
            out.insert(
                "pdfNote".into(),
                json!("PDF wordt niet apart gemaakt: open rapport.html en kies Afdrukken > Opslaan als PDF (A4 liggend staat al ingesteld)."),
            );
        }
        let resp = Value::Object(out.clone());
        let _ = std::fs::write(
            dir.join("resultaat.json"),
            serde_json::to_string_pretty(&resp).unwrap_or_default(),
        );
    }
    let _ = ctx;
}

fn prepare_dir(dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dir)
        .map_err(|e| format!("Kan uitvoermap niet maken ({}): {e}", dir.display()))
}

// ------------------------------------------------------------------------------------------
// pallet / container / optimize
// ------------------------------------------------------------------------------------------

fn single(lr: &LegacyRequest, mode: &str, ctx: &LegacyContext, t0: Instant) -> Value {
    let Some(lp) = lr.product.as_ref() else {
        return err(
            mode,
            "product ontbreekt",
            "Geef \"product\": {\"name\": ..., \"length\": ..., \"width\": ..., \"height\": ..., \"weight\": ...} in mm en kg.",
        );
    };
    let fallback = lr.name.clone().unwrap_or_else(|| "product".into());
    let product = match product_spec(lp, &fallback) {
        Ok(p) => p,
        Err((e, h)) => return err(mode, e, h),
    };
    let mut eff = effective(lr, Some(lp), &ctx.book);
    if mode == "container" && eff.container.is_none() {
        eff.container = Some(json!("40HC"));
    }
    let mut req = base_request(lr, &eff);
    req.product = product;
    req.quantity = lp.quantity.filter(|q| *q > 0.0).map(|q| q.round() as u64);
    let mut grid = None;
    req.suggest = Some(if mode.starts_with("optimi") {
        let mut so = suggest_options(lr);
        if so.step > 0.0 && !grid_fits_engine(&so) {
            // the engine's breakpoint search finds every size where the count changes; the
            // results are put on the requested grid afterwards
            grid = Some(so.clone());
            so.step = 0.0;
        }
        so
    } else {
        no_suggestions()
    });
    if mode.starts_with("optimi") {
        req.top = Some(req.top.unwrap_or(5).max(2));
    }
    ctx.say(&format!("StackBuilder RS: {} ({mode})", req.product.name));
    let mut resp = sb_core::solve(&req, &ctx.book);
    if let Some(so) = grid {
        snap_to_grid(&mut resp.suggestions, &so);
        resp.extra
            .insert("searchMethod".into(), json!("breakpoints"));
        resp.extra
            .insert("variantsEvaluated".into(), json!(grid_variants(&so)));
        req.suggest = Some(so);
    }
    let mode_out = if mode == "optimise" { "optimize" } else { mode };
    if !resp.ok || resp.pallets.is_empty() {
        let mut e = engine_error(mode_out, &resp);
        e["product"] = product_json(&req.product, req.quantity);
        return e;
    }
    match mode_out {
        "container" => container_mode(lr, &eff, &req, &resp, ctx, t0),
        "optimize" => optimize_mode(lr, &eff, &req, &resp, ctx, t0),
        _ => pallet_mode(lr, &eff, &req, &resp, ctx, t0),
    }
}

fn common_head(
    mode: &str,
    eff: &Effective,
    req: &SolveRequest,
    resp: &SolveResponse,
) -> Map<String, Value> {
    let mut out = Map::new();
    out.insert("ok".into(), json!(true));
    out.insert("mode".into(), json!(mode));
    out.insert("product".into(), product_json(&req.product, req.quantity));
    out.insert("requirements".into(), requirements_json(eff, resp));
    out
}

/// Warnings and errors, plus the notice that the size search was cut short.
fn messages_json(resp: &SolveResponse) -> Value {
    serde_json::to_value(
        resp.messages
            .iter()
            .filter(|m| m.level != "info" || m.code == "suggestCapped")
            .collect::<Vec<_>>(),
    )
    .unwrap_or(Value::Null)
}

fn pallet_mode(
    lr: &LegacyRequest,
    eff: &Effective,
    req: &SolveRequest,
    resp: &SolveResponse,
    ctx: &LegacyContext,
    t0: Instant,
) -> Value {
    let mut out = common_head("pallet", eff, req, resp);
    out.insert("customerNotes".into(), json!(eff.notes));
    let tried = resp
        .extra
        .get("solutionsTried")
        .cloned()
        .unwrap_or_else(|| json!(resp.pallets.len()));
    out.insert("solutionsTried".into(), tried);
    out.insert(
        "maxCountFound".into(),
        json!(resp.pallets.iter().map(|p| p.count).max().unwrap_or(0)),
    );
    out.insert(
        "seconds".into(),
        json!(round1(
            t0.elapsed().as_secs_f64().max(resp.elapsed_ms / 1000.0)
        )),
    );
    let mut options: Vec<Map<String, Value>> = resp
        .pallets
        .iter()
        .enumerate()
        .map(|(i, p)| option_json(p, i as u32 + 1))
        .collect();
    out.insert("palletsNeeded".into(), json!(resp.totals.pallets_needed));
    let best = &resp.pallets[0];
    let mut container = resp
        .container
        .as_ref()
        .and_then(|c| container_pallets_json(c, best, eff));
    let images = lr.images.unwrap_or(true);
    let mut visuals = Vec::new();
    let mut dir_used = None;
    if ctx.write_files {
        let dir = output_dir(lr, &req.product.name, None, ctx);
        match prepare_dir(&dir) {
            Ok(()) => {
                if images {
                    ctx.say("Afbeeldingen maken...");
                    let mut jobs = Jobs::default();
                    for (i, p) in resp.pallets.iter().enumerate() {
                        let v = Visual::pallet(p, &format!("Optie {}", i + 1));
                        let (plate, iso, top) =
                            jobs.visual(&dir, &format!("optie{}", i + 1), &v, true);
                        options[i].insert("image3d".into(), p2s(&iso));
                        options[i].insert("imageLayer".into(), p2s(&top));
                        options[i].insert("imageViews".into(), p2s(&plate));
                        visuals.push(p2s(&plate));
                    }
                    if let (Some(c), Some(cj)) = (resp.container.as_ref(), container.as_mut()) {
                        if let Some(v) = Visual::container_pallets(c, Some(best)) {
                            let (plate, iso, _) = jobs.visual(&dir, "container_pallets", &v, true);
                            cj.insert("image".into(), p2s(&iso));
                            cj.insert("imageViews".into(), p2s(&plate));
                            visuals.push(p2s(&plate));
                        }
                    }
                    let errors = jobs.run();
                    if !errors.is_empty() {
                        out.insert("imageErrors".into(), json!(errors));
                    }
                }
                dir_used = Some(dir);
            }
            Err(e) => {
                out.insert("outputError".into(), json!(e));
            }
        }
    }
    out.insert(
        "options".into(),
        Value::Array(options.into_iter().map(Value::Object).collect()),
    );
    if let Some(c) = container {
        out.insert("container".into(), Value::Object(c));
    }
    if !resp.messages.is_empty() {
        out.insert("messages".into(), messages_json(resp));
    }
    if let Some(d) = &dir_used {
        out.insert("outputDir".into(), p2s(d));
    }
    out.insert("visuals".into(), Value::Array(visuals));
    let report = dir_used
        .as_ref()
        .map(|_| pallet_report(req, resp, eff, "Palletindeling"));
    finish(
        &mut out,
        dir_used.as_deref(),
        report,
        ctx,
        lr.pdf == Some(true),
    );
    Value::Object(out)
}

fn container_mode(
    lr: &LegacyRequest,
    eff: &Effective,
    req: &SolveRequest,
    resp: &SolveResponse,
    ctx: &LegacyContext,
    t0: Instant,
) -> Value {
    let mut out = common_head("container", eff, req, resp);
    if !eff.notes.is_empty() {
        out.insert("customerNotes".into(), json!(eff.notes));
    }
    let best = &resp.pallets[0];
    let Some(c) = resp.container.as_ref() else {
        let mut e = err(
            "container",
            "Geen containerberekening ontvangen",
            "Controleer de containernaam (20ft, 40ft, 40HC, 45HC, trailer, mega, bakwagen) of geef een object met length/width/height/maxLoad.",
        );
        e["product"] = product_json(&req.product, req.quantity);
        return e;
    };
    let mut via = container_pallets_json(c, best, eff);
    if let Some(v) = via.as_mut() {
        v.insert("perPallet".into(), json!(best.count));
        v.insert("palletTiHi".into(), json!(best.ti_hi));
    }
    let mut loose = loose_json(c, eff);
    let mut visuals = Vec::new();
    let mut pallet_views = None;
    let mut dir_used = None;
    if ctx.write_files {
        let dir = output_dir(lr, &req.product.name, Some("container"), ctx);
        match prepare_dir(&dir) {
            Ok(()) => {
                if lr.images.unwrap_or(true) {
                    ctx.say("Afbeeldingen maken...");
                    let mut jobs = Jobs::default();
                    if let (Some(v), Some(vj)) =
                        (Visual::container_pallets(c, Some(best)), via.as_mut())
                    {
                        let (plate, iso, _) = jobs.visual(&dir, "container_pallets", &v, true);
                        vj.insert("image".into(), p2s(&iso));
                        vj.insert("imageViews".into(), p2s(&plate));
                        visuals.push(p2s(&plate));
                    }
                    if let (Some(v), Some(lj)) = (Visual::container_cases(c), loose.as_mut()) {
                        let (plate, iso, _) = jobs.visual(&dir, "container_dozen", &v, true);
                        lj.insert("image".into(), p2s(&iso));
                        lj.insert("imageViews".into(), p2s(&plate));
                        visuals.push(p2s(&plate));
                    }
                    let pv = Visual::pallet(best, "Pallet");
                    let (plate, _, _) = jobs.visual(&dir, "pallet", &pv, true);
                    visuals.push(p2s(&plate));
                    pallet_views = Some(p2s(&plate));
                    let errors = jobs.run();
                    if !errors.is_empty() {
                        out.insert("imageErrors".into(), json!(errors));
                    }
                }
                dir_used = Some(dir);
            }
            Err(e) => {
                out.insert("outputError".into(), json!(e));
            }
        }
    }
    out.insert(
        "viaPallets".into(),
        via.map(Value::Object).unwrap_or(Value::Null),
    );
    out.insert(
        "looseCases".into(),
        loose.map(Value::Object).unwrap_or(Value::Null),
    );
    out.insert(
        "primary".into(),
        json!(if eff.load == "cases" {
            "cases"
        } else {
            "pallets"
        }),
    );
    out.insert("seconds".into(), json!(round1(t0.elapsed().as_secs_f64())));
    if !resp.messages.is_empty() {
        out.insert("messages".into(), messages_json(resp));
    }
    if let Some(d) = &dir_used {
        out.insert("outputDir".into(), p2s(d));
    }
    out.insert("visuals".into(), Value::Array(visuals));
    if let Some(pv) = pallet_views {
        out.insert("palletImageViews".into(), pv);
    }
    let report = dir_used
        .as_ref()
        .map(|_| pallet_report(req, resp, eff, "Containerbelading"));
    finish(
        &mut out,
        dir_used.as_deref(),
        report,
        ctx,
        lr.pdf == Some(true),
    );
    Value::Object(out)
}

fn dim_change_text(d: f64, name: &str) -> Option<String> {
    (d.abs() >= 0.05).then(|| format!("{name} {} mm", nl_signed(d, 1)))
}

fn optimize_mode(
    lr: &LegacyRequest,
    eff: &Effective,
    req: &SolveRequest,
    resp: &SolveResponse,
    ctx: &LegacyContext,
    t0: Instant,
) -> Value {
    let mut out = common_head("optimize", eff, req, resp);
    if !eff.notes.is_empty() {
        out.insert("customerNotes".into(), json!(eff.notes));
    }
    let best = &resp.pallets[0];
    let so = req.suggest.clone().unwrap_or_default();
    // Re-solve each suggested size to report its full layout (tiHi, container numbers).
    let wanted: Vec<&Suggestion> = resp
        .suggestions
        .iter()
        .filter(|s| matches!(s.level, Level::Product | Level::Outer))
        .take(so.max_suggestions.max(1))
        .collect();
    ctx.say(&format!("{} voorstellen doorrekenen...", wanted.len()));
    let variant_reqs: Vec<SolveRequest> = wanted
        .iter()
        .map(|s| {
            let mut r = req.clone();
            r.product.dims = s.to;
            r.suggest = Some(no_suggestions());
            r.top = Some(1);
            r
        })
        .collect();
    let variants = sb_core::solve_many(&variant_reqs, &ctx.book);
    let before = best.count.max(1) as f64;
    let vol_from = req.product.dims.volume();
    let snapped = resp.extra.get("searchMethod").and_then(Value::as_str) == Some("breakpoints")
        && so.step > 0.0;
    // after snapping onto the grid, a larger change must still win something (per pallet or
    // per container) over every smaller one
    let mut top = (
        best.count as u64,
        resp.totals.units_per_container_pallets.unwrap_or(0),
    );
    let mut suggestions = Vec::new();
    let mut best_variant: Option<(&PalletSolution, String)> = None;
    for (s, v) in wanted.iter().zip(variants.iter()) {
        if snapped {
            let got = (
                v.pallets.first().map_or(0, |p| p.count as u64),
                v.totals.units_per_container_pallets.unwrap_or(0),
            );
            if got.0 <= top.0 && got.1 <= top.1 {
                continue;
            }
            top = (top.0.max(got.0), top.1.max(got.1));
        }
        let d = [
            s.to.length - s.from.length,
            s.to.width - s.from.width,
            s.to.height - s.from.height,
        ];
        let vbest = v.pallets.first();
        let count = vbest
            .map(|p| p.count as f64)
            .unwrap_or(s.units_per_pallet_after as f64);
        let extra = count - before;
        let gain = extra / before * 100.0;
        let changes: Vec<String> = [
            dim_change_text(d[0], "lengte"),
            dim_change_text(d[1], "breedte"),
            dim_change_text(d[2], "hoogte"),
        ]
        .into_iter()
        .flatten()
        .collect();
        let advice = format!(
            "{} → {} per pallet ({}, {}%)",
            changes.join(", "),
            nl(count, 0),
            nl_signed(extra, 0),
            nl_signed(gain, 1)
        );
        let mut m = Map::new();
        m.insert("dL".into(), json!(round1(d[0])));
        m.insert("dW".into(), json!(round1(d[1])));
        m.insert("dH".into(), json!(round1(d[2])));
        m.insert("length".into(), json!(s.to.length));
        m.insert("width".into(), json!(s.to.width));
        m.insert("height".into(), json!(s.to.height));
        m.insert("count".into(), json!(count as u64));
        m.insert(
            "volumeEfficiencyPct".into(),
            json!(round1(
                vbest
                    .map(|p| p.volume_eff_pct)
                    .unwrap_or(100.0 - s.air_after_pct)
            )),
        );
        m.insert(
            "change".into(),
            json!(round1(d.iter().map(|x| x.abs()).sum())),
        );
        m.insert(
            "maxChange".into(),
            json!(round1(d.iter().fold(0.0f64, |a, x| a.max(x.abs())))),
        );
        m.insert(
            "volumeChangePct".into(),
            json!(if vol_from > 0.0 {
                round1((s.to.volume() / vol_from - 1.0) * 100.0)
            } else {
                0.0
            }),
        );
        m.insert("extraPerPallet".into(), json!(extra as i64));
        m.insert("gainPct".into(), json!(round1(gain)));
        m.insert(
            "palletsPer1000Before".into(),
            json!(round2(1000.0 / before)),
        );
        m.insert(
            "palletsPer1000After".into(),
            json!(if count > 0.0 {
                round2(1000.0 / count)
            } else {
                0.0
            }),
        );
        m.insert("advice".into(), json!(advice));
        m.insert(
            "tiHi".into(),
            json!(
                vbest
                    .map(|p| p.ti_hi.clone())
                    .unwrap_or_else(|| s.detail.clone())
            ),
        );
        m.insert(
            "bestLayoutCount".into(),
            json!(
                vbest
                    .map(|p| p.count)
                    .unwrap_or(s.units_per_pallet_after as u32)
            ),
        );
        m.insert(
            "productsPerContainer".into(),
            json!(v.totals.units_per_container_pallets),
        );
        m.insert(
            "palletsPerContainer".into(),
            json!(v.totals.pallets_per_container),
        );
        m.insert(
            "text".into(),
            json!(if s.text.is_empty() { &advice } else { &s.text }),
        );
        m.insert("metric".into(), json!(s.metric));
        if best_variant.is_none() {
            if let Some(p) = vbest {
                best_variant = Some((p, changes.join(", ")));
            }
        }
        suggestions.push(Value::Object(m));
    }
    // "grid": every grid point computed; "breakpoints": every size where the count changes
    // computed (and put on the grid), which covers the same grid points
    let method = resp
        .extra
        .get("searchMethod")
        .and_then(Value::as_str)
        .unwrap_or(if so.step > 0.0 { "grid" } else { "breakpoints" });
    let capped = resp.messages.iter().any(|m| m.code == "suggestCapped");
    let variants_evaluated = resp
        .extra
        .get("variantsEvaluated")
        .cloned()
        .unwrap_or_else(|| {
            let all = grid_variants(&so);
            if capped && method == "grid" {
                // the engine computed only the smallest changes
                json!(all.min(sb_core::suggest::MAX_VARIANTS as u64))
            } else {
                json!(all)
            }
        });
    out.insert(
        "search".into(),
        json!({
            "tolerance": so.tolerance,
            "step": so.step,
            "direction": so.direction,
            "variantsEvaluated": variants_evaluated,
            "method": method,
            "complete": !capped,
            "seconds": round1(t0.elapsed().as_secs_f64()),
        }),
    );
    out.insert("current".into(), Value::Object(option_json(best, 0)));
    out.insert("suggestions".into(), Value::Array(suggestions));
    let notes = messages_json(resp);
    if notes.as_array().is_some_and(|a| !a.is_empty()) {
        out.insert("messages".into(), notes);
    }
    let current_container = resp
        .container
        .as_ref()
        .and_then(|c| container_pallets_json(c, best, eff));
    out.insert(
        "currentContainer".into(),
        current_container.map(Value::Object).unwrap_or(Value::Null),
    );
    let mut options: Vec<Map<String, Value>> = resp
        .pallets
        .iter()
        .enumerate()
        .map(|(i, p)| option_json(p, i as u32 + 1))
        .collect();
    let mut visuals = Vec::new();
    let mut dir_used = None;
    if ctx.write_files {
        let dir = output_dir(lr, &req.product.name, Some("optimize"), ctx);
        match prepare_dir(&dir) {
            Ok(()) => {
                if lr.images.unwrap_or(true) {
                    let mut jobs = Jobs::default();
                    let v = Visual::pallet(best, "Huidig");
                    let (plate, iso, top) = jobs.visual(&dir, "optie1", &v, true);
                    options[0].insert("image3d".into(), p2s(&iso));
                    options[0].insert("imageLayer".into(), p2s(&top));
                    options[0].insert("imageViews".into(), p2s(&plate));
                    visuals.push(p2s(&plate));
                    if let Some((p, what)) = &best_variant {
                        let v = Visual::pallet(p, &format!("Voorstel ({what})"));
                        let (plate, _, _) = jobs.visual(&dir, "suggestie1", &v, true);
                        visuals.push(p2s(&plate));
                    }
                    let errors = jobs.run();
                    if !errors.is_empty() {
                        out.insert("imageErrors".into(), json!(errors));
                    }
                }
                dir_used = Some(dir);
            }
            Err(e) => {
                out.insert("outputError".into(), json!(e));
            }
        }
    }
    out.insert(
        "options".into(),
        Value::Array(options.into_iter().map(Value::Object).collect()),
    );
    if let Some(d) = &dir_used {
        out.insert("outputDir".into(), p2s(d));
    }
    out.insert("visuals".into(), Value::Array(visuals));
    let report = dir_used
        .as_ref()
        .map(|_| pallet_report(req, resp, eff, "Maatoptimalisatie"));
    finish(
        &mut out,
        dir_used.as_deref(),
        report,
        ctx,
        lr.pdf == Some(true),
    );
    Value::Object(out)
}

fn pallet_report(req: &SolveRequest, resp: &SolveResponse, eff: &Effective, kind: &str) -> String {
    let d = req.product.dims;
    let mut r = Report::new(
        format!("{kind}: {}", req.product.name),
        format!(
            "{} x {} x {} mm{} · pallet {} · max {} mm incl. pallet{}",
            nl_auto(d.length, 1),
            nl_auto(d.width, 1),
            nl_auto(d.height, 1),
            req.product
                .weight
                .map(|w| format!(", {} kg", nl_auto(w, 3)))
                .unwrap_or_default(),
            match &eff.pallet {
                Value::String(s) => s.clone(),
                _ => "maatwerk".into(),
            },
            nl_auto(eff.max_height, 0),
            eff.customer
                .as_ref()
                .map(|c| format!(" · klant {c}"))
                .unwrap_or_default()
        ),
    );
    let best = &resp.pallets[0];
    let mut kpis = vec![
        ("Per pallet".to_string(), nl(best.count as f64, 0)),
        ("TiHi".to_string(), best.ti_hi.clone()),
        (
            "Hoogte".to_string(),
            format!("{} mm", nl_auto(best.total_height, 0)),
        ),
        (
            "Gewicht".to_string(),
            format!("{} kg", nl_auto(best.total_weight, 1)),
        ),
        ("Lucht".to_string(), format!("{}%", nl(best.air_pct, 1))),
    ];
    if let Some(n) = resp.totals.pallets_needed {
        kpis.push(("Pallets nodig".into(), nl(n as f64, 0)));
    }
    if let Some(p) = resp.totals.pallets_per_container {
        kpis.push(("Pallets per container".into(), nl(p as f64, 0)));
    }
    r.push(Block::Kpis(kpis));
    if !eff.notes.is_empty() {
        r.push(Block::Notes(eff.notes.clone()));
    }
    r.push(Block::Heading("Opties".into()));
    r.push(options_table(resp));
    for p in &resp.pallets {
        let v = Visual::pallet(p, &format!("Optie {}", p.rank));
        r.push(Block::Plate {
            caption: format!("Optie {}: {} per pallet, {}", p.rank, p.count, p.ti_hi),
            svg: v.plate_svg(),
        });
    }
    if let Some(c) = &resp.container {
        r.push(Block::Heading("Container".into()));
        if let Some(v) = Visual::container_pallets(c, Some(best)) {
            r.push(Block::Plate {
                caption: v.title.clone(),
                svg: v.plate_svg(),
            });
        }
        if let Some(v) = Visual::container_cases(c) {
            r.push(Block::Plate {
                caption: v.title.clone(),
                svg: v.plate_svg(),
            });
        }
    }
    if !resp.suggestions.is_empty() {
        r.push(Block::Heading("Kleine maatwijziging, grote winst".into()));
        r.push(Block::Table {
            headers: vec!["Voorstel".into(), "Winst".into(), "Resultaat".into()],
            rows: resp
                .suggestions
                .iter()
                .map(|s| {
                    vec![
                        s.text.clone(),
                        format!("{}%", nl(s.gain_pct, 1)),
                        s.detail.clone(),
                    ]
                })
                .collect(),
        });
    }
    let msgs: Vec<String> = resp
        .messages
        .iter()
        .filter(|m| m.level != "info")
        .map(|m| m.text.clone())
        .collect();
    if !msgs.is_empty() {
        r.push(Block::Heading("Meldingen".into()));
        r.push(Block::Notes(msgs));
    }
    r.to_html()
}

// ------------------------------------------------------------------------------------------
// batch
// ------------------------------------------------------------------------------------------

fn sheet_name(v: &Option<Value>) -> Option<String> {
    match v {
        Some(Value::String(s)) if !s.trim().is_empty() => Some(s.clone()),
        Some(Value::Number(n)) => Some(n.to_string()),
        _ => None,
    }
}

/// Fill what a row/item does not say from its customer profile (request <- profile <- defaults).
fn apply_profile(req: &mut SolveRequest, book: &CustomerBook) {
    let Some(c) = req.customer.clone() else {
        return;
    };
    let Some((_, p)) = find_profile(book, &c) else {
        return;
    };
    if req.pallet.is_none() {
        req.pallet = p.pallet.clone().map(PalletInput::Preset);
    }
    let k = &mut req.constraints;
    k.max_height = k.max_height.or(p.max_height);
    k.max_weight = k.max_weight.or(p.max_weight);
    k.overhang = k.overhang.or(p.overhang);
    k.upright_only = k.upright_only.or(p.upright_only);
    k.max_layers = k.max_layers.or(p.max_layers);
    if req.container.is_none() {
        req.container = p.container.clone().map(ContainerInput::Preset);
    }
    if req.margins.is_none() {
        req.margins = p.margins.clone();
    }
}

fn batch(lr: &LegacyRequest, ctx: &LegacyContext, t0: Instant) -> Value {
    // Template from the top-level fields; nothing per article here.
    let mut top_eff = effective(lr, None, &ctx.book);
    // In a batch a row's own customer profile must be able to set the pallet/height, so only
    // explicit top-level values go into the template.
    if lr.pallet.is_none() {
        top_eff.pallet = Value::Null;
    }
    let mut template = base_request(lr, &top_eff);
    if lr.max_height.is_none() {
        template.constraints.max_height = None;
    }
    if lr.overhang.is_none() {
        template.constraints.overhang = None;
    }
    template.customer = lr.customer.clone();
    template.suggest = Some(if lr.optimize_each == Some(true) {
        suggest_options(lr)
    } else {
        no_suggestions()
    });
    template.top = Some(lr.top.map(|t| t.round().max(1.0) as usize).unwrap_or(3));

    let mut errors: Vec<Value> = Vec::new();
    let mut warnings: Vec<String> = Vec::new();
    let mut reqs: Vec<SolveRequest> = Vec::new();
    let mut rows: Vec<Option<usize>> = Vec::new();
    let mut source = Map::new();
    let too_many = |n: usize| {
        let max = ctx.max_items.filter(|m| n > *m)?;
        Some(err(
            "batch",
            format!("{n} artikelen; maximaal {max} per batch"),
            "Splits de lijst in kleinere delen.",
        ))
    };
    if let Some(items) = &lr.items {
        if let Some(e) = too_many(items.len()) {
            return e;
        }
        source.insert("items".into(), json!(items.len()));
        for (i, it) in items.iter().enumerate() {
            let prod_v = it.get("product").cloned().unwrap_or_else(|| it.clone());
            let lp: LegacyProduct = match serde_json::from_value(prod_v) {
                Ok(p) => p,
                Err(e) => {
                    errors.push(json!({ "row": i + 1, "error": format!("ongeldig artikel: {e}") }));
                    continue;
                }
            };
            match product_spec(&lp, &format!("Artikel {}", i + 1)) {
                Ok(p) => {
                    let mut r = template.clone();
                    r.product = p;
                    r.quantity = lp.quantity.filter(|q| *q > 0.0).map(|q| q.round() as u64);
                    if let Some(c) = lp.customer.clone().or_else(|| {
                        it.get("customer")
                            .and_then(Value::as_str)
                            .map(str::to_string)
                    }) {
                        r.customer = Some(c);
                    }
                    if lp.upright_only == Some(true) {
                        r.constraints.upright_only = Some(true);
                    }
                    reqs.push(r);
                    rows.push(Some(i + 1));
                }
                Err((e, _)) => errors.push(json!({ "row": i + 1, "error": e })),
            }
        }
    } else if let Some(x) = lr.excel.as_deref().filter(|x| !x.trim().is_empty()) {
        let opts = ImportOptions {
            sheet: sheet_name(&lr.sheet),
            units: Units::parse(lr.units.as_deref().unwrap_or("auto")),
            columns: lr.columns.clone().unwrap_or_default(),
            template: template.clone(),
        };
        ctx.say(&format!("Lijst lezen: {x}"));
        match import_path(Path::new(x), &opts) {
            Ok(imp) => {
                if let Some(e) = too_many(imp.requests.len() + imp.errors.len()) {
                    return e;
                }
                source.insert("excel".into(), json!(x));
                source.insert("sheet".into(), json!(imp.sheet));
                source.insert("units".into(), json!(imp.units.as_str()));
                source.insert("headerRow".into(), json!(imp.header_row));
                source.insert("columns".into(), json!(imp.columns));
                if !imp.extra_columns.is_empty() {
                    source.insert("extraColumns".into(), json!(imp.extra_columns));
                }
                warnings.extend(imp.warnings);
                for e in imp.errors {
                    errors.push(json!({ "row": e.row, "error": e.message }));
                }
                rows.extend(imp.rows.iter().map(|r| Some(*r)));
                reqs = imp.requests;
            }
            Err(e) => {
                return err(
                    "batch",
                    e.to_string(),
                    "Controleer het pad en de kolomkoppen (artikelnummer, naam, lengte, breedte, hoogte, gewicht); gebruik \"columns\" voor afwijkende koppen.",
                );
            }
        }
    } else {
        return err(
            "batch",
            "Geef \"excel\" (pad naar .xlsx/.csv) of \"items\"",
            "Bijv. {\"mode\":\"batch\",\"excel\":\"C:\\\\pad\\\\artikelen.xlsx\"}",
        );
    }
    for r in reqs.iter_mut() {
        apply_profile(r, &ctx.book);
        if r.pallet.is_none() {
            r.pallet = Some(PalletInput::Preset("EUR".into()));
        }
        if r.constraints.max_height.is_none() {
            r.constraints.max_height = Some(1800.0);
        }
    }
    ctx.say(&format!("{} artikelen berekenen...", reqs.len()));
    let resps = sb_core::solve_many(&reqs, &ctx.book);
    let result_rows: Vec<ResultRow> = reqs
        .iter()
        .zip(resps.iter())
        .zip(rows.iter())
        .map(|((q, s), r)| ResultRow {
            row: *r,
            request: q,
            response: s,
        })
        .collect();

    let dir = if ctx.write_files {
        let name = lr
            .excel
            .as_deref()
            .and_then(|x| {
                Path::new(x)
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .map(str::to_string)
            })
            .or_else(|| lr.name.clone())
            .unwrap_or_else(|| "batch".into());
        let d = output_dir(lr, &name, Some("batch"), ctx);
        match prepare_dir(&d) {
            Ok(()) => Some(d),
            Err(e) => {
                warnings.push(e);
                None
            }
        }
    } else {
        None
    };

    // per-article plates
    let mut images: Vec<Option<PathBuf>> = vec![None; reqs.len()];
    if let Some(d) = &dir {
        if lr.images.unwrap_or(true) {
            ctx.say("Afbeeldingen maken...");
            let mut jobs = Jobs::default();
            for (i, (q, s)) in reqs.iter().zip(resps.iter()).enumerate() {
                if let Some(p) = s.pallets.first() {
                    let base = format!("{:03}_{}", i + 1, paths::safe_name(&q.product.name));
                    let v = Visual::pallet(p, &q.product.name);
                    let (plate, _, _) = jobs.visual(d, &base, &v, false);
                    images[i] = Some(plate);
                }
            }
            let errs = jobs.run();
            if !errs.is_empty() {
                warnings.extend(errs);
            }
        }
    }

    let mut results = Vec::new();
    for (i, ((q, s), row)) in reqs.iter().zip(resps.iter()).zip(rows.iter()).enumerate() {
        let mut m = Map::new();
        m.insert("row".into(), json!(row));
        m.insert("name".into(), json!(q.product.name));
        if let Some(sku) = &q.product.sku {
            m.insert("sku".into(), json!(sku));
        }
        m.insert("customer".into(), json!(q.customer));
        m.insert("product".into(), product_json(&q.product, q.quantity));
        m.insert("ok".into(), json!(s.ok && !s.pallets.is_empty()));
        match s.pallets.first() {
            Some(b) => {
                m.insert("count".into(), json!(b.count));
                m.insert("tiHi".into(), json!(b.ti_hi));
                m.insert("layers".into(), json!(b.layers));
                m.insert("totalHeightMm".into(), json!(round1(b.total_height)));
                m.insert("totalWeightKg".into(), json!(round2(b.total_weight)));
                m.insert(
                    "volumeEfficiencyPct".into(),
                    json!(round1(b.volume_eff_pct)),
                );
                m.insert("airPct".into(), json!(round1(b.air_pct)));
                m.insert("palletsNeeded".into(), json!(s.totals.pallets_needed));
                m.insert(
                    "palletsPerContainer".into(),
                    json!(s.totals.pallets_per_container),
                );
                m.insert(
                    "productsPerContainer".into(),
                    json!(s.totals.units_per_container_pallets),
                );
            }
            None => {
                let e: Vec<String> = s
                    .messages
                    .iter()
                    .filter(|m| m.level == "error")
                    .map(|m| m.text.clone())
                    .collect();
                m.insert(
                    "error".into(),
                    json!(if e.is_empty() {
                        "geen oplossing".to_string()
                    } else {
                        e.join("; ")
                    }),
                );
            }
        }
        if let Some(sg) = s.suggestions.first() {
            m.insert(
                "suggestion".into(),
                json!({ "advice": sg.text, "gainPct": round1(sg.gain_pct), "length": sg.to.length, "width": sg.to.width, "height": sg.to.height, "countAfter": sg.units_per_pallet_after }),
            );
        }
        if let Some(img) = &images[i] {
            m.insert("image".into(), p2s(img));
        }
        results.push(Value::Object(m));
    }

    let ok_count = resps
        .iter()
        .filter(|r| r.ok && !r.pallets.is_empty())
        .count();
    let mut out = Map::new();
    out.insert("ok".into(), json!(true));
    out.insert("mode".into(), json!("batch"));
    out.insert("source".into(), Value::Object(source));
    out.insert("count".into(), json!(reqs.len()));
    out.insert("okCount".into(), json!(ok_count));
    out.insert("errors".into(), json!(errors));
    if !warnings.is_empty() {
        out.insert("warnings".into(), json!(warnings));
    }
    out.insert("seconds".into(), json!(round1(t0.elapsed().as_secs_f64())));
    out.insert("results".into(), Value::Array(results));
    let mut visuals = Vec::new();
    if let Some(d) = &dir {
        let csv_path = d.join("resultaten.csv");
        match std::fs::write(&csv_path, to_csv(&result_rows)) {
            Ok(()) => {
                out.insert("csv".into(), p2s(&csv_path));
            }
            Err(e) => {
                out.insert("csvError".into(), json!(e.to_string()));
            }
        }
        if let Ok(x) = to_xlsx(&result_rows) {
            let xp = d.join("resultaten.xlsx");
            if std::fs::write(&xp, x).is_ok() {
                out.insert("xlsx".into(), p2s(&xp));
            }
        }
        visuals = images.iter().flatten().take(50).map(|p| p2s(p)).collect();
        out.insert("outputDir".into(), p2s(d));
    }
    out.insert("visuals".into(), Value::Array(visuals));
    let report = dir.as_ref().map(|_| batch_report(&result_rows, &errors));
    finish(&mut out, dir.as_deref(), report, ctx, lr.pdf == Some(true));
    Value::Object(out)
}

fn batch_report(rows: &[ResultRow], errors: &[Value]) -> String {
    let ok = rows
        .iter()
        .filter(|r| r.response.ok && !r.response.pallets.is_empty())
        .count();
    let mut r = Report::new(
        "Batch: palletindeling per artikel",
        format!("{} artikelen, {} berekend", rows.len(), ok),
    );
    let table_rows: Vec<Vec<String>> = rows
        .iter()
        .map(|x| {
            let b = x.response.pallets.first();
            let d = x.request.product.dims;
            vec![
                x.row.map(|r| r.to_string()).unwrap_or_default(),
                x.request.product.sku.clone().unwrap_or_default(),
                x.request.product.name.clone(),
                format!(
                    "{} x {} x {}",
                    nl_auto(d.length, 1),
                    nl_auto(d.width, 1),
                    nl_auto(d.height, 1)
                ),
                b.map(|b| nl(b.count as f64, 0))
                    .unwrap_or_else(|| "-".into()),
                b.map(|b| b.ti_hi.clone()).unwrap_or_default(),
                b.map(|b| format!("{} mm", nl_auto(b.total_height, 0)))
                    .unwrap_or_default(),
                b.map(|b| format!("{}%", nl(b.air_pct, 1)))
                    .unwrap_or_default(),
                x.response
                    .totals
                    .pallets_per_container
                    .map(|p| p.to_string())
                    .unwrap_or_default(),
                x.response
                    .suggestions
                    .first()
                    .map(|s| s.text.clone())
                    .unwrap_or_default(),
            ]
        })
        .collect();
    r.push(Block::Table {
        headers: [
            "Rij",
            "Artikel",
            "Naam",
            "Maat (mm)",
            "Per pallet",
            "TiHi",
            "Hoogte",
            "Lucht",
            "Pallets/cont.",
            "Voorstel",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect(),
        rows: table_rows,
    });
    if !errors.is_empty() {
        r.push(Block::Heading("Niet ingelezen".into()));
        r.push(Block::Notes(
            errors
                .iter()
                .map(|e| {
                    format!(
                        "Rij {}: {}",
                        e.get("row").map(|v| v.to_string()).unwrap_or_default(),
                        e.get("error").and_then(Value::as_str).unwrap_or("")
                    )
                })
                .collect(),
        ));
    }
    for x in rows.iter().take(60) {
        if let Some(b) = x.response.pallets.first() {
            let v = Visual::pallet(b, &x.request.product.name);
            r.push(Block::Plate {
                caption: format!(
                    "{}: {} per pallet, {}",
                    x.request.product.name, b.count, b.ti_hi
                ),
                svg: v.plate_svg(),
            });
        }
    }
    r.to_html()
}

// ------------------------------------------------------------------------------------------
// Pure mapping entry points (used by tests and by callers that already have a response)
// ------------------------------------------------------------------------------------------

/// Map a legacy request to the new request format (no solving, no files).
pub fn to_solve_request(req: &Value, book: &CustomerBook) -> Result<SolveRequest, String> {
    let lr: LegacyRequest = serde_json::from_value(req.clone()).map_err(|e| e.to_string())?;
    let mode = lr
        .mode
        .clone()
        .unwrap_or_else(|| "pallet".into())
        .to_ascii_lowercase();
    let lp = lr.product.clone().ok_or("product ontbreekt")?;
    let mut eff = effective(&lr, Some(&lp), book);
    if mode == "container" && eff.container.is_none() {
        eff.container = Some(json!("40HC"));
    }
    let mut r = base_request(&lr, &eff);
    r.product = product_spec(&lp, "product").map_err(|e| e.0)?;
    r.quantity = lp.quantity.filter(|q| *q > 0.0).map(|q| q.round() as u64);
    r.suggest = Some(if mode.starts_with("optimi") {
        suggest_options(&lr)
    } else {
        no_suggestions()
    });
    Ok(r)
}

/// Build the legacy response for an already solved request (no files written).
pub fn to_legacy_response(req: &Value, resp: &SolveResponse, book: &CustomerBook) -> Value {
    let lr: LegacyRequest = serde_json::from_value(req.clone()).unwrap_or_default();
    let mode = lr
        .mode
        .clone()
        .unwrap_or_else(|| "pallet".into())
        .to_ascii_lowercase();
    let Some(lp) = lr.product.clone() else {
        return err(&mode, "product ontbreekt", "");
    };
    let mut eff = effective(&lr, Some(&lp), book);
    if mode == "container" && eff.container.is_none() {
        eff.container = Some(json!("40HC"));
    }
    let Ok(sreq) = to_solve_request(req, book) else {
        return err(&mode, "ongeldig verzoek", "");
    };
    if !resp.ok || resp.pallets.is_empty() {
        return engine_error(&mode, resp);
    }
    let ctx = LegacyContext {
        write_files: false,
        ..LegacyContext::new(book.clone())
    };
    let t0 = Instant::now();
    match mode.as_str() {
        "container" => container_mode(&lr, &eff, &sreq, resp, &ctx, t0),
        "optimize" | "optimise" => optimize_mode(&lr, &eff, &sreq, resp, &ctx, t0),
        _ => pallet_mode(&lr, &eff, &sreq, resp, &ctx, t0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sample;

    fn fixture(name: &str) -> Value {
        let p = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../docs/compat")
            .join(name);
        serde_json::from_str(&std::fs::read_to_string(p).unwrap()).unwrap()
    }

    fn keys(v: &Value) -> Vec<String> {
        v.as_object()
            .map(|m| m.keys().cloned().collect())
            .unwrap_or_default()
    }

    fn assert_superset(ours: &Value, theirs: &Value, path: &str) {
        for k in keys(theirs) {
            assert!(ours.get(&k).is_some(), "missing key {path}.{k}");
            let (a, b) = (&ours[&k], &theirs[&k]);
            if b.is_object() && a.is_object() {
                assert_superset(a, b, &format!("{path}.{k}"));
            }
            if let (Some(aa), Some(bb)) = (a.as_array(), b.as_array()) {
                if let (Some(a0), Some(b0)) = (aa.first(), bb.first()) {
                    if b0.is_object() {
                        assert_superset(a0, b0, &format!("{path}.{k}[0]"));
                    }
                }
            }
        }
    }

    #[test]
    fn maps_pallet_request() {
        let req = fixture("sbcli_pallet_request.json");
        let book = sb_core::default_customer_book();
        let r = to_solve_request(&req, &book).unwrap();
        assert_eq!(r.product.dims, Dims::new(385.0, 285.0, 230.0));
        assert_eq!(r.product.weight, Some(6.4));
        assert_eq!(r.quantity, Some(1200));
        assert_eq!(r.constraints.max_height, Some(1800.0));
        assert_eq!(r.top, Some(3));
        assert!(matches!(r.pallet, Some(PalletInput::Preset(ref p)) if p == "EUR"));
        assert!(matches!(r.container, Some(ContainerInput::Preset(ref c)) if c == "40HC"));
        assert_eq!(r.priority.weight("count"), 1.0);
        assert!(!r.suggest.unwrap().enabled);
    }

    #[test]
    fn maps_optimize_request() {
        let req = fixture("sbcli_optimize_request.json");
        let r = to_solve_request(&req, &sb_core::default_customer_book()).unwrap();
        let s = r.suggest.unwrap();
        assert!(s.enabled);
        assert_eq!(s.tolerance, [6.0, 6.0, 6.0]);
        assert_eq!(s.step, 2.0);
        assert_eq!(s.max_suggestions, 4);
        assert_eq!(s.min_volume_ratio, None);
    }

    #[test]
    fn pallet_response_has_plugin_shape() {
        let req = fixture("sbcli_pallet_request.json");
        let resp = sample::sample_response();
        let out = to_legacy_response(&req, &resp, &sb_core::default_customer_book());
        assert_eq!(out["ok"], json!(true), "{out}");
        assert_superset(&out, &fixture("sbcli_pallet_response.json"), "");
        assert_eq!(out["options"][0]["tiHi"], json!("7 x 5 + 9 x 1"));
        assert_eq!(out["options"][0]["perLayer"], json!(9));
        assert_eq!(
            out["options"][0]["layerPatterns"],
            json!("TwoBlock|ZP|t / Block|YP|f")
        );
        assert_eq!(out["container"]["palletsPerContainer"], json!(25));
        assert_eq!(
            out["container"]["loadedPalletDims"],
            json!("1200 x 800 x 1579 mm")
        );
        assert_eq!(out["requirements"]["priority"], json!("count"));
        assert_eq!(out["product"]["orientations"], json!([true, true, true]));
        // first keys keep the plugin order
        assert_eq!(&keys(&out)[..4], &["ok", "mode", "product", "requirements"]);
    }

    #[test]
    fn optimize_response_has_plugin_shape() {
        let req = fixture("sbcli_optimize_request.json");
        let resp = sample::sample_response();
        let out = to_legacy_response(&req, &resp, &sb_core::default_customer_book());
        assert_eq!(out["ok"], json!(true), "{out}");
        let expected = fixture("sbcli_optimize_response.json");
        assert_superset(&out, &expected, "");
        assert_eq!(out["current"]["rank"], json!(0));
        assert_eq!(out["suggestions"][0]["dW"], json!(-5.0));
    }

    #[test]
    fn container_response_shape() {
        let mut req = fixture("sbcli_pallet_request.json");
        req["mode"] = json!("container");
        let out = to_legacy_response(
            &req,
            &sample::sample_response(),
            &sb_core::default_customer_book(),
        );
        for k in ["viaPallets", "looseCases", "primary", "visuals"] {
            assert!(out.get(k).is_some(), "missing {k}: {out}");
        }
        assert_eq!(out["viaPallets"]["perPallet"], json!(44));
        assert_eq!(out["looseCases"]["casesPerContainer"], json!(2728));
    }

    fn optimize(tolerance: f64, step: f64) -> Value {
        let ctx = LegacyContext {
            write_files: false,
            ..LegacyContext::new(sb_core::default_customer_book())
        };
        run_legacy(
            &json!({
                "mode": "optimize",
                "product": { "length": 427, "width": 300, "height": 230, "weight": 6 },
                "optimize": { "tolerance": [tolerance, tolerance, tolerance], "step": step }
            }),
            &ctx,
        )
    }

    #[test]
    fn fine_grid_still_finds_the_gains() {
        // the engine computes at most 900 grid points: a 1 mm grid of +-15 mm used to search
        // only changes of about 8 mm and report "no suggestions" for 29,791 variants
        let smart = optimize(15.0, 0.0);
        assert_eq!(smart["ok"], json!(true), "{smart}");
        let current = smart["current"]["count"].as_u64().unwrap();
        let first_smart = &smart["suggestions"][0];
        assert!(first_smart["count"].as_u64().unwrap() > current, "{smart}");

        for step in [1.0, 2.0] {
            let out = optimize(15.0, step);
            assert_eq!(out["ok"], json!(true), "{out}");
            assert_eq!(out["current"]["count"].as_u64().unwrap(), current);
            let sugs = out["suggestions"].as_array().unwrap();
            assert!(!sugs.is_empty(), "step {step}: {out}");
            let mut last = current;
            for s in sugs {
                let count = s["count"].as_u64().unwrap();
                assert!(count > current, "{s}");
                for k in ["dL", "dW", "dH"] {
                    let d = s[k].as_f64().unwrap();
                    assert!(d.abs() <= 15.0 + 1e-9, "{s}");
                    assert!(
                        (d / step - (d / step).round()).abs() < 1e-9,
                        "{k} on the grid: {s}"
                    );
                }
                assert!(!s["text"].as_str().unwrap().is_empty());
                last = last.max(count);
            }
            // the grid search reaches the same best result as the breakpoint search
            let best_smart = smart["suggestions"]
                .as_array()
                .unwrap()
                .iter()
                .map(|s| s["count"].as_u64().unwrap())
                .max()
                .unwrap();
            if step == 1.0 {
                assert_eq!(last, best_smart, "{out}");
            }
            assert_eq!(out["search"]["method"], json!("breakpoints"));
            assert_eq!(out["search"]["step"], json!(step));
        }
        assert_eq!(
            optimize(15.0, 1.0)["search"]["variantsEvaluated"],
            json!(29_790)
        );
        // a grid the engine can cover is still searched point by point (plugin: 342 variants)
        let small = optimize(6.0, 2.0);
        assert_eq!(small["search"]["method"], json!("grid"));
        assert_eq!(small["search"]["variantsEvaluated"], json!(342));
    }

    #[test]
    fn grid_snapping() {
        let so = SuggestOptions {
            tolerance: [15.0, 15.0, 0.0],
            step: 5.0,
            ..Default::default()
        };
        assert_eq!(grid_variants(&so), 7 * 7 - 1);
        assert!(!grid_fits_engine(&SuggestOptions {
            tolerance: [15.0, 0.0, 0.0],
            step: 1.0,
            direction: "shrink".into(),
            ..Default::default()
        }));
        // a real suggestion as template (its other fields do not matter here)
        let req: SolveRequest = serde_json::from_value(json!({
            "product": { "length": 427, "width": 300, "height": 230, "weight": 6 },
            "suggest": { "tolerance": [15, 15, 15] }
        }))
        .unwrap();
        let template = sb_core::solve(&req, &sb_core::default_customer_book())
            .suggestions
            .into_iter()
            .next()
            .expect("a suggestion");
        let sug = |to: [f64; 3]| Suggestion {
            from: Dims::new(427.0, 300.0, 230.0),
            to: Dims::from_array(to),
            ..template.clone()
        };
        let mut v = vec![
            sug([414.0, 300.0, 230.0]), // -13 -> -15
            sug([415.0, 300.0, 230.0]), // -12 -> -15 (duplicate)
            sug([427.0, 297.0, 233.0]), // -3, +3 -> -5, 0
            sug([410.0, 300.0, 230.0]), // -17 -> -20: outside the tolerance
        ];
        snap_to_grid(&mut v, &so);
        let to: Vec<[f64; 3]> = v.iter().map(|s| s.to.as_array()).collect();
        assert_eq!(to, vec![[427.0, 295.0, 230.0], [412.0, 300.0, 230.0]]);
        assert_eq!(v[1].change_mm, 15.0);
        assert!(v[0].text.is_empty());
    }

    #[test]
    fn errors_and_profiles() {
        let ctx = LegacyContext {
            write_files: false,
            ..LegacyContext::new(sb_core::default_customer_book())
        };
        let out = run_legacy(
            &json!({"mode": "pallet", "product": {"length": 300, "width": 200}}),
            &ctx,
        );
        assert_eq!(out["ok"], json!(false));
        assert!(out["error"].as_str().unwrap().contains("height"));
        assert!(out["hint"].is_string());
        let out = run_legacy(&json!({"mode": "nope"}), &ctx);
        assert_eq!(out["ok"], json!(false));
        let out = run_legacy(&json!({"mode": "profiles"}), &ctx);
        assert_eq!(out["ok"], json!(true));
        assert!(out["klanten"].is_object());
    }

    #[test]
    fn customer_profile_merges() {
        let mut book = CustomerBook::default();
        book.klanten.insert(
            "Action".into(),
            CustomerProfile {
                pallet: Some("EUR2".into()),
                max_height: Some(1600.0),
                notes: vec!["let op".into()],
                ..Default::default()
            },
        );
        let req = json!({"mode": "pallet", "customer": "action", "product": {"length": 300, "width": 200, "height": 100}});
        let r = to_solve_request(&req, &book).unwrap();
        assert_eq!(r.constraints.max_height, Some(1600.0));
        assert!(matches!(r.pallet, Some(PalletInput::Preset(ref p)) if p == "EUR2"));
        let req = json!({"mode": "pallet", "customer": "action", "maxHeight": 2000, "product": {"length": 300, "width": 200, "height": 100}});
        assert_eq!(
            to_solve_request(&req, &book)
                .unwrap()
                .constraints
                .max_height,
            Some(2000.0)
        );
    }

    #[test]
    fn writes_output_folder() {
        let dir = std::env::temp_dir().join(format!("sbrs-legacy-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut out = common_head(
            "pallet",
            &effective(&LegacyRequest::default(), None, &CustomerBook::default()),
            &sample::sample_request(),
            &sample::sample_response(),
        );
        std::fs::create_dir_all(&dir).unwrap();
        let resp = sample::sample_response();
        let mut jobs = Jobs::default();
        let v = Visual::pallet(&resp.pallets[0], "Optie 1");
        let (plate, iso, _) = jobs.visual(&dir, "optie1", &v, true);
        assert!(jobs.run().is_empty());
        assert!(plate.is_file() && iso.is_file());
        let ctx = LegacyContext::new(CustomerBook::default());
        finish(
            &mut out,
            Some(&dir),
            Some("<html></html>".into()),
            &ctx,
            true,
        );
        assert!(dir.join("resultaat.json").is_file());
        assert!(dir.join("rapport.html").is_file());
        assert!(out["pdfNote"].is_string());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
