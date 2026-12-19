//! Packaging hierarchy: product -> optional blister -> optional inner box -> optional outer case.
//!
//! A case without dims is *designed*: every count from its [`CountSpec`], every grid
//! `nx * ny * nz = n` and every allowed child orientation is a candidate; candidates are scored by
//! the cascaded result (units per pallet, or per container when a container is given), with board
//! area and case weight as tie-breakers. A case with fixed dims gets the grid that fits (fixed
//! count) or the maximum that fits (auto count).

use rayon::prelude::*;

use crate::container;
use crate::model::*;
use crate::pallet::{self, Board, Cache, CaseInput};
use crate::presets;
use crate::profiles::Settings;
use crate::util::{fit, nl_num, pct, pos, r1, r2, r3};

/// Counts tried for `"auto"`.
pub const AUTO_COUNTS: [u32; 22] = [
    2, 3, 4, 6, 8, 10, 12, 16, 18, 20, 24, 30, 32, 36, 40, 48, 50, 60, 64, 72, 80, 96,
];
/// Auto-designed cases heavier than this are skipped (manual handling limit).
pub const MAX_CASE_KG: f64 = 25.0;
/// Auto-designed cases longer than this on any side are skipped.
pub const MAX_CASE_SIDE: f64 = 800.0;
/// Designed cases: longest side at most this times the shortest.
pub const MAX_CASE_ASPECT: f64 = 4.0;
/// Auto count limit for an inner box that goes into an outer case.
pub const MAX_AUTO_INNER: u32 = 24;
/// Most children per case (explicit counts are clamped to it, an automatic count above it is
/// refused).
pub const MAX_CASE_COUNT: u32 = 100_000;
/// Product weight estimate when none is given (kg per dm3).
pub const DENSITY_KG_DM3: f64 = 0.15;

/// The arrangement chosen for a designed case.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Design {
    pub grid: [u32; 3],
    pub orient: Orient,
}

/// One level of the chain plus what the next level needs to know.
#[derive(Debug, Clone)]
pub struct Unit {
    pub info: LevelInfo,
    /// How this unit may be placed (inside the parent case, or on the pallet when shipping).
    /// For a blister or case this already includes the product's restriction (see [`carried`]).
    pub orientations: Orientations,
    pub board: Option<Board>,
    /// Product volume inside one unit (mm3).
    pub product_volume: f64,
}

/// Evaluation of a shipping case: units per pallet (and per container).
#[derive(Debug, Clone)]
pub struct Eval {
    pub quick: pallet::Quick,
    pub units_pallet: u64,
    pub pallets_container: Option<u32>,
    pub units_container: Option<u64>,
    /// The number being maximised (units per container if a container is given, else per pallet).
    pub metric: f64,
}

/// Scores a shipping case quickly (shared by the designer and the suggestion search).
pub struct Evaluator<'a> {
    pub params: pallet::Params,
    pub container: Option<ContainerDef>,
    pub margins: Margins,
    pub stackable: bool,
    pub upright_only: bool,
    pub cache: &'a Cache,
}

impl Evaluator<'_> {
    pub fn eval(&self, ship: &CaseInput) -> Option<Eval> {
        let q = pallet::quick(ship, &self.params, self.cache)?;
        let units_pallet = q.count as u64 * ship.units as u64;
        let (pc, uc) = match &self.container {
            Some(c) => {
                let fx = self.params.pallet.length.max(q.load_xy[0]);
                let fy = self.params.pallet.width.max(q.load_xy[1]);
                let h = self.params.pallet.height + q.load_height;
                let w = self.params.pallet.weight + q.load_weight;
                match container::pallet_fit(
                    fx,
                    fy,
                    h,
                    w,
                    c,
                    &self.margins,
                    self.stackable,
                    self.cache,
                ) {
                    Some((f, _)) => (Some(f.count), Some(f.count as u64 * units_pallet)),
                    None => (Some(0), Some(0)),
                }
            }
            None => (None, None),
        };
        let metric = uc.map(|u| u as f64).unwrap_or(units_pallet as f64);
        Some(Eval {
            quick: q,
            units_pallet,
            pallets_container: pc,
            units_container: uc,
            metric,
        })
    }

    /// What `solve()` reports for this shipping case: the first option of the full pallet ranking
    /// (which, unlike [`pallet::quick`], weighs stability), with the container count computed
    /// the way `container::via_pallets` does it. Slower than [`Self::eval`].
    pub fn eval_exact(&self, ship: &CaseInput) -> Option<Eval> {
        let sol = pallet::solve(ship, &self.params, self.cache)
            .into_iter()
            .next()?;
        Some(self.eval_solution(&sol))
    }

    /// The evaluation of a solved pallet (the main result's or [`Self::eval_exact`]'s).
    pub fn eval_solution(&self, sol: &PalletSolution) -> Eval {
        let (pc, uc) = match &self.container {
            Some(c) => {
                // same footprint, height and weight as `container::via_pallets`
                let fx = sol.pallet.length.max(sol.load_dims.length);
                let fy = sol.pallet.width.max(sol.load_dims.width);
                match container::pallet_fit(
                    fx,
                    fy,
                    sol.total_height,
                    sol.total_weight,
                    c,
                    &self.margins,
                    self.stackable,
                    self.cache,
                ) {
                    Some((f, _)) => (Some(f.count), Some(f.count as u64 * sol.units)),
                    None => (Some(0), Some(0)),
                }
            }
            None => (None, None),
        };
        let per_layer = sol
            .stack
            .first()
            .and_then(|l| sol.patterns.get(l.pattern as usize))
            .map(|p| p.count)
            .unwrap_or(0);
        Eval {
            quick: pallet::Quick {
                count: sol.count,
                layers: sol.layers,
                per_layer,
                ti_hi: sol.ti_hi.clone(),
                load_height: sol.load_dims.height,
                load_xy: [sol.load_dims.length, sol.load_dims.width],
                load_weight: sol.load_weight,
            },
            units_pallet: sol.units,
            pallets_container: pc,
            units_container: uc,
            metric: uc.map(|u| u as f64).unwrap_or(sol.units as f64),
        }
    }
}

/// A complete chain candidate.
#[derive(Debug, Clone)]
pub struct ChainCand {
    pub units: Vec<Unit>,
    /// Per case level (in chain order), the design used when the level was designed.
    pub designs: Vec<Option<Design>>,
    pub eval: Option<Eval>,
}

impl ChainCand {
    pub fn ship(&self) -> &Unit {
        // a chain always has at least the product
        &self.units[self.units.len() - 1]
    }
}

/// Result of the designer.
pub struct ChainResult {
    pub best: ChainCand,
    pub alternatives: Vec<ChainCand>,
    pub messages: Vec<Message>,
}

#[derive(Debug, Clone)]
struct CaseCfg {
    level: Level,
    name: String,
    clearance: f64,
    wall: f64,
    flute: Flute,
    ect: f64,
    grammage: f64,
    hl: u32,
    tare: Option<f64>,
    orientations: Orientations,
    spec: CaseSpec,
}

fn msg(level: &str, code: &str, text: impl Into<String>) -> Message {
    Message {
        level: level.into(),
        code: code.into(),
        text: text.into(),
    }
}

/// Dutch noun for a level (UI texts).
pub fn level_nl(l: Level) -> &'static str {
    match l {
        Level::Product => "product",
        Level::Blister => "blister",
        Level::Inner => "binnendoos",
        Level::Outer => "omdoos",
        Level::Pallet => "pallet",
        Level::Container => "container",
    }
}

/// English noun for a level.
pub fn level_en(l: Level) -> &'static str {
    match l {
        Level::Product => "product",
        Level::Blister => "blister",
        Level::Inner => "inner box",
        Level::Outer => "outer case",
        Level::Pallet => "pallet",
        Level::Container => "container",
    }
}

/// The orientations a parent may take so that its content keeps an allowed axis up: with the child
/// placed as `o` inside the parent, parent axis A may point up only when the child axis that lies
/// along A may. Applied level by level, an upright product keeps every case around it upright
/// (and a product that may also lie on its side lets the case lie on the matching side).
pub fn carried(child: Orientations, o: Orient) -> Orientations {
    // the same axis mapping as `Orient::placed`
    let (i, j) = match o.vertical {
        Axis::Length => (1, 2),
        Axis::Width => (0, 2),
        Axis::Height => (0, 1),
    };
    let (x, y) = if o.swapped { (j, i) } else { (i, j) };
    let c = child.0;
    Orientations([c[x], c[y], c[o.vertical.index()]])
}

/// The shipping case as the pallet solver sees it (bulge added, upright rule applied).
pub fn ship_input(u: &Unit, s: &Settings) -> CaseInput {
    let b = s.margins.case_bulge.max(0.0);
    let d = u.info.dims;
    CaseInput {
        dims: Dims::new(d.length + b, d.width + b, d.height + b),
        weight: u.info.weight,
        orientations: if s.upright_only {
            Orientations::UPRIGHT
        } else {
            u.orientations
        },
        units: u.info.units.max(1),
        product_volume: u.product_volume,
        board: u.board,
    }
}

// ------------------------------------------------------------------ fixed parts of the chain

/// Product level. Estimates the weight when missing.
pub fn product_unit(p: &ProductSpec, msgs: &mut Vec<Message>) -> Unit {
    let d = p.dims;
    let weight = match p.weight {
        Some(w) if w.is_finite() && w >= 0.0 => w,
        _ => {
            let w = d.volume() / 1e6 * DENSITY_KG_DM3;
            msgs.push(msg(
                "warning",
                "weightEstimated",
                format!("Geen gewicht opgegeven: geschat op {} kg ({} kg/dm³). Vul het echte gewicht in voor een juiste pallet- en BCT-berekening.", nl_num(r3(w)), nl_num(DENSITY_KG_DM3)),
            ));
            w
        }
    };
    Unit {
        info: LevelInfo {
            level: Level::Product,
            name: if p.name.trim().is_empty() {
                "Product".into()
            } else {
                p.name.clone()
            },
            dims: d,
            inner_dims: None,
            weight: r3(weight),
            tare: 0.0,
            units: 1,
            child: None,
            child_count: 0,
            grid: None,
            fill_pct: 100.0,
            empty_space_pct: 0.0,
            board_m2: None,
            flute: None,
            shape: p.shape,
            designed: false,
        },
        orientations: if p.orientations.any() {
            p.orientations
        } else {
            Orientations::ALL
        },
        board: None,
        product_volume: d.volume(),
    }
}

/// Blister level: fixed dims or derived from the product + margins (+ hang tab header).
pub fn blister_unit(
    b: &BlisterSpec,
    product: &Unit,
    m: &Margins,
    msgs: &mut Vec<Message>,
) -> Result<Unit, String> {
    let units = b.units.clamp(1, 10_000);
    let p = product.info.dims;
    let clr = m.product_in_blister;
    let (dims, designed) = match b.dims {
        Some(d) => {
            if !d.is_valid() {
                return Err("Blister: maten moeten > 0 zijn.".into());
            }
            let fits = Axis::ALL.iter().any(|v| {
                product.orientations.allows(*v) && {
                    let o = Orient {
                        vertical: *v,
                        swapped: false,
                    }
                    .placed(p);
                    let o2 = Orient {
                        vertical: *v,
                        swapped: true,
                    }
                    .placed(p);
                    [o, o2].iter().any(|o| {
                        let mut s = [o.length, o.width * units as f64, o.height];
                        let mut t = [d.length, d.width, d.height];
                        s.sort_by(f64::total_cmp);
                        t.sort_by(f64::total_cmp);
                        s.iter().zip(t.iter()).all(|(a, b)| *a <= *b + 1e-6)
                    })
                }
            });
            if !fits {
                msgs.push(msg(
                    "warning",
                    "blisterTooSmall",
                    "Het product lijkt niet in de opgegeven blistermaten te passen.",
                ));
            }
            (d, false)
        }
        None => {
            let card = if b.card_thickness.is_finite() && b.card_thickness >= 0.0 {
                b.card_thickness
            } else {
                1.0
            };
            let header = if b.hang_tab && b.header_height.is_finite() && b.header_height > 0.0 {
                b.header_height
            } else {
                0.0
            };
            (
                Dims::new(
                    p.length + clr + header,
                    units as f64 * p.width + clr,
                    p.height + clr + card,
                ),
                true,
            )
        }
    };
    let tare = match b.tare {
        Some(t) if t.is_finite() && t >= 0.0 => t,
        // card (~350 g/m2) + PET bubble, ~0.6 kg per m2 of card face
        _ => dims.length * dims.width / 1e6 * 0.6,
    };
    let weight = product.info.weight * units as f64 + tare;
    let pvol = product.product_volume * units as f64;
    Ok(Unit {
        info: LevelInfo {
            level: Level::Blister,
            name: "Blister".into(),
            dims,
            inner_dims: None,
            weight: r3(weight),
            tare: r3(tare),
            units: product.info.units * units,
            child: Some(Level::Product),
            child_count: units,
            grid: designed.then_some(Grid {
                nx: 1,
                ny: units,
                nz: 1,
                orient: Orient::UPRIGHT,
                child_placed: p,
            }),
            fill_pct: r1(pct(pvol, dims.volume())),
            empty_space_pct: r1(100.0 - pct(pvol, dims.volume())),
            board_m2: None,
            flute: None,
            shape: b.shape,
            designed,
        },
        // the product lies in the blister with its own axes along the blister's (see the derived
        // dims above), so the blister may only be placed the ways the product may
        orientations: carried(product.orientations, Orient::UPRIGHT),
        board: None,
        product_volume: pvol,
    })
}

fn case_cfg(level: Level, spec: &CaseSpec, m: &Margins) -> Result<CaseCfg, String> {
    let default_wall = if level == Level::Inner {
        m.inner_wall
    } else {
        m.outer_wall
    };
    if let Some(w) = spec.wall {
        if !w.is_finite() || !(0.0..=50.0).contains(&w) {
            return Err(format!(
                "{}: wanddikte {w} mm is ongeldig.",
                level_nl(level)
            ));
        }
    }
    let flute = spec
        .flute
        .unwrap_or_else(|| presets::flute_for_thickness(spec.wall.unwrap_or(default_wall)));
    let fi = presets::flute(flute);
    let wall = spec
        .wall
        .unwrap_or(if spec.flute.is_some() {
            fi.thickness
        } else {
            default_wall
        })
        .max(0.0);
    let ect = spec.ect.filter(|e| pos(*e)).unwrap_or(fi.ect);
    let name = if spec.name.trim().is_empty() {
        if level == Level::Inner {
            "Binnendoos".to_string()
        } else {
            "Omdoos".to_string()
        }
    } else {
        spec.name.clone()
    };
    Ok(CaseCfg {
        level,
        name,
        clearance: if level == Level::Inner {
            m.in_inner
        } else {
            m.in_outer
        },
        wall,
        flute,
        ect,
        grammage: fi.grammage,
        hl: m.height_wall_layers,
        tare: spec.tare.filter(|t| t.is_finite() && *t >= 0.0),
        orientations: spec
            .orientations
            .filter(|o| o.any())
            .unwrap_or(Orientations::ALL),
        spec: spec.clone(),
    })
}

/// RSC (FEFCO 0201) blank area in m2: (2L + 2W + 35) x (W + H).
pub fn rsc_board_m2(d: Dims) -> f64 {
    (2.0 * d.length + 2.0 * d.width + 35.0) * (d.width + d.height) / 1e6
}

/// How a case holding `child` placed as `o` may be placed itself: the case's own setting, narrowed
/// to what keeps the content right side up.
fn case_orientations(child: &Unit, cfg: &CaseCfg, o: Orient) -> Orientations {
    let c = carried(child.orientations, o);
    let both = cfg.orientations.intersect(c);
    // (empty only in the "does not fit" fallbacks, which already warn; the content wins)
    if both.any() { both } else { c }
}

/// The placements of `child` inside a case. Normally the orientations the child allows (the case
/// then stands upright); when the case itself may not stand upright, every placement that still
/// leaves the case a way to be placed with the content right side up.
fn child_orients(child: &Unit, cfg: &CaseCfg) -> Vec<Orient> {
    let mut v = Vec::new();
    for vertical in Axis::ALL {
        for swapped in [false, true] {
            let o = Orient { vertical, swapped };
            let ok = if cfg.orientations.allows(Axis::Height) {
                child.orientations.allows(vertical)
            } else {
                cfg.orientations
                    .intersect(carried(child.orientations, o))
                    .any()
            };
            if ok {
                v.push(o);
            }
        }
    }
    v
}

fn case_unit(
    child: &Unit,
    cfg: &CaseCfg,
    ext: Dims,
    internal: Dims,
    n: u32,
    grid: Option<Grid>,
    designed: bool,
) -> Unit {
    let board = rsc_board_m2(ext);
    let tare = cfg.tare.unwrap_or(board * cfg.grammage);
    let weight = child.info.weight * n as f64 + tare;
    let pvol = child.product_volume * n as f64;
    let orientations = case_orientations(
        child,
        cfg,
        grid.map(|g| g.orient).unwrap_or(Orient::UPRIGHT),
    );
    Unit {
        info: LevelInfo {
            level: cfg.level,
            name: cfg.name.clone(),
            dims: Dims::new(r3(ext.length), r3(ext.width), r3(ext.height)),
            inner_dims: Some(Dims::new(
                r3(internal.length),
                r3(internal.width),
                r3(internal.height),
            )),
            weight: r3(weight),
            tare: r3(tare),
            units: child.info.units.saturating_mul(n),
            child: Some(child.info.level),
            child_count: n,
            grid,
            fill_pct: r1(pct(child.info.dims.volume() * n as f64, internal.volume())),
            empty_space_pct: r1(100.0 - pct(pvol, ext.volume())),
            board_m2: Some(r3(board)),
            flute: Some(cfg.flute),
            shape: Shape::Box,
            designed,
        },
        orientations,
        board: Some(Board {
            t: cfg.wall.max(0.1),
            ect: cfg.ect,
        }),
        product_volume: pvol,
    }
}

fn designed_case(child: &Unit, cfg: &CaseCfg, d: Design) -> Unit {
    let cp = d.orient.placed(child.info.dims);
    let [nx, ny, nz] = d.grid;
    let c = cfg.clearance;
    let internal = Dims::new(
        nx as f64 * cp.length + c,
        ny as f64 * cp.width + c,
        nz as f64 * cp.height + c,
    );
    let ext = Dims::new(
        internal.length + 2.0 * cfg.wall,
        internal.width + 2.0 * cfg.wall,
        internal.height + cfg.hl as f64 * cfg.wall,
    );
    let grid = Grid {
        nx,
        ny,
        nz,
        orient: d.orient,
        child_placed: cp,
    };
    case_unit(child, cfg, ext, internal, nx * ny * nz, Some(grid), true)
}

fn factor3(n: u32) -> Vec<[u32; 3]> {
    let mut v = Vec::new();
    for a in 1..=n {
        if n % a != 0 {
            continue;
        }
        let r = n / a;
        for b in 1..=r {
            if r % b == 0 {
                v.push([a, b, r / b]);
            }
        }
    }
    v
}

fn counts_of(spec: &CountSpec) -> (Vec<u32>, bool) {
    match spec {
        CountSpec::Fixed(n) => (vec![(*n).clamp(1, MAX_CASE_COUNT)], false),
        CountSpec::Range { min, max } => {
            let lo = (*min).max(1);
            let hi = (*max).clamp(lo, lo.saturating_add(499));
            ((lo..=hi).collect(), false)
        }
        CountSpec::List(v) => {
            let mut v: Vec<u32> = v
                .iter()
                .copied()
                .filter(|n| *n >= 1 && *n <= MAX_CASE_COUNT)
                .take(500)
                .collect();
            v.sort_unstable();
            v.dedup();
            if v.is_empty() {
                (AUTO_COUNTS.to_vec(), true)
            } else {
                (v, false)
            }
        }
        CountSpec::Auto(_) => (AUTO_COUNTS.to_vec(), true),
    }
}

/// A designed case a warehouse can handle: <= 25 kg, <= 800 mm per side, not a stick
/// (longest side <= 4x the shortest).
fn reasonable(u: &Unit) -> bool {
    let e = u.info.dims;
    let max = e.length.max(e.width).max(e.height);
    let min = e.length.min(e.width).min(e.height);
    u.info.weight <= MAX_CASE_KG && max <= MAX_CASE_SIDE && max <= MAX_CASE_ASPECT * min
}

/// Identity of a designed case for deduplication: count, external size and allowed vertical axes,
/// the same for every rotation of the same box (dims and mask permuted together, smallest wins).
fn design_key(u: &Unit, g: [u32; 3]) -> [i64; 4] {
    const PERMS: [[usize; 3]; 6] = [
        [0, 1, 2],
        [0, 2, 1],
        [1, 0, 2],
        [1, 2, 0],
        [2, 0, 1],
        [2, 1, 0],
    ];
    let d = u.info.dims.as_array();
    let m = u.orientations.0;
    let n = g[0] as i64 * g[1] as i64 * g[2] as i64;
    PERMS
        .iter()
        .map(|p| {
            let mask = m[p[0]] as i64 | (m[p[1]] as i64) << 1 | (m[p[2]] as i64) << 2;
            [
                crate::util::key(d[p[0]]),
                crate::util::key(d[p[1]]),
                crate::util::key(d[p[2]]),
                n * 8 + mask,
            ]
        })
        .min()
        .unwrap_or_default()
}

/// All design candidates for a designed case (deduplicated by external size). The bool is false
/// when no candidate met the handling limits and the limits were dropped.
fn design_candidates(child: &Unit, cfg: &CaseCfg, has_parent: bool) -> (Vec<(Design, Unit)>, bool) {
    let (mut counts, auto) = counts_of(&cfg.spec.count);
    if auto && has_parent {
        // an inner box inside an outer: retail inner packs (2..24)
        counts.retain(|n| *n <= MAX_AUTO_INNER);
    }
    let grids: Vec<[u32; 3]> = match cfg.spec.grid {
        Some(g) if g.iter().all(|x| *x >= 1) => vec![g],
        _ => counts.iter().flat_map(|n| factor3(*n)).collect(),
    };
    // A case that may stand upright gets its content in the child's own orientations, unswapped
    // (the grid permutations cover the swap); otherwise the swap decides which side the case can
    // lie on, so both are tried.
    let orients: Vec<Orient> = child_orients(child, cfg)
        .into_iter()
        .filter(|o| !o.swapped || !cfg.orientations.allows(Axis::Height))
        .collect();
    let mut all: Vec<(Design, Unit)> = Vec::new();
    let mut seen: Vec<[i64; 4]> = Vec::new();
    for g in grids {
        for o in &orients {
            let d = Design {
                grid: g,
                orient: *o,
            };
            let u = designed_case(child, cfg, d);
            let key = design_key(&u, g);
            if seen.contains(&key) {
                continue;
            }
            seen.push(key);
            all.push((d, u));
        }
    }
    let ok: Vec<(Design, Unit)> = all.iter().filter(|(_, u)| reasonable(u)).cloned().collect();
    if ok.is_empty() {
        (all, false)
    } else {
        (ok, true)
    }
}

fn fits_grid(cp: Dims, g: [u32; 3], internal: Dims, clr: f64) -> Option<f64> {
    let need = [
        g[0] as f64 * cp.length + clr,
        g[1] as f64 * cp.width + clr,
        g[2] as f64 * cp.height + clr,
    ];
    let have = [internal.length, internal.width, internal.height];
    let mut slack = 0.0;
    for i in 0..3 {
        if need[i] > have[i] + 1e-6 {
            return None;
        }
        slack += have[i] - need[i];
    }
    Some(slack)
}

/// A case with user-given external dims.
fn fixed_case(
    child: &Unit,
    cfg: &CaseCfg,
    ext: Dims,
    msgs: &mut Vec<Message>,
) -> Result<Unit, String> {
    if !ext.is_valid() {
        return Err(format!("{}: maten moeten > 0 zijn.", cfg.name));
    }
    let internal = Dims::new(
        ext.length - 2.0 * cfg.wall,
        ext.width - 2.0 * cfg.wall,
        ext.height - cfg.hl as f64 * cfg.wall,
    );
    if !internal.is_valid() {
        return Err(format!("{}: de wanden zijn dikker dan de doos.", cfg.name));
    }
    let clr = cfg.clearance;
    let orients = child_orients(child, cfg);
    let (counts, auto) = counts_of(&cfg.spec.count);
    let fixed_count = matches!(cfg.spec.count, CountSpec::Fixed(_));

    // best (grid, orient) for a given count: most snug fit
    let best_for = |n: u32| -> Option<(Design, f64)> {
        let mut best: Option<(Design, f64)> = None;
        let grids = match cfg.spec.grid {
            Some(g) if g.iter().all(|x| *x >= 1) => vec![g],
            _ => factor3(n),
        };
        for g in grids {
            for o in &orients {
                let cp = o.placed(child.info.dims);
                if let Some(sl) = fits_grid(cp, g, internal, clr) {
                    if best.is_none_or(|b| sl < b.1) {
                        best = Some((
                            Design {
                                grid: g,
                                orient: *o,
                            },
                            sl,
                        ));
                    }
                }
            }
        }
        best
    };

    let chosen: Option<Design> = if let Some(g) =
        cfg.spec.grid.filter(|g| g.iter().all(|x| *x >= 1))
    {
        let n = g[0] * g[1] * g[2];
        best_for(n).map(|x| x.0).or_else(|| {
            msgs.push(msg(
                "warning",
                "caseDoesNotFit",
                format!(
                    "{}: het opgegeven raster {}x{}x{} past niet.",
                    cfg.name, g[0], g[1], g[2]
                ),
            ));
            Some(Design {
                grid: g,
                orient: orients.first().copied().unwrap_or(Orient::UPRIGHT),
            })
        })
    } else if fixed_count {
        let n = counts[0];
        best_for(n).map(|x| x.0).or_else(|| {
            msgs.push(msg(
                "warning",
                "caseDoesNotFit",
                format!(
                    "{}: {n} stuks passen niet in {}x{}x{} mm.",
                    cfg.name, ext.length, ext.width, ext.height
                ),
            ));
            // closest arrangement (least overflow) so the chain can still be shown
            let mut best: Option<(Design, f64)> = None;
            for g in factor3(n) {
                for o in &orients {
                    let cp = o.placed(child.info.dims);
                    let over = (g[0] as f64 * cp.length + clr - internal.length).max(0.0)
                        + (g[1] as f64 * cp.width + clr - internal.width).max(0.0)
                        + (g[2] as f64 * cp.height + clr - internal.height).max(0.0);
                    if best.is_none_or(|b| over < b.1) {
                        best = Some((
                            Design {
                                grid: g,
                                orient: *o,
                            },
                            over,
                        ));
                    }
                }
            }
            best.map(|b| b.0)
        })
    } else if auto {
        // max that fits, any count (u64: each axis alone can be in the thousands)
        let mut best: Option<(Design, u64, f64)> = None;
        for o in &orients {
            let cp = o.placed(child.info.dims);
            let g = [
                fit(internal.length - clr + 1e-6, cp.length),
                fit(internal.width - clr + 1e-6, cp.width),
                fit(internal.height - clr + 1e-6, cp.height),
            ];
            let n = g[0] as u64 * g[1] as u64 * g[2] as u64;
            if n == 0 {
                continue;
            }
            let sl = fits_grid(cp, g, internal, clr).unwrap_or(f64::INFINITY);
            if best.is_none_or(|b| n > b.1 || (n == b.1 && sl < b.2)) {
                best = Some((
                    Design {
                        grid: g,
                        orient: *o,
                    },
                    n,
                    sl,
                ));
            }
        }
        if let Some((_, n, _)) = best.filter(|b| b.1 > MAX_CASE_COUNT as u64) {
            return Err(format!(
                "{}: er passen {} stuks in {}x{}x{} mm, meer dan de {} per doos die de motor aankan; geef een aantal op.",
                cfg.name,
                crate::util::nl_int(n),
                nl_num(ext.length),
                nl_num(ext.width),
                nl_num(ext.height),
                crate::util::nl_int(MAX_CASE_COUNT as u64)
            ));
        }
        best.map(|b| b.0)
    } else {
        // range / list: the largest allowed count that fits
        counts.iter().rev().find_map(|n| best_for(*n).map(|x| x.0))
    };
    let Some(d) = chosen else {
        msgs.push(msg(
            "warning",
            "caseDoesNotFit",
            format!(
                "{}: de inhoud past niet in {}x{}x{} mm.",
                cfg.name, ext.length, ext.width, ext.height
            ),
        ));
        let g = Grid {
            nx: 1,
            ny: 1,
            nz: 1,
            orient: Orient::UPRIGHT,
            child_placed: child.info.dims,
        };
        return Ok(case_unit(child, cfg, ext, internal, 1, Some(g), false));
    };
    let cp = d.orient.placed(child.info.dims);
    let g = Grid {
        nx: d.grid[0],
        ny: d.grid[1],
        nz: d.grid[2],
        orient: d.orient,
        child_placed: cp,
    };
    // (an explicit grid is at most 1000 per axis, an automatic count at most MAX_CASE_COUNT)
    let n = d.grid[0] as u64 * d.grid[1] as u64 * d.grid[2] as u64;
    let n = u32::try_from(n).map_err(|_| format!("{}: te veel stuks per doos.", cfg.name))?;
    Ok(case_unit(child, cfg, ext, internal, n, Some(g), false))
}

/// Cheap upper-ish estimate of units per pallet for prefiltering designs.
fn estimate(u: &Unit, s: &Settings, p: &pallet::Params) -> f64 {
    let ship = ship_input(u, s);
    let len = p.pallet.length + 2.0 * p.overhang.length;
    let wid = p.pallet.width + 2.0 * p.overhang.width;
    let hload = p.max_height - p.pallet.height;
    let mut best: f64 = 0.0;
    for v in Axis::ALL {
        if !ship.orientations.allows(v) {
            continue;
        }
        let d = Orient {
            vertical: v,
            swapped: false,
        }
        .placed(ship.dims);
        let homog = (fit(len, d.length) * fit(wid, d.width))
            .max(fit(len, d.width) * fit(wid, d.length)) as f64;
        let area = (len * wid / (d.length * d.width)).floor();
        let mut cases = (homog + area) / 2.0 * fit(hload, d.height) as f64;
        if let Some(mw) = p.max_weight {
            if ship.weight > 0.0 {
                cases = cases.min((mw / ship.weight).floor());
            }
        }
        best = best.max(cases * ship.units as f64);
    }
    best
}

fn compactness(u: &Unit) -> f64 {
    // higher is better: fill first, then a cube-ish shape
    let d = u.info.dims;
    let area = 2.0 * (d.length * d.width + d.length * d.height + d.width * d.height);
    let cube = 6.0 * d.volume().powf(2.0 / 3.0) / area.max(1e-9);
    u.info.fill_pct + 5.0 * cube
}

fn board_per_unit(units: &[Unit]) -> f64 {
    units
        .iter()
        .filter_map(|u| u.info.board_m2.map(|b| b / u.info.units.max(1) as f64))
        .sum()
}

fn cmp_cands(a: &ChainCand, b: &ChainCand) -> std::cmp::Ordering {
    let ma = a.eval.as_ref().map(|e| e.metric).unwrap_or(-1.0);
    let mb = b.eval.as_ref().map(|e| e.metric).unwrap_or(-1.0);
    let upa = a.eval.as_ref().map(|e| e.units_pallet).unwrap_or(0);
    let upb = b.eval.as_ref().map(|e| e.units_pallet).unwrap_or(0);
    mb.total_cmp(&ma)
        // neither pallet fits the container (0 per container): the pallet still matters
        .then(if ma == 0.0 && mb == 0.0 {
            upb.cmp(&upa)
        } else {
            std::cmp::Ordering::Equal
        })
        .then(board_per_unit(&a.units).total_cmp(&board_per_unit(&b.units)))
        .then(a.ship().info.weight.total_cmp(&b.ship().info.weight))
        .then(a.ship().info.units.cmp(&b.ship().info.units))
        .then(key_dims(a).cmp(&key_dims(b)))
}

fn key_dims(c: &ChainCand) -> Vec<i64> {
    c.units
        .iter()
        .flat_map(|u| u.info.dims.as_array().map(crate::util::key))
        .collect()
}

/// Builds and (when something must be designed) optimises the chain.
pub struct Designer<'a> {
    pub req: &'a SolveRequest,
    pub settings: &'a Settings,
    pub ev: &'a Evaluator<'a>,
}

impl Designer<'_> {
    fn case_levels(&self) -> Vec<(Level, &CaseSpec)> {
        let mut v = Vec::new();
        if let Some(i) = self.req.inner.as_ref().filter(|c| c.enabled) {
            v.push((Level::Inner, i));
        }
        if let Some(o) = self.req.outer.as_ref().filter(|c| c.enabled) {
            v.push((Level::Outer, o));
        }
        v
    }

    /// Product (+ blister) units.
    fn base_units(&self, msgs: &mut Vec<Message>) -> Result<Vec<Unit>, String> {
        let p = product_unit(&self.req.product, msgs);
        let mut v = vec![p];
        if let Some(b) = self.req.blister.as_ref().filter(|b| b.enabled) {
            let bu = blister_unit(b, &v[0], &self.settings.margins, msgs)?;
            v.push(bu);
        }
        Ok(v)
    }

    /// Rebuild the chain with fixed designs (used by the suggestion search). No evaluation.
    pub fn rebuild(&self, designs: &[Option<Design>]) -> Result<ChainCand, String> {
        let mut msgs = Vec::new();
        let mut units = self.base_units(&mut msgs)?;
        let mut used = Vec::new();
        for (i, (level, spec)) in self.case_levels().into_iter().enumerate() {
            let cfg = case_cfg(level, spec, &self.settings.margins)?;
            let child = units[units.len() - 1].clone();
            let u = match spec.dims {
                Some(d) => {
                    used.push(None);
                    fixed_case(&child, &cfg, d, &mut msgs)?
                }
                None => {
                    let d = designs
                        .get(i)
                        .copied()
                        .flatten()
                        .ok_or("ontwerp ontbreekt")?;
                    used.push(Some(d));
                    designed_case(&child, &cfg, d)
                }
            };
            units.push(u);
        }
        Ok(ChainCand {
            units,
            designs: used,
            eval: None,
        })
    }

    /// Build the chain; design what has no dims.
    pub fn run(&self) -> Result<ChainResult, String> {
        let mut msgs = Vec::new();
        let base = self.base_units(&mut msgs)?;
        let levels = self.case_levels();
        let mut cfgs = Vec::new();
        for (level, spec) in &levels {
            cfgs.push(case_cfg(*level, spec, &self.settings.margins)?);
        }
        let any_designed = levels.iter().any(|(_, s)| s.dims.is_none());
        let mut results = self.search(0, base, vec![], &levels, &cfgs, &mut msgs)?;
        if results.is_empty() {
            return Err("Geen enkele verpakking past op de pallet binnen de eisen.".into());
        }
        results.sort_by(cmp_cands);
        let best = results.remove(0);
        let mut alternatives = Vec::new();
        if any_designed {
            let best_units = best.ship().info.units;
            let mut used_counts = vec![best_units];
            // first distinct counts, then other arrangements
            for c in &results {
                if alternatives.len() >= 5 {
                    break;
                }
                if c.eval.as_ref().is_some_and(|e| e.metric > 0.0)
                    && !used_counts.contains(&c.ship().info.units)
                {
                    used_counts.push(c.ship().info.units);
                    alternatives.push(c.clone());
                }
            }
            for c in &results {
                if alternatives.len() >= 5 {
                    break;
                }
                let dup = alternatives
                    .iter()
                    .any(|a: &ChainCand| key_dims(a) == key_dims(c));
                if !dup && c.eval.as_ref().is_some_and(|e| e.metric > 0.0) {
                    alternatives.push(c.clone());
                }
            }
        }
        Ok(ChainResult {
            best,
            alternatives,
            messages: msgs,
        })
    }

    fn search(
        &self,
        idx: usize,
        prefix: Vec<Unit>,
        designs: Vec<Option<Design>>,
        levels: &[(Level, &CaseSpec)],
        cfgs: &[CaseCfg],
        msgs: &mut Vec<Message>,
    ) -> Result<Vec<ChainCand>, String> {
        let child = prefix[prefix.len() - 1].clone();
        if idx == levels.len() {
            let ship = ship_input(&child, self.settings);
            let eval = self.ev.eval(&ship);
            return Ok(vec![ChainCand {
                units: prefix,
                designs,
                eval,
            }]);
        }
        let cfg = &cfgs[idx];
        let spec = levels[idx].1;
        if let Some(d) = spec.dims {
            let u = fixed_case(&child, cfg, d, msgs)?;
            let mut p = prefix;
            p.push(u);
            let mut ds = designs;
            ds.push(None);
            return self.search(idx + 1, p, ds, levels, cfgs, msgs);
        }
        let (mut cands, within_limits) = design_candidates(&child, cfg, idx + 1 < levels.len());
        if !within_limits && !cands.is_empty() {
            msgs.push(msg(
                "warning",
                "caseLimits",
                format!(
                    "{}: geen ontwerp binnen {} kg, {} mm per zijde en verhouding 1:{}; de grenzen zijn losgelaten.",
                    cfg.name, MAX_CASE_KG, MAX_CASE_SIDE, MAX_CASE_ASPECT
                ),
            ));
        }
        if cands.is_empty() {
            return Err(format!(
                "{}: geen ontwerp mogelijk binnen {} kg en {} mm per zijde; geef een aantal of maten op.",
                cfg.name, MAX_CASE_KG, MAX_CASE_SIDE
            ));
        }
        let top_level = idx + 1 == levels.len();
        let mut picked: Vec<(Design, Unit)> = Vec::new();
        if top_level {
            // prefilter on a cheap estimate, keep the best per count for diversity
            let mut scored: Vec<(f64, usize)> = cands
                .iter()
                .enumerate()
                .map(|(i, (_, u))| (estimate(u, self.settings, &self.ev.params), i))
                .collect();
            scored.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
            let mut take: Vec<usize> = scored.iter().take(24).map(|x| x.1).collect();
            let mut per_count: Vec<u32> = Vec::new();
            for (_, i) in &scored {
                let n = cands[*i].1.info.child_count;
                if !per_count.contains(&n) {
                    per_count.push(n);
                    if !take.contains(i) {
                        take.push(*i);
                    }
                }
            }
            take.sort_unstable();
            for i in take.into_iter().rev() {
                picked.push(cands.swap_remove(i));
            }
            picked.reverse();
            let evaluated: Vec<ChainCand> = picked
                .into_par_iter()
                .map(|(d, u)| {
                    let ship = ship_input(&u, self.settings);
                    let eval = self.ev.eval(&ship);
                    let mut p = prefix.clone();
                    p.push(u);
                    let mut ds = designs.clone();
                    ds.push(Some(d));
                    ChainCand {
                        units: p,
                        designs: ds,
                        eval,
                    }
                })
                .collect();
            return Ok(evaluated);
        }
        // intermediate designed level: best compact design per count, the 6 best counts
        cands.sort_by(|a, b| compactness(&b.1).total_cmp(&compactness(&a.1)));
        let mut per_count: Vec<u32> = Vec::new();
        for (d, u) in cands {
            if per_count.contains(&u.info.child_count) {
                continue;
            }
            per_count.push(u.info.child_count);
            picked.push((d, u));
            if picked.len() >= 6 {
                break;
            }
        }
        let mut out = Vec::new();
        for (d, u) in picked {
            let mut p = prefix.clone();
            p.push(u);
            let mut ds = designs.clone();
            ds.push(Some(d));
            let mut sub_msgs = Vec::new();
            match self.search(idx + 1, p, ds, levels, cfgs, &mut sub_msgs) {
                Ok(v) => out.extend(v),
                Err(_) => continue,
            }
        }
        Ok(out)
    }
}

/// Short Dutch summary of a chain candidate, e.g. "24 per omdoos (4x3x2), 12 x 7 per pallet, 2.016 st/pallet".
pub fn summary(c: &ChainCand) -> String {
    let ship = c.ship();
    let mut s = String::new();
    if ship.info.level != Level::Product {
        s.push_str(&format!(
            "{} per {}",
            ship.info.child_count,
            level_nl(ship.info.level)
        ));
        if let Some(g) = ship.info.grid {
            s.push_str(&format!(" ({}x{}x{})", g.nx, g.ny, g.nz));
        }
        s.push_str(&format!(
            ", {}x{}x{} mm, {} kg",
            r1(ship.info.dims.length),
            r1(ship.info.dims.width),
            r1(ship.info.dims.height),
            r2(ship.info.weight)
        ));
    }
    if let Some(e) = &c.eval {
        if !s.is_empty() {
            s.push_str(", ");
        }
        s.push_str(&format!(
            "{} per pallet = {} st/pallet",
            e.quick.ti_hi,
            crate::util::nl_int(e.units_pallet)
        ));
        if let Some(u) = e.units_container {
            s.push_str(&format!(", {} st/container", crate::util::nl_int(u)));
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn factorisations() {
        assert_eq!(factor3(1), vec![[1, 1, 1]]);
        assert_eq!(factor3(12).len(), 18);
        assert!(factor3(24).contains(&[4, 3, 2]));
    }

    #[test]
    fn rsc_area() {
        // 400 x 300 x 200: (1400 + 35) * 500 = 717500 mm2
        assert!((rsc_board_m2(Dims::new(400.0, 300.0, 200.0)) - 0.7175).abs() < 1e-9);
    }
}
