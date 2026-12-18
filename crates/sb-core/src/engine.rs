//! `solve()`: validation, settings merge, chain design, pallet + container, totals, suggestions.

use crate::chain::{self, Designer, Evaluator};
use crate::metrics::{self, TotalsCtx};
use crate::model::*;
use crate::pallet::{self, Cache};
use crate::profiles;
use crate::util::{nl_num, pos, r1, r3};
use crate::{ENGINE, container, suggest};

/// Biggest accepted size for any packaging level (mm).
pub const MAX_SIDE: f64 = 20_000.0;
/// Heaviest accepted unit (kg).
pub const MAX_KG: f64 = 50_000.0;

fn msg(level: &str, code: &str, text: impl Into<String>) -> Message {
    Message {
        level: level.into(),
        code: code.into(),
        text: text.into(),
    }
}

fn check_dims(what: &str, d: &Dims) -> Result<(), String> {
    if !d.is_valid() {
        return Err(format!(
            "{what}: lengte, breedte en hoogte moeten getallen > 0 zijn (mm)."
        ));
    }
    if d.length > MAX_SIDE || d.width > MAX_SIDE || d.height > MAX_SIDE {
        return Err(format!(
            "{what}: maten groter dan {MAX_SIDE} mm worden niet ondersteund."
        ));
    }
    Ok(())
}

fn check_weight(what: &str, w: Option<f64>) -> Result<(), String> {
    if let Some(w) = w {
        if !w.is_finite() || !(0.0..=MAX_KG).contains(&w) {
            return Err(format!("{what}: gewicht {} kg is ongeldig.", nl_num(w)));
        }
    }
    Ok(())
}

/// Input validation (before anything is computed).
pub fn validate(req: &SolveRequest) -> Result<(), String> {
    check_dims("Product", &req.product.dims)?;
    check_weight("Product", req.product.weight)?;
    if !req.product.orientations.any() {
        return Err("Product: minstens één oriëntatie moet toegestaan zijn.".into());
    }
    if let Some(b) = req.blister.as_ref().filter(|b| b.enabled) {
        if let Some(d) = &b.dims {
            check_dims("Blister", d)?;
        }
        check_weight("Blister (tarra)", b.tare)?;
        if b.units == 0 || b.units > 10_000 {
            return Err("Blister: aantal producten per blister moet 1..10000 zijn.".into());
        }
        if !(b.header_height.is_finite() && (0.0..=2000.0).contains(&b.header_height)) {
            return Err("Blister: de hoogte van de ophangkop (headerHeight) is ongeldig.".into());
        }
    }
    for (name, c) in [("Binnendoos", &req.inner), ("Omdoos", &req.outer)] {
        if let Some(c) = c.as_ref().filter(|c| c.enabled) {
            if let Some(d) = &c.dims {
                check_dims(name, d)?;
            }
            check_weight(name, c.tare)?;
            match &c.count {
                CountSpec::Fixed(0) => return Err(format!("{name}: aantal moet minstens 1 zijn.")),
                CountSpec::Range { min, max } if *max < *min || *max == 0 => {
                    return Err(format!("{name}: ongeldig bereik {min}..{max}."));
                }
                CountSpec::Auto(s)
                    if !matches!(
                        s.trim().to_ascii_lowercase().as_str(),
                        "auto" | "" | "automatisch"
                    ) =>
                {
                    return Err(format!(
                        "{name}: aantal '{s}' wordt niet herkend; gebruik een getal, een lijst, {{min,max}} of \"auto\"."
                    ));
                }
                _ => {}
            }
            if let Some(g) = c.grid {
                if g.iter().any(|x| *x == 0 || *x > 1000) {
                    return Err(format!("{name}: raster {g:?} is ongeldig."));
                }
            }
            if let Some(o) = c.orientations {
                if !o.any() {
                    return Err(format!(
                        "{name}: minstens één oriëntatie moet toegestaan zijn."
                    ));
                }
            }
        }
    }
    let c = &req.constraints;
    if !(c.case_gap.is_finite() && (0.0..=500.0).contains(&c.case_gap)) {
        return Err("De ruimte tussen de dozen (caseGap) is ongeldig (0..500 mm).".into());
    }
    if let Some(q) = req.quantity {
        if q > 1_000_000_000_000 {
            return Err("Het aantal stuks (quantity) is onrealistisch groot.".into());
        }
    }
    Ok(())
}

/// Explain why nothing fits on the pallet.
fn why_no_fit(ship: &pallet::CaseInput, p: &pallet::Params) -> String {
    let hload = p.max_height - p.pallet.height;
    let len = p.pallet.length + 2.0 * p.overhang.length;
    let wid = p.pallet.width + 2.0 * p.overhang.width;
    let d = ship.dims;
    let mut any_height = false;
    let mut any_floor = false;
    for v in Axis::ALL {
        if !ship.orientations.allows(v) {
            continue;
        }
        let pd = Orient {
            vertical: v,
            swapped: false,
        }
        .placed(d);
        if pd.height <= hload + 1e-6 {
            any_height = true;
            if (pd.length <= len + 1e-6 && pd.width <= wid + 1e-6)
                || (pd.width <= len + 1e-6 && pd.length <= wid + 1e-6)
            {
                any_floor = true;
            }
        }
    }
    if !any_height {
        format!(
            "De doos ({} x {} x {} mm) is te hoog: er is maar {} mm laadhoogte (max. hoogte {} mm incl. pallet).",
            nl_num(d.length),
            nl_num(d.width),
            nl_num(d.height),
            nl_num(hload),
            nl_num(p.max_height)
        )
    } else if !any_floor {
        format!(
            "De doos ({} x {} mm) past niet op de pallet ({} x {} mm incl. overstek).",
            nl_num(d.length),
            nl_num(d.width),
            nl_num(len),
            nl_num(wid)
        )
    } else if let Some(mw) = p.max_weight.filter(|mw| ship.weight > *mw) {
        format!(
            "Eén doos ({} kg) is zwaarder dan het maximale laadgewicht ({} kg).",
            nl_num(ship.weight),
            nl_num(mw)
        )
    } else {
        "Te veel (te kleine) eenheden voor één laag; voeg een omdoos toe.".into()
    }
}

/// The full pipeline. Errors are returned as Dutch text (code `invalidInput` / `noFit`).
pub fn run(
    req: &SolveRequest,
    book: &CustomerBook,
    resp: &mut SolveResponse,
) -> Result<(), (String, String)> {
    let bad = |e: String| ("invalidInput".to_string(), e);
    validate(req).map_err(bad)?;
    let settings = profiles::resolve(req, book, &mut resp.messages).map_err(bad)?;
    resp.resolved = settings.to_resolved();

    let cache = Cache::new();
    let params = pallet::Params {
        pallet: settings.pallet.clone(),
        max_height: settings.max_height,
        max_weight: settings.max_weight,
        overhang: settings.overhang,
        max_layers: settings.max_layers,
        max_count: settings.max_count,
        allow_mixed_layers: req.constraints.allow_mixed_layers,
        allow_mixed_orientation: req.constraints.allow_mixed_orientation,
        gap: req.constraints.case_gap,
        priority: settings.priority.clone(),
        top: req.top.unwrap_or(5).clamp(1, 50),
        five_block: true,
    };
    let ev = Evaluator {
        params: params.clone(),
        container: settings.container.clone(),
        margins: settings.margins.clone(),
        stackable: req.constraints.pallets_stackable,
        upright_only: settings.upright_only,
        cache: &cache,
    };
    let designer = Designer {
        req,
        settings: &settings,
        ev: &ev,
    };
    let chain_res = designer.run().map_err(|e| ("noFit".to_string(), e))?;
    resp.messages.extend(chain_res.messages.iter().cloned());
    let best = chain_res.best;
    resp.chain = best.units.iter().map(|u| u.info.clone()).collect();

    let ship = chain::ship_input(best.ship(), &settings);
    let pallets = pallet::solve(&ship, &params, &cache);
    if pallets.is_empty() {
        return Err(("noFit".into(), why_no_fit(&ship, &params)));
    }
    if cfg!(debug_assertions) {
        for s in &pallets {
            debug_assert!(
                pallet::verify(
                    s,
                    settings.max_height,
                    settings.max_weight,
                    settings.overhang
                )
                .is_ok()
            );
        }
    }
    if let Some(b) = pallets[0].bct.as_ref().filter(|b| !b.ok) {
        resp.messages.push(msg(
            "warning",
            "bctLow",
            format!(
                "Stapelsterkte: de onderste doos draagt {} kg, de geschatte BCT is {} kg (veiligheidsfactor {}). Kies een zwaardere golf (bv. BC) of minder hoog stapelen.",
                nl_num(b.load_kg),
                nl_num(b.bct_kg),
                nl_num(b.safety_factor)
            ),
        ));
    }
    if pallets[0].bct.is_some() {
        resp.messages.push(msg(
            "info",
            "boardTypical",
            "BCT volgens McKee met typische kartonwaarden (ECT/dikte per golf); vraag de echte waarden op bij de leverancier.",
        ));
    }

    let mut container_sol = None;
    if let Some(c) = &settings.container {
        let via = container::via_pallets(
            &pallets[0],
            ship.product_volume,
            c,
            &settings.margins,
            req.constraints.pallets_stackable,
            &cache,
            &mut resp.messages,
        );
        let loose = container::loose(
            &ship,
            settings.upright_only,
            &params,
            c,
            &settings.margins,
            &cache,
        );
        if via.is_none() && loose.is_none() {
            resp.messages.push(msg(
                "warning",
                "containerNoFit",
                format!("Er past niets in de {}.", c.name),
            ));
        }
        resp.messages.extend(
            [via.as_ref(), loose.as_ref()]
                .into_iter()
                .flatten()
                .filter_map(|l| container::tight_message(l, c, &settings.margins)),
        );
        container_sol = Some(ContainerSolution {
            container: c.clone(),
            via_pallets: via,
            loose,
        });
    }

    let hload = settings.max_height - settings.pallet.height;
    let space = (settings.pallet.length + 2.0 * settings.overhang.length)
        * (settings.pallet.width + 2.0 * settings.overhang.width)
        * hload;
    let tctx = TotalsCtx {
        costs: &req.costs,
        quantity: req.quantity,
        container: settings.container.as_ref(),
        pallet_space: space,
    };
    resp.totals = metrics::totals(&best.units, &pallets[0], container_sol.as_ref(), &tctx);
    if resp.totals.co2_g_per_unit.is_some() && req.costs.co2_per_container.is_none() {
        if let Some(c) = &settings.container {
            if let Some(kg) = metrics::default_co2(c) {
                resp.messages.push(msg(
                    "info",
                    "co2Estimate",
                    format!("CO2 per stuk is een schatting: {} kg CO2e per containerreis Azië → Rotterdam (40HC = {} kg). Geef costs.co2PerContainer op voor een eigen waarde.", nl_num(r1(kg)), nl_num(metrics::CO2_40HC_KG)),
                ));
            }
        }
    }

    let best_metric = best.eval.as_ref().map(|e| e.metric).unwrap_or(0.0);
    resp.alternatives = chain_res
        .alternatives
        .iter()
        .filter_map(|a| {
            let e = a.eval.as_ref()?;
            Some(ChainAlternative {
                chain: a.units.iter().map(|u| u.info.clone()).collect(),
                totals: metrics::totals_from_eval(a, e, &tctx),
                score: if best_metric > 0.0 {
                    r3(e.metric / best_metric)
                } else {
                    0.0
                },
                summary: chain::summary(a),
            })
        })
        .collect();

    let opts = req.suggest.clone().unwrap_or_default();
    if opts.enabled {
        let view = suggest::BaseView {
            pallet: &pallets[0],
            units_container: container_sol
                .as_ref()
                .and_then(|c| c.via_pallets.as_ref())
                .map(|v| v.units),
        };
        let (sug, m) = suggest::run(req, &settings, &ev, &best, &opts, &view);
        resp.suggestions = sug;
        resp.messages.extend(m);
    }
    resp.pallets = pallets;
    resp.container = container_sol;
    // dims sanity: never report NaN
    if !pos(resp.pallets[0].total_height) {
        return Err(("internal".into(), "interne fout: ongeldige hoogte".into()));
    }
    Ok(())
}

/// Public entry point (see `crate::solve`).
pub fn solve(req: &SolveRequest, book: &CustomerBook) -> SolveResponse {
    let t0 = crate::now();
    let mut resp = SolveResponse {
        ok: false,
        engine: ENGINE.to_string(),
        chain: vec![],
        pallets: vec![],
        container: None,
        totals: Totals::default(),
        alternatives: vec![],
        suggestions: vec![],
        messages: vec![],
        resolved: ResolvedSettings::default(),
        elapsed_ms: 0.0,
        extra: req.extra.clone(),
    };
    match run(req, book, &mut resp) {
        Ok(()) => resp.ok = true,
        Err((code, text)) => {
            resp.ok = false;
            resp.pallets.clear();
            resp.container = None;
            resp.suggestions.clear();
            resp.alternatives.clear();
            resp.messages.push(msg("error", &code, text));
        }
    }
    resp.elapsed_ms = crate::util::round_to(crate::elapsed(t0).as_secs_f64() * 1000.0, 3);
    resp
}
