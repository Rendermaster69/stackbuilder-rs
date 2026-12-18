//! Reference data: pallets, containers / trucks and corrugated board grades.
//!
//! Pallet and container sizes are the usual published values. Pallet tare and max load, and all
//! board values (thickness, ECT, grammage) are **typical values** for planning, not a spec.

use crate::model::{ContainerDef, ContainerInput, Flute, PalletDef, PalletInput};
use crate::util::{norm_name, pos};
use crate::{FluteInfo, Presets};

struct PalletRow {
    id: &'static str,
    name: &'static str,
    l: f64,
    w: f64,
    h: f64,
    kg: f64,
    max_load: f64,
    aliases: &'static [&'static str],
}

const PALLETS: &[PalletRow] = &[
    PalletRow {
        id: "EUR",
        name: "EUR-pallet (EPAL 1)",
        l: 1200.0,
        w: 800.0,
        h: 144.0,
        kg: 25.0,
        max_load: 1500.0,
        aliases: &[
            "eur",
            "eur1",
            "epal",
            "epal1",
            "euro",
            "europallet",
            "europal",
            "eurpallet",
            "1200x800",
        ],
    },
    PalletRow {
        id: "EUR2",
        name: "Industriepallet / blokpallet (EPAL 2)",
        l: 1200.0,
        w: 1000.0,
        h: 144.0,
        kg: 33.0,
        max_load: 1500.0,
        aliases: &[
            "eur2",
            "epal2",
            "industrie",
            "industriepallet",
            "industry",
            "blok",
            "blokpallet",
            "block",
            "1200x1000",
        ],
    },
    PalletRow {
        id: "EUR6",
        name: "Halve pallet / displaypallet (EPAL 6)",
        l: 800.0,
        w: 600.0,
        h: 144.0,
        kg: 9.5,
        max_load: 500.0,
        aliases: &[
            "eur6",
            "epal6",
            "half",
            "halve",
            "halvepallet",
            "display",
            "displaypallet",
            "800x600",
        ],
    },
    PalletRow {
        id: "KWART",
        name: "Kwartpallet",
        l: 600.0,
        w: 400.0,
        h: 144.0,
        kg: 5.0,
        max_load: 250.0,
        aliases: &["kwart", "kwartpallet", "quarter", "eurkwart", "600x400"],
    },
    PalletRow {
        id: "UK",
        name: "UK-pallet (GKN)",
        l: 1200.0,
        w: 1000.0,
        h: 150.0,
        kg: 30.0,
        max_load: 1250.0,
        aliases: &["uk", "ukpallet", "gkn", "british"],
    },
    PalletRow {
        id: "US",
        name: "US GMA-pallet (48x40 in)",
        l: 1219.0,
        w: 1016.0,
        h: 140.0,
        kg: 17.0,
        max_load: 1250.0,
        aliases: &["us", "usa", "gma", "uspallet", "48x40", "1219x1016"],
    },
    PalletRow {
        id: "CHEP",
        name: "CHEP-pallet (blauw)",
        l: 1200.0,
        w: 1000.0,
        h: 150.0,
        kg: 31.0,
        max_load: 1250.0,
        aliases: &["chep", "cheppallet", "blauw"],
    },
    PalletRow {
        id: "ASIA",
        name: "Aziatische pallet T11",
        l: 1100.0,
        w: 1100.0,
        h: 150.0,
        kg: 25.0,
        max_load: 1000.0,
        aliases: &["asia", "asian", "azie", "t11", "jis", "1100x1100"],
    },
];

struct ContainerRow {
    id: &'static str,
    name: &'static str,
    l: f64,
    w: f64,
    h: f64,
    door: Option<(f64, f64)>,
    payload: f64,
    tare: Option<f64>,
    aliases: &'static [&'static str],
}

const CONTAINERS: &[ContainerRow] = &[
    ContainerRow {
        id: "20ft",
        name: "20ft container (20' DV)",
        l: 5898.0,
        w: 2352.0,
        h: 2393.0,
        door: Some((2340.0, 2280.0)),
        payload: 28200.0,
        tare: Some(2200.0),
        aliases: &[
            "20", "20ft", "20dv", "20gp", "20dc", "20voet", "20feet", "20foot",
        ],
    },
    ContainerRow {
        id: "40ft",
        name: "40ft container (40' DV)",
        l: 12032.0,
        w: 2352.0,
        h: 2393.0,
        door: Some((2340.0, 2280.0)),
        payload: 26500.0,
        tare: Some(3750.0),
        aliases: &[
            "40", "40ft", "40dv", "40gp", "40dc", "40voet", "40feet", "40foot",
        ],
    },
    ContainerRow {
        id: "40HC",
        name: "40ft High Cube (40' HC)",
        l: 12032.0,
        w: 2352.0,
        h: 2698.0,
        door: Some((2340.0, 2585.0)),
        payload: 26500.0,
        tare: Some(3900.0),
        aliases: &[
            "40hc",
            "40hq",
            "hc",
            "hq",
            "40highcube",
            "highcube",
            "40fthc",
            "40fthq",
        ],
    },
    ContainerRow {
        id: "45HC",
        name: "45ft High Cube (45' HC)",
        l: 13556.0,
        w: 2352.0,
        h: 2698.0,
        door: Some((2340.0, 2585.0)),
        payload: 27600.0,
        tare: Some(4800.0),
        aliases: &["45", "45hc", "45hq", "45ft", "45fthc", "45highcube"],
    },
    ContainerRow {
        id: "trailer",
        name: "Trailer / oplegger (13,6 m)",
        l: 13600.0,
        w: 2450.0,
        h: 2700.0,
        door: None,
        payload: 24000.0,
        tare: None,
        aliases: &[
            "trailer",
            "oplegger",
            "semi",
            "semitrailer",
            "tautliner",
            "136",
            "13600",
            "vrachtwagen",
        ],
    },
    ContainerRow {
        id: "mega",
        name: "Megatrailer (13,6 m, 3 m hoog)",
        l: 13600.0,
        w: 2450.0,
        h: 3000.0,
        door: None,
        payload: 24000.0,
        tare: None,
        aliases: &["mega", "megatrailer", "jumbo", "megaoplegger"],
    },
    ContainerRow {
        id: "bakwagen",
        name: "Bakwagen (7,2 m)",
        l: 7200.0,
        w: 2450.0,
        h: 2500.0,
        door: None,
        payload: 8000.0,
        tare: None,
        aliases: &["bakwagen", "truck", "rigid", "boxtruck", "motorwagen", "72"],
    },
];

struct FluteRow {
    flute: Flute,
    name: &'static str,
    t: f64,
    ect: f64,
    g: f64,
}

/// Typical values: thickness (mm), ECT (kN/m), board weight (kg/m2).
const FLUTES: &[FluteRow] = &[
    FluteRow {
        flute: Flute::F,
        name: "F-golf (microgolf)",
        t: 0.8,
        ect: 3.5,
        g: 0.35,
    },
    FluteRow {
        flute: Flute::E,
        name: "E-golf",
        t: 1.5,
        ect: 4.5,
        g: 0.45,
    },
    FluteRow {
        flute: Flute::B,
        name: "B-golf",
        t: 3.0,
        ect: 5.5,
        g: 0.55,
    },
    FluteRow {
        flute: Flute::C,
        name: "C-golf",
        t: 4.0,
        ect: 6.5,
        g: 0.6,
    },
    FluteRow {
        flute: Flute::A,
        name: "A-golf",
        t: 5.0,
        ect: 7.0,
        g: 0.65,
    },
    FluteRow {
        flute: Flute::Eb,
        name: "EB dubbelgolf",
        t: 4.5,
        ect: 9.0,
        g: 0.85,
    },
    FluteRow {
        flute: Flute::Bc,
        name: "BC dubbelgolf",
        t: 7.0,
        ect: 11.0,
        g: 1.0,
    },
    FluteRow {
        flute: Flute::Carton,
        name: "Vouwkarton (geen golf)",
        t: 0.6,
        ect: 2.0,
        g: 0.35,
    },
];

fn pallet_def(r: &PalletRow) -> PalletDef {
    PalletDef {
        id: r.id.to_string(),
        name: r.name.to_string(),
        length: r.l,
        width: r.w,
        height: r.h,
        weight: r.kg,
        max_load: Some(r.max_load),
    }
}

fn container_def(r: &ContainerRow) -> ContainerDef {
    ContainerDef {
        id: r.id.to_string(),
        name: r.name.to_string(),
        length: r.l,
        width: r.w,
        height: r.h,
        door_width: r.door.map(|d| d.0),
        door_height: r.door.map(|d| d.1),
        max_payload: Some(r.payload),
        tare: r.tare,
    }
}

/// All reference data for the UI pickers.
pub fn all() -> Presets {
    Presets {
        pallets: PALLETS.iter().map(pallet_def).collect(),
        containers: CONTAINERS.iter().map(container_def).collect(),
        flutes: FLUTES.iter().map(flute_row_info).collect(),
    }
}

fn flute_row_info(r: &FluteRow) -> FluteInfo {
    FluteInfo {
        flute: r.flute,
        name: format!("{} (typische waarden)", r.name),
        thickness: r.t,
        ect: r.ect,
        grammage: r.g,
    }
}

/// Typical board values for a flute.
pub fn flute(f: Flute) -> FluteInfo {
    FLUTES
        .iter()
        .find(|r| r.flute == f)
        .map(flute_row_info)
        .unwrap_or(FluteInfo {
            flute: Flute::C,
            name: "C-golf".into(),
            thickness: 4.0,
            ect: 6.5,
            grammage: 0.6,
        })
}

/// Corrugated flute whose thickness is closest to `t` (mm). Folding carton below 1 mm.
pub fn flute_for_thickness(t: f64) -> Flute {
    if !pos(t) {
        return Flute::C;
    }
    let mut best = Flute::C;
    let mut bd = f64::INFINITY;
    for r in FLUTES {
        // single-wall preferred on ties (EB 4.5 vs C 4.0 / A 5.0)
        let d = (r.t - t).abs()
            + if matches!(r.flute, Flute::Eb | Flute::Bc) {
                0.01
            } else {
                0.0
            };
        if d < bd {
            bd = d;
            best = r.flute;
        }
    }
    best
}

/// Look up a pallet preset by name or alias (case-insensitive).
pub fn find_pallet(name: &str) -> Option<PalletDef> {
    let n = norm_name(name);
    if n.is_empty() {
        return None;
    }
    PALLETS
        .iter()
        .find(|r| norm_name(r.id) == n || r.aliases.contains(&n.as_str()))
        .map(pallet_def)
}

/// Look up a container / truck preset by name or alias (case-insensitive).
pub fn find_container(name: &str) -> Option<ContainerDef> {
    let n = norm_name(name);
    if n.is_empty() {
        return None;
    }
    CONTAINERS
        .iter()
        .find(|r| norm_name(r.id) == n || r.aliases.contains(&n.as_str()))
        .map(container_def)
}

/// Resolve a request pallet (preset name or custom object).
pub fn resolve_pallet(p: &PalletInput) -> Result<PalletDef, String> {
    match p {
        PalletInput::Preset(name) => find_pallet(name).ok_or_else(|| {
            format!("Onbekende pallet '{name}'. Kies uit EUR, EUR2/BLOK/INDUSTRIE, EUR6/HALF, KWART, UK, US/GMA, CHEP, ASIA/T11 of geef maten op.")
        }),
        PalletInput::Custom(d) => {
            if !(pos(d.length) && pos(d.width) && d.height.is_finite() && d.height >= 0.0) {
                return Err("Pallet: lengte en breedte moeten > 0 zijn en de hoogte >= 0.".into());
            }
            if d.length > 20_000.0 || d.width > 20_000.0 || d.height > 5_000.0 {
                return Err("Pallet: maten zijn onrealistisch groot.".into());
            }
            let mut d = d.clone();
            if d.id.is_empty() {
                d.id = "custom".into();
            }
            if d.name.is_empty() {
                d.name = format!("Eigen pallet {}x{}", d.length, d.width);
            }
            if !d.weight.is_finite() || d.weight < 0.0 {
                d.weight = 0.0;
            }
            if let Some(m) = d.max_load {
                if !pos(m) {
                    d.max_load = None;
                }
            }
            Ok(d)
        }
    }
}

/// Resolve a request container (preset name or custom object).
pub fn resolve_container(c: &ContainerInput) -> Result<ContainerDef, String> {
    match c {
        ContainerInput::Preset(name) => find_container(name).ok_or_else(|| {
            format!("Onbekende container '{name}'. Kies uit 20ft, 40ft, 40HC, 45HC, trailer, mega, bakwagen of geef maten op.")
        }),
        ContainerInput::Custom(d) => {
            if !(pos(d.length) && pos(d.width) && pos(d.height)) {
                return Err("Container: lengte, breedte en hoogte moeten > 0 zijn.".into());
            }
            if d.length > 100_000.0 || d.width > 20_000.0 || d.height > 20_000.0 {
                return Err("Container: maten zijn onrealistisch groot.".into());
            }
            let mut d = d.clone();
            if d.id.is_empty() {
                d.id = "custom".into();
            }
            if d.name.is_empty() {
                d.name = format!("Eigen ruimte {}x{}x{}", d.length, d.width, d.height);
            }
            if let Some(m) = d.max_payload {
                if !pos(m) {
                    d.max_payload = None;
                }
            }
            for v in [&mut d.door_width, &mut d.door_height] {
                if let Some(x) = *v {
                    if !pos(x) {
                        *v = None;
                    }
                }
            }
            Ok(d)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aliases_resolve() {
        assert_eq!(find_pallet("eur").unwrap().length, 1200.0);
        assert_eq!(find_pallet("EPAL 1").unwrap().id, "EUR");
        assert_eq!(find_pallet("Industrie").unwrap().width, 1000.0);
        assert_eq!(find_pallet("blok").unwrap().id, "EUR2");
        assert_eq!(find_pallet("half").unwrap().id, "EUR6");
        assert_eq!(find_pallet("GMA").unwrap().length, 1219.0);
        assert_eq!(find_pallet("t11").unwrap().length, 1100.0);
        assert!(find_pallet("nope").is_none());
        assert_eq!(find_container("40hq").unwrap().id, "40HC");
        assert_eq!(find_container("40' HC").unwrap().id, "40HC");
        assert_eq!(find_container("20FT").unwrap().length, 5898.0);
        assert_eq!(find_container("Oplegger").unwrap().id, "trailer");
        assert_eq!(find_container("mega").unwrap().height, 3000.0);
        assert_eq!(find_container("40HC").unwrap().door_height, Some(2585.0));
    }

    #[test]
    fn flutes() {
        assert_eq!(flute(Flute::B).thickness, 3.0);
        assert_eq!(flute_for_thickness(4.0), Flute::C);
        assert_eq!(flute_for_thickness(1.5), Flute::E);
        assert_eq!(flute_for_thickness(7.0), Flute::Bc);
        assert_eq!(all().flutes.len(), 8);
    }
}
