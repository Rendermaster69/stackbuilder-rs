//! Roll-up numbers (Totals): units per case / pallet / container, pallets and containers needed,
//! air shipped, freight and CO2 per unit, board per unit.

use crate::chain::{ChainCand, Eval, Unit};
use crate::model::*;
use crate::util::{pct, r1, r2, r3};

/// Default CO2e per container trip Asia -> Rotterdam (kg), 40HC. An estimate (GLEC-style
/// average for a 40ft box on a Far East - North Europe lane); override with `costs.co2PerContainer`.
pub const CO2_40HC_KG: f64 = 2000.0;

/// Default CO2e (kg) per trip for a container, scaled by internal volume vs a 40HC. Trucks and
/// trailers get no default (not a sea trip).
pub fn default_co2(c: &ContainerDef) -> Option<f64> {
    match c.id.as_str() {
        "trailer" | "mega" | "bakwagen" => None,
        "20ft" => Some(CO2_40HC_KG / 2.0),
        "40ft" | "40HC" => Some(CO2_40HC_KG),
        "45HC" => Some(CO2_40HC_KG * 13556.0 / 12032.0),
        _ => Some(CO2_40HC_KG * (c.length * c.width * c.height) / (12032.0 * 2352.0 * 2698.0)),
    }
}

fn board_per_unit(units: &[Unit]) -> Option<f64> {
    let mut any = false;
    let mut s = 0.0;
    for u in units {
        if let Some(b) = u.info.board_m2 {
            any = true;
            s += b / u.info.units.max(1) as f64;
        }
    }
    any.then_some(r3(s))
}

fn ceil_div(q: u64, per: u64) -> Option<u64> {
    (per > 0).then(|| q.div_ceil(per))
}

/// Inputs shared by both totals builders.
pub struct TotalsCtx<'a> {
    pub costs: &'a Costs,
    pub quantity: Option<u64>,
    pub container: Option<&'a ContainerDef>,
    /// Carrier area (incl. overhang) x allowed load height (mm3).
    pub pallet_space: f64,
}

fn finish(t: &mut Totals, ctx: &TotalsCtx, units: &[Unit], product_vol: f64) {
    t.board_m2_per_unit = board_per_unit(units);
    let upc = t
        .units_per_container_pallets
        .filter(|u| *u > 0)
        .or(t.units_per_container_loose.filter(|u| *u > 0));
    if let Some(q) = ctx.quantity {
        t.pallets_needed = ceil_div(q, t.units_per_pallet);
        if ctx.container.is_some() {
            t.containers_needed = upc.and_then(|u| ceil_div(q, u));
        }
    }
    t.air_shipped_pct = match (ctx.container, upc) {
        (Some(c), Some(u)) => {
            r1(100.0 - pct(product_vol * u as f64, c.length * c.width * c.height))
        }
        _ => r1(100.0 - pct(product_vol * t.units_per_pallet as f64, ctx.pallet_space)),
    };
    if let (Some(f), Some(u)) = (
        ctx.costs
            .container_freight
            .filter(|f| f.is_finite() && *f >= 0.0),
        upc,
    ) {
        t.freight_per_unit = Some(r3(f / u as f64));
    }
    if let (Some(c), Some(u)) = (ctx.container, upc) {
        let co2 = ctx
            .costs
            .co2_per_container
            .filter(|v| v.is_finite() && *v >= 0.0)
            .or_else(|| default_co2(c));
        if let Some(kg) = co2 {
            t.co2_g_per_unit = Some(r2(kg * 1000.0 / u as f64));
        }
    }
}

/// Totals for the main result.
pub fn totals(
    units: &[Unit],
    best: &PalletSolution,
    cont: Option<&ContainerSolution>,
    ctx: &TotalsCtx,
) -> Totals {
    let ship = &units[units.len() - 1];
    let product_vol = units[0].product_volume;
    let mut t = Totals {
        units_per_case: ship.info.units,
        cases_per_pallet: best.count,
        units_per_pallet: best.units,
        ..Default::default()
    };
    if let Some(c) = cont {
        if let Some(v) = &c.via_pallets {
            t.pallets_per_container = Some(v.count);
            t.units_per_container_pallets = Some(v.units);
        } else {
            t.pallets_per_container = Some(0);
            t.units_per_container_pallets = Some(0);
        }
        t.units_per_container_loose = c.loose.as_ref().map(|l| l.units);
    }
    finish(&mut t, ctx, units, product_vol);
    t
}

/// Totals for an alternative chain from its quick evaluation.
pub fn totals_from_eval(c: &ChainCand, e: &Eval, ctx: &TotalsCtx) -> Totals {
    let ship = c.ship();
    let mut t = Totals {
        units_per_case: ship.info.units,
        cases_per_pallet: e.quick.count,
        units_per_pallet: e.units_pallet,
        pallets_per_container: e.pallets_container,
        units_per_container_pallets: e.units_container,
        ..Default::default()
    };
    finish(&mut t, ctx, &c.units, c.units[0].product_volume);
    t
}
