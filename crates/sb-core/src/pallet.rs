//! Pallet stacking: layer patterns per vertical axis, single and mixed stacks (`14 x 2 + 10 x 3`),
//! weight / layer / count limits with a partial top layer, interlocking (mirrored layers),
//! stability, BCT check, metrics and ranking.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use rayon::prelude::*;

use crate::model::*;
use crate::pattern::{self, LayerSpec, Layout};
use crate::util::{EPS, fit, pct, r1, r2};

/// Board data for the BCT check of the shipping case.
#[derive(Debug, Clone, Copy)]
pub struct Board {
    /// Wall thickness (mm).
    pub t: f64,
    /// Edge crush (kN/m = N/mm).
    pub ect: f64,
}

/// The unit stacked on the pallet (the shipping case).
#[derive(Debug, Clone)]
pub struct CaseInput {
    /// External dims used for stacking (incl. bulge).
    pub dims: Dims,
    /// Gross weight (kg).
    pub weight: f64,
    pub orientations: Orientations,
    /// Products per case.
    pub units: u32,
    /// Product volume inside one case (mm3).
    pub product_volume: f64,
    pub board: Option<Board>,
}

/// Stacking rules.
#[derive(Debug, Clone)]
pub struct Params {
    pub pallet: PalletDef,
    /// Including the pallet.
    pub max_height: f64,
    pub max_weight: Option<f64>,
    pub overhang: Overhang,
    pub max_layers: Option<u32>,
    pub max_count: Option<u32>,
    pub allow_mixed_layers: bool,
    pub allow_mixed_orientation: bool,
    pub gap: f64,
    pub priority: Priority,
    pub top: usize,
    pub five_block: bool,
}

/// Thread-safe memo of layer solves (shared by the chain designer and the suggestion search).
#[derive(Default)]
pub struct Cache {
    layers: Mutex<HashMap<[i64; 6], Arc<Vec<Layout>>>>,
}

impl Cache {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn layer(&self, s: &LayerSpec) -> Arc<Vec<Layout>> {
        use crate::util::key;
        let flags = s.allow_rot as i64 | (s.allow_mixed as i64) << 1 | (s.five_block as i64) << 2;
        let k = [
            key(s.len),
            key(s.wid),
            key(s.a),
            key(s.b),
            key(s.gap),
            flags,
        ];
        if let Some(v) = self.layers.lock().ok().and_then(|m| m.get(&k).cloned()) {
            return v;
        }
        let v = Arc::new(pattern::solve(s));
        if let Ok(mut m) = self.layers.lock() {
            if m.len() > 50_000 {
                m.clear();
            }
            m.insert(k, v.clone());
        }
        v
    }
}

#[derive(Clone)]
struct Cand {
    orient: Orient,
    a: f64,
    b: f64,
    h: f64,
    lay: Arc<Vec<Layout>>,
    idx: usize,
}

impl Cand {
    fn layout(&self) -> &Layout {
        &self.lay[self.idx]
    }
    fn count(&self) -> u32 {
        self.layout().count
    }
}

#[derive(Clone, Debug)]
struct Stack {
    /// (candidate, full layers), bottom first.
    segs: Vec<(usize, u32)>,
    /// Partial top layer: (candidate, boxes).
    partial: Option<(usize, u32)>,
    count: u32,
    height: f64,
    limit: &'static str,
}

impl Stack {
    /// The layer types used, bottom first, including the partial top layer. A stack whose first
    /// layer is already cut by the weight / count limit has no full layers (`segs` is empty) but
    /// still one layer type.
    fn cands(&self) -> Vec<usize> {
        let mut v: Vec<usize> = Vec::with_capacity(self.segs.len() + 1);
        for c in self
            .segs
            .iter()
            .map(|x| x.0)
            .chain(self.partial.map(|x| x.0))
        {
            if !v.contains(&c) {
                v.push(c);
            }
        }
        v
    }

    /// Boxes in the bottom layer (full or partial).
    fn bottom_count(&self, cands: &[Cand]) -> u32 {
        match (self.segs.first(), self.partial) {
            (Some((c, _)), _) => cands[*c].count(),
            (None, Some((_, k))) => k,
            (None, None) => 0,
        }
    }
}

/// Result of the quick evaluation used by the chain designer and the suggestion search.
#[derive(Debug, Clone)]
pub struct Quick {
    pub count: u32,
    pub layers: u32,
    /// Boxes in the bottom layer.
    pub per_layer: u32,
    pub ti_hi: String,
    /// Load height (without pallet).
    pub load_height: f64,
    /// Load bounding box (x, y).
    pub load_xy: [f64; 2],
    pub load_weight: f64,
}

fn carrier(p: &Params) -> (f64, f64) {
    (
        p.pallet.length + 2.0 * p.overhang.length,
        p.pallet.width + 2.0 * p.overhang.width,
    )
}

fn candidates(case: &CaseInput, p: &Params, cache: &Cache) -> Vec<Cand> {
    let (len, wid) = carrier(p);
    let hload = p.max_height - p.pallet.height;
    let mut seen: Vec<(f64, f64, f64)> = Vec::new();
    let mut specs: Vec<(Orient, f64, f64, f64)> = Vec::new();
    for v in Axis::ALL {
        if !case.orientations.allows(v) {
            continue;
        }
        let orient = Orient {
            vertical: v,
            swapped: false,
        };
        let d = orient.placed(case.dims);
        let (a, b, h) = (d.length, d.width, d.height);
        if h > hload + EPS {
            continue;
        }
        let dup = seen.iter().any(|&(x, y, z)| {
            (z - h).abs() < 1e-9
                && (((x - a).abs() < 1e-9 && (y - b).abs() < 1e-9)
                    || ((x - b).abs() < 1e-9 && (y - a).abs() < 1e-9))
        });
        if dup {
            continue;
        }
        seen.push((a, b, h));
        specs.push((orient, a, b, h));
    }
    // the (up to three) layer solves are independent
    let lays: Vec<Arc<Vec<Layout>>> = specs
        .par_iter()
        .map(|&(_, a, b, _)| {
            cache.layer(&LayerSpec {
                len,
                wid,
                a,
                b,
                gap: p.gap.max(0.0),
                allow_rot: true,
                allow_mixed: p.allow_mixed_orientation,
                five_block: p.five_block,
            })
        })
        .collect();
    let mut out = Vec::new();
    for ((orient, a, b, h), lay) in specs.into_iter().zip(lays) {
        for idx in 0..lay.len() {
            if lay[idx].count > 0 {
                out.push(Cand {
                    orient,
                    a,
                    b,
                    h,
                    lay: lay.clone(),
                    idx,
                });
            }
        }
    }
    out
}

/// Apply weight / count limits to a list of full layers (bottom first).
fn finish_stack(
    cands: &[Cand],
    mut segs: Vec<(usize, u32)>,
    w: f64,
    p: &Params,
    mut limit: &'static str,
) -> Option<Stack> {
    segs.retain(|s| s.1 > 0);
    if segs.is_empty() {
        return None;
    }
    let maxw = p.max_weight.unwrap_or(f64::INFINITY);
    let maxc = p.max_count.map(|c| c as u64).unwrap_or(u64::MAX);
    let mut out: Vec<(usize, u32)> = Vec::new();
    let mut count: u64 = 0;
    let mut height = 0.0;
    let mut partial = None;
    'seg: for &(c, n) in &segs {
        let per = cands[c].count() as u64;
        for _ in 0..n {
            let wt_after = (count + per) as f64 * w;
            if wt_after > maxw + 1e-9 || count + per > maxc {
                let room_w = if w > 0.0 {
                    fit(maxw - count as f64 * w + 1e-9, w) as u64
                } else {
                    u64::MAX
                };
                let room_c = maxc.saturating_sub(count);
                let room = room_w.min(room_c).min(per);
                if room > 0 {
                    partial = Some((c, room as u32));
                    count += room;
                    height += cands[c].h;
                }
                limit = if room_w <= room_c {
                    "weight"
                } else {
                    "maxCount"
                };
                break 'seg;
            }
            count += per;
            height += cands[c].h;
            match out.last_mut() {
                Some(last) if last.0 == c => last.1 += 1,
                _ => out.push((c, 1)),
            }
        }
    }
    if count == 0 {
        return None;
    }
    Some(Stack {
        segs: out,
        partial,
        count: count.min(u32::MAX as u64) as u32,
        height,
        limit,
    })
}

fn enumerate(cands: &[Cand], case: &CaseInput, p: &Params) -> Vec<Stack> {
    let hload = p.max_height - p.pallet.height;
    let ml = p.max_layers.unwrap_or(u32::MAX);
    let mut stacks = Vec::new();
    let mut single_best = vec![0u32; cands.len()];
    for (i, c) in cands.iter().enumerate() {
        let nh = fit(hload + EPS, c.h);
        let n = nh.min(ml);
        let limit = if n < nh { "maxLayers" } else { "height" };
        if let Some(s) = finish_stack(cands, vec![(i, n)], case.weight, p, limit) {
            single_best[i] = s.count;
            stacks.push(s);
        }
    }
    if p.allow_mixed_layers {
        for i in 0..cands.len() {
            for j in 0..cands.len() {
                if i == j || (cands[i].h - cands[j].h).abs() < 1e-6 {
                    continue;
                }
                let (ci, cj) = (&cands[i], &cands[j]);
                // bottom = larger coverage (then taller); each unordered pair once
                let ai = ci.count() as f64 * ci.a * ci.b;
                let aj = cj.count() as f64 * cj.a * cj.b;
                let bottom_first = ai > aj + 1e-6
                    || ((ai - aj).abs() <= 1e-6 && (ci.h > cj.h || (ci.h == cj.h && i < j)));
                if !bottom_first {
                    continue;
                }
                let n1max = fit(hload + EPS, ci.h).min(ml);
                for n1 in 1..=n1max {
                    let rem = hload - n1 as f64 * ci.h;
                    let mut n2 = fit(rem + EPS, cj.h);
                    if n1 + n2 > ml {
                        n2 = ml.saturating_sub(n1);
                    }
                    if n2 == 0 {
                        continue;
                    }
                    let raw = n1 as u64 * ci.count() as u64 + n2 as u64 * cj.count() as u64;
                    if raw <= single_best[i].max(single_best[j]) as u64 {
                        continue;
                    }
                    let limit = if n1 + n2 == ml && p.max_layers.is_some() {
                        "maxLayers"
                    } else {
                        "height"
                    };
                    if let Some(s) =
                        finish_stack(cands, vec![(i, n1), (j, n2)], case.weight, p, limit)
                    {
                        if s.count > single_best[i].max(single_best[j]) {
                            stacks.push(s);
                        }
                    }
                }
            }
        }
    }
    stacks
}

fn ti_hi(cands: &[Cand], s: &Stack) -> String {
    let mut parts: Vec<String> = s
        .segs
        .iter()
        .map(|(c, n)| format!("{} x {}", cands[*c].count(), n))
        .collect();
    if let Some((_, k)) = s.partial {
        parts.push(k.to_string());
    }
    parts.join(" + ")
}

fn simple_score(cands: &[Cand], s: &Stack) -> f64 {
    let used = s.cands();
    let mut v = if used.len() <= 1 { 1.0 } else { 0.5 };
    if used.iter().any(|c| cands[*c].layout().mixed_rot) {
        v *= 0.85;
    }
    if used
        .windows(2)
        .any(|w| cands[w[0]].orient.vertical != cands[w[1]].orient.vertical)
    {
        v *= 0.95;
    }
    if s.partial.is_some() {
        v *= 0.9;
    }
    v
}

/// The "smart" ranking value in 0..1: every option within 2% of the best count ranks above all
/// others; among those, simplicity (one layer type, no mixed orientation) decides first, then
/// stability, then count.
pub fn smart_value(count: u32, max_count: u32, simple: f64, stability_pct: f64) -> f64 {
    let max = max_count.max(1) as f64;
    let r = count as f64 / max;
    if r >= 0.98 - 1e-12 {
        0.97 + 0.02 * simple.clamp(0.0, 1.0)
            + 0.005 * (stability_pct / 100.0).clamp(0.0, 1.0)
            + 0.005 * ((r - 0.98) / 0.02).clamp(0.0, 1.0)
    } else {
        0.97 * r
    }
}

fn total_layers(s: &Stack) -> u32 {
    s.segs.iter().map(|x| x.1).sum::<u32>() + s.partial.is_some() as u32
}

/// Upper bound on the cases per pallet any stack of this solver can reach: per orientation the
/// area bound per layer, combined over at most two layer heights (like the enumerator), capped by
/// weight, layers and count. Used to prune the suggestion search.
pub fn upper_bound(case: &CaseInput, p: &Params) -> u64 {
    let (len, wid) = carrier(p);
    let g = p.gap.max(0.0);
    let hload = p.max_height - p.pallet.height;
    let ml = p.max_layers.unwrap_or(u32::MAX);
    let mut types: Vec<(f64, u64)> = Vec::new();
    for v in Axis::ALL {
        if !case.orientations.allows(v) {
            continue;
        }
        let d = Orient {
            vertical: v,
            swapped: false,
        }
        .placed(case.dims);
        if d.height > hload + EPS || !(d.length > 0.0 && d.width > 0.0) {
            continue;
        }
        let ub = ((len + g) * (wid + g) / ((d.length + g) * (d.width + g)) + 1e-9).floor();
        if ub >= 1.0 {
            types.push((d.height, ub.min(1e9) as u64));
        }
    }
    let mut best: u64 = 0;
    for (i, &(h1, c1)) in types.iter().enumerate() {
        let n1max = fit(hload + EPS, h1).min(ml);
        best = best.max(n1max as u64 * c1);
        if !p.allow_mixed_layers {
            continue;
        }
        for (j, &(h2, c2)) in types.iter().enumerate() {
            if i == j {
                continue;
            }
            for n1 in 1..=n1max.min(10_000) {
                let n2 = fit(hload - n1 as f64 * h1 + EPS, h2).min(ml.saturating_sub(n1));
                best = best.max(n1 as u64 * c1 + n2 as u64 * c2);
            }
        }
    }
    if let Some(mw) = p.max_weight {
        if case.weight > 0.0 {
            best = best.min(fit(mw + 1e-9, case.weight) as u64);
        }
    }
    if let Some(mc) = p.max_count {
        best = best.min(mc as u64);
    }
    best
}

/// Fast evaluation: best stack by count (with the smart simplicity bonus), no geometry output.
pub fn quick(case: &CaseInput, p: &Params, cache: &Cache) -> Option<Quick> {
    if !case.dims.is_valid() {
        return None;
    }
    let cands = candidates(case, p, cache);
    let stacks = enumerate(&cands, case, p);
    let maxc = stacks.iter().map(|s| s.count).max()?;
    let smart = p.priority.weight("smart") > 0.0 || p.priority.0.is_empty();
    let value = |s: &Stack| {
        if smart {
            smart_value(s.count, maxc, simple_score(&cands, s), 0.0)
        } else {
            s.count as f64 + 0.01 * simple_score(&cands, s)
        }
    };
    let best = stacks.iter().max_by(|x, y| {
        value(x)
            .total_cmp(&value(y))
            .then(y.height.total_cmp(&x.height))
            .then(ti_hi(&cands, y).cmp(&ti_hi(&cands, x)))
    })?;
    let mut lx: f64 = 0.0;
    let mut ly: f64 = 0.0;
    for c in best.cands() {
        let l = cands[c].layout();
        lx = lx.max(l.span[0]);
        ly = ly.max(l.span[1]);
    }
    Some(Quick {
        count: best.count,
        layers: total_layers(best),
        per_layer: best.bottom_count(&cands),
        ti_hi: ti_hi(&cands, best),
        load_height: best.height,
        load_xy: [lx, ly],
        load_weight: best.count as f64 * case.weight,
    })
}

type Rect = [f64; 4];

fn rects(pat: &LayerPattern, fx: bool, fy: bool) -> Vec<Rect> {
    let mut minx = f64::INFINITY;
    let mut miny = f64::INFINITY;
    let mut maxx = f64::NEG_INFINITY;
    let mut maxy = f64::NEG_INFINITY;
    let size = |p: &Place2| {
        if p.rot {
            (pat.b, pat.a)
        } else {
            (pat.a, pat.b)
        }
    };
    for p in &pat.places {
        let (sx, sy) = size(p);
        minx = minx.min(p.x);
        miny = miny.min(p.y);
        maxx = maxx.max(p.x + sx);
        maxy = maxy.max(p.y + sy);
    }
    let v: Vec<Rect> = pat
        .places
        .iter()
        .map(|p| {
            let (sx, sy) = size(p);
            let x = if fx { minx + maxx - p.x - sx } else { p.x };
            let y = if fy { miny + maxy - p.y - sy } else { p.y };
            [x, y, x + sx, y + sy]
        })
        .collect();
    v
}

/// Can this box take part in a support at all? `supports` needs an overlap of more than 1 mm in
/// x and in y, which a box with a side of 1 mm or less never gives nor gets.
#[inline]
fn can_support(r: &Rect) -> bool {
    r[2] - r[0] > 1.0 && r[3] - r[1] > 1.0
}

/// Number of upper boxes resting on two or more lower boxes (overlap > 1 mm both ways and at
/// least 5% of the upper footprint). Uses a uniform grid over the lower boxes, with the largest
/// box extent per axis as cell size: O(n) for one box size, also for long thin boxes.
fn supported_by_two(lower: &[Rect], upper: &[Rect]) -> u32 {
    let lower: Vec<Rect> = lower.iter().copied().filter(can_support).collect();
    let upper: Vec<&Rect> = upper.iter().filter(|u| can_support(u)).collect();
    if lower.is_empty() || upper.is_empty() {
        return 0;
    }
    let mut minx = f64::INFINITY;
    let mut miny = f64::INFINITY;
    let mut maxx = f64::NEG_INFINITY;
    let mut maxy = f64::NEG_INFINITY;
    let mut cell_x: f64 = 1.0;
    let mut cell_y: f64 = 1.0;
    for r in &lower {
        minx = minx.min(r[0]);
        miny = miny.min(r[1]);
        maxx = maxx.max(r[0]);
        maxy = maxy.max(r[1]);
        cell_x = cell_x.max(r[2] - r[0]);
        cell_y = cell_y.max(r[3] - r[1]);
    }
    let nx = (((maxx - minx) / cell_x).floor() as usize)
        .saturating_add(1)
        .min(1 << 20);
    let ny = (((maxy - miny) / cell_y).floor() as usize)
        .saturating_add(1)
        .min(1 << 20);
    if nx.saturating_mul(ny) > 4 * lower.len() + 64 {
        // degenerate spread: fall back to the plain check
        return upper
            .iter()
            .filter(|u| count_support(lower.iter(), u) >= 2)
            .count() as u32;
    }
    let cell_of = |x: f64, y: f64| -> usize {
        let cx = (((x - minx) / cell_x).floor().max(0.0) as usize).min(nx - 1);
        let cy = (((y - miny) / cell_y).floor().max(0.0) as usize).min(ny - 1);
        cy * nx + cx
    };
    // counting sort of the lower boxes by cell (CSR)
    let mut start = vec![0u32; nx * ny + 1];
    for r in &lower {
        start[cell_of(r[0], r[1]) + 1] += 1;
    }
    for i in 0..nx * ny {
        start[i + 1] += start[i];
    }
    let mut fill = start.clone();
    let mut idx = vec![0u32; lower.len()];
    for (i, r) in lower.iter().enumerate() {
        let c = cell_of(r[0], r[1]);
        idx[fill[c] as usize] = i as u32;
        fill[c] += 1;
    }
    let mut n = 0;
    for u in upper {
        // a lower box overlapping u starts within one cell before u (cell >= its extent)
        let x0 = (((u[0] - cell_x - minx) / cell_x).floor().max(0.0) as usize).min(nx - 1);
        let x1 = (((u[2] - minx) / cell_x).floor().max(0.0) as usize).min(nx - 1);
        let y0 = (((u[1] - cell_y - miny) / cell_y).floor().max(0.0) as usize).min(ny - 1);
        let y1 = (((u[3] - miny) / cell_y).floor().max(0.0) as usize).min(ny - 1);
        let mut k = 0;
        'cells: for cy in y0..=y1 {
            for cx in x0..=x1 {
                let c = cy * nx + cx;
                for &li in &idx[start[c] as usize..start[c + 1] as usize] {
                    if supports(&lower[li as usize], u) {
                        k += 1;
                        if k >= 2 {
                            break 'cells;
                        }
                    }
                }
            }
        }
        if k >= 2 {
            n += 1;
        }
    }
    n
}

#[inline]
fn supports(r: &Rect, u: &Rect) -> bool {
    let ox = u[2].min(r[2]) - u[0].max(r[0]);
    let oy = u[3].min(r[3]) - u[1].max(r[1]);
    ox > 1.0 && oy > 1.0 && ox * oy >= 0.05 * (u[2] - u[0]) * (u[3] - u[1])
}

fn count_support<'a>(lower: impl Iterator<Item = &'a Rect>, u: &Rect) -> u32 {
    let mut k = 0;
    for r in lower {
        if supports(r, u) {
            k += 1;
            if k >= 2 {
                break;
            }
        }
    }
    k
}

/// McKee BCT of the bottom case (kgf) and the safety factor that applies.
/// BCT[N] = 5.87 * ECT[N/mm] * sqrt(t[mm] * Z[mm]), Z = perimeter of the case footprint.
fn bct(board: Board, bottom: &LayerPattern, stability: f64) -> (f64, f64) {
    let z = 2.0 * (bottom.a + bottom.b);
    let mut bct_n = 5.87 * board.ect * (board.t * z).max(0.0).sqrt();
    if bottom.orient.vertical != Axis::Height {
        // flutes horizontal: a case on its side carries roughly half
        bct_n *= 0.5;
    }
    // interlocked stacks lose ~20-40% strength -> larger safety factor
    let sf = if stability >= 50.0 { 4.0 } else { 3.0 };
    (bct_n / 9.80665, sf)
}

fn layer_pattern(
    c: &Cand,
    places: &[Place2],
    kind: PatternKind,
    pallet: &PalletDef,
) -> LayerPattern {
    let l = c.layout();
    // span of this (possibly partial) set
    let mut minx = f64::INFINITY;
    let mut miny = f64::INFINITY;
    let mut maxx = f64::NEG_INFINITY;
    let mut maxy = f64::NEG_INFINITY;
    for p in places {
        let (sx, sy) = if p.rot { (c.b, c.a) } else { (c.a, c.b) };
        minx = minx.min(p.x);
        miny = miny.min(p.y);
        maxx = maxx.max(p.x + sx);
        maxy = maxy.max(p.y + sy);
    }
    // centre the full pattern on the pallet; partial layers keep the full pattern's positions
    let ox = (pallet.length - l.span[0]) / 2.0;
    let oy = (pallet.width - l.span[1]) / 2.0;
    let places: Vec<Place2> = places
        .iter()
        .map(|p| Place2 {
            x: r3(p.x + ox),
            y: r3(p.y + oy),
            rot: p.rot,
        })
        .collect();
    let count = places.len() as u32;
    let span = if count > 0 {
        [r3(maxx - minx), r3(maxy - miny)]
    } else {
        [0.0, 0.0]
    };
    LayerPattern {
        kind,
        orient: c.orient,
        a: c.a,
        b: c.b,
        height: c.h,
        places,
        count,
        span,
        area_pct: r1(pct(count as f64 * c.a * c.b, pallet.length * pallet.width)),
    }
}

fn r3(x: f64) -> f64 {
    crate::util::r3(x)
}

struct Built {
    sol: PalletSolution,
    simple: f64,
    mixed_layer: bool,
}

fn build(cands: &[Cand], s: &Stack, case: &CaseInput, p: &Params) -> Built {
    let pallet = &p.pallet;
    let mut patterns: Vec<LayerPattern> = Vec::new();
    let mut pat_of_cand: HashMap<usize, u32> = HashMap::new();
    let mut layers: Vec<u32> = Vec::new();
    for &(c, n) in &s.segs {
        let idx = *pat_of_cand.entry(c).or_insert_with(|| {
            let l = cands[c].layout();
            patterns.push(layer_pattern(&cands[c], &l.places, l.kind, pallet));
            (patterns.len() - 1) as u32
        });
        for _ in 0..n {
            layers.push(idx);
        }
    }
    if let Some((c, k)) = s.partial {
        let l = cands[c].layout();
        let k = (k as usize).min(l.places.len());
        patterns.push(layer_pattern(&cands[c], &l.places[..k], l.kind, pallet));
        layers.push((patterns.len() - 1) as u32);
    }

    // interlock: choose flips greedily layer by layer
    let flips = [(false, false), (true, false), (false, true), (true, true)];
    let mut rect_cache: HashMap<(u32, usize), Vec<Rect>> = HashMap::new();
    let mut sup_cache: HashMap<(u32, usize, u32, usize), u32> = HashMap::new();
    let mut stack = Vec::with_capacity(layers.len());
    let mut z = 0.0;
    let mut prev: Option<(u32, usize)> = None;
    let mut supported_total = 0u64;
    let mut upper_total = 0u64;
    for &pi in &layers {
        let mut chosen = 0usize;
        if let Some((pp, pf)) = prev {
            let mut best = None::<u32>;
            for (fi, _) in flips.iter().enumerate() {
                let key = (pp, pf, pi, fi);
                let v = if let Some(v) = sup_cache.get(&key) {
                    *v
                } else {
                    let lo = rect_cache
                        .entry((pp, pf))
                        .or_insert_with(|| rects(&patterns[pp as usize], flips[pf].0, flips[pf].1))
                        .clone();
                    let up = rect_cache
                        .entry((pi, fi))
                        .or_insert_with(|| rects(&patterns[pi as usize], flips[fi].0, flips[fi].1));
                    let v = supported_by_two(&lo, up);
                    sup_cache.insert(key, v);
                    v
                };
                if best.is_none_or(|b| v > b) {
                    best = Some(v);
                    chosen = fi;
                }
            }
            supported_total += best.unwrap_or(0) as u64;
            upper_total += patterns[pi as usize].count as u64;
        }
        stack.push(StackLayer {
            pattern: pi,
            z: r3(z),
            flip_x: flips[chosen].0,
            flip_y: flips[chosen].1,
        });
        z += patterns[pi as usize].height;
        prev = Some((pi, chosen));
    }
    let stability = if upper_total > 0 {
        pct(supported_total as f64, upper_total as f64)
    } else {
        0.0
    };

    let count = s.count;
    let units = count as u64 * case.units as u64;
    let load_weight = count as f64 * case.weight;
    let (len, wid) = carrier(p);
    let hload = p.max_height - pallet.height;
    let mut lx: f64 = 0.0;
    let mut ly: f64 = 0.0;
    for pt in &patterns {
        lx = lx.max(pt.span[0]);
        ly = ly.max(pt.span[1]);
    }
    let load_dims = Dims::new(r3(lx), r3(ly), r3(s.height));
    let case_vol = case.dims.volume();
    let product_vol = case.product_volume * count as f64;
    let volume_eff = pct(product_vol, len * wid * hload);
    let fill = pct(case_vol * count as f64, lx * ly * s.height);
    let bottom = &patterns[layers[0] as usize];
    let area_eff = bottom.area_pct;
    let used_cands = s.cands();
    let mixed_layer = used_cands.iter().any(|c| cands[*c].layout().mixed_rot);
    let mixed_axes = used_cands
        .windows(2)
        .any(|w| cands[w[0]].orient.vertical != cands[w[1]].orient.vertical);
    let layer_types = used_cands.len() as u32;

    let bct_check = case.board.map(|b| {
        let (bct_kg, sf) = bct(b, bottom, stability);
        let bottom_weight = bottom.count as f64 * case.weight;
        let load_on_bottom = if bottom.count > 0 {
            (load_weight - bottom_weight) / bottom.count as f64
        } else {
            0.0
        };
        BctCheck {
            bct_kg: r1(bct_kg),
            load_kg: r1(load_on_bottom),
            safety_factor: sf,
            ok: bct_kg / sf >= load_on_bottom - 1e-9,
        }
    });

    let mut tags = Vec::new();
    if layer_types == 1 {
        tags.push("Eén patroon".to_string());
    } else {
        tags.push("Gemengde lagen".to_string());
    }
    if stability >= 50.0 {
        tags.push("In verband".to_string());
    } else if layers.len() > 1 && stability < 10.0 {
        tags.push("Kolomstapeling".to_string());
    }
    if mixed_layer {
        tags.push("Gemengde oriëntatie".to_string());
    }
    if used_cands
        .iter()
        .any(|c| cands[*c].orient.vertical != Axis::Height)
    {
        tags.push("Gekanteld".to_string());
    } else {
        tags.push("Rechtop".to_string());
    }
    match s.limit {
        "weight" => tags.push("Gewichtslimiet".to_string()),
        "maxLayers" => tags.push("Max lagen".to_string()),
        "maxCount" => tags.push("Max aantal bereikt".to_string()),
        _ => {}
    }
    if 100.0 - volume_eff < 10.0 {
        tags.push("Weinig lucht".to_string());
    }
    if let Some(b) = &bct_check {
        if !b.ok {
            tags.push("BCT te laag".to_string());
        }
    }
    if (p.overhang.length > 0.0 || p.overhang.width > 0.0)
        && (lx > pallet.length + 1e-6 || ly > pallet.width + 1e-6)
    {
        tags.push("Overstek".to_string());
    }

    let sol = PalletSolution {
        rank: 0,
        score: 0.0,
        count,
        units,
        ti_hi: ti_hi(cands, s),
        layers: layers.len() as u32,
        patterns,
        stack,
        pallet: pallet.clone(),
        load_dims,
        total_height: r3(pallet.height + s.height),
        load_weight: r2(load_weight),
        total_weight: r2(load_weight + pallet.weight),
        volume_eff_pct: r1(volume_eff),
        air_pct: r1(100.0 - volume_eff),
        fill_of_stack_pct: r1(fill),
        area_eff_pct: area_eff,
        stability_pct: r1(stability),
        layer_types,
        mixed_orientation: mixed_layer || mixed_axes,
        limit: s.limit.to_string(),
        bct: bct_check,
        tags,
    };
    Built {
        sol,
        simple: simple_score(cands, s),
        mixed_layer,
    }
}

/// Full solve: ranked, deduplicated pallet options (best first).
pub fn solve(case: &CaseInput, p: &Params, cache: &Cache) -> Vec<PalletSolution> {
    // (written so that NaN heights also return nothing)
    if !case.dims.is_valid()
        || p.max_height.partial_cmp(&p.pallet.height) != Some(std::cmp::Ordering::Greater)
    {
        return vec![];
    }
    let cands = candidates(case, p, cache);
    let mut stacks = enumerate(&cands, case, p);
    if stacks.is_empty() {
        return vec![];
    }
    // pre-selection: all single-type stacks + the best mixed stacks by count
    stacks.sort_by(|x, y| {
        y.count
            .cmp(&x.count)
            .then(x.cands().len().cmp(&y.cands().len()))
            .then(x.height.total_cmp(&y.height))
            .then(ti_hi(&cands, x).cmp(&ti_hi(&cands, y)))
    });
    let keep = (p.top.max(1) * 3).max(10);
    // (a stack cut by the weight / count limit inside its first layer has no full layer at all)
    let mut chosen: Vec<&Stack> = stacks.iter().filter(|s| s.cands().len() <= 1).collect();
    for s in stacks.iter().filter(|s| s.cands().len() > 1) {
        if chosen.len() >= keep {
            break;
        }
        chosen.push(s);
    }
    let mut built: Vec<Built> = chosen
        .par_iter()
        .map(|s| build(&cands, s, case, p))
        .collect();

    // scoring
    let maxc = built.iter().map(|b| b.sol.count).max().unwrap_or(1).max(1) as f64;
    let max_eff = built
        .iter()
        .map(|b| b.sol.volume_eff_pct)
        .fold(0.0, f64::max)
        .max(1e-9);
    let min_h = built
        .iter()
        .map(|b| b.sol.total_height)
        .fold(f64::INFINITY, f64::min);
    let weights: Vec<(String, f64)> = p
        .priority
        .0
        .iter()
        .filter(|(_, w)| w.is_finite() && **w > 0.0)
        .map(|(k, w)| (k.clone(), *w))
        .collect();
    let weights = if weights.is_empty() {
        vec![("smart".to_string(), 1.0)]
    } else {
        weights
    };
    for b in &mut built {
        let s = &b.sol;
        let c_count = s.count as f64 / maxc;
        let c_stab = s.stability_pct / 100.0;
        let c_gaps = s.fill_of_stack_pct / 100.0;
        let smart = smart_value(s.count, maxc as u32, b.simple, s.stability_pct);
        let mut num = 0.0;
        let mut den = 0.0;
        for (k, w) in &weights {
            let c = match k.as_str() {
                "smart" => smart,
                "count" | "cost" => c_count,
                "air" => s.volume_eff_pct / max_eff,
                "gaps" => c_gaps,
                "stability" => c_stab,
                "simple" => b.simple * if b.mixed_layer { 0.9 } else { 1.0 },
                "low" => {
                    if s.total_height > 0.0 {
                        min_h / s.total_height
                    } else {
                        0.0
                    }
                }
                "board" => 1.0,
                _ => smart,
            };
            num += w * c;
            den += w;
        }
        b.sol.score = if den > 0.0 { num / den } else { smart };
    }
    built.sort_by(|x, y| {
        y.sol
            .score
            .total_cmp(&x.sol.score)
            .then(y.sol.count.cmp(&x.sol.count))
            .then(y.sol.stability_pct.total_cmp(&x.sol.stability_pct))
            .then(x.sol.total_height.total_cmp(&y.sol.total_height))
            .then(x.sol.ti_hi.cmp(&y.sol.ti_hi))
    });
    // dedupe identical results
    let mut out: Vec<PalletSolution> = Vec::new();
    let max_count = maxc as u32;
    for b in built {
        let s = b.sol;
        let dup = out.iter().any(|o| {
            o.count == s.count
                && o.ti_hi == s.ti_hi
                && (o.total_height - s.total_height).abs() < 0.5
                && o.layer_types == s.layer_types
                && (o.stability_pct - s.stability_pct).abs() < 0.5
                && o.mixed_orientation == s.mixed_orientation
        });
        if dup {
            continue;
        }
        out.push(s);
        if out.len() >= p.top.max(1) {
            break;
        }
    }
    for (i, s) in out.iter_mut().enumerate() {
        s.rank = i as u32 + 1;
        s.score = crate::util::round_to(s.score, 4);
        if s.count == max_count {
            s.tags.insert(0, "Maximaal aantal".to_string());
        }
    }
    out
}

/// Geometry check of a pallet solution (used by tests and debug builds): every box inside the
/// pallet + overhang, no overlaps per layer (after mirroring), height and weight within limits.
pub fn verify(
    s: &PalletSolution,
    max_height: f64,
    max_weight: Option<f64>,
    overhang: Overhang,
) -> Result<(), String> {
    let len = s.pallet.length + 2.0 * overhang.length;
    let wid = s.pallet.width + 2.0 * overhang.width;
    for (li, layer) in s.stack.iter().enumerate() {
        let pat = s
            .patterns
            .get(layer.pattern as usize)
            .ok_or(format!("layer {li}: bad pattern index"))?;
        let rs = rects(pat, layer.flip_x, layer.flip_y);
        for r in &rs {
            if r[0] < -overhang.length - 1e-3
                || r[1] < -overhang.width - 1e-3
                || r[2] > s.pallet.length + overhang.length + 1e-3
                || r[3] > s.pallet.width + overhang.width + 1e-3
            {
                return Err(format!(
                    "layer {li}: box {:?} outside pallet {}x{} (+overhang)",
                    r, len, wid
                ));
            }
        }
        let places: Vec<Place2> = rs
            .iter()
            .map(|r| Place2 {
                x: r[0],
                y: r[1],
                rot: (r[2] - r[0] - pat.a).abs() > 1e-6,
            })
            .collect();
        if let Some((i, j)) = pattern::find_overlap(&places, pat.a, pat.b) {
            return Err(format!("layer {li}: boxes {i} and {j} overlap"));
        }
    }
    let h: f64 = s
        .stack
        .iter()
        .map(|l| s.patterns[l.pattern as usize].height)
        .sum();
    if s.pallet.height + h > max_height + 1e-6 {
        return Err(format!(
            "height {} > max {}",
            s.pallet.height + h,
            max_height
        ));
    }
    if let Some(mw) = max_weight {
        if s.load_weight > mw + 0.01 {
            return Err(format!("weight {} > max {}", s.load_weight, mw));
        }
    }
    let n: u32 = s
        .stack
        .iter()
        .map(|l| s.patterns[l.pattern as usize].count)
        .sum();
    if n != s.count {
        return Err(format!("count {} != sum of layers {}", s.count, n));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::presets;

    fn params(max_h: f64) -> Params {
        Params {
            pallet: presets::find_pallet("EUR").unwrap(),
            max_height: max_h,
            max_weight: Some(1500.0),
            overhang: Overhang::default(),
            max_layers: None,
            max_count: None,
            allow_mixed_layers: true,
            allow_mixed_orientation: true,
            gap: 0.0,
            priority: Priority::default(),
            top: 5,
            five_block: true,
        }
    }

    fn case(l: f64, w: f64, h: f64, kg: f64) -> CaseInput {
        let dims = Dims::new(l, w, h);
        CaseInput {
            dims,
            weight: kg,
            orientations: Orientations::ALL,
            units: 1,
            product_volume: dims.volume(),
            board: None,
        }
    }

    #[test]
    fn knuffel_58() {
        let cache = Cache::new();
        let p = params(1800.0);
        let sols = solve(&case(385.0, 285.0, 230.0, 6.4), &p, &cache);
        assert!(sols[0].count >= 58, "{}", sols[0].count);
        for s in &sols {
            verify(s, 1800.0, Some(1500.0), Overhang::default()).unwrap();
        }
    }

    #[test]
    fn weight_limit_partial_layer() {
        let cache = Cache::new();
        let mut p = params(1800.0);
        p.max_weight = Some(300.0);
        let sols = solve(&case(385.0, 285.0, 230.0, 6.4), &p, &cache);
        assert_eq!(sols[0].count, 46); // 300 / 6.4 = 46.9
        assert_eq!(sols[0].limit, "weight");
        verify(&sols[0], 1800.0, Some(300.0), Overhang::default()).unwrap();
    }

    #[test]
    fn limit_inside_the_first_layer() {
        // 113 kg / 8 kg = 14 boxes, less than one layer: the stack has no full layer, only a
        // partial one (this used to give "nothing fits")
        let cache = Cache::new();
        let mut p = params(1800.0);
        p.max_weight = Some(113.0);
        let upright = CaseInput {
            orientations: Orientations::UPRIGHT,
            ..case(367.0, 159.0, 209.0, 8.0)
        };
        let sols = solve(&upright, &p, &cache);
        assert!(!sols.is_empty());
        assert_eq!(
            (sols[0].count, sols[0].layers, sols[0].layer_types),
            (14, 1, 1)
        );
        assert_eq!(sols[0].limit, "weight");
        verify(&sols[0], 1800.0, Some(113.0), Overhang::default()).unwrap();
        let q = quick(&upright, &p, &cache).unwrap();
        assert_eq!((q.count, q.layers, q.per_layer), (14, 1, 14));
        assert!(q.load_xy[0] > 0.0 && q.load_xy[1] > 0.0);
        // same with a count limit
        let mut p = params(1800.0);
        p.max_count = Some(5);
        let sols = solve(&upright, &p, &cache);
        assert_eq!(
            (sols[0].count, sols[0].layers, sols[0].limit.as_str()),
            (5, 1, "maxCount")
        );
    }

    /// Rectangles of a layer pattern given as (x, y, rot) with box size a x b.
    fn layer(a: f64, b: f64, places: &[(f64, f64, bool)]) -> Vec<Rect> {
        places
            .iter()
            .map(|&(x, y, rot)| {
                let (sx, sy) = if rot { (b, a) } else { (a, b) };
                [x, y, x + sx, y + sy]
            })
            .collect()
    }

    #[test]
    fn support_grid_matches_the_plain_check() {
        // the per-axis grid must count exactly what the O(n*m) check counts
        let brute = |lo: &[Rect], up: &[Rect]| {
            up.iter()
                .filter(|u| count_support(lo.iter(), u) >= 2)
                .count() as u32
        };
        let mut seed: u64 = 7;
        let mut rnd = || {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (seed >> 33) as f64 / (1u64 << 31) as f64
        };
        for _ in 0..200 {
            let a = 2.0 + rnd() * 300.0;
            let b = 0.5 + rnd() * 60.0;
            let mut lo = Vec::new();
            let mut up = Vec::new();
            for (v, shift) in [(&mut lo, 0.0), (&mut up, rnd() * a)] {
                let mut y = 0.0;
                while y < 800.0 {
                    let rot = rnd() < 0.3;
                    let (sx, sy) = if rot { (b, a) } else { (a, b) };
                    let mut x = shift * rnd();
                    while x + sx <= 1200.0 {
                        v.push((x, y, rot));
                        x += sx;
                    }
                    y += sy;
                }
            }
            let (lo, up) = (layer(a, b, &lo), layer(a, b, &up));
            assert_eq!(supported_by_two(&lo, &up), brute(&lo, &up), "{a} x {b}");
        }
    }

    #[test]
    fn thin_boxes_keep_the_stability_check_fast() {
        // review E9: boxes thinner than 1 mm can never support (overlap > 1 mm both ways), and
        // long thin boxes all fell into a few grid cells: O(n^2) per flip, 2.8 s for 100x100x0.1
        // and 15 s for 1000x100x0.012
        let cache = Cache::new();
        let p = params(1800.0);
        for (l, w, h) in [
            (100.0, 100.0, 0.1),
            (1000.0, 100.0, 0.012),
            (300.0, 200.0, 2.0),
        ] {
            let t = std::time::Instant::now();
            let sols = solve(&case(l, w, h, 0.0001), &p, &cache);
            assert!(!sols.is_empty());
            if !cfg!(debug_assertions) {
                let ms = t.elapsed().as_millis();
                assert!(ms < 1000, "{l}x{w}x{h}: {ms} ms");
            }
        }
        // a 2 mm board standing on its 300 mm edge still interlocks correctly
        let lo = layer(300.0, 2.0, &[(0.0, 0.0, false), (300.0, 0.0, false)]);
        let up = layer(300.0, 2.0, &[(150.0, 0.0, false)]);
        assert_eq!(supported_by_two(&lo, &up), 1);
        let thin = layer(300.0, 0.5, &[(0.0, 0.0, false), (300.0, 0.0, false)]);
        let up = layer(300.0, 0.5, &[(150.0, 0.0, false)]);
        assert_eq!(supported_by_two(&thin, &up), 0);
    }
}
