//! Excel / CSV article lists -> [`SolveRequest`]s.
//!
//! Header recognition follows the old StackBuilder plugin: artikelnummer/sku/code,
//! naam/omschrijving/name, lengte/length/L, breedte/width/B, hoogte/height/H,
//! gewicht/weight/kg, aantal/qty, klant/customer, "deze kant boven"/upright. Extra
//! recognised columns: pallet, container, max hoogte, max gewicht, kleur, orientatie.
//! Every other column is carried into `ProductSpec.extra` under its original header.
//!
//! Units: `auto` (a header with "cm" -> cm; all dimensions < 100 -> cm; else mm), or `mm`/`cm`/`m`.
//! A unit in a header (`Lengte (cm)`, `Gewicht (g)`) always wins for that column.

use crate::num::{parse_bool, parse_number};
use sb_core::{ContainerInput, Dims, Orientations, PalletInput, ProductSpec, SolveRequest};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::Cursor;
use std::path::Path;

/// Length unit of the dimension columns.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Units {
    #[default]
    Auto,
    Mm,
    Cm,
    M,
}

impl Units {
    /// `"auto"`, `"mm"`, `"cm"`, `"m"` (case-insensitive); anything else is `Auto`.
    pub fn parse(s: &str) -> Units {
        match s.trim().to_ascii_lowercase().as_str() {
            "mm" | "millimeter" | "millimetre" => Units::Mm,
            "cm" | "centimeter" | "centimetre" => Units::Cm,
            "m" | "meter" | "metre" | "mtr" => Units::M,
            _ => Units::Auto,
        }
    }
    /// Factor to millimetres (Auto counts as mm).
    pub fn factor(self) -> f64 {
        match self {
            Units::Auto | Units::Mm => 1.0,
            Units::Cm => 10.0,
            Units::M => 1000.0,
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Units::Auto => "auto",
            Units::Mm => "mm",
            Units::Cm => "cm",
            Units::M => "m",
        }
    }
}

/// How to read the list.
#[derive(Debug, Clone, Default)]
pub struct ImportOptions {
    /// Sheet name (case-insensitive) or 1-based index. Default: the first sheet with a recognisable header.
    pub sheet: Option<String>,
    pub units: Units,
    /// Custom column mapping: field -> header text, e.g. `{"length": "L doos"}`.
    /// Fields: sku, name, length, width, height, weight, quantity, customer, upright,
    /// orientations, pallet, container, maxHeight, maxWeight, color (Dutch names work too).
    pub columns: BTreeMap<String, String>,
    /// Base request every row starts from (pallet, container, customer, constraints, margins, ...).
    pub template: SolveRequest,
}

/// A row that could not be turned into a request.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RowError {
    /// 1-based spreadsheet row.
    pub row: usize,
    pub message: String,
}

/// Result of an import.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportResult {
    pub requests: Vec<SolveRequest>,
    /// 1-based spreadsheet row of each request.
    pub rows: Vec<usize>,
    pub errors: Vec<RowError>,
    pub warnings: Vec<String>,
    pub sheet: Option<String>,
    /// Unit used for the dimension columns without a unit in the header.
    pub units: Units,
    /// 1-based row number of the header.
    pub header_row: usize,
    /// field -> header text as found in the file.
    pub columns: BTreeMap<String, String>,
    /// Headers carried into `product.extra`.
    pub extra_columns: Vec<String>,
}

/// A spreadsheet cell.
#[derive(Debug, Clone, PartialEq)]
pub enum Cell {
    Empty,
    Number(f64),
    Text(String),
    Bool(bool),
}

impl Cell {
    pub fn is_empty(&self) -> bool {
        match self {
            Cell::Empty => true,
            Cell::Text(t) => t.trim().is_empty(),
            _ => false,
        }
    }
    pub fn text(&self) -> String {
        match self {
            Cell::Empty => String::new(),
            Cell::Number(n) => {
                if n.fract() == 0.0 && n.abs() < 1e15 {
                    format!("{}", *n as i64)
                } else {
                    format!("{n}")
                }
            }
            Cell::Text(t) => t.trim().to_string(),
            Cell::Bool(b) => b.to_string(),
        }
    }
    pub fn number(&self) -> Option<f64> {
        match self {
            Cell::Number(n) if n.is_finite() => Some(*n),
            Cell::Text(t) => parse_number(t),
            Cell::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
            _ => None,
        }
    }
    pub fn boolean(&self) -> Option<bool> {
        match self {
            Cell::Bool(b) => Some(*b),
            Cell::Number(n) => Some(*n != 0.0),
            Cell::Text(t) => parse_bool(t),
            Cell::Empty => None,
        }
    }
    fn to_json(&self) -> serde_json::Value {
        match self {
            Cell::Empty => serde_json::Value::Null,
            Cell::Number(n) => serde_json::Number::from_f64(*n)
                .map(serde_json::Value::Number)
                .unwrap_or(serde_json::Value::Null),
            Cell::Bool(b) => serde_json::Value::Bool(*b),
            Cell::Text(t) => serde_json::Value::String(t.trim().to_string()),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Field {
    Sku,
    Name,
    Length,
    Width,
    Height,
    Weight,
    Quantity,
    Customer,
    Upright,
    Orientations,
    Pallet,
    Container,
    MaxHeight,
    MaxWeight,
    Color,
    Depth,
}

impl Field {
    fn key(self) -> &'static str {
        match self {
            Field::Sku => "sku",
            Field::Name => "name",
            Field::Length => "length",
            Field::Width => "width",
            Field::Height => "height",
            Field::Weight => "weight",
            Field::Quantity => "quantity",
            Field::Customer => "customer",
            Field::Upright => "upright",
            Field::Orientations => "orientations",
            Field::Pallet => "pallet",
            Field::Container => "container",
            Field::MaxHeight => "maxHeight",
            Field::MaxWeight => "maxWeight",
            Field::Color => "color",
            Field::Depth => "depth",
        }
    }
}

/// Columns that are recognised but deliberately kept as extra data.
const KEEP_AS_EXTRA: &[&str] = &[
    "ean",
    "gtin",
    "barcode",
    "upc",
    "hs code",
    "hscode",
    "taric",
    "per doos",
    "per omdoos",
    "per case",
    "per carton",
    "per inner",
    "inhoud",
    "pcs per",
    "units per",
    "stuks per",
    "prijs",
    "price",
];

/// Synonyms per field, checked in this order (specific before generic).
const SYNONYMS: &[(Field, &[&str])] = &[
    (
        Field::MaxHeight,
        &[
            "max hoogte",
            "maxhoogte",
            "max height",
            "maxheight",
            "maximale hoogte",
            "max pallethoogte",
        ],
    ),
    (
        Field::MaxWeight,
        &[
            "max gewicht",
            "maxgewicht",
            "max weight",
            "maxweight",
            "maximaal gewicht",
            "max palletgewicht",
        ],
    ),
    (
        Field::Upright,
        &[
            "deze kant boven",
            "this side up",
            "upright",
            "uprightonly",
            "upright only",
            "rechtop",
            "dkb",
            "kant boven",
            "thissideup",
        ],
    ),
    (
        Field::Orientations,
        &[
            "orientations",
            "orientatie",
            "oriëntatie",
            "orientation",
            "orientaties",
        ],
    ),
    (
        Field::Sku,
        &[
            "artikelnummer",
            "artikelnr",
            "artikel nr",
            "art nr",
            "artnr",
            "artikelcode",
            "artikel code",
            "sku",
            "code",
            "itemcode",
            "item code",
            "item number",
            "item no",
            "item nr",
            "article number",
            "article no",
            "articlenumber",
            "product code",
            "productcode",
            "productnummer",
            "product nr",
            "productnr",
            "referentie",
            "reference",
            "ref",
        ],
    ),
    (
        Field::Customer,
        &[
            "klant",
            "customer",
            "client",
            "afnemer",
            "klantnaam",
            "debiteur",
        ],
    ),
    (
        Field::Pallet,
        &["pallet", "pallettype", "pallet type", "palletsoort"],
    ),
    (
        Field::Container,
        &["container", "containertype", "container type"],
    ),
    (Field::Color, &["kleur", "color", "colour"]),
    (
        Field::Name,
        &[
            "naam",
            "name",
            "omschrijving",
            "description",
            "artikelomschrijving",
            "artikel omschrijving",
            "productnaam",
            "product naam",
            "product name",
            "product",
            "titel",
            "title",
            "artikel",
            "article",
            "benaming",
            "desc",
        ],
    ),
    (Field::Length, &["lengte", "length", "l", "len", "lang"]),
    (Field::Width, &["breedte", "width", "b", "w", "breed"]),
    (Field::Height, &["hoogte", "height", "h", "hoog"]),
    (Field::Depth, &["diepte", "depth", "d"]),
    (
        Field::Weight,
        &[
            "gewicht",
            "weight",
            "bruto gewicht",
            "brutogewicht",
            "gross weight",
            "massa",
            "mass",
            "kg",
            "gew",
            "kilo",
        ],
    ),
    (
        Field::Quantity,
        &[
            "aantal",
            "qty",
            "quantity",
            "stuks",
            "aantal stuks",
            "pcs",
            "pieces",
            "order qty",
            "orderaantal",
            "hoeveelheid",
            "amount",
        ],
    ),
];

#[derive(Debug, Clone, Copy, PartialEq)]
enum HeaderUnit {
    Len(f64),
    Grams,
    Kilograms,
}

/// Normalise a header: lowercase, punctuation to spaces, collapse spaces; split off a unit.
fn normalise_header(h: &str) -> (String, Option<HeaderUnit>) {
    let lower = h.trim().to_lowercase();
    let mut unit = None;
    let mut base = String::with_capacity(lower.len());
    let mut depth = 0i32;
    let mut inside = String::new();
    for c in lower.chars() {
        match c {
            '(' | '[' => {
                depth += 1;
                inside.clear();
            }
            ')' | ']' => {
                depth = (depth - 1).max(0);
                if let Some(u) = unit_token(inside.trim()) {
                    unit = Some(u);
                }
                base.push(' ');
            }
            _ if depth > 0 => inside.push(c),
            _ => base.push(c),
        }
    }
    let cleaned: String = base
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == ' ' {
                c
            } else {
                ' '
            }
        })
        .collect();
    let mut words: Vec<&str> = cleaned.split_whitespace().collect();
    // Trailing unit word: "lengte cm", "gewicht in kg"
    if words.len() >= 2 {
        if let Some(u) = unit_token(words[words.len() - 1]) {
            unit = unit.or(Some(u));
            words.pop();
            if words.last() == Some(&"in") {
                words.pop();
            }
        }
    } else if words.len() == 1 {
        if let Some(u @ (HeaderUnit::Kilograms | HeaderUnit::Grams)) = unit_token(words[0]) {
            return (String::new(), Some(u));
        }
    }
    (words.join(" "), unit)
}

fn unit_token(t: &str) -> Option<HeaderUnit> {
    match t {
        "mm" | "millimeter" | "millimetre" => Some(HeaderUnit::Len(1.0)),
        "cm" | "centimeter" | "centimetre" => Some(HeaderUnit::Len(10.0)),
        "m" | "meter" | "metre" | "mtr" => Some(HeaderUnit::Len(1000.0)),
        "g" | "gr" | "gram" | "grams" => Some(HeaderUnit::Grams),
        "kg" | "kilo" | "kilogram" | "kgs" => Some(HeaderUnit::Kilograms),
        _ => None,
    }
}

fn syn_matches(base: &str, syn: &str) -> bool {
    if syn.chars().count() <= 2 {
        return base == syn;
    }
    base == syn
        || base.starts_with(&format!("{syn} "))
        || base.ends_with(&format!(" {syn}"))
        || base.contains(&format!(" {syn} "))
        || (syn.chars().count() >= 5 && base.starts_with(syn) && !base.contains(' '))
}

/// Which field a header means (None = extra column).
fn classify(header: &str) -> (Option<Field>, Option<HeaderUnit>) {
    let (base, unit) = normalise_header(header);
    if base.is_empty() {
        // "kg" alone
        return match unit {
            Some(HeaderUnit::Kilograms) | Some(HeaderUnit::Grams) => (Some(Field::Weight), unit),
            _ => (None, unit),
        };
    }
    if KEEP_AS_EXTRA
        .iter()
        .any(|k| syn_matches(&base, k) || base.contains(k))
    {
        return (None, unit);
    }
    for (field, syns) in SYNONYMS {
        // "Dozen/pallet" or "Pallets/container" are results, not a pallet or container choice.
        let exact_only = matches!(field, Field::Pallet | Field::Container);
        if syns.iter().any(|s| {
            if exact_only {
                base == *s
            } else {
                syn_matches(&base, s)
            }
        }) {
            return (Some(*field), unit);
        }
    }
    (None, unit)
}

/// Map a custom-mapping key (English, Dutch or camelCase) to a field.
fn field_from_key(k: &str) -> Option<Field> {
    match k.trim().to_ascii_lowercase().as_str() {
        "maxheight" => return Some(Field::MaxHeight),
        "maxweight" => return Some(Field::MaxWeight),
        "upright" | "uprightonly" => return Some(Field::Upright),
        _ => {}
    }
    classify(k).0
}

struct HeaderMap {
    row: usize,
    cols: BTreeMap<Field, (usize, Option<HeaderUnit>)>,
    extra: Vec<(usize, String)>,
    names: BTreeMap<String, String>,
}

fn map_header(cells: &[Cell], row: usize, custom: &BTreeMap<String, String>) -> HeaderMap {
    let mut cols: BTreeMap<Field, (usize, Option<HeaderUnit>)> = BTreeMap::new();
    let mut names = BTreeMap::new();
    let mut extra = Vec::new();
    let custom: Vec<(Field, String)> = custom
        .iter()
        .filter_map(|(k, v)| field_from_key(k).map(|f| (f, normalise_header(v).0)))
        .collect();
    for (ci, cell) in cells.iter().enumerate() {
        let h = cell.text();
        if h.is_empty() {
            continue;
        }
        let (base, hunit) = normalise_header(&h);
        let forced = custom
            .iter()
            .find(|(_, hv)| *hv == base && !base.is_empty())
            .map(|(f, _)| *f);
        let (field, unit) = match forced {
            Some(f) => (Some(f), hunit),
            None => classify(&h),
        };
        // A field with a custom mapping only takes its mapped column.
        let allowed = |f: Field| forced.is_some() || !custom.iter().any(|(cf, _)| *cf == f);
        match field {
            Some(f) if !cols.contains_key(&f) && allowed(f) => {
                cols.insert(f, (ci, unit));
                names.insert(f.key().to_string(), h.clone());
            }
            _ => extra.push((ci, h.clone())),
        }
    }
    // depth -> width when there is no width column
    if !cols.contains_key(&Field::Width) {
        if let Some(d) = cols.remove(&Field::Depth) {
            cols.insert(Field::Width, d);
            if let Some(n) = names.remove("depth") {
                names.insert("width".into(), n);
            }
        }
    } else if let Some((ci, _)) = cols.remove(&Field::Depth) {
        if let Some(n) = names.remove("depth") {
            extra.push((ci, n));
        }
    }
    extra.sort();
    HeaderMap {
        row,
        cols,
        extra,
        names,
    }
}

fn header_score(h: &HeaderMap) -> usize {
    let dims = [Field::Length, Field::Width, Field::Height]
        .iter()
        .filter(|f| h.cols.contains_key(f))
        .count();
    if dims < 2 {
        return 0;
    }
    dims * 10 + h.cols.len()
}

fn find_header(
    rows: &[(usize, Vec<Cell>)],
    custom: &BTreeMap<String, String>,
) -> Option<HeaderMap> {
    let mut best: Option<HeaderMap> = None;
    for (rn, cells) in rows.iter().take(40) {
        let h = map_header(cells, *rn, custom);
        let s = header_score(&h);
        if s >= 30 {
            return Some(h);
        }
        if s > 0 && best.as_ref().is_none_or(|b| header_score(b) < s) {
            best = Some(h);
        }
    }
    best
}

struct RawRow {
    row: usize,
    cells: Vec<Cell>,
    dims: [Option<f64>; 3],
}

const DIM_FIELDS: [Field; 3] = [Field::Length, Field::Width, Field::Height];

/// Turn a table (1-based row number + cells) into requests.
pub fn import_table(
    rows: &[(usize, Vec<Cell>)],
    opts: &ImportOptions,
) -> Result<ImportResult, String> {
    let header = find_header(rows, &opts.columns)
        .ok_or_else(|| "Geen kopregel gevonden met lengte/breedte/hoogte (gebruik 'columns' voor afwijkende koppen)".to_string())?;
    let mut res = ImportResult {
        header_row: header.row,
        columns: header.names.clone(),
        ..Default::default()
    };
    res.extra_columns = header.extra.iter().map(|(_, n)| n.clone()).collect();
    let col = |f: Field| header.cols.get(&f).copied();
    let cell_of = |cells: &[Cell], f: Field| {
        col(f)
            .and_then(|(ci, _)| cells.get(ci))
            .cloned()
            .unwrap_or(Cell::Empty)
    };

    // Collect raw rows first: units are decided over the whole list.
    let mut raws = Vec::new();
    for (rn, cells) in rows.iter().filter(|(rn, _)| *rn > header.row) {
        if cells.iter().all(Cell::is_empty) {
            continue;
        }
        let dims = [
            cell_of(cells, Field::Length).number(),
            cell_of(cells, Field::Width).number(),
            cell_of(cells, Field::Height).number(),
        ];
        if dims.iter().all(Option::is_none) {
            let label = format!(
                "{} {}",
                cell_of(cells, Field::Name).text(),
                cell_of(cells, Field::Sku).text()
            )
            .to_lowercase();
            if label.contains("totaal") || label.contains("total") || label.trim().is_empty() {
                continue; // totals / note rows
            }
        }
        raws.push(RawRow {
            row: *rn,
            cells: cells.clone(),
            dims,
        });
    }

    // Unit decision for dimension columns without a unit in the header.
    let has_len_unit = |f: Field| matches!(col(f), Some((_, Some(HeaderUnit::Len(_)))));
    let header_has_cm = DIM_FIELDS
        .iter()
        .any(|f| matches!(col(*f), Some((_, Some(HeaderUnit::Len(u)))) if u == 10.0));
    let unitless: Vec<f64> = raws
        .iter()
        .flat_map(|r| {
            DIM_FIELDS
                .iter()
                .enumerate()
                .filter(|(_, f)| !has_len_unit(**f))
                .filter_map(|(i, _)| r.dims[i])
                .collect::<Vec<_>>()
        })
        .collect();
    let auto_unit = if opts.units != Units::Auto {
        opts.units
    } else if header_has_cm {
        Units::Cm
    } else if !unitless.is_empty()
        && unitless.iter().all(|v| *v <= 3.0)
        && unitless.iter().any(|v| v.fract() != 0.0)
    {
        Units::M
    } else if !unitless.is_empty() && unitless.iter().all(|v| *v < 100.0) {
        Units::Cm
    } else {
        Units::Mm
    };
    res.units = auto_unit;
    if opts.units == Units::Auto && auto_unit != Units::Mm {
        res.warnings.push(format!(
            "Maten gelezen als {} (automatisch herkend)",
            auto_unit.as_str()
        ));
    }
    let dim_factor = |f: Field| match col(f) {
        Some((_, Some(HeaderUnit::Len(u)))) => u,
        _ => auto_unit.factor(),
    };
    let factors = [
        dim_factor(Field::Length),
        dim_factor(Field::Width),
        dim_factor(Field::Height),
    ];

    // Weight unit
    let mut weight_factor = match col(Field::Weight) {
        Some((_, Some(HeaderUnit::Grams))) => 0.001,
        _ => 1.0,
    };
    if let Some((ci, None)) = col(Field::Weight) {
        let ws: Vec<f64> = raws
            .iter()
            .filter_map(|r| r.cells.get(ci).and_then(Cell::number))
            .collect();
        if !ws.is_empty() && ws.iter().all(|w| *w >= 100.0) {
            weight_factor = 0.001;
            res.warnings
                .push("Gewichten gelezen als gram (alle waarden >= 100)".into());
        }
    }

    for r in raws {
        let get = |f: Field| cell_of(&r.cells, f);
        let labels = ["lengte", "breedte", "hoogte"];
        let mut dims = [0.0; 3];
        let mut err = None;
        for i in 0..3 {
            match r.dims[i] {
                Some(v) if v > 0.0 && v.is_finite() => dims[i] = v * factors[i],
                Some(v) => err = Some(format!("{} is {v} (moet groter dan 0 zijn)", labels[i])),
                None => {
                    let raw = get(DIM_FIELDS[i]).text();
                    err = Some(if raw.is_empty() {
                        format!("{} ontbreekt", labels[i])
                    } else {
                        format!("{} '{raw}' is geen getal", labels[i])
                    });
                }
            }
            if err.is_some() {
                break;
            }
        }
        if let Some(e) = err {
            res.errors.push(RowError {
                row: r.row,
                message: e,
            });
            continue;
        }
        let mut req = opts.template.clone();
        let sku = Some(get(Field::Sku).text()).filter(|s| !s.is_empty());
        let mut name = get(Field::Name).text();
        if name.is_empty() {
            name = sku.clone().unwrap_or_else(|| format!("Rij {}", r.row));
        }
        let mut product = ProductSpec {
            name,
            sku,
            dims: Dims::new(dims[0], dims[1], dims[2]),
            weight: get(Field::Weight)
                .number()
                .filter(|w| *w > 0.0)
                .map(|w| w * weight_factor),
            orientations: opts.template.product.orientations,
            shape: opts.template.product.shape,
            color: opts.template.product.color.clone(),
            extra: opts.template.product.extra.clone(),
        };
        if let Some(q) = get(Field::Quantity).number().filter(|q| *q > 0.0) {
            req.quantity = Some(q.round() as u64);
        }
        let customer = get(Field::Customer).text();
        if !customer.is_empty() {
            req.customer = Some(customer);
        }
        if get(Field::Upright).boolean() == Some(true) {
            product.orientations = Orientations::UPRIGHT;
            req.constraints.upright_only = Some(true);
        }
        let o = get(Field::Orientations).text();
        if !o.is_empty() {
            match serde_json::from_value::<Orientations>(serde_json::Value::String(o.clone())) {
                Ok(v) => product.orientations = v,
                Err(_) => res.warnings.push(format!(
                    "Rij {}: orientatie '{o}' onbekend, genegeerd",
                    r.row
                )),
            }
        }
        let p = get(Field::Pallet).text();
        if !p.is_empty() {
            req.pallet = Some(PalletInput::Preset(p));
        }
        let c = get(Field::Container).text();
        if !c.is_empty() {
            req.container = Some(ContainerInput::Preset(c));
        }
        if let Some(mh) = get(Field::MaxHeight).number().filter(|v| *v > 0.0) {
            let mh = match col(Field::MaxHeight) {
                Some((_, Some(HeaderUnit::Len(u)))) => mh * u,
                _ if mh < 10.0 => mh * 1000.0,
                _ if mh < 300.0 => mh * 10.0,
                _ => mh,
            };
            req.constraints.max_height = Some(mh);
        }
        if let Some(mw) = get(Field::MaxWeight).number().filter(|v| *v > 0.0) {
            req.constraints.max_weight = Some(mw);
        }
        let color = get(Field::Color).text();
        if color.starts_with('#') {
            product.color = Some(color);
        } else if !color.is_empty() {
            product.extra.insert(
                header
                    .names
                    .get("color")
                    .cloned()
                    .unwrap_or_else(|| "kleur".into()),
                color.into(),
            );
        }
        for (ci, h) in &header.extra {
            if let Some(cell) = r.cells.get(*ci) {
                if !cell.is_empty() {
                    product.extra.insert(h.clone(), cell.to_json());
                }
            }
        }
        req.product = product;
        res.requests.push(req);
        res.rows.push(r.row);
    }
    Ok(res)
}

/// Import a file from disk (.xlsx, .xlsm, .xlsb, .xls, .ods, .csv, .txt, .tsv).
pub fn import_path(path: &Path, opts: &ImportOptions) -> anyhow::Result<ImportResult> {
    let bytes = std::fs::read(path).map_err(|e| anyhow::anyhow!("{}: {e}", path.display()))?;
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("bestand");
    import_bytes(&bytes, name, opts)
}

/// Import from memory. Spreadsheets are recognised by their content (zip / OLE2), everything else is CSV.
pub fn import_bytes(
    bytes: &[u8],
    filename: &str,
    opts: &ImportOptions,
) -> anyhow::Result<ImportResult> {
    let _ = filename;
    if looks_like_spreadsheet(bytes) {
        return read_spreadsheet(bytes, opts);
    }
    let rows = read_csv(bytes)?;
    let mut r = import_table(&rows, opts).map_err(anyhow::Error::msg)?;
    r.sheet = None;
    Ok(r)
}

fn looks_like_spreadsheet(bytes: &[u8]) -> bool {
    // zip (xlsx/xlsm/xlsb/ods) or OLE2 compound file (xls)
    bytes.starts_with(b"PK\x03\x04") || bytes.starts_with(&[0xD0, 0xCF, 0x11, 0xE0])
}

fn data_to_cell(d: &calamine::Data) -> Cell {
    use calamine::Data;
    match d {
        Data::Int(i) => Cell::Number(*i as f64),
        Data::Float(f) => Cell::Number(*f),
        Data::String(s) => {
            if s.trim().is_empty() {
                Cell::Empty
            } else {
                Cell::Text(s.clone())
            }
        }
        Data::Bool(b) => Cell::Bool(*b),
        Data::DateTime(dt) => Cell::Number(dt.as_f64()),
        Data::DateTimeIso(s) | Data::DurationIso(s) => Cell::Text(s.clone()),
        Data::Error(_) | Data::Empty => Cell::Empty,
    }
}

fn data_ref_to_cell(d: &calamine::DataRef) -> Cell {
    data_to_cell(&calamine::Data::from(d.clone()))
}

/// Columns of a sheet the import looks at; cells further right are ignored (with a warning).
pub const MAX_SHEET_COLS: usize = 200;
/// Most cell slots (rows x used width) kept from one sheet, about 128 MB.
pub const MAX_SHEET_SLOTS: usize = 4_000_000;
/// Most cells read from one sheet, counting empty and ignored ones (bounds the CPU time).
const MAX_SHEET_SCANNED: usize = 20_000_000;
/// Most rows with content in one sheet or CSV file. Every row becomes a full request, so a small
/// compressed file must not turn into millions of them (the API takes 10,000 per batch anyway).
pub const MAX_IMPORT_ROWS: usize = 100_000;
/// Largest unpacked `content.xml` of an .ods file.
const MAX_ODS_XML: u64 = 256 * 1024 * 1024;

fn too_big() -> anyhow::Error {
    anyhow::anyhow!(
        "Het werkblad is te groot om in te lezen (meer dan {} cellen); verwijder lege of verre cellen of splits de lijst",
        MAX_SHEET_SLOTS
    )
}

fn too_many_rows() -> anyhow::Error {
    anyhow::anyhow!(
        "De lijst is te groot om in te lezen (meer dan {MAX_IMPORT_ROWS} regels); splits de lijst"
    )
}

/// The cells of one sheet, kept sparse: a sheet that declares a huge range with only a few
/// cells (A1 and CU1000000) must not become a dense multi-gigabyte grid.
#[derive(Default)]
struct SheetGrid {
    rows: BTreeMap<usize, Vec<Cell>>,
    slots: usize,
    scanned: usize,
    wide: bool,
}

impl SheetGrid {
    /// `row` and `col` are 0-based.
    fn put(&mut self, row: usize, col: usize, cell: Cell) -> anyhow::Result<()> {
        self.scanned += 1;
        if self.scanned > MAX_SHEET_SCANNED {
            return Err(too_big());
        }
        if cell.is_empty() {
            return Ok(());
        }
        if col >= MAX_SHEET_COLS {
            self.wide = true;
            return Ok(());
        }
        if !self.rows.contains_key(&row) && self.rows.len() >= MAX_IMPORT_ROWS {
            return Err(too_many_rows());
        }
        let cells = self.rows.entry(row).or_default();
        if cells.len() <= col {
            self.slots += col + 1 - cells.len();
            if self.slots > MAX_SHEET_SLOTS {
                return Err(too_big());
            }
            cells.resize(col + 1, Cell::Empty);
        }
        cells[col] = cell;
        Ok(())
    }

    /// 1-based row numbers, only rows with content.
    fn into_rows(self) -> Vec<(usize, Vec<Cell>)> {
        self.rows.into_iter().map(|(r, c)| (r + 1, c)).collect()
    }
}

type Book<'a> = calamine::Sheets<Cursor<&'a [u8]>>;

/// Scan an .ods `content.xml` (streaming, nothing is built) and refuse a workbook whose dense
/// ranges would be too large: calamine expands repeated rows and columns of every sheet into a
/// full grid as soon as it opens the file.
fn check_ods_size(bytes: &[u8]) -> anyhow::Result<()> {
    use quick_xml::events::Event;
    use std::io::{BufReader, Read};
    let fail = |e: &dyn std::fmt::Display| anyhow::anyhow!("Kan het bestand niet lezen: {e}");
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|e| fail(&e))?;
    let file = zip.by_name("content.xml").map_err(|e| fail(&e))?;
    let limited = file.take(MAX_ODS_XML + 1);
    let mut xml = quick_xml::Reader::from_reader(BufReader::new(limited));
    let mut buf = Vec::new();
    let repeat = |e: &quick_xml::events::BytesStart, name: &str| -> usize {
        e.try_get_attribute(name)
            .ok()
            .flatten()
            .and_then(|a| a.value.trim().parse::<usize>().ok())
            .unwrap_or(1)
            .max(1)
    };
    // cells of the sheets before this one; per sheet: current row, end of the last row with a
    // value, widest valued column
    let mut done = 0usize;
    let (mut row, mut rows_used, mut cols_used) = (0usize, 0usize, 0usize);
    let (mut row_repeat, mut col, mut row_has_value) = (1usize, 0usize, false);
    loop {
        let ev = match xml.read_event_into(&mut buf) {
            Ok(ev) => ev,
            Err(_) if xml.get_ref().get_ref().limit() == 0 => return Err(too_big()),
            Err(e) => return Err(fail(&e)),
        };
        match &ev {
            Event::Start(e) | Event::Empty(e) => match e.name().as_ref() {
                "table:table" => {
                    done = done.saturating_add(rows_used.saturating_mul(cols_used));
                    (row, rows_used, cols_used) = (0, 0, 0);
                }
                "table:table-row" => {
                    row_repeat = repeat(e, "table:number-rows-repeated");
                    col = 0;
                    row_has_value = false;
                    if matches!(ev, Event::Empty(_)) {
                        row = row.saturating_add(row_repeat);
                    }
                }
                "table:table-cell" | "table:covered-table-cell" => {
                    let n = repeat(e, "table:number-columns-repeated");
                    // a cell element with content or a value type counts as filled
                    let valued = matches!(ev, Event::Start(_))
                        || e.try_get_attribute("office:value-type")
                            .ok()
                            .flatten()
                            .is_some();
                    if valued {
                        row_has_value = true;
                        cols_used = cols_used.max(col.saturating_add(n));
                    }
                    col = col.saturating_add(n);
                }
                _ => {}
            },
            Event::End(e) if e.name().as_ref() == "table:table-row" => {
                row = row.saturating_add(row_repeat);
                if row_has_value {
                    rows_used = row;
                }
                let here = rows_used.saturating_mul(cols_used.min(16_384));
                if done.saturating_add(here) > MAX_SHEET_SLOTS {
                    return Err(too_big());
                }
            }
            Event::Eof => break,
            _ => {}
        }
        buf.clear();
    }
    if xml.get_ref().get_ref().limit() == 0 {
        return Err(too_big());
    }
    Ok(())
}

/// Open a workbook with memory limits. `.xls` files are read whole on opening, so they get a
/// cell limit; `.ods` files are checked before calamine expands them.
fn open_book(bytes: &[u8]) -> anyhow::Result<Book<'_>> {
    use calamine::{Ods, Reader, Sheets, Xls, XlsOptions, Xlsb, Xlsx};
    let cur = || Cursor::new(bytes);
    let fail = |e: &dyn std::fmt::Display| anyhow::anyhow!("Kan het Excel-bestand niet lezen: {e}");
    if bytes.starts_with(&[0xD0, 0xCF, 0x11, 0xE0]) {
        let mut o = XlsOptions::default();
        // all sheets plus their formula ranges
        o.max_cells = 2 * MAX_SHEET_SLOTS;
        return match Xls::new_with_options(cur(), o) {
            Ok(x) => Ok(Sheets::Xls(x)),
            Err(calamine::XlsError::CellLimitExceeded { .. }) => Err(too_big()),
            Err(e) => Err(fail(&e)),
        };
    }
    if let Ok(x) = Xlsx::new(cur()) {
        return Ok(Sheets::Xlsx(x));
    }
    if let Ok(x) = Xlsb::new(cur()) {
        return Ok(Sheets::Xlsb(x));
    }
    check_ods_size(bytes)?;
    Ods::new(cur()).map(Sheets::Ods).map_err(|e| fail(&e))
}

/// The non-empty cells of a sheet. xlsx and xlsb are streamed cell by cell; xls and ods ranges
/// are already bounded by [`open_book`].
fn sheet_grid(wb: &mut Book, sheet: &str) -> anyhow::Result<SheetGrid> {
    use calamine::{Reader, Sheets};
    let mut g = SheetGrid::default();
    match wb {
        Sheets::Xlsx(x) => {
            let mut r = x.worksheet_cells_reader(sheet)?;
            while let Some(c) = r.next_cell()? {
                let (row, col) = c.get_position();
                g.put(row as usize, col as usize, data_ref_to_cell(c.get_value()))?;
            }
        }
        Sheets::Xlsb(x) => {
            let mut r = x.worksheet_cells_reader(sheet)?;
            while let Some(c) = r.next_cell()? {
                let (row, col) = c.get_position();
                g.put(row as usize, col as usize, data_ref_to_cell(c.get_value()))?;
            }
        }
        other => {
            let range = other.worksheet_range(sheet)?;
            let (r0, c0) = range.start().unwrap_or((0, 0));
            for (r, c, d) in range.used_cells() {
                g.put(r0 as usize + r, c0 as usize + c, data_to_cell(d))?;
            }
        }
    }
    Ok(g)
}

fn read_spreadsheet(bytes: &[u8], opts: &ImportOptions) -> anyhow::Result<ImportResult> {
    use calamine::Reader;
    let mut wb = open_book(bytes)?;
    let names = wb.sheet_names();
    if names.is_empty() {
        anyhow::bail!("Het bestand bevat geen werkbladen");
    }
    let order: Vec<String> = match opts
        .sheet
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(s) => {
            let found = names
                .iter()
                .find(|n| n.eq_ignore_ascii_case(s))
                .cloned()
                .or_else(|| {
                    s.parse::<usize>()
                        .ok()
                        .and_then(|i| names.get(i.saturating_sub(1)).cloned())
                });
            match found {
                Some(n) => vec![n],
                None => anyhow::bail!(
                    "Werkblad '{s}' niet gevonden (beschikbaar: {})",
                    names.join(", ")
                ),
            }
        }
        None => names.clone(),
    };
    let mut first_err = None;
    for sheet in order {
        let grid = match sheet_grid(&mut wb, &sheet) {
            Ok(g) => g,
            Err(e) => {
                first_err.get_or_insert_with(|| format!("{sheet}: {e}"));
                continue;
            }
        };
        let wide = grid.wide;
        let rows = grid.into_rows();
        match import_table(&rows, opts) {
            Ok(mut r) => {
                if wide {
                    r.warnings.push(format!(
                        "Kolommen na kolom {MAX_SHEET_COLS} zijn genegeerd."
                    ));
                }
                r.sheet = Some(sheet);
                return Ok(r);
            }
            Err(e) => {
                first_err.get_or_insert_with(|| format!("{sheet}: {e}"));
            }
        }
    }
    anyhow::bail!(first_err.unwrap_or_else(|| "Geen bruikbaar werkblad gevonden".into()))
}

/// Decode text: UTF-8 (with or without BOM), UTF-16 with BOM, else Windows-1252.
pub fn decode_text(bytes: &[u8]) -> String {
    if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        return String::from_utf8_lossy(rest).into_owned();
    }
    if bytes.starts_with(&[0xFF, 0xFE]) || bytes.starts_with(&[0xFE, 0xFF]) {
        let le = bytes[0] == 0xFF;
        let units: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|c| {
                if le {
                    u16::from_le_bytes([c[0], c[1]])
                } else {
                    u16::from_be_bytes([c[0], c[1]])
                }
            })
            .collect();
        return String::from_utf16_lossy(&units);
    }
    match std::str::from_utf8(bytes) {
        Ok(s) => s.to_string(),
        Err(_) => bytes.iter().map(|b| cp1252(*b)).collect(),
    }
}

fn cp1252(b: u8) -> char {
    const HIGH: [char; 32] = [
        '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž',
        '\u{8f}', '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9d}',
        'ž', 'Ÿ',
    ];
    if (0x80..0xA0).contains(&b) {
        HIGH[(b - 0x80) as usize]
    } else {
        b as char
    }
}

/// Pick the delimiter from the first non-empty line: `;` (Dutch Excel), tab or `,`.
pub fn detect_delimiter(text: &str) -> u8 {
    let line = text.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
    let mut counts = [(b';', 0usize), (b'\t', 0), (b',', 0)];
    let mut in_q = false;
    for c in line.bytes() {
        if c == b'"' {
            in_q = !in_q;
        } else if !in_q {
            for (d, n) in counts.iter_mut() {
                if c == *d {
                    *n += 1;
                }
            }
        }
    }
    let max = counts.iter().map(|(_, n)| *n).max().unwrap_or(0);
    if max == 0 {
        return b';';
    }
    counts
        .iter()
        .find(|(_, n)| *n == max)
        .map(|(d, _)| *d)
        .unwrap_or(b';')
}

fn read_csv(bytes: &[u8]) -> anyhow::Result<Vec<(usize, Vec<Cell>)>> {
    let text = decode_text(bytes);
    let delim = detect_delimiter(&text);
    let mut rdr = csv::ReaderBuilder::new()
        .delimiter(delim)
        .has_headers(false)
        .flexible(true)
        .trim(csv::Trim::All)
        .from_reader(text.as_bytes());
    let mut rows = Vec::new();
    let mut filled = 0usize;
    for (i, rec) in rdr.records().enumerate() {
        let rec = rec.map_err(|e| anyhow::anyhow!("CSV-fout in rij {}: {e}", i + 1))?;
        let line = rec.position().map(|p| p.line() as usize).unwrap_or(i + 1);
        let cells: Vec<Cell> = rec
            .iter()
            .map(|f| {
                let t = f.trim();
                if t.is_empty() {
                    Cell::Empty
                } else {
                    Cell::Text(t.to_string())
                }
            })
            .collect();
        if cells.iter().all(Cell::is_empty) {
            continue;
        }
        filled += 1;
        if filled > MAX_IMPORT_ROWS {
            return Err(too_many_rows());
        }
        rows.push((line, cells));
    }
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(s: &str) -> Cell {
        Cell::Text(s.into())
    }
    fn n(v: f64) -> Cell {
        Cell::Number(v)
    }

    #[test]
    fn classifies_headers() {
        assert_eq!(classify("Artikelnummer").0, Some(Field::Sku));
        assert_eq!(classify("Omschrijving").0, Some(Field::Name));
        assert_eq!(classify("Artikel omschrijving").0, Some(Field::Name));
        assert_eq!(
            classify("Lengte (cm)"),
            (Some(Field::Length), Some(HeaderUnit::Len(10.0)))
        );
        assert_eq!(classify("L").0, Some(Field::Length));
        assert_eq!(classify("B").0, Some(Field::Width));
        assert_eq!(classify("H (mm)").0, Some(Field::Height));
        assert_eq!(classify("Gewicht kg").0, Some(Field::Weight));
        assert_eq!(classify("kg").0, Some(Field::Weight));
        assert_eq!(classify("Gewicht (g)").1, Some(HeaderUnit::Grams));
        assert_eq!(classify("Aantal").0, Some(Field::Quantity));
        assert_eq!(classify("Klant").0, Some(Field::Customer));
        assert_eq!(classify("Deze kant boven").0, Some(Field::Upright));
        assert_eq!(classify("Max hoogte").0, Some(Field::MaxHeight));
        assert_eq!(classify("EAN code").0, None);
        assert_eq!(classify("Aantal per doos").0, None);
        assert_eq!(classify("Leverancier").0, None);
    }

    #[test]
    fn imports_table_mm() {
        let rows = vec![
            (1, vec![t("Prijslijst 2027")]),
            (
                2,
                vec![
                    t("Artikelnummer"),
                    t("Omschrijving"),
                    t("Lengte"),
                    t("Breedte"),
                    t("Hoogte"),
                    t("Gewicht"),
                    t("Aantal"),
                    t("Klant"),
                    t("Deze kant boven"),
                    t("Leverancier"),
                ],
            ),
            (
                3,
                vec![
                    t("RT-1001"),
                    t("Knuffel"),
                    n(385.0),
                    n(285.0),
                    n(230.0),
                    t("6,4"),
                    n(1200.0),
                    t("Action"),
                    t("ja"),
                    t("Ruby"),
                ],
            ),
            (
                4,
                vec![
                    t("RT-1002"),
                    t("Puzzel"),
                    n(310.0),
                    n(230.0),
                    n(240.0),
                    n(7.1),
                    Cell::Empty,
                    Cell::Empty,
                    t("nee"),
                    Cell::Empty,
                ],
            ),
            (
                5,
                vec![t("RT-1003"), t("Kapot"), Cell::Empty, n(230.0), n(240.0)],
            ),
            (6, vec![Cell::Empty, t("Totaal")]),
        ];
        let r = import_table(&rows, &ImportOptions::default()).unwrap();
        assert_eq!(r.header_row, 2);
        assert_eq!(r.requests.len(), 2);
        assert_eq!(r.rows, vec![3, 4]);
        assert_eq!(r.errors.len(), 1);
        assert_eq!(r.errors[0].row, 5);
        assert_eq!(r.units, Units::Mm);
        let a = &r.requests[0];
        assert_eq!(a.product.sku.as_deref(), Some("RT-1001"));
        assert_eq!(a.product.name, "Knuffel");
        assert_eq!(a.product.dims, Dims::new(385.0, 285.0, 230.0));
        assert_eq!(a.product.weight, Some(6.4));
        assert_eq!(a.quantity, Some(1200));
        assert_eq!(a.customer.as_deref(), Some("Action"));
        assert_eq!(a.constraints.upright_only, Some(true));
        assert_eq!(a.product.orientations, Orientations::UPRIGHT);
        assert_eq!(
            a.product.extra.get("Leverancier"),
            Some(&serde_json::json!("Ruby"))
        );
        assert_eq!(r.requests[1].constraints.upright_only, None);
    }

    #[test]
    fn auto_units_cm() {
        let rows = vec![
            (1, vec![t("naam"), t("L"), t("B"), t("H"), t("kg")]),
            (2, vec![t("a"), t("38,5"), t("28,5"), t("23"), t("6,4")]),
        ];
        let r = import_table(&rows, &ImportOptions::default()).unwrap();
        assert_eq!(r.units, Units::Cm);
        assert_eq!(r.requests[0].product.dims, Dims::new(385.0, 285.0, 230.0));
        assert_eq!(r.requests[0].product.weight, Some(6.4));
        let rows = vec![
            (
                1,
                vec![
                    t("naam"),
                    t("Lengte (cm)"),
                    t("Breedte (cm)"),
                    t("Hoogte (cm)"),
                    t("Gewicht (g)"),
                ],
            ),
            (2, vec![t("a"), n(120.0), n(80.0), n(10.0), n(500.0)]),
        ];
        let r = import_table(&rows, &ImportOptions::default()).unwrap();
        assert_eq!(r.requests[0].product.dims, Dims::new(1200.0, 800.0, 100.0));
        assert_eq!(r.requests[0].product.weight, Some(0.5));
    }

    #[test]
    fn custom_columns() {
        let rows = vec![
            (
                1,
                vec![t("Code"), t("L doos"), t("B doos"), t("H doos"), t("Massa")],
            ),
            (2, vec![t("X1"), n(400.0), n(300.0), n(200.0), n(5.0)]),
        ];
        let mut opts = ImportOptions::default();
        opts.columns.insert("length".into(), "L doos".into());
        opts.columns.insert("width".into(), "B doos".into());
        opts.columns.insert("hoogte".into(), "H doos".into());
        let r = import_table(&rows, &opts).unwrap();
        assert_eq!(r.requests.len(), 1);
        assert_eq!(r.requests[0].product.dims, Dims::new(400.0, 300.0, 200.0));
        assert_eq!(r.requests[0].product.weight, Some(5.0));
        assert_eq!(r.requests[0].product.name, "X1");
    }

    #[test]
    fn csv_semicolon_and_comma() {
        let csv = "Artikelnummer;Naam;Lengte;Breedte;Hoogte;Gewicht\nA1;Doos één;385;285;230;6,4\n";
        let r = import_bytes(csv.as_bytes(), "lijst.csv", &ImportOptions::default()).unwrap();
        assert_eq!(r.requests.len(), 1);
        assert_eq!(r.requests[0].product.name, "Doos één");
        assert_eq!(r.requests[0].product.weight, Some(6.4));
        let csv =
            "sku,name,length,width,height,weight\nA1,Box,385,285,230,6.4\nA2,Box2,300,200,100,2\n";
        let r = import_bytes(csv.as_bytes(), "list.csv", &ImportOptions::default()).unwrap();
        assert_eq!(r.requests.len(), 2);
        assert_eq!(r.requests[1].product.dims, Dims::new(300.0, 200.0, 100.0));
        // Windows-1252
        let mut bytes = b"naam;lengte;breedte;hoogte\nCaf".to_vec();
        bytes.push(0xE9);
        bytes.extend_from_slice(b";300;200;100\n");
        let r = import_bytes(&bytes, "x.csv", &ImportOptions::default()).unwrap();
        assert_eq!(r.requests[0].product.name, "Café");
    }

    #[test]
    fn xlsx_roundtrip() {
        let mut wb = rust_xlsxwriter::Workbook::new();
        let ws = wb.add_worksheet();
        ws.set_name("Artikelen").unwrap();
        for (c, h) in [
            "Artikelnr",
            "Naam",
            "Lengte (mm)",
            "Breedte (mm)",
            "Hoogte (mm)",
            "Gewicht (kg)",
            "Kleur",
        ]
        .iter()
        .enumerate()
        {
            ws.write_string(0, c as u16, *h).unwrap();
        }
        ws.write_string(1, 0, "RT-1").unwrap();
        ws.write_string(1, 1, "Knuffel").unwrap();
        ws.write_number(1, 2, 385).unwrap();
        ws.write_number(1, 3, 285).unwrap();
        ws.write_number(1, 4, 230).unwrap();
        ws.write_number(1, 5, 6.4).unwrap();
        ws.write_string(1, 6, "#ff4d6d").unwrap();
        let bytes = wb.save_to_buffer().unwrap();
        let r = import_bytes(&bytes, "a.xlsx", &ImportOptions::default()).unwrap();
        assert_eq!(r.sheet.as_deref(), Some("Artikelen"));
        assert_eq!(r.requests.len(), 1);
        assert_eq!(r.requests[0].product.dims, Dims::new(385.0, 285.0, 230.0));
        assert_eq!(r.requests[0].product.color.as_deref(), Some("#ff4d6d"));
    }

    fn small_list(ws: &mut rust_xlsxwriter::Worksheet) {
        for (c, h) in ["Naam", "Lengte", "Breedte", "Hoogte"].iter().enumerate() {
            ws.write_string(0, c as u16, *h).unwrap();
        }
        ws.write_string(1, 0, "Doos").unwrap();
        for (c, v) in [385, 285, 230].iter().enumerate() {
            ws.write_number(1, c as u16 + 1, *v).unwrap();
        }
    }

    #[test]
    fn sparse_xlsx_is_read_without_a_dense_grid() {
        // A1..CU1000000 used to become a 99-million-cell grid (gigabytes) before import.
        let mut wb = rust_xlsxwriter::Workbook::new();
        let ws = wb.add_worksheet();
        small_list(ws);
        ws.write_string(999_999, 98, "ver weg").unwrap();
        ws.write_string(1, 300, "te ver rechts").unwrap();
        let bytes = wb.save_to_buffer().unwrap();
        let t = std::time::Instant::now();
        let r = import_bytes(&bytes, "big.xlsx", &ImportOptions::default()).unwrap();
        assert!(t.elapsed().as_secs_f64() < 5.0);
        assert_eq!(r.requests.len(), 1);
        assert_eq!(r.requests[0].product.dims, Dims::new(385.0, 285.0, 230.0));
        assert!(
            r.warnings.iter().any(|w| w.contains("genegeerd")),
            "{:?}",
            r.warnings
        );
    }

    #[test]
    fn sheet_grid_limits_slots() {
        let mut g = SheetGrid::default();
        // one far cell per row costs the whole row width
        let rows = MAX_SHEET_SLOTS / MAX_SHEET_COLS;
        for r in 0..rows {
            g.put(r, MAX_SHEET_COLS - 1, Cell::Number(1.0)).unwrap();
        }
        let e = g.put(rows, MAX_SHEET_COLS - 1, Cell::Number(1.0));
        assert!(e.unwrap_err().to_string().contains("te groot"));
    }

    #[test]
    fn row_count_is_limited() {
        // every row becomes a request: a small file must not yield millions of them
        let mut g = SheetGrid::default();
        for r in 0..MAX_IMPORT_ROWS {
            g.put(r, 0, Cell::Number(1.0)).unwrap();
        }
        g.put(MAX_IMPORT_ROWS - 1, 1, Cell::Number(2.0)).unwrap();
        let e = g.put(MAX_IMPORT_ROWS, 0, Cell::Number(1.0));
        assert!(e.unwrap_err().to_string().contains("regels"));

        let mut csv = String::from("naam;lengte;breedte;hoogte\n");
        for _ in 0..MAX_IMPORT_ROWS {
            csv.push_str("Doos;385;285;230\n;;;\n");
        }
        let e = import_bytes(csv.as_bytes(), "lijst.csv", &ImportOptions::default());
        assert!(e.unwrap_err().to_string().contains("regels"));
        // empty lines do not count
        let small = "naam;lengte;breedte;hoogte\n;;;\nDoos;385;285;230\n";
        let r = import_bytes(small.as_bytes(), "lijst.csv", &ImportOptions::default()).unwrap();
        assert_eq!(r.requests.len(), 1);
        assert_eq!(r.rows, vec![3], "row numbers stay those of the file");
    }

    fn ods(content: &str) -> Vec<u8> {
        use std::io::Write;
        let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let o = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        z.start_file("mimetype", o).unwrap();
        z.write_all(b"application/vnd.oasis.opendocument.spreadsheet")
            .unwrap();
        z.start_file("content.xml", o).unwrap();
        z.write_all(content.as_bytes()).unwrap();
        z.finish().unwrap().into_inner()
    }

    #[test]
    fn ods_with_a_huge_repeated_range_is_refused() {
        let cell = |v: &str| {
            format!(
                r#"<table:table-cell office:value-type="string"><text:p>{v}</text:p></table:table-cell>"#
            )
        };
        let doc = |middle: &str| {
            format!(
                r#"<?xml version="1.0" encoding="UTF-8"?><office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"><office:body><office:spreadsheet><table:table table:name="Blad1"><table:table-row>{}{}{}{}</table:table-row>{middle}<table:table-row table:number-rows-repeated="1048000"><table:table-cell table:number-columns-repeated="1024"/></table:table-row></table:table></office:spreadsheet></office:body></office:document-content>"#,
                cell("naam"),
                cell("lengte"),
                cell("breedte"),
                cell("hoogte")
            )
        };
        // trailing empty rows (as LibreOffice writes them) are fine
        assert!(check_ods_size(&ods(&doc(""))).is_ok());
        // 999,998 empty rows and then a value 99 columns out: about 99 million cells
        let far = format!(
            r#"<table:table-row table:number-rows-repeated="999998"><table:table-cell/></table:table-row><table:table-row><table:table-cell table:number-columns-repeated="98"/>{}</table:table-row>"#,
            cell("x")
        );
        let e = import_bytes(&ods(&doc(&far)), "big.ods", &ImportOptions::default());
        assert!(e.unwrap_err().to_string().contains("te groot"));
    }
}
