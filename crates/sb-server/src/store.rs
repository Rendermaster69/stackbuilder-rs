//! JSON file store in the data folder:
//!
//! ```text
//! <data dir>/klanten.json              customer profiles (plugin format)
//! <data dir>/settings.json             settings (margins, defaults, webhook, ...)
//! <data dir>/products.json             product library
//! <data dir>/calculations/<id>.json    stored calculations (request + response)
//! <data dir>/calculations/index.json   summaries (id, externalId, idempotency key)
//! <data dir>/batches/<id>/             batch uploads: results.xlsx, results.csv, results.json
//! ```
//!
//! Writes are atomic (temp file + rename). Everything is cached in memory; the files are the
//! source of truth on start-up.

use sb_core::{
    BlisterSpec, CaseSpec, ContainerInput, Costs, CustomerBook, Margins, PalletInput, ProductSpec,
    SolveRequest, SolveResponse,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

/// Masked value returned for secrets.
pub const MASK: &str = "********";

/// Application settings (`GET/PUT /api/v1/settings`).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub company_name: String,
    /// "nl" or "en".
    pub language: String,
    /// Display units in the UI: "mm" or "cm" (the API always speaks mm/kg).
    pub units: String,
    /// Default packaging tolerances (below customer profiles and requests).
    pub margins: Margins,
    pub default_pallet: Option<String>,
    pub default_container: Option<String>,
    pub default_customer: Option<String>,
    /// Default max height incl. pallet (mm).
    pub default_max_height: Option<f64>,
    /// Default cost inputs (freight per container, board price, ...).
    pub costs: Costs,
    /// POST every stored calculation to this URL (CRM webhook).
    pub webhook_url: Option<String>,
    /// HMAC-SHA256 secret for the `X-SB-Signature` header. Never returned in clear.
    pub webhook_secret: Option<String>,
    /// Free extra settings for the UI.
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            company_name: String::new(),
            language: "nl".into(),
            units: "mm".into(),
            margins: Margins::default(),
            default_pallet: Some("EUR".into()),
            default_container: Some("40HC".into()),
            default_customer: None,
            default_max_height: None,
            costs: Costs::default(),
            webhook_url: None,
            webhook_secret: None,
            extra: BTreeMap::new(),
        }
    }
}

impl Settings {
    /// Copy for output: secrets masked.
    pub fn public(&self) -> Settings {
        let mut s = self.clone();
        if s.webhook_secret.as_deref().is_some_and(|x| !x.is_empty()) {
            s.webhook_secret = Some(MASK.into());
        }
        s
    }
}

/// A product in the library (`/api/v1/products`).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProductRecord {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub sku: Option<String>,
    pub product: ProductSpec,
    #[serde(default)]
    pub blister: Option<BlisterSpec>,
    #[serde(default)]
    pub inner: Option<CaseSpec>,
    #[serde(default)]
    pub outer: Option<CaseSpec>,
    #[serde(default)]
    pub customer: Option<String>,
    #[serde(default)]
    pub pallet: Option<PalletInput>,
    #[serde(default)]
    pub container: Option<ContainerInput>,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub extra: BTreeMap<String, Value>,
    #[serde(default)]
    pub created_at: Option<String>,
    #[serde(default)]
    pub updated_at: Option<String>,
}

impl ProductRecord {
    /// The request this product stands for (packaging levels, customer, carriers).
    pub fn to_request(&self) -> SolveRequest {
        let mut product = self.product.clone();
        if product.name.is_empty() {
            product.name = self.name.clone();
        }
        if product.sku.is_none() {
            product.sku = self.sku.clone();
        }
        SolveRequest {
            product,
            blister: self.blister.clone(),
            inner: self.inner.clone(),
            outer: self.outer.clone(),
            customer: self.customer.clone(),
            pallet: self.pallet.clone(),
            container: self.container.clone(),
            ..Default::default()
        }
    }
}

/// A stored calculation (`/api/v1/calculations`).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Calculation {
    pub id: String,
    #[serde(default)]
    pub external_id: Option<String>,
    #[serde(default)]
    pub idempotency_key: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
    pub created_at: String,
    pub request: SolveRequest,
    pub response: SolveResponse,
    /// Free data from the caller (CRM deal id, user, ...).
    #[serde(default)]
    pub meta: BTreeMap<String, Value>,
}

/// Index entry of a calculation.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CalcSummary {
    pub id: String,
    #[serde(default)]
    pub external_id: Option<String>,
    #[serde(default)]
    pub idempotency_key: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
    pub created_at: String,
    pub ok: bool,
    #[serde(default)]
    pub units_per_pallet: u64,
    #[serde(default)]
    pub cases_per_pallet: u32,
    #[serde(default)]
    pub ti_hi: Option<String>,
    #[serde(default)]
    pub pallets_per_container: Option<u32>,
}

impl CalcSummary {
    pub fn of(c: &Calculation) -> Self {
        CalcSummary {
            id: c.id.clone(),
            external_id: c.external_id.clone(),
            idempotency_key: c.idempotency_key.clone(),
            name: c.name.clone(),
            created_at: c.created_at.clone(),
            ok: c.response.ok,
            units_per_pallet: c.response.totals.units_per_pallet,
            cases_per_pallet: c.response.totals.cases_per_pallet,
            ti_hi: c.response.pallets.first().map(|p| p.ti_hi.clone()),
            pallets_per_container: c.response.totals.pallets_per_container,
        }
    }
}

pub struct Store {
    pub dir: PathBuf,
    profiles: RwLock<Arc<CustomerBook>>,
    settings: RwLock<Settings>,
    products: RwLock<BTreeMap<String, ProductRecord>>,
    calcs: RwLock<Vec<CalcSummary>>,
}

/// Write a file atomically.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension(format!("tmp{}", std::process::id()));
    std::fs::write(&tmp, bytes)?;
    match std::fs::rename(&tmp, path) {
        Ok(()) => Ok(()),
        Err(_) => {
            // Windows: rename over an open file can fail; fall back to a plain write.
            let r = std::fs::write(path, bytes);
            let _ = std::fs::remove_file(&tmp);
            r
        }
    }
}

fn write_json<T: Serialize>(path: &Path, v: &T) -> std::io::Result<()> {
    let bytes = serde_json::to_vec_pretty(v).map_err(std::io::Error::other)?;
    write_atomic(path, &bytes)
}

fn read_json<T: for<'de> Deserialize<'de>>(path: &Path) -> Option<T> {
    let text = std::fs::read_to_string(path).ok()?;
    match serde_json::from_str(text.trim_start_matches('\u{feff}')) {
        Ok(v) => Some(v),
        Err(e) => {
            tracing::warn!("cannot parse {}: {e}", path.display());
            None
        }
    }
}

pub fn now_iso() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

/// Ids in URLs: keep it to safe characters.
pub fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        && !id.starts_with('.')
}

impl Store {
    /// Open (and initialise) the store. On first start the customer book is seeded from the
    /// built-in defaults merged with the plugin's `Documents/StackBuilder-resultaten/klanten.json`
    /// when that exists (`import_plugin_book`).
    pub fn open(dir: &Path, import_plugin_book: bool) -> anyhow::Result<Store> {
        std::fs::create_dir_all(dir)
            .map_err(|e| anyhow::anyhow!("data folder {}: {e}", dir.display()))?;
        std::fs::create_dir_all(dir.join("calculations"))?;
        std::fs::create_dir_all(dir.join("batches"))?;
        let book_path = dir.join(sb_io::paths::CUSTOMER_BOOK_FILE);
        let book = if book_path.is_file() {
            match sb_io::paths::load_customer_book(&book_path) {
                Ok(b) => b,
                Err(e) => {
                    tracing::warn!("{}: {e}; using defaults", book_path.display());
                    sb_core::default_customer_book()
                }
            }
        } else {
            let mut b = sb_core::default_customer_book();
            if import_plugin_book {
                let plugin = sb_io::paths::plugin_customer_book_path();
                if plugin.is_file() {
                    match sb_io::paths::load_customer_book(&plugin) {
                        Ok(p) => {
                            tracing::info!("imported customer profiles from {}", plugin.display());
                            b = sb_io::paths::merge_books(b, p);
                        }
                        Err(e) => tracing::warn!("{}: {e}", plugin.display()),
                    }
                }
            }
            write_json(&book_path, &b)?;
            b
        };
        let settings = read_json(&dir.join("settings.json")).unwrap_or_default();
        let products = read_json(&dir.join("products.json")).unwrap_or_default();
        let calcs = read_json::<Vec<CalcSummary>>(&dir.join("calculations").join("index.json"))
            .unwrap_or_else(|| Self::rebuild_index(dir));
        Ok(Store {
            dir: dir.to_path_buf(),
            profiles: RwLock::new(Arc::new(book)),
            settings: RwLock::new(settings),
            products: RwLock::new(products),
            calcs: RwLock::new(calcs),
        })
    }

    fn rebuild_index(dir: &Path) -> Vec<CalcSummary> {
        let mut out = Vec::new();
        if let Ok(rd) = std::fs::read_dir(dir.join("calculations")) {
            for e in rd.flatten() {
                let p = e.path();
                if p.extension().is_some_and(|x| x == "json")
                    && p.file_stem().is_some_and(|s| s != "index")
                {
                    if let Some(c) = read_json::<Calculation>(&p) {
                        out.push(CalcSummary::of(&c));
                    }
                }
            }
        }
        out.sort_by(|a, b| a.created_at.cmp(&b.created_at));
        out
    }

    // -- profiles --------------------------------------------------------------------------

    pub fn profiles(&self) -> Arc<CustomerBook> {
        self.profiles.read().map(|g| g.clone()).unwrap_or_default()
    }

    pub fn set_profiles(&self, book: CustomerBook) -> std::io::Result<Arc<CustomerBook>> {
        write_json(&self.dir.join(sb_io::paths::CUSTOMER_BOOK_FILE), &book)?;
        let arc = Arc::new(book);
        if let Ok(mut g) = self.profiles.write() {
            *g = arc.clone();
        }
        Ok(arc)
    }

    // -- settings --------------------------------------------------------------------------

    pub fn settings(&self) -> Settings {
        self.settings.read().map(|g| g.clone()).unwrap_or_default()
    }

    pub fn set_settings(&self, s: Settings) -> std::io::Result<Settings> {
        write_json(&self.dir.join("settings.json"), &s)?;
        if let Ok(mut g) = self.settings.write() {
            *g = s.clone();
        }
        Ok(s)
    }

    // -- products --------------------------------------------------------------------------

    pub fn products(&self) -> Vec<ProductRecord> {
        self.products
            .read()
            .map(|g| g.values().cloned().collect())
            .unwrap_or_default()
    }

    pub fn product(&self, id: &str) -> Option<ProductRecord> {
        self.products.read().ok()?.get(id).cloned()
    }

    /// Insert or replace. Returns the stored record.
    pub fn put_product(&self, mut p: ProductRecord) -> std::io::Result<ProductRecord> {
        let mut g = self
            .products
            .write()
            .map_err(|_| std::io::Error::other("lock poisoned"))?;
        let now = now_iso();
        p.created_at = g
            .get(&p.id)
            .and_then(|o| o.created_at.clone())
            .or(p.created_at)
            .or(Some(now.clone()));
        p.updated_at = Some(now);
        g.insert(p.id.clone(), p.clone());
        write_json(&self.dir.join("products.json"), &*g)?;
        Ok(p)
    }

    pub fn delete_product(&self, id: &str) -> std::io::Result<bool> {
        let mut g = self
            .products
            .write()
            .map_err(|_| std::io::Error::other("lock poisoned"))?;
        let existed = g.remove(id).is_some();
        if existed {
            write_json(&self.dir.join("products.json"), &*g)?;
        }
        Ok(existed)
    }

    // -- calculations ----------------------------------------------------------------------

    pub fn calc_by_idempotency_key(&self, key: &str) -> Option<String> {
        self.calcs
            .read()
            .ok()?
            .iter()
            .find(|c| c.idempotency_key.as_deref() == Some(key))
            .map(|c| c.id.clone())
    }

    pub fn insert_calc(&self, c: &Calculation) -> std::io::Result<()> {
        write_json(
            &self.dir.join("calculations").join(format!("{}.json", c.id)),
            c,
        )?;
        let mut g = self
            .calcs
            .write()
            .map_err(|_| std::io::Error::other("lock poisoned"))?;
        g.retain(|x| x.id != c.id);
        g.push(CalcSummary::of(c));
        write_json(&self.dir.join("calculations").join("index.json"), &*g)
    }

    pub fn calc(&self, id: &str) -> Option<Calculation> {
        if !valid_id(id) {
            return None;
        }
        read_json(&self.dir.join("calculations").join(format!("{id}.json")))
    }

    /// Newest first.
    pub fn calc_summaries(&self, external_id: Option<&str>, limit: usize) -> Vec<CalcSummary> {
        let g = match self.calcs.read() {
            Ok(g) => g,
            Err(_) => return vec![],
        };
        g.iter()
            .rev()
            .filter(|c| external_id.is_none_or(|e| c.external_id.as_deref() == Some(e)))
            .take(limit)
            .cloned()
            .collect()
    }

    pub fn delete_calc(&self, id: &str) -> std::io::Result<bool> {
        if !valid_id(id) {
            return Ok(false);
        }
        let mut g = self
            .calcs
            .write()
            .map_err(|_| std::io::Error::other("lock poisoned"))?;
        let before = g.len();
        g.retain(|x| x.id != id);
        let existed = g.len() != before;
        let _ = std::fs::remove_file(self.dir.join("calculations").join(format!("{id}.json")));
        if existed {
            write_json(&self.dir.join("calculations").join("index.json"), &*g)?;
        }
        Ok(existed)
    }

    // -- batches ---------------------------------------------------------------------------

    pub fn batch_dir(&self, id: &str) -> Option<PathBuf> {
        valid_id(id).then(|| self.dir.join("batches").join(id))
    }
}
