//! Container / truck loading: loaded pallets on the floor (optionally stacked in tiers) and loose
//! cases (the pallet solver with the container floor as carrier).
//!
//! Coordinates: x along the container length from the front wall (doors at x = length),
//! y across, centred between the side walls.

use crate::model::*;
use crate::pallet::{self, Cache, CaseInput};
use crate::pattern::LayerSpec;
use crate::util::{fit, nl_num, pct, r1, r2, r3};

/// A load that leaves less free length or width than this (mm) gets an info message.
pub const TIGHT_MM: f64 = 50.0;

/// Usable space after the margins (length, width, height).
pub fn usable(c: &ContainerDef, m: &Margins) -> (f64, f64, f64) {
    (
        c.length - m.container_door_gap.max(0.0),
        c.width - m.container_side_gap.max(0.0),
        c.height - m.container_top_gap.max(0.0),
    )
}

/// How many loaded pallets fit.
#[derive(Debug, Clone)]
pub struct PalletFit {
    pub floor: u32,
    pub tiers: u32,
    pub count: u32,
    pub limit: &'static str,
}

/// Quick pallet count: footprint `fx x fy`, total height and weight of one loaded pallet.
#[allow(clippy::too_many_arguments)]
pub fn pallet_fit(
    fx: f64,
    fy: f64,
    h: f64,
    w: f64,
    c: &ContainerDef,
    m: &Margins,
    stackable: bool,
    cache: &Cache,
) -> Option<(PalletFit, crate::pattern::Layout)> {
    let (ul, uw, uh) = usable(c, m);
    if !(ul > 0.0 && uw > 0.0 && uh > 0.0) || h > uh + 1e-6 {
        return None;
    }
    if let Some(dh) = c.door_height {
        if h > dh + 1e-6 {
            return None;
        }
    }
    if let Some(dw) = c.door_width {
        if fx.min(fy) > dw + 1e-6 {
            return None;
        }
    }
    let spec = LayerSpec {
        len: ul,
        wid: uw,
        a: fx,
        b: fy,
        gap: m.pallet_gap.max(0.0),
        allow_rot: true,
        allow_mixed: true,
        five_block: true,
    };
    let lay = cache.layer(&spec);
    let best = lay.first()?.clone();
    if best.count == 0 {
        return None;
    }
    let tiers = if stackable {
        fit(uh + 1e-6, h).max(1)
    } else {
        1
    };
    let mut count = best.count.saturating_mul(tiers);
    let mut limit = if tiers > 1 { "floor+tiers" } else { "floor" };
    if let Some(p) = c.max_payload {
        if w > 0.0 {
            let by_w = fit(p + 1e-9, w);
            if by_w < count {
                count = by_w;
                limit = "weight";
            }
        }
    }
    Some((
        PalletFit {
            floor: best.count,
            tiers,
            count,
            limit,
        },
        best,
    ))
}

/// Loaded pallets in the container (for the recommended pallet).
pub fn via_pallets(
    sol: &PalletSolution,
    product_volume_per_case: f64,
    c: &ContainerDef,
    m: &Margins,
    stackable: bool,
    cache: &Cache,
    msgs: &mut Vec<Message>,
) -> Option<ContainerLoad> {
    let fx = sol.pallet.length.max(sol.load_dims.length);
    let fy = sol.pallet.width.max(sol.load_dims.width);
    let (_, _, uh) = usable(c, m);
    if sol.total_height > uh + 1e-6 {
        msgs.push(msg(
            "warning",
            "palletTooHigh",
            format!(
                "De pallet ({} mm) is te hoog voor de {} (bruikbaar {} mm).",
                nl_num(sol.total_height),
                c.name,
                nl_num(uh)
            ),
        ));
        return None;
    }
    if let Some(dh) = c.door_height {
        if sol.total_height > dh + 1e-6 {
            msgs.push(msg(
                "warning",
                "doorHeight",
                format!(
                    "De pallet ({} mm) past niet door de deur ({} mm).",
                    nl_num(sol.total_height),
                    nl_num(dh)
                ),
            ));
            return None;
        }
    }
    let (fitres, layout) = pallet_fit(
        fx,
        fy,
        sol.total_height,
        sol.total_weight,
        c,
        m,
        stackable,
        cache,
    )?;

    // hint: does a smaller door margin fit more pallets?
    if m.container_door_gap > 0.0 {
        let mut m0 = m.clone();
        m0.container_door_gap = 0.0;
        if let Some((f0, l0)) = pallet_fit(
            fx,
            fy,
            sol.total_height,
            sol.total_weight,
            c,
            &m0,
            stackable,
            cache,
        ) {
            if f0.count > fitres.count {
                let max_gap = (c.length - l0.span[0]).max(0.0).floor();
                msgs.push(msg(
                    "info",
                    "doorGapHint",
                    format!(
                        "Met een deurmarge van max {} mm passen er {} pallets in de {} (nu {} bij {} mm deurmarge).",
                        nl_num(max_gap),
                        f0.count,
                        c.id,
                        fitres.count,
                        nl_num(m.container_door_gap)
                    ),
                ));
            }
        }
    }

    let positions = if fitres.tiers > 0 {
        fitres.count.div_ceil(fitres.tiers)
    } else {
        0
    } as usize;
    let oy = (c.width - layout.span[1]) / 2.0;
    let places: Vec<Place2> = layout
        .places
        .iter()
        .take(positions)
        .map(|p| Place2 {
            x: r3(p.x),
            y: r3(p.y + oy),
            rot: p.rot,
        })
        .collect();
    let floor = LayerPattern {
        kind: layout.kind,
        orient: Orient::UPRIGHT,
        a: fx,
        b: fy,
        height: sol.total_height,
        count: places.len() as u32,
        places,
        span: [r3(layout.span[0]), r3(layout.span[1])],
        area_pct: r1(pct(positions as f64 * fx * fy, c.length * c.width)),
    };
    let units = fitres.count as u64 * sol.units;
    let weight = fitres.count as f64 * sol.total_weight;
    Some(ContainerLoad {
        kind: "pallets".into(),
        count: fitres.count,
        units,
        floor,
        tiers: fitres.tiers,
        stack: None,
        weight: r2(weight),
        volume_eff_pct: r1(pct(
            product_volume_per_case * (fitres.count as f64 * sol.count as f64),
            c.length * c.width * c.height,
        )),
        limit: fitres.limit.to_string(),
    })
}

/// Loose cases stacked on the container floor.
pub fn loose(
    case: &CaseInput,
    upright_only: bool,
    base: &pallet::Params,
    c: &ContainerDef,
    m: &Margins,
    cache: &Cache,
) -> Option<ContainerLoad> {
    let (ul, uw, uh) = usable(c, m);
    if !(ul > 0.0 && uw > 0.0 && uh > 0.0) {
        return None;
    }
    let floor_pallet = PalletDef {
        id: "floor".into(),
        name: c.name.clone(),
        length: ul,
        width: uw,
        height: 0.0,
        weight: 0.0,
        max_load: c.max_payload,
    };
    let mut case = case.clone();
    if upright_only {
        case.orientations = Orientations::UPRIGHT;
    }
    let params = pallet::Params {
        pallet: floor_pallet,
        max_height: uh,
        max_weight: c.max_payload,
        overhang: Overhang::default(),
        max_layers: None,
        max_count: None,
        allow_mixed_layers: base.allow_mixed_layers,
        allow_mixed_orientation: base.allow_mixed_orientation,
        gap: base.gap,
        // loose floor loading is about units per container: no "smart" simplicity trade-off
        priority: Priority([("count".to_string(), 1.0)].into_iter().collect()),
        top: 1,
        five_block: false,
    };
    let mut sol = pallet::solve(&case, &params, cache).into_iter().next()?;
    // from the usable area to container coordinates: start at the front wall, centre across.
    for pat in &mut sol.patterns {
        let minx = pat.places.iter().map(|p| p.x).fold(f64::INFINITY, f64::min);
        let miny = pat.places.iter().map(|p| p.y).fold(f64::INFINITY, f64::min);
        if !minx.is_finite() {
            continue;
        }
        let oy = (c.width - pat.span[1]) / 2.0 - miny;
        for p in &mut pat.places {
            p.x = r3(p.x - minx);
            p.y = r3(p.y + oy);
        }
    }
    let floor = sol.patterns.first()?.clone();
    let units = sol.units;
    Some(ContainerLoad {
        kind: "cases".into(),
        count: sol.count,
        units,
        floor,
        tiers: sol.layers,
        weight: sol.load_weight,
        volume_eff_pct: r1(pct(
            case.product_volume * sol.count as f64,
            c.length * c.width * c.height,
        )),
        limit: sol.limit.clone(),
        stack: Some(sol),
    })
}

/// Free length (from the front wall to the doors) and free width left by a floor pattern.
pub fn free_space(floor: &LayerPattern, c: &ContainerDef) -> Option<(f64, f64)> {
    let mut minx = f64::INFINITY;
    let mut miny = f64::INFINITY;
    let mut maxx = f64::NEG_INFINITY;
    let mut maxy = f64::NEG_INFINITY;
    for p in &floor.places {
        let (sx, sy) = if p.rot {
            (floor.b, floor.a)
        } else {
            (floor.a, floor.b)
        };
        minx = minx.min(p.x);
        miny = miny.min(p.y);
        maxx = maxx.max(p.x + sx);
        maxy = maxy.max(p.y + sy);
    }
    if !(minx.is_finite() && maxx.is_finite()) {
        return None;
    }
    Some((
        (c.length - (maxx - minx)).max(0.0),
        (c.width - (maxy - miny)).max(0.0),
    ))
}

/// Info message when a load leaves less than [`TIGHT_MM`] free length or width, so the user can
/// decide to add a loading margin (`containerDoorGap` / `containerSideGap`). A direction in which
/// the user already set a margin is not reported: that was a conscious choice.
pub fn tight_message(load: &ContainerLoad, c: &ContainerDef, m: &Margins) -> Option<Message> {
    let (fl, fw) = free_space(&load.floor, c)?;
    let mut parts = Vec::new();
    if fl < TIGHT_MM && m.container_door_gap <= 0.0 {
        parts.push(format!("{} mm in de lengte", nl_num(fl)));
    }
    if fw < TIGHT_MM && m.container_side_gap <= 0.0 {
        parts.push(format!("{} mm in de breedte", nl_num(fw)));
    }
    if parts.is_empty() {
        return None;
    }
    let what = if load.kind == "pallets" {
        "pallets"
    } else {
        "losse dozen"
    };
    Some(msg(
        "info",
        "containerTight",
        format!(
            "Krappe belading ({what}): er blijft maar {} vrij in de {}. Is dat te krap om te laden en te lossen, geef dan een marge op bij de deuren (containerDoorGap) of langs de wanden (containerSideGap).",
            parts.join(" en "),
            c.name
        ),
    ))
}

fn msg(level: &str, code: &str, text: String) -> Message {
    Message {
        level: level.into(),
        code: code.into(),
        text,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::presets;

    #[test]
    fn eur_in_40hc() {
        let cache = Cache::new();
        let c = presets::find_container("40HC").unwrap();
        // defaults: no door / side margin, like the old engine -> 25 (15 crosswise + 10 lengthwise)
        let (f, l) = pallet_fit(
            1200.0,
            800.0,
            1800.0,
            400.0,
            &c,
            &Margins::default(),
            false,
            &cache,
        )
        .unwrap();
        assert_eq!(f.count, 25);
        assert!(l.mixed_rot);
        // 50 mm at the doors: 12032 - 50 < 15 x 800 -> one less
        let m = Margins {
            container_door_gap: 50.0,
            container_side_gap: 20.0,
            ..Margins::default()
        };
        let (f, _) = pallet_fit(1200.0, 800.0, 1800.0, 400.0, &c, &m, false, &cache).unwrap();
        assert_eq!(f.count, 24);
        // up to 32 mm still gives 25
        let m = Margins {
            container_door_gap: 32.0,
            ..Margins::default()
        };
        assert_eq!(
            pallet_fit(1200.0, 800.0, 1800.0, 400.0, &c, &m, false, &cache)
                .unwrap()
                .0
                .count,
            25
        );
    }
}
