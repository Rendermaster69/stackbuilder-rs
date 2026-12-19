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
//! Writes are atomic (temp file flushed to disk, then renamed) and happen under the lock of what
//! they store. Everything is cached in memory; the files are the source of truth on start-up. A
//! data file that cannot be parsed is moved aside (`<name>.corrupt-<time>`) instead of being
//! overwritten by the next save.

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

/// Write a file atomically: a unique temp file next to it, flushed to disk, then renamed over
/// the target. The target is never written in place, so a crash or power loss leaves either the
/// old or the new content, never a torn file.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let dir = path.parent().filter(|d| !d.as_os_str().is_empty());
    if let Some(dir) = dir {
        std::fs::create_dir_all(dir)?;
    }
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let tmp = path.with_file_name(format!(
        ".{name}.{}-{}.tmp",
        std::process::id(),
        SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    let written = (|| {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()
    })();
    if let Err(e) = written {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    // Windows: renaming over a file that another process (virus scanner, editor) holds open
    // can fail for a moment; retry instead of falling back to a non-atomic write.
    let mut wait = std::time::Duration::from_millis(10);
    let mut attempt = 0;
    loop {
        match std::fs::rename(&tmp, path) {
            Ok(()) => break,
            Err(e) if attempt < 8 => {
                attempt += 1;
                tracing::debug!("rename {} failed ({e}), retrying", path.display());
                std::thread::sleep(wait);
                wait = (wait * 2).min(std::time::Duration::from_millis(500));
            }
            Err(e) => {
                let _ = std::fs::remove_file(&tmp);
                return Err(e);
            }
        }
    }
    #[cfg(unix)]
    if let Some(dir) = dir {
        // make the rename itself durable
        if let Ok(d) = std::fs::File::open(dir) {
            let _ = d.sync_all();
        }
    }
    Ok(())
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

/// Move an unreadable data file aside (`<name>.corrupt-<time>`) so the next save cannot
/// overwrite what may still be recovered by hand.
fn quarantine(path: &Path, why: &str) -> anyhow::Result<()> {
    let stamp = chrono::Utc::now().format("%Y%m%dT%H%M%S%.3fZ");
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let aside = path.with_file_name(format!("{name}.corrupt-{stamp}"));
    std::fs::rename(path, &aside).map_err(|e| {
        anyhow::anyhow!(
            "{} cannot be read ({why}) and cannot be moved aside ({e}); fix or remove the file",
            path.display()
        )
    })?;
    tracing::error!(
        "{} cannot be read ({why}); moved to {} and starting without it",
        path.display(),
        aside.display()
    );
    Ok(())
}

/// Load a JSON data file: missing = default; unreadable or invalid = moved aside (see
/// [`quarantine`]) and default. Never silently replaced by the next write.
fn load_json<T: for<'de> Deserialize<'de> + Default>(path: &Path) -> anyhow::Result<T> {
    let text = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(T::default()),
        Err(e) => anyhow::bail!("{}: {e}", path.display()),
    };
    let text = String::from_utf8_lossy(&text);
    match serde_json::from_str(text.trim_start_matches('\u{feff}')) {
        Ok(v) => Ok(v),
        Err(e) => {
            quarantine(path, &e.to_string())?;
            Ok(T::default())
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
        let existing = if book_path.is_file() {
            match sb_io::paths::load_customer_book(&book_path) {
                Ok(b) => Some(b),
                Err(e) => {
                    // keep the broken file for the user; start as on a first run
                    quarantine(&book_path, &e.to_string())?;
                    None
                }
            }
        } else {
            None
        };
        let book = if let Some(b) = existing {
            b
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
        let settings = load_json(&dir.join("settings.json"))?;
        let products = load_json(&dir.join("products.json"))?;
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
        // write under the lock: disk and memory change together, in the same order
        let mut g = self
            .profiles
            .write()
            .map_err(|_| std::io::Error::other("lock poisoned"))?;
        write_json(&self.dir.join(sb_io::paths::CUSTOMER_BOOK_FILE), &book)?;
        let arc = Arc::new(book);
        *g = arc.clone();
        Ok(arc)
    }

    // -- settings --------------------------------------------------------------------------

    pub fn settings(&self) -> Settings {
        self.settings.read().map(|g| g.clone()).unwrap_or_default()
    }

    pub fn set_settings(&self, s: Settings) -> std::io::Result<Settings> {
        self.update_settings(|_| Ok::<_, std::io::Error>(s))
    }

    /// Read-modify-write of the settings under their lock, so concurrent updates cannot lose
    /// each other's changes and disk and memory stay the same. `f` gets the current settings.
    pub fn update_settings<E: From<std::io::Error>>(
        &self,
        f: impl FnOnce(&Settings) -> Result<Settings, E>,
    ) -> Result<Settings, E> {
        let mut g = self
            .settings
            .write()
            .map_err(|_| std::io::Error::other("lock poisoned"))?;
        let s = f(&g)?;
        write_json(&self.dir.join("settings.json"), &s)?;
        *g = s.clone();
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
        // memory changes only when the file was written (both under the lock)
        let mut next = g.clone();
        next.insert(p.id.clone(), p.clone());
        write_json(&self.dir.join("products.json"), &next)?;
        *g = next;
        Ok(p)
    }

    pub fn delete_product(&self, id: &str) -> std::io::Result<bool> {
        let mut g = self
            .products
            .write()
            .map_err(|_| std::io::Error::other("lock poisoned"))?;
        if !g.contains_key(id) {
            return Ok(false);
        }
        let mut next = g.clone();
        next.remove(id);
        write_json(&self.dir.join("products.json"), &next)?;
        *g = next;
        Ok(true)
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

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir() -> PathBuf {
        let p =
            std::env::temp_dir().join(format!("sb-store-test-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    fn record(id: &str) -> ProductRecord {
        serde_json::from_value(serde_json::json!({
            "id": id, "name": id, "product": { "length": 300, "width": 200, "height": 100 }
        }))
        .unwrap()
    }

    #[test]
    fn corrupt_files_are_kept_aside_not_overwritten() {
        let dir = temp_dir();
        let store = Store::open(&dir, false).unwrap();
        for id in ["prod-A", "prod-B", "prod-C"] {
            store.put_product(record(id)).unwrap();
        }
        store
            .update_settings(|s| {
                let mut s = s.clone();
                s.company_name = "Ruby Toys".into();
                Ok::<_, std::io::Error>(s)
            })
            .unwrap();
        drop(store);
        // a torn write: half a file
        for name in ["products.json", "settings.json"] {
            let full = std::fs::read(dir.join(name)).unwrap();
            std::fs::write(dir.join(name), &full[..full.len() / 2]).unwrap();
        }
        let store = Store::open(&dir, false).unwrap();
        assert!(store.products().is_empty());
        store.put_product(record("prod-D")).unwrap();
        let aside: Vec<PathBuf> = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.to_string_lossy().contains(".corrupt-"))
            .collect();
        assert_eq!(aside.len(), 2, "{aside:?}");
        let kept = aside
            .iter()
            .find(|p| p.to_string_lossy().contains("products.json"))
            .unwrap();
        let text = std::fs::read_to_string(kept).unwrap();
        assert!(
            text.contains("prod-A"),
            "the old library is still there to recover"
        );
        // no temp files left behind
        assert!(
            std::fs::read_dir(&dir)
                .unwrap()
                .flatten()
                .all(|e| !e.file_name().to_string_lossy().ends_with(".tmp"))
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn concurrent_writes_keep_disk_and_memory_equal() {
        let dir = temp_dir();
        let store = Arc::new(Store::open(&dir, false).unwrap());
        let threads: Vec<_> = (0..8)
            .map(|t| {
                let store = store.clone();
                std::thread::spawn(move || {
                    for i in 0..10 {
                        store.put_product(record(&format!("p{t}-{i}"))).unwrap();
                        store
                            .update_settings(|s| {
                                let mut s = s.clone();
                                s.extra.insert(format!("k{t}-{i}"), serde_json::json!(i));
                                Ok::<_, std::io::Error>(s)
                            })
                            .unwrap();
                    }
                })
            })
            .collect();
        for t in threads {
            t.join().unwrap();
        }
        assert_eq!(store.products().len(), 80);
        assert_eq!(store.settings().extra.len(), 80, "no update lost");
        let again = Store::open(&dir, false).unwrap();
        assert_eq!(again.products().len(), 80);
        assert_eq!(again.settings().extra.len(), 80);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
