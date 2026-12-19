//! "Small change, big win": vary the size of one packaging level within a tolerance and cascade
//! the change through the whole chain (product -> blister -> inner -> outer -> pallet ->
//! container).
//!
//! `step = 0` (default) is SMART: instead of a brute-force grid we only evaluate the values where
//! a count can change. For every level above the varied one we measure how its size depends on the
//! varied dimension (the chain is affine in it, slope = grid multiplier), and collect the
//! breakpoints of
//! * the pallet floor and the stack height: `p * s + q * u = L | W | H` (s = varied case side,
//!   u = another case side), which covers single and mixed layers;
//! * a fixed-size parent case with an automatic count: `p * s = internal - clearance`;
//!
//! plus the tolerance extremes. Each breakpoint maps back to a whole-mm change of the varied
//! level. Variants are evaluated in parallel (rayon) with a cached layer solver, pruned with a
//! volume upper bound, and reduced to a Pareto front: for each gain level the smallest change.
//! That quick pass only proposes candidates; every reported number comes from re-solving the
//! variant the way `solve()` would after the change (chain designed afresh, full pallet ranking).

use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::Duration;

use rayon::prelude::*;

use crate::chain::{self, ChainCand, Design, Designer, Eval, Evaluator};
use crate::model::*;
use crate::profiles::Settings;
use crate::util::{en_int, en_num, fit, nl_int, nl_num, pct, r1};

/// Hard cap on evaluated variants.
pub const MAX_VARIANTS: usize = 900;
/// Safety net: stop evaluating after this long (normal requests finish far below it). Checked per
/// variant; the final check of the Pareto candidates always gets one batch.
pub const TIME_BUDGET: Duration = Duration::from_millis(4000);
/// Most Pareto candidates per level that are re-solved exactly (see `Ctx::exact`).
pub const MAX_EXACT: usize = 64;
/// Candidates re-solved in parallel per round.
const EXACT_BATCH: usize = 8;

fn msg(level: &str, code: &str, text: impl Into<String>) -> Message {
    Message {
        level: level.into(),
        code: code.into(),
        text: text.into(),
    }
}

/// Default level to vary: walk down from the shipping case while the level is designed; the first
/// level with user-given dims is the one whose change cascades all the way up.
pub fn default_level(c: &ChainCand) -> Level {
    for u in c.units.iter().rev() {
        if !u.info.designed {
            return u.info.level;
        }
    }
    Level::Product
}

fn level_dims_mut(req: &mut SolveRequest, level: Level) -> Option<&mut Dims> {
    match level {
        Level::Product => Some(&mut req.product.dims),
        Level::Blister => req.blister.as_mut().and_then(|b| b.dims.as_mut()),
        Level::Inner => req.inner.as_mut().and_then(|c| c.dims.as_mut()),
        Level::Outer => req.outer.as_mut().and_then(|c| c.dims.as_mut()),
        _ => None,
    }
}

fn with_dims(req: &SolveRequest, level: Level, d: Dims) -> SolveRequest {
    let mut r = req.clone();
    if let Some(x) = level_dims_mut(&mut r, level) {
        *x = d;
    }
    r
}

struct Ctx<'a> {
    req: &'a SolveRequest,
    settings: &'a Settings,
    ev: &'a Evaluator<'a>,
    designs: Vec<Option<Design>>,
}

impl Ctx<'_> {
    fn rebuild(&self, level: Level, d: Dims) -> Option<ChainCand> {
        if !d.is_valid() {
            return None;
        }
        let r = with_dims(self.req, level, d);
        let dz = Designer {
            req: &r,
            settings: self.settings,
            ev: self.ev,
        };
        dz.rebuild(&self.designs).ok()
    }

    fn eval(&self, c: &ChainCand) -> Option<Eval> {
        let ship = chain::ship_input(c.ship(), self.settings);
        self.ev.eval(&ship)
    }

    /// The variant as `solve()` reports it once the change is applied: the chain designed afresh
    /// (the frozen base designs only steer the candidate search) and the first option of the full
    /// pallet ranking. Suggestions are reported with this, so applying one reproduces its numbers.
    fn exact(&self, level: Level, d: Dims) -> Option<(ChainCand, Eval)> {
        if !d.is_valid() || d.as_array().iter().any(|x| *x > crate::engine::MAX_SIDE) {
            return None;
        }
        let r = with_dims(self.req, level, d);
        let dz = Designer {
            req: &r,
            settings: self.settings,
            ev: self.ev,
        };
        let best = dz.run().ok()?.best;
        let e = self
            .ev
            .eval_exact(&chain::ship_input(best.ship(), self.settings))?;
        Some((best, e))
    }

    fn upper_bound(&self, c: &ChainCand, ppc: Option<u32>) -> f64 {
        let ship = chain::ship_input(c.ship(), self.settings);
        let per_pallet =
            crate::pallet::upper_bound(&ship, &self.ev.params) as f64 * ship.units as f64;
        match ppc {
            // the base pallet does not fit the container: its count says nothing about a variant
            Some(0) => f64::INFINITY,
            Some(n) => {
                let o = self.ev.params.overhang;
                // tiers or a smaller overhanging footprint could fit more pallets
                let slack = if self.ev.stackable {
                    3.0
                } else if o.length > 0.0 || o.width > 0.0 {
                    2.0
                } else {
                    1.0
                };
                per_pallet * n as f64 * slack
            }
            None => per_pallet,
        }
    }
}

fn dim_name_nl(k: usize) -> &'static str {
    ["lengte", "breedte", "hoogte"][k.min(2)]
}

fn dim_name_en(k: usize) -> &'static str {
    ["length", "width", "height"][k.min(2)]
}

/// Dutch comparative used after the dimension name: "breedte 6 mm kleiner".
fn change_nl(k: usize, d: f64) -> &'static str {
    match (k, d < 0.0) {
        (0, true) => "korter",
        (0, false) => "langer",
        (1, true) => "kleiner",
        (1, false) => "groter",
        (_, true) => "lager",
        (_, false) => "hoger",
    }
}

fn change_en(k: usize, d: f64) -> &'static str {
    match (k, d < 0.0) {
        (0, true) => "shorter",
        (0, false) => "longer",
        (1, true) => "narrower",
        (1, false) => "wider",
        (_, true) => "lower",
        (_, false) => "taller",
    }
}

fn level_title_nl(l: Level) -> &'static str {
    match l {
        Level::Product => "Product",
        Level::Blister => "Blister",
        Level::Inner => "Binnendoos",
        Level::Outer => "Omdoos",
        Level::Pallet => "Pallet",
        Level::Container => "Container",
    }
}

fn level_title_en(l: Level) -> &'static str {
    match l {
        Level::Product => "Product",
        Level::Blister => "Blister",
        Level::Inner => "Inner box",
        Level::Outer => "Outer case",
        Level::Pallet => "Pallet",
        Level::Container => "Container",
    }
}

/// Whole-mm change for a breakpoint offset `delta` (mm of the varied dimension).
fn whole_mm(delta: f64) -> f64 {
    if delta < 0.0 {
        -((-delta) - 1e-6).ceil()
    } else {
        (delta + 1e-6).floor()
    }
}

#[allow(clippy::too_many_arguments)]
fn push_breaks(
    out: &mut Vec<f64>,
    c: f64,
    u: f64,
    s0: f64,
    m: f64,
    lo: f64,
    hi: f64,
    limit: usize,
) {
    // values s with p * s + q * u = c, s in [lo, hi] (in units of the case side), mapped to
    // changes of the varied dimension: delta = (s - s0) / m
    if !(c > 0.0 && u > 0.0 && m.abs() > 1e-9 && lo > 0.0) {
        return;
    }
    let qmax = fit(c, u).min(400);
    for q in 0..=qmax {
        let rest = c - q as f64 * u;
        if rest <= 0.0 {
            break;
        }
        let pmin = (rest / hi).ceil().max(1.0) as u64;
        let pmax = (rest / lo).floor() as u64;
        for p in pmin..=pmax.min(pmin + 50) {
            let s = rest / p as f64;
            if s < lo - 1e-9 || s > hi + 1e-9 {
                continue;
            }
            out.push((s - s0) / m);
            if out.len() > limit {
                return;
            }
        }
    }
}

/// What the main result shows, so suggestion texts start from the same numbers.
pub struct BaseView<'a> {
    /// The recommended pallet (`solve()`'s first option); with a container its count via pallets
    /// is derived from it the same way as for the variants.
    pub pallet: &'a PalletSolution,
}

/// Run the search. `base` is the chain of the main result; its designs are kept fixed while
/// searching, and the candidates that make the Pareto front are re-solved from scratch.
pub fn run(
    req: &SolveRequest,
    settings: &Settings,
    ev: &Evaluator,
    base: &ChainCand,
    opts: &SuggestOptions,
    view: &BaseView,
) -> (Vec<Suggestion>, Vec<Message>) {
    let mut msgs = Vec::new();
    if !opts.enabled || opts.max_suggestions == 0 {
        return (vec![], msgs);
    }
    let started = crate::now();
    let ctx = Ctx {
        req,
        settings,
        ev,
        designs: base.designs.clone(),
    };
    let levels: Vec<Level> = if opts.levels.is_empty() {
        vec![default_level(base)]
    } else {
        opts.levels.clone()
    };
    let dir = opts.direction.trim().to_ascii_lowercase();
    let (allow_shrink, allow_grow) = match dir.as_str() {
        "shrink" | "kleiner" | "smaller" => (true, false),
        "grow" | "groter" | "larger" => (false, true),
        _ => (true, true),
    };
    let tol = opts.tolerance.map(|t| {
        if t.is_finite() {
            t.clamp(0.0, 200.0)
        } else {
            0.0
        }
    });
    let Some(base_eval) = ctx.eval(base) else {
        return (vec![], msgs);
    };
    // shown "before" = the main result, in the same metric as every "after" (0 per container
    // when the recommended pallet does not fit the container)
    let base_exact = ev.eval_solution(view.pallet);
    let metric_name = if base_exact.units_container.is_some() {
        "unitsPerContainer"
    } else {
        "unitsPerPallet"
    };
    let before = base_exact.metric;
    // a variant must beat both that and the quick base value to be a candidate
    let floor = before.max(base_eval.metric);
    let out_of_time = AtomicBool::new(false);
    let mut all: Vec<Suggestion> = Vec::new();

    for level in levels {
        let Some(li) = base.units.iter().position(|u| u.info.level == level) else {
            continue;
        };
        if base.units[li].info.designed {
            msgs.push(msg(
                "info",
                "suggestSkipped",
                format!("{} wordt door de motor ontworpen; geef maten op om er wijzigingen voor te laten voorstellen.", level_title_nl(level)),
            ));
            continue;
        }
        let d0 = base.units[li].info.dims;
        let a0 = d0.as_array();

        // slopes of every level above (and including) the varied one, per varied axis
        let mut per_axis: Vec<Vec<f64>> = vec![vec![0.0]; 3];
        for k in 0..3 {
            if tol[k] <= 0.0 {
                continue;
            }
            let mut vals: Vec<f64> = Vec::new();
            if opts.step > 0.0 && opts.step.is_finite() {
                let n = (tol[k] / opts.step).floor().min(40.0) as i64;
                for j in 1..=n {
                    let d = j as f64 * opts.step;
                    if allow_shrink {
                        vals.push(-d);
                    }
                    if allow_grow {
                        vals.push(d);
                    }
                }
            } else {
                let mut probe = a0;
                probe[k] += 1.0;
                let Some(p1) = ctx.rebuild(level, Dims::from_array(probe)) else {
                    continue;
                };
                let mut raw: Vec<f64> = Vec::new();
                for ai in li..base.units.len() {
                    let s_base = base.units[ai].info.dims.as_array();
                    let s_probe = p1
                        .units
                        .get(ai)
                        .map(|u| u.info.dims.as_array())
                        .unwrap_or(s_base);
                    let bulge = settings.margins.case_bulge.max(0.0);
                    let is_ship = ai + 1 == base.units.len();
                    for j in 0..3 {
                        let m = s_probe[j] - s_base[j];
                        if m.abs() < 1e-9 {
                            continue;
                        }
                        let s0 = s_base[j] + if is_ship { bulge } else { 0.0 };
                        let lo = if allow_shrink {
                            s0 - m.abs() * tol[k]
                        } else {
                            s0
                        };
                        let hi = if allow_grow {
                            s0 + m.abs() * tol[k]
                        } else {
                            s0
                        };
                        let lo = lo.max(1e-3);
                        if is_ship {
                            let p = &ev.params;
                            let len = p.pallet.length + 2.0 * p.overhang.length;
                            let wid = p.pallet.width + 2.0 * p.overhang.width;
                            let hload = p.max_height - p.pallet.height;
                            // on the floor the layer solver grows every box and the carrier by
                            // the gap: p*(s+g) + q*(u+g) = L + g; the stack height has no gap
                            let g = p.gap.max(0.0);
                            let others: Vec<f64> = (0..3)
                                .filter(|i| *i != j)
                                .map(|i| s_base[i] + bulge)
                                .collect();
                            for (c, g) in [(len, g), (wid, g), (hload, 0.0)] {
                                let (c, s0, lo, hi) = (c + g, s0 + g, lo + g, hi + g);
                                for u in &others {
                                    push_breaks(&mut raw, c, *u + g, s0, m, lo, hi, 4000);
                                }
                                push_breaks(&mut raw, c, s0, s0, m, lo, hi, 4000);
                            }
                        } else if let Some(parent) = base.units.get(ai + 1) {
                            let pspec = match parent.info.level {
                                Level::Inner => req.inner.as_ref(),
                                Level::Outer => req.outer.as_ref(),
                                _ => None,
                            };
                            let auto_count = pspec.is_some_and(|s| {
                                s.dims.is_some()
                                    && !matches!(s.count, CountSpec::Fixed(_))
                                    && s.grid.is_none()
                            });
                            if auto_count {
                                if let Some(int) = parent.info.inner_dims {
                                    let clr = if parent.info.level == Level::Inner {
                                        settings.margins.in_inner
                                    } else {
                                        settings.margins.in_outer
                                    };
                                    for c in int.as_array() {
                                        push_breaks(&mut raw, c - clr, s0, s0, m, lo, hi, 4000);
                                    }
                                }
                            }
                        }
                    }
                }
                for delta in raw {
                    let w = whole_mm(delta);
                    if w == 0.0
                        || w.abs() > tol[k] + 1e-9
                        || (w < 0.0 && !allow_shrink)
                        || (w > 0.0 && !allow_grow)
                    {
                        continue;
                    }
                    vals.push(w);
                }
                if allow_shrink {
                    vals.push(-tol[k].floor());
                }
                if allow_grow {
                    vals.push(tol[k].floor());
                }
            }
            vals.retain(|v| *v != 0.0 && a0[k] + *v > 0.5);
            vals.sort_by(|a, b| a.abs().total_cmp(&b.abs()).then(a.total_cmp(b)));
            vals.dedup();
            // keep the nearest breakpoints per side plus the extremes
            let mut kept: Vec<f64> = Vec::new();
            let (mut neg, mut posv) = (0, 0);
            for v in &vals {
                let side = if *v < 0.0 { &mut neg } else { &mut posv };
                if *side < 12 {
                    *side += 1;
                    kept.push(*v);
                }
            }
            for v in [-tol[k].floor(), tol[k].floor()] {
                if vals.contains(&v) && !kept.contains(&v) {
                    kept.push(v);
                }
            }
            per_axis[k].extend(kept);
        }

        // variants: all combinations, smallest total change first
        let mut variants: Vec<[f64; 3]> = Vec::new();
        for x in &per_axis[0] {
            for y in &per_axis[1] {
                for z in &per_axis[2] {
                    if *x == 0.0 && *y == 0.0 && *z == 0.0 {
                        continue;
                    }
                    let nd = [a0[0] + x, a0[1] + y, a0[2] + z];
                    if let Some(r) = opts.min_volume_ratio {
                        if r.is_finite() && nd[0] * nd[1] * nd[2] < r * d0.volume() - 1e-6 {
                            continue;
                        }
                    }
                    variants.push([*x, *y, *z]);
                }
            }
        }
        variants.sort_by(|a, b| {
            let ca: f64 = a.iter().map(|v| v.abs()).sum();
            let cb: f64 = b.iter().map(|v| v.abs()).sum();
            ca.total_cmp(&cb)
                .then(a[0].total_cmp(&b[0]))
                .then(a[1].total_cmp(&b[1]))
                .then(a[2].total_cmp(&b[2]))
        });
        if variants.len() > MAX_VARIANTS {
            msgs.push(msg(
                "info",
                "suggestCapped",
                format!(
                    "Maatvoorstellen: {} varianten, de {} kleinste wijzigingen doorgerekend.",
                    variants.len(),
                    MAX_VARIANTS
                ),
            ));
            variants.truncate(MAX_VARIANTS);
        }

        let ppc = base_eval.pallets_container;
        // Evaluate in chunks of increasing change; a variant whose upper bound cannot beat the
        // best result of a smaller change is dominated and skipped (Pareto pruning). The time
        // budget is checked per variant: one variant can need several new layer solves.
        let mut results: Vec<(Dims, f64)> = Vec::new();
        let mut best_so_far = floor;
        for chunk in variants.chunks(96) {
            if out_of_time.load(Relaxed) || crate::elapsed(started) > TIME_BUDGET {
                out_of_time.store(true, Relaxed);
                break;
            }
            let threshold = best_so_far;
            let res: Vec<Option<(Dims, f64)>> = chunk
                .par_iter()
                .map(|dv| {
                    if crate::elapsed(started) > TIME_BUDGET {
                        out_of_time.store(true, Relaxed);
                        return None;
                    }
                    let nd = Dims::new(a0[0] + dv[0], a0[1] + dv[1], a0[2] + dv[2]);
                    let c = ctx.rebuild(level, nd)?;
                    if ctx.upper_bound(&c, ppc) <= threshold + 0.5 {
                        return None;
                    }
                    let e = ctx.eval(&c)?;
                    (e.metric > floor + 0.5).then_some((nd, e.metric))
                })
                .collect();
            for r in res.into_iter().flatten() {
                best_so_far = best_so_far.max(r.1);
                results.push(r);
            }
        }

        // Pareto: for each gain level the smallest change. The quick values above (frozen
        // designs, pallet ranking without stability) only propose candidates: in order of
        // change, each candidate that could still raise the front is re-solved the way solve()
        // would after the change, and only that outcome is reported.
        let mut found: Vec<(f64, Dims, f64)> = results
            .into_iter()
            .map(|(nd, m)| {
                let ch = (nd.length - d0.length).abs()
                    + (nd.width - d0.width).abs()
                    + (nd.height - d0.height).abs();
                (ch, nd, m)
            })
            .collect();
        found.sort_by(|a, b| a.0.total_cmp(&b.0).then(b.2.total_cmp(&a.2)));
        let mut front: Vec<(f64, Dims, ChainCand, Eval)> = Vec::new();
        let mut best = before;
        let (mut next, mut checked) = (0, 0);
        while next < found.len() && checked < MAX_EXACT {
            if checked > 0 && crate::elapsed(started) > TIME_BUDGET {
                out_of_time.store(true, Relaxed);
                break;
            }
            let batch: Vec<usize> = (next..found.len())
                .filter(|i| found[*i].2 > best + 0.5)
                .take(EXACT_BATCH.min(MAX_EXACT - checked))
                .collect();
            let Some(&last) = batch.last() else {
                break;
            };
            let res: Vec<Option<(ChainCand, Eval)>> = batch
                .par_iter()
                .map(|i| ctx.exact(level, found[*i].1))
                .collect();
            for (i, r) in batch.iter().zip(res) {
                if let Some((c, e)) = r.filter(|r| r.1.metric > best + 0.5) {
                    best = e.metric;
                    // the same change for more: the earlier entry is dominated
                    if front.last().is_some_and(|f| f.0 >= found[*i].0 - 1e-9) {
                        front.pop();
                    }
                    front.push((found[*i].0, found[*i].1, c, e));
                }
            }
            checked += batch.len();
            next = last + 1;
        }
        for (ch, nd, c, e) in front {
            all.push(make_suggestion(
                level,
                d0,
                nd,
                ch,
                metric_name,
                before,
                &base_exact,
                view,
                base,
                &c,
                &e,
                ev,
            ));
        }
    }
    if out_of_time.load(Relaxed) {
        msgs.push(msg(
            "warning",
            "suggestTimeLimit",
            "Maatvoorstellen: tijdslimiet bereikt, niet alle varianten doorgerekend.",
        ));
    }

    // keep the smallest changes plus the biggest win
    if all.len() > opts.max_suggestions {
        let biggest = all
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.after.total_cmp(&b.1.after))
            .map(|x| x.0)
            .unwrap_or(0);
        let mut keep: Vec<Suggestion> = Vec::new();
        for (i, s) in all.iter().enumerate() {
            if keep.len() + 1 < opts.max_suggestions || i == biggest {
                keep.push(s.clone());
            }
        }
        all = keep;
    }
    (all, msgs)
}

fn air(e: &Eval, ship_product_volume: f64, ev: &Evaluator) -> f64 {
    // same definition as PalletSolution::air_pct
    let p = &ev.params;
    let len = p.pallet.length + 2.0 * p.overhang.length;
    let wid = p.pallet.width + 2.0 * p.overhang.width;
    let hload = p.max_height - p.pallet.height;
    r1(100.0
        - pct(
            ship_product_volume * e.quick.count as f64,
            len * wid * hload,
        ))
}

#[allow(clippy::too_many_arguments)]
fn make_suggestion(
    level: Level,
    from: Dims,
    to: Dims,
    change: f64,
    metric: &str,
    before: f64,
    be: &Eval,
    view: &BaseView,
    base: &ChainCand,
    c: &ChainCand,
    e: &Eval,
    ev: &Evaluator,
) -> Suggestion {
    let after = e.metric;
    // before = 0 only per container: the recommended pallet does not fit it, the variant's does
    let now_fits = before <= 0.0;
    let gain = if now_fits {
        100.0
    } else {
        pct(after - before, before)
    };
    let fa = from.as_array();
    let ta = to.as_array();
    let mut parts_nl = Vec::new();
    let mut parts_en = Vec::new();
    for k in 0..3 {
        let d = ta[k] - fa[k];
        if d.abs() > 1e-9 {
            parts_nl.push(format!(
                "{} {} mm {} ({} → {} mm)",
                dim_name_nl(k),
                nl_num(d.abs()),
                change_nl(k, d),
                nl_num(fa[k]),
                nl_num(ta[k])
            ));
            parts_en.push(format!(
                "{} {} mm {} ({} → {} mm)",
                dim_name_en(k),
                en_num(d.abs()),
                change_en(k, d),
                en_num(fa[k]),
                en_num(ta[k])
            ));
        }
    }
    let ship_lvl = c.ship().info.level;
    // (singular, plural)
    let (noun_nl, noun_en) = match ship_lvl {
        Level::Blister => (("blister", "blisters"), ("blister", "blisters")),
        _ => (("doos", "dozen"), ("case", "cases")),
    };
    let bp = view.pallet;
    let b_per_layer = bp
        .stack
        .first()
        .and_then(|l| bp.patterns.get(l.pattern as usize))
        .map(|p| p.count)
        .unwrap_or(0);
    let aq = &e.quick;
    let base_upc = base.ship().info.units;
    let new_upc = c.ship().info.units;
    let (eff_nl, eff_en) = if new_upc != base_upc {
        (
            format!(
                "{} per {} i.p.v. {}",
                new_upc,
                chain::level_nl(ship_lvl),
                base_upc
            ),
            format!(
                "{} per {} instead of {}",
                new_upc,
                chain::level_en(ship_lvl),
                base_upc
            ),
        )
    } else if aq.per_layer > b_per_layer
        && aq.layers == bp.layers
        && !aq.ti_hi.contains('+')
        && !bp.ti_hi.contains('+')
    {
        let n = aq.per_layer - b_per_layer;
        let (nl, en) = if n == 1 {
            (noun_nl.0, noun_en.0)
        } else {
            (noun_nl.1, noun_en.1)
        };
        (
            format!("{n} {nl} meer per laag"),
            format!("{n} more {en} per layer"),
        )
    } else if aq.layers > bp.layers
        && aq.per_layer == b_per_layer
        && !aq.ti_hi.contains('+')
        && !bp.ti_hi.contains('+')
    {
        let n = aq.layers - bp.layers;
        (
            format!("{n} {} extra", if n == 1 { "laag" } else { "lagen" }),
            format!("{n} extra {}", if n == 1 { "layer" } else { "layers" }),
        )
    } else if aq.count != bp.count {
        (
            format!("{} wordt {} per pallet", bp.ti_hi, aq.ti_hi),
            format!("{} becomes {} per pallet", bp.ti_hi, aq.ti_hi),
        )
    } else {
        let (pb, pa) = (
            be.pallets_container.unwrap_or(0),
            e.pallets_container.unwrap_or(0),
        );
        (
            format!("{pa} pallets per container i.p.v. {pb}"),
            format!("{pa} pallets per container instead of {pb}"),
        )
    };
    let per_nl = if metric == "unitsPerContainer" {
        "per container"
    } else {
        "per pallet"
    };
    let (text, text_en) = if now_fits {
        // no percentage from zero: say what changes
        let pa = e.pallets_container.unwrap_or(0);
        (
            format!(
                "{}: {} → de pallet past nu in de container ({pa} pallets) → {} st. per container (was 0)",
                level_title_nl(level),
                parts_nl.join(" en "),
                nl_int(after as u64)
            ),
            format!(
                "{}: {} → the pallet now fits in the container ({pa} pallets) → {} units per container (was 0)",
                level_title_en(level),
                parts_en.join(" and "),
                en_int(after as u64)
            ),
        )
    } else {
        (
            format!(
                "{}: {} → {} → +{}% {} ({} → {} st.)",
                level_title_nl(level),
                parts_nl.join(" en "),
                eff_nl,
                nl_num(r1(gain)),
                per_nl,
                nl_int(before as u64),
                nl_int(after as u64)
            ),
            format!(
                "{}: {} → {} → +{}% {} ({} → {} units)",
                level_title_en(level),
                parts_en.join(" and "),
                eff_en,
                en_num(r1(gain)),
                per_nl,
                en_int(before as u64),
                en_int(after as u64)
            ),
        )
    };
    let detail = if ship_lvl == Level::Product {
        format!(
            "{} per pallet, {} st/pallet",
            aq.ti_hi,
            nl_int(e.units_pallet)
        )
    } else {
        format!(
            "{}/{}, {} per pallet, {} st/pallet",
            new_upc,
            chain::level_nl(ship_lvl),
            aq.ti_hi,
            nl_int(e.units_pallet)
        )
    };
    Suggestion {
        level,
        from,
        to,
        change_mm: r1(change),
        metric: metric.to_string(),
        before,
        after,
        gain_pct: r1(gain),
        units_per_pallet_before: bp.units,
        units_per_pallet_after: e.units_pallet,
        air_before_pct: bp.air_pct,
        air_after_pct: air(e, c.ship().product_volume, ev),
        text,
        text_en,
        detail,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rounding_to_whole_mm() {
        assert_eq!(whole_mm(-5.67), -6.0);
        assert_eq!(whole_mm(-6.0), -6.0);
        assert_eq!(whole_mm(2.9), 2.0);
        assert_eq!(whole_mm(0.4), 0.0);
    }

    #[test]
    fn breakpoints() {
        let mut v = Vec::new();
        // (1656 - 310) / 6 = 224.33 -> delta from 230 = -5.67
        push_breaks(&mut v, 1656.0, 310.0, 230.0, 1.0, 220.0, 240.0, 1000);
        assert!(v.iter().any(|d| (d + 5.6667).abs() < 1e-3), "{v:?}");
    }
}
