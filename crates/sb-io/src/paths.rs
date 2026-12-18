//! Well-known locations and file naming, compatible with the old StackBuilder plugin.

use sb_core::{CustomerBook, CustomerProfile};
use serde_json::Value;
use std::path::{Path, PathBuf};

/// Folder name the plugin used under Documents.
pub const RESULTS_FOLDER: &str = "StackBuilder-resultaten";
/// File name of the customer profile book.
pub const CUSTOMER_BOOK_FILE: &str = "klanten.json";

/// The user's Documents folder (Windows known folder, macOS ~/Documents, Linux XDG), falling
/// back to the home folder and finally the current directory.
pub fn documents_dir() -> PathBuf {
    if let Some(u) = directories::UserDirs::new() {
        if let Some(d) = u.document_dir() {
            return d.to_path_buf();
        }
        return u.home_dir().join("Documents");
    }
    std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
}

/// `Documents/StackBuilder-resultaten` (may not exist).
pub fn results_root() -> PathBuf {
    documents_dir().join(RESULTS_FOLDER)
}

/// The plugin's own copy of the customer book: `Documents/StackBuilder-resultaten/klanten.json`.
pub fn plugin_customer_book_path() -> PathBuf {
    results_root().join(CUSTOMER_BOOK_FILE)
}

/// Default data folder of the server/desktop app (`ProjectDirs("com","stackbuilder-rs","StackBuilderRS")`).
pub fn default_data_dir() -> PathBuf {
    directories::ProjectDirs::from("com", "stackbuilder-rs", "StackBuilderRS")
        .map(|p| p.data_dir().to_path_buf())
        .unwrap_or_else(|| documents_dir().join("StackBuilderRS"))
}

/// File-system safe name: letters, digits, `-`, `_`, `.`; spaces become `_`; max 60 chars.
pub fn safe_name(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.trim().chars() {
        if c.is_alphanumeric() || c == '-' || c == '_' || c == '.' {
            out.push(c);
        } else if (c.is_whitespace() || c == '/' || c == '\\' || c == '+' || c == ',')
            && !out.ends_with('_')
        {
            out.push('_');
        }
    }
    let out = out.trim_matches(|c| c == '_' || c == '.').to_string();
    let out: String = out.chars().take(60).collect();
    if out.is_empty() {
        "resultaat".to_string()
    } else {
        out
    }
}

/// `2026-12-17_112615_<name>[_<suffix>]`, like the plugin.
pub fn output_dir_name(
    now: chrono::DateTime<chrono::Local>,
    name: &str,
    suffix: Option<&str>,
) -> String {
    let mut s = format!("{}_{}", now.format("%Y-%m-%d_%H%M%S"), safe_name(name));
    if let Some(sfx) = suffix.filter(|s| !s.is_empty()) {
        s.push('_');
        s.push_str(sfx);
    }
    s
}

/// Remove JSON nulls recursively so `null = not filled in` works for every field.
pub fn strip_nulls(v: &mut Value) {
    match v {
        Value::Object(m) => {
            m.retain(|_, x| !x.is_null());
            for x in m.values_mut() {
                strip_nulls(x);
            }
        }
        Value::Array(a) => {
            for x in a.iter_mut() {
                strip_nulls(x);
            }
        }
        _ => {}
    }
}

/// Parse a `klanten.json` text (plugin format, `null` = not filled in).
pub fn parse_customer_book(text: &str) -> anyhow::Result<CustomerBook> {
    let text = text.trim_start_matches('\u{feff}');
    let mut v: Value = serde_json::from_str(text)?;
    let uitleg = v
        .get("_uitleg")
        .and_then(|u| u.as_str())
        .map(str::to_string);
    if let Some(k) = v.get_mut("klanten") {
        strip_nulls(k);
    }
    // Accept a bare map of profiles as well.
    let klanten_v = match v.get("klanten") {
        Some(k) => k.clone(),
        None => {
            let mut m = v.clone();
            if let Value::Object(o) = &mut m {
                o.retain(|k, _| !k.starts_with('_'));
            }
            strip_nulls(&mut m);
            m
        }
    };
    let klanten = serde_json::from_value(klanten_v)?;
    Ok(CustomerBook { uitleg, klanten })
}

/// Read a `klanten.json` file.
pub fn load_customer_book(path: &Path) -> anyhow::Result<CustomerBook> {
    let text = std::fs::read_to_string(path)?;
    parse_customer_book(&text)
}

/// `over` wins per customer (case-insensitive name match keeps the `over` spelling).
pub fn merge_books(base: CustomerBook, over: CustomerBook) -> CustomerBook {
    let mut out = base;
    for (name, prof) in over.klanten {
        if let Some(existing) = out
            .klanten
            .keys()
            .find(|k| k.eq_ignore_ascii_case(&name))
            .cloned()
        {
            out.klanten.remove(&existing);
        }
        out.klanten.insert(name, prof);
    }
    if over.uitleg.is_some() {
        out.uitleg = over.uitleg;
    }
    out
}

/// Case-insensitive profile lookup.
pub fn find_profile<'a>(
    book: &'a CustomerBook,
    name: &str,
) -> Option<(&'a String, &'a CustomerProfile)> {
    book.klanten
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(name.trim()))
}

/// The customer book the CLI / sbcli uses, searched like the plugin did:
/// 1. `Documents/StackBuilder-resultaten/klanten.json` (own copy, wins),
/// 2. `<data dir>/klanten.json` (desktop app / server),
/// 3. `klanten.json` next to the executable,
/// 4. the built-in defaults.
///
/// Returns the book and the file it came from (if any). Files found are merged over the defaults.
pub fn find_customer_book(data_dir: Option<&Path>) -> (CustomerBook, Option<PathBuf>) {
    let mut candidates = vec![plugin_customer_book_path()];
    candidates.push(
        data_dir
            .map(Path::to_path_buf)
            .unwrap_or_else(default_data_dir)
            .join(CUSTOMER_BOOK_FILE),
    );
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join(CUSTOMER_BOOK_FILE));
        }
    }
    for c in candidates {
        if c.is_file() {
            match load_customer_book(&c) {
                Ok(book) => return (merge_books(sb_core::default_customer_book(), book), Some(c)),
                Err(e) => tracing::warn!("cannot read {}: {e}", c.display()),
            }
        }
    }
    (sb_core::default_customer_book(), None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn safe_names() {
        assert_eq!(safe_name("RT-1001 Knuffel"), "RT-1001_Knuffel");
        assert_eq!(safe_name("a/b\\c: d?"), "a_b_c_d");
        assert_eq!(safe_name("   "), "resultaat");
    }

    #[test]
    fn parses_plugin_book() {
        let text = r#"{
          "_uitleg": "uitleg",
          "klanten": {
            "Standaard": { "pallet": "EUR", "maxHeight": 1800, "maxWeight": null, "overhang": [0, 0], "uprightOnly": null, "notes": [] },
            "Action": { "pallet": null, "maxHeight": null, "notes": ["TODO: eisen"] }
          }
        }"#;
        let b = parse_customer_book(text).unwrap();
        assert_eq!(b.klanten.len(), 2);
        assert_eq!(b.klanten["Standaard"].max_height, Some(1800.0));
        assert_eq!(b.klanten["Action"].notes.len(), 1);
        assert!(find_profile(&b, "action").is_some());
    }
}
