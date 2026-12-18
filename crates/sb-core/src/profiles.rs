//! Customer profiles (`klanten.json`) and the settings merge
//! `defaults <- customer profile <- request` (the request wins).
//!
//! We never invent retailer requirements: the built-in "Action" profile is empty with a TODO note,
//! exactly like the plugin.

use std::collections::BTreeMap;

use crate::model::*;
use crate::presets;
use crate::util::{nl_num, pos};

/// Default max height including the pallet (mm).
pub const DEFAULT_MAX_HEIGHT: f64 = 1800.0;

/// The plugin's `klanten.json`.
pub fn default_book() -> CustomerBook {
    let mut klanten = BTreeMap::new();
    klanten.insert(
        "Standaard".to_string(),
        CustomerProfile {
            pallet: Some("EUR".into()),
            max_height: Some(DEFAULT_MAX_HEIGHT),
            max_weight: None,
            overhang: Some(Overhang {
                length: 0.0,
                width: 0.0,
            }),
            upright_only: None,
            max_layers: None,
            container: None,
            margins: None,
            notes: vec![],
        },
    );
    klanten.insert(
        "Action".to_string(),
        CustomerProfile {
            notes: vec![
                "TODO: eisen van Action nog invullen (palletsoort, max hoogte incl. pallet, max gewicht, overstek, deze kant boven)."
                    .into(),
            ],
            ..Default::default()
        },
    );
    CustomerBook {
        uitleg: Some(
            "Vaste eisen per klant. Een waarde null betekent: nog niet ingevuld, dan geldt de standaard (EUR-pallet, max 1800 mm, \
             max belasting pallet, geen overstek). maxHeight is INCLUSIEF pallet, in mm. overhang is per zijde in mm [lengte, breedte]."
                .into(),
        ),
        klanten,
    }
}

/// Case-insensitive profile lookup. Returns the canonical name and the profile.
pub fn find<'a>(book: &'a CustomerBook, name: &str) -> Option<(&'a str, &'a CustomerProfile)> {
    let n = name.trim().to_lowercase();
    if n.is_empty() {
        return None;
    }
    book.klanten
        .iter()
        .find(|(k, _)| k.trim().to_lowercase() == n)
        .map(|(k, v)| (k.as_str(), v))
}

/// Effective settings for one request.
#[derive(Debug, Clone)]
pub struct Settings {
    pub pallet: PalletDef,
    pub container: Option<ContainerDef>,
    /// Including the pallet.
    pub max_height: f64,
    /// Max load weight on the pallet (kg); `None` = no limit known.
    pub max_weight: Option<f64>,
    pub overhang: Overhang,
    pub upright_only: bool,
    pub max_layers: Option<u32>,
    pub max_count: Option<u32>,
    pub margins: Margins,
    pub priority: Priority,
    pub customer: Option<String>,
}

impl Settings {
    pub fn to_resolved(&self) -> ResolvedSettings {
        ResolvedSettings {
            pallet: Some(self.pallet.clone()),
            container: self.container.clone(),
            max_height: self.max_height,
            max_weight: self.max_weight,
            overhang: self.overhang,
            upright_only: self.upright_only,
            customer: self.customer.clone(),
            margins: self.margins.clone(),
            priority: self.priority.clone(),
        }
    }
}

fn msg(level: &str, code: &str, text: impl Into<String>) -> Message {
    Message {
        level: level.into(),
        code: code.into(),
        text: text.into(),
    }
}

/// Merge defaults <- customer profile <- request. Errors are fatal (bad preset names, bad numbers).
pub fn resolve(
    req: &SolveRequest,
    book: &CustomerBook,
    messages: &mut Vec<Message>,
) -> Result<Settings, String> {
    let empty = CustomerProfile::default();
    let mut customer = None;
    let profile: &CustomerProfile = match req.customer.as_deref().map(str::trim) {
        Some(name) if !name.is_empty() => match find(book, name) {
            Some((canon, p)) => {
                customer = Some(canon.to_string());
                for n in &p.notes {
                    let level = if n.to_uppercase().contains("TODO") {
                        "warning"
                    } else {
                        "info"
                    };
                    messages.push(msg(level, "customerNote", format!("{canon}: {n}")));
                }
                p
            }
            None => {
                messages.push(msg(
                    "warning",
                    "unknownCustomer",
                    format!("Klant '{name}' staat niet in de klantprofielen; de standaardeisen worden gebruikt."),
                ));
                &empty
            }
        },
        _ => &empty,
    };

    // Pallet: request > profile > EUR
    let pallet = if let Some(p) = &req.pallet {
        presets::resolve_pallet(p)?
    } else if let Some(name) = profile.pallet.as_deref().filter(|s| !s.trim().is_empty()) {
        presets::find_pallet(name)
            .ok_or_else(|| format!("Klantprofiel: onbekende pallet '{name}'."))?
    } else {
        presets::find_pallet("EUR").ok_or("interne fout: EUR-pallet ontbreekt")?
    };

    let container = if let Some(c) = &req.container {
        Some(presets::resolve_container(c)?)
    } else if let Some(name) = profile
        .container
        .as_deref()
        .filter(|s| !s.trim().is_empty())
    {
        Some(
            presets::find_container(name)
                .ok_or_else(|| format!("Klantprofiel: onbekende container '{name}'."))?,
        )
    } else {
        None
    };

    let c = &req.constraints;
    let max_height = c
        .max_height
        .or(profile.max_height)
        .unwrap_or(DEFAULT_MAX_HEIGHT);
    if !pos(max_height) || max_height > 30_000.0 {
        return Err(format!(
            "De maximale hoogte (maxHeight) {} mm is ongeldig.",
            nl_num(max_height)
        ));
    }
    if max_height <= pallet.height {
        return Err(format!(
            "De maximale hoogte (maxHeight) {} mm is lager dan of gelijk aan de pallethoogte ({} mm); de maximale hoogte is inclusief pallet.",
            nl_num(max_height),
            nl_num(pallet.height)
        ));
    }
    let max_weight = c.max_weight.or(profile.max_weight).or(pallet.max_load);
    if let Some(w) = max_weight {
        if !pos(w) {
            return Err(format!(
                "Het maximale laadgewicht (maxWeight) {} kg is ongeldig.",
                nl_num(w)
            ));
        }
    }
    let overhang = c.overhang.or(profile.overhang).unwrap_or_default();
    if !(overhang.length.is_finite() && overhang.width.is_finite())
        || overhang.length.abs() > 1000.0
        || overhang.width.abs() > 1000.0
    {
        return Err("De overstek (overhang) is ongeldig (max 1000 mm per zijde).".into());
    }
    if pallet.length + 2.0 * overhang.length <= 0.0 || pallet.width + 2.0 * overhang.width <= 0.0 {
        return Err("Negatieve overstek is groter dan de pallet.".into());
    }
    let upright_only = c.upright_only.or(profile.upright_only).unwrap_or(false);
    let max_layers = c.max_layers.or(profile.max_layers).filter(|v| *v > 0);
    let max_count = c.max_count.filter(|v| *v > 0);
    let margins = req
        .margins
        .clone()
        .or_else(|| profile.margins.clone())
        .unwrap_or_default();
    validate_margins(&margins)?;

    Ok(Settings {
        pallet,
        container,
        max_height,
        max_weight,
        overhang,
        upright_only,
        max_layers,
        max_count,
        margins,
        priority: req.priority.clone(),
        customer,
    })
}

fn validate_margins(m: &Margins) -> Result<(), String> {
    let vals = [
        ("productInBlister", m.product_in_blister),
        ("inInner", m.in_inner),
        ("inOuter", m.in_outer),
        ("innerWall", m.inner_wall),
        ("outerWall", m.outer_wall),
        ("caseBulge", m.case_bulge),
        ("containerDoorGap", m.container_door_gap),
        ("containerSideGap", m.container_side_gap),
        ("containerTopGap", m.container_top_gap),
        ("palletGap", m.pallet_gap),
    ];
    for (name, v) in vals {
        if !v.is_finite() || !(-50.0..=2000.0).contains(&v) {
            return Err(format!("Marge {name} = {} mm is ongeldig.", nl_num(v)));
        }
    }
    if m.height_wall_layers > 20 {
        return Err(
            "Het aantal kartonlagen in de hoogte (heightWallLayers) is ongeldig (max 20).".into(),
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn action_is_empty_with_todo() {
        let b = default_book();
        let (_, a) = find(&b, "action").unwrap();
        assert!(
            a.pallet.is_none()
                && a.max_height.is_none()
                && a.max_weight.is_none()
                && a.overhang.is_none()
        );
        assert!(a.notes[0].starts_with("TODO"));
    }

    #[test]
    fn request_wins() {
        let b = default_book();
        let mut req = SolveRequest::default();
        req.product.dims = Dims::new(100.0, 100.0, 100.0);
        req.customer = Some("standaard".into());
        req.constraints.max_height = Some(1500.0);
        let mut m = vec![];
        let s = resolve(&req, &b, &mut m).unwrap();
        assert_eq!(s.max_height, 1500.0);
        assert_eq!(s.pallet.id, "EUR");
        assert_eq!(s.max_weight, Some(1500.0));
        assert_eq!(s.customer.as_deref(), Some("Standaard"));
        req.customer = Some("Onbekend BV".into());
        let mut m = vec![];
        resolve(&req, &b, &mut m).unwrap();
        assert!(m.iter().any(|x| x.code == "unknownCustomer"));
    }
}
