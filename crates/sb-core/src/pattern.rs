//! 2D layer patterns: identical rectangles `a x b` on a rectangular carrier `len x wid`.
//!
//! * homogeneous patterns (all boxes the same way, both rotations tried);
//! * exact guillotine dynamic programming over *raster points* (all combinations `i*a + j*b`,
//!   Herz' normal patterns) with memoised sub-rectangles;
//! * first-order non-guillotine **5-block** patterns on top of the DP table (for layers up to
//!   ~250 boxes);
//! * for many tiny items (raster points explode) a graceful fallback: a coarse raster DP plus an
//!   exact three-stage *slab -> row -> box* knapsack. The coarse DP is held to the same work
//!   budget as the exact one (thinned when one side is tiny, e.g. a sheet on its edge), so a
//!   layer solve stays in the milliseconds.
//!
//! A gap between boxes is handled with the usual trick: every box and the carrier grow by `gap`.
//! Placements are lower-left corners relative to the carrier origin, normalised so that the
//! smallest x and y are 0 (the caller centres the pattern on the pallet).

use crate::model::{PatternKind, Place2};
use crate::util::{EPS, fit};

/// What to solve.
#[derive(Debug, Clone, Copy)]
pub struct LayerSpec {
    /// Usable carrier length (x), including overhang on both sides.
    pub len: f64,
    /// Usable carrier width (y).
    pub wid: f64,
    /// Box size along x when not rotated.
    pub a: f64,
    /// Box size along y when not rotated.
    pub b: f64,
    /// Gap between neighbouring boxes.
    pub gap: f64,
    /// Boxes may be turned 90 degrees on the floor.
    pub allow_rot: bool,
    /// Rotated and non-rotated boxes may be mixed in one layer.
    pub allow_mixed: bool,
    /// Try first-order non-guillotine (5-block) patterns.
    pub five_block: bool,
}

/// A solved layer.
#[derive(Debug, Clone)]
pub struct Layout {
    pub kind: PatternKind,
    pub places: Vec<Place2>,
    pub count: u32,
    /// Bounding box of the boxes (x, y).
    pub span: [f64; 2],
    pub mixed_rot: bool,
}

/// Refuse layers with more boxes than this (the JSON would be absurd).
pub const MAX_BOXES_PER_LAYER: f64 = 100_000.0;
/// Max work units for the exact guillotine DP: nx * ny * (nx + ny) / 2.
const DP_BUDGET: f64 = 6.0e6;
/// Raster size per axis for the coarse fallback DP.
const NMAX_COARSE: usize = 120;
/// Max raster cells (nx * ny) for the 5-block search.
const FIVE_BLOCK_MAX_CELLS: usize = 2600;
/// 5-block is only tried for layers up to this many boxes.
const FIVE_BLOCK_MAX_COUNT: u64 = 260;
/// Max raster points we are willing to enumerate exactly.
const ENUM_LIMIT: usize = 6000;

/// Solve one layer. Returns the best pattern first and, when different, the best homogeneous
/// (one-direction) pattern as a simpler alternative. Empty when nothing fits or the input is bad.
pub fn solve(spec: &LayerSpec) -> Vec<Layout> {
    let s = *spec;
    let ok = |v: f64| v.is_finite() && v > 0.0;
    if !(ok(s.len) && ok(s.wid) && ok(s.a) && ok(s.b) && s.gap.is_finite() && s.gap >= 0.0) {
        return vec![];
    }
    let ea = s.a + s.gap;
    let eb = s.b + s.gap;
    let el = s.len + s.gap;
    let ew = s.wid + s.gap;
    if el * ew / (ea * eb) > MAX_BOXES_PER_LAYER {
        return vec![];
    }
    let g = Geo {
        ea,
        eb,
        a: s.a,
        b: s.b,
    };

    let homog = homogeneous(&g, el, ew, s.allow_rot);
    if !s.allow_rot || !s.allow_mixed {
        return homog.into_iter().collect();
    }
    let ub = area_bound(el, ew, ea, eb);
    if let Some(h) = &homog {
        if h.count as u64 >= ub {
            return vec![h.clone()];
        }
    }
    let best = general(&g, el, ew, ub, s.five_block);
    let mut out = Vec::with_capacity(2);
    match (best, homog) {
        (Some(b), Some(h)) => {
            if h.count >= b.count {
                out.push(h);
            } else {
                out.push(b);
                out.push(h);
            }
        }
        (Some(b), None) => out.push(b),
        (None, Some(h)) => out.push(h),
        (None, None) => {}
    }
    out
}

/// Check a layout: no overlaps, everything inside `len x wid` (placements as given).
pub fn check(places: &[Place2], a: f64, b: f64, len: f64, wid: f64) -> Result<(), String> {
    for (i, p) in places.iter().enumerate() {
        let (sx, sy) = if p.rot { (b, a) } else { (a, b) };
        if p.x < -1e-6 || p.y < -1e-6 || p.x + sx > len + 1e-6 || p.y + sy > wid + 1e-6 {
            return Err(format!(
                "box {i} at ({:.2},{:.2}) outside {len}x{wid}",
                p.x, p.y
            ));
        }
    }
    if let Some((i, j)) = find_overlap(places, a, b) {
        return Err(format!("boxes {i} and {j} overlap"));
    }
    Ok(())
}

/// First pair of overlapping boxes, if any (sweep over x).
pub fn find_overlap(places: &[Place2], a: f64, b: f64) -> Option<(usize, usize)> {
    let mut idx: Vec<usize> = (0..places.len()).collect();
    idx.sort_by(|&i, &j| places[i].x.total_cmp(&places[j].x));
    let size = |p: &Place2| if p.rot { (b, a) } else { (a, b) };
    for (n, &i) in idx.iter().enumerate() {
        let p = places[i];
        let (sx, sy) = size(&p);
        for &j in &idx[n + 1..] {
            let q = places[j];
            if q.x >= p.x + sx - 1e-6 {
                break;
            }
            let (_, qy) = size(&q);
            if q.y < p.y + sy - 1e-6 && p.y < q.y + qy - 1e-6 {
                return Some((i.min(j), i.max(j)));
            }
        }
    }
    None
}

// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy)]
struct Geo {
    /// Effective (gap-inflated) sizes.
    ea: f64,
    eb: f64,
    /// Real sizes (for spans).
    a: f64,
    b: f64,
}

fn area_bound(l: f64, w: f64, a: f64, b: f64) -> u64 {
    let v = (l * w / (a * b) + 1e-9).floor();
    if v.is_finite() && v > 0.0 {
        v as u64
    } else {
        0
    }
}

fn homog_count(g: &Geo, w: f64, h: f64, rot_ok: bool) -> (u64, bool) {
    let n0 = fit(w, g.ea) as u64 * fit(h, g.eb) as u64;
    let n1 = if rot_ok {
        fit(w, g.eb) as u64 * fit(h, g.ea) as u64
    } else {
        0
    };
    if n1 > n0 { (n1, true) } else { (n0, false) }
}

fn grid_fill(g: &Geo, w: f64, h: f64, rot: bool, ox: f64, oy: f64, out: &mut Vec<Place2>) -> u32 {
    let (sx, sy) = if rot { (g.eb, g.ea) } else { (g.ea, g.eb) };
    let nx = fit(w, sx);
    let ny = fit(h, sy);
    for i in 0..nx {
        for j in 0..ny {
            out.push(Place2 {
                x: ox + i as f64 * sx,
                y: oy + j as f64 * sy,
                rot,
            });
        }
    }
    nx * ny
}

fn homogeneous(g: &Geo, l: f64, w: f64, rot_ok: bool) -> Option<Layout> {
    let (n, rot) = homog_count(g, l, w, rot_ok);
    if n == 0 {
        return None;
    }
    let mut places = Vec::with_capacity(n as usize);
    grid_fill(g, l, w, rot, 0.0, 0.0, &mut places);
    Some(finish(g, places, PatternKind::Column))
}

fn finish(g: &Geo, mut places: Vec<Place2>, kind: PatternKind) -> Layout {
    let mut minx = f64::INFINITY;
    let mut miny = f64::INFINITY;
    let mut maxx = f64::NEG_INFINITY;
    let mut maxy = f64::NEG_INFINITY;
    let mut any_rot = false;
    let mut any_norm = false;
    for p in &places {
        let (sx, sy) = if p.rot { (g.b, g.a) } else { (g.a, g.b) };
        minx = minx.min(p.x);
        miny = miny.min(p.y);
        maxx = maxx.max(p.x + sx);
        maxy = maxy.max(p.y + sy);
        if p.rot {
            any_rot = true;
        } else {
            any_norm = true;
        }
    }
    if places.is_empty() {
        return Layout {
            kind,
            places,
            count: 0,
            span: [0.0, 0.0],
            mixed_rot: false,
        };
    }
    for p in &mut places {
        p.x -= minx;
        p.y -= miny;
    }
    // Deterministic order: by y then x (row-wise from the front-left corner).
    places.sort_by(|p, q| p.y.total_cmp(&q.y).then(p.x.total_cmp(&q.x)));
    let count = places.len() as u32;
    Layout {
        kind,
        places,
        count,
        span: [maxx - minx, maxy - miny],
        mixed_rot: any_rot && any_norm,
    }
}

// ------------------------------------------------------------------ raster points

/// All `i*a + j*b <= limit`, sorted, deduplicated; `None` when there would be too many.
fn raster_full(limit: f64, a: f64, b: f64, cap: usize) -> Option<Vec<f64>> {
    let (big, small) = if a >= b { (a, b) } else { (b, a) };
    let imax = fit(limit, big) as usize;
    let jmax = fit(limit, small) as usize;
    if (imax + 1).saturating_mul(jmax + 1) > cap.saturating_mul(8) {
        return None;
    }
    let mut v = Vec::new();
    for i in 0..=imax {
        let base = i as f64 * big;
        let rem = limit - base;
        let jm = fit(rem + EPS, small);
        for j in 0..=jm {
            v.push(base + j as f64 * small);
        }
    }
    v.sort_by(f64::total_cmp);
    v.dedup_by(|x, y| (*x - *y).abs() < 1e-7);
    v.retain(|x| *x <= limit + EPS);
    if v.len() > cap { None } else { Some(v) }
}

/// Largest `i*a + j*b <= t`.
fn raster_max_le(t: f64, a: f64, b: f64) -> f64 {
    let (big, small) = if a >= b { (a, b) } else { (b, a) };
    let imax = fit(t + EPS, big).min(200_000);
    let mut best = 0.0f64;
    for i in 0..=imax {
        let base = i as f64 * big;
        let rem = t - base;
        if rem < -EPS {
            break;
        }
        let v = base + fit(rem + EPS, small) as f64 * small;
        if v > best {
            best = v;
            if t - best < EPS {
                break;
            }
        }
    }
    best
}

/// Coarse raster: exact small values (at most `max_exact` of them) plus `n` snapped values over
/// the full range. Any subset of raster points that contains 0 gives valid patterns.
fn raster_coarse(limit: f64, a: f64, b: f64, n: usize, max_exact: usize) -> Vec<f64> {
    let (big, small) = if a >= b { (a, b) } else { (b, a) };
    let cap = (2.0 * big + small).min(limit);
    let mut v = raster_full(cap, a, b, 4000).unwrap_or_else(|| vec![0.0]);
    if v.len() > max_exact {
        // an even selection (from 0) plus the multiples of the larger side, the natural cuts
        let step = v.len().div_ceil(max_exact.saturating_sub(2).max(1));
        let mut t: Vec<f64> = v.iter().step_by(step).copied().collect();
        t.extend([big, 2.0 * big].into_iter().filter(|x| *x <= cap + EPS));
        v = t;
    }
    for k in 1..=n {
        let t = limit * k as f64 / n as f64;
        v.push(raster_max_le(t, a, b));
    }
    v.sort_by(f64::total_cmp);
    v.dedup_by(|x, y| (*x - *y).abs() < 1e-7);
    v
}

/// Index of the largest value `<= t` (values sorted, `v[0] == 0`).
#[inline]
fn idx_le(v: &[f64], t: f64) -> usize {
    let p = v.partition_point(|x| *x <= t + EPS);
    p.saturating_sub(1)
}

// ------------------------------------------------------------------ guillotine DP

struct Dp<'a> {
    xs: &'a [f64],
    ys: &'a [f64],
    nx: usize,
    ny: usize,
    /// Best count per raster cell.
    g: Vec<u32>,
    /// Choice: 0 homog, 1 homog rotated, 2+2k cut x at xs[k], 3+2m cut y at ys[m].
    ch: Vec<u32>,
    /// rx[i*nx+k] = index of r(xs[i] - xs[k]) for k <= i.
    rx: Vec<u32>,
    ry: Vec<u32>,
    geo: Geo,
}

impl<'a> Dp<'a> {
    fn build(xs: &'a [f64], ys: &'a [f64], geo: Geo) -> Dp<'a> {
        let nx = xs.len();
        let ny = ys.len();
        let mut rx = vec![0u32; nx * nx];
        for i in 0..nx {
            for k in 0..=i {
                rx[i * nx + k] = idx_le(xs, xs[i] - xs[k]) as u32;
            }
        }
        let mut ry = vec![0u32; ny * ny];
        for j in 0..ny {
            for m in 0..=j {
                ry[j * ny + m] = idx_le(ys, ys[j] - ys[m]) as u32;
            }
        }
        // half[i]: number of k with xs[k] <= xs[i] / 2
        let hx: Vec<usize> = (0..nx)
            .map(|i| xs.partition_point(|x| *x <= xs[i] / 2.0 + EPS))
            .collect();
        let hy: Vec<usize> = (0..ny)
            .map(|j| ys.partition_point(|y| *y <= ys[j] / 2.0 + EPS))
            .collect();
        let mut g = vec![0u32; nx * ny];
        let mut ch = vec![0u32; nx * ny];
        let cell = geo.ea * geo.eb;
        for i in 0..nx {
            for j in 0..ny {
                let (h, rot) = homog_count(&geo, xs[i], ys[j], true);
                let mut best = h.min(u32::MAX as u64) as u32;
                let mut choice = rot as u32;
                let ub = ((xs[i] * ys[j] / cell) + 1e-9).floor().min(u32::MAX as f64) as u32;
                if best < ub {
                    let row_i = i * nx;
                    for k in 1..hx[i] {
                        let rem = rx[row_i + k] as usize;
                        let v = g[k * ny + j] + g[rem * ny + j];
                        if v > best {
                            best = v;
                            choice = 2 + 2 * k as u32;
                            if best >= ub {
                                break;
                            }
                        }
                    }
                }
                if best < ub {
                    let row_j = j * ny;
                    let base = i * ny;
                    for m in 1..hy[j] {
                        let rem = ry[row_j + m] as usize;
                        let v = g[base + m] + g[base + rem];
                        if v > best {
                            best = v;
                            choice = 3 + 2 * m as u32;
                            if best >= ub {
                                break;
                            }
                        }
                    }
                }
                g[i * ny + j] = best;
                ch[i * ny + j] = choice;
            }
        }
        Dp {
            xs,
            ys,
            nx,
            ny,
            g,
            ch,
            rx,
            ry,
            geo,
        }
    }

    #[inline]
    fn val(&self, i: usize, j: usize) -> u32 {
        self.g[i * self.ny + j]
    }

    /// Emit placements for cell (i, j) at origin (ox, oy). Returns the number of non-empty blocks.
    fn emit(&self, i: usize, j: usize, ox: f64, oy: f64, out: &mut Vec<Place2>) -> u32 {
        let mut blocks = 0;
        let mut stack = vec![(i, j, ox, oy)];
        while let Some((i, j, ox, oy)) = stack.pop() {
            let c = self.ch[i * self.ny + j];
            match c {
                0 | 1 => {
                    if grid_fill(&self.geo, self.xs[i], self.ys[j], c == 1, ox, oy, out) > 0 {
                        blocks += 1;
                    }
                }
                c if c % 2 == 0 => {
                    let k = ((c - 2) / 2) as usize;
                    let rem = self.rx[i * self.nx + k] as usize;
                    stack.push((k, j, ox, oy));
                    stack.push((rem, j, ox + self.xs[k], oy));
                }
                c => {
                    let m = ((c - 3) / 2) as usize;
                    let rem = self.ry[j * self.ny + m] as usize;
                    stack.push((i, m, ox, oy));
                    stack.push((i, rem, ox, oy + self.ys[m]));
                }
            }
        }
        blocks
    }

    fn layout(&self, i: usize, j: usize) -> Layout {
        let mut places = Vec::with_capacity(self.val(i, j) as usize);
        let blocks = self.emit(i, j, 0.0, 0.0, &mut places);
        let kind = match blocks {
            0 | 1 => PatternKind::Column,
            2 => PatternKind::TwoBlock,
            _ => PatternKind::Guillotine,
        };
        finish(&self.geo, places, kind)
    }

    /// First-order non-guillotine 5-block patterns over the full carrier `l x w`.
    fn five_block(&self, l: f64, w: f64, beat: u32, ub: u32) -> Option<Layout> {
        let (nx, ny) = (self.nx, self.ny);
        let xs = self.xs;
        let ys = self.ys;
        // complement indices: r(l - xs[i]) and r(w - ys[j])
        let cx: Vec<usize> = xs.iter().map(|x| idx_le(xs, l - x)).collect();
        let cy: Vec<usize> = ys.iter().map(|y| idx_le(ys, w - y)).collect();
        let mut best = beat;
        let mut arg: Option<(usize, usize, usize, usize)> = None;
        // x1 = xs[i], x2 = l - xs[k]; y1 = ys[p], y2 = w - ys[m]
        'outer: for i in 1..nx {
            for k in 1..nx {
                if xs[i] + xs[k] > l + EPS {
                    break;
                }
                let mid_x = idx_le(xs, l - xs[i] - xs[k]);
                for p in 1..ny {
                    // block 2: [x1,l] x [0,y1]
                    let b2 = self.val(cx[i], p);
                    for m in 1..ny {
                        if ys[p] + ys[m] > w + EPS {
                            break;
                        }
                        let b1 = self.val(i, cy[m]); // [0,x1] x [0,y2]
                        let b3 = self.val(k, cy[p]); // [x2,l] x [y1,w]
                        let b4 = self.val(cx[k], m); // [0,x2] x [y2,w]
                        let mid_y = idx_le(ys, w - ys[p] - ys[m]);
                        let b5 = self.val(mid_x, mid_y);
                        let v = b1 + b2 + b3 + b4 + b5;
                        if v > best {
                            best = v;
                            arg = Some((i, k, p, m));
                            if best >= ub {
                                break 'outer;
                            }
                        }
                    }
                }
            }
        }
        let (i, k, p, m) = arg?;
        let x1 = xs[i];
        let x2 = l - xs[k];
        let y1 = ys[p];
        let y2 = w - ys[m];
        let mut places = Vec::with_capacity(best as usize);
        let mut blocks = 0;
        blocks += (self.emit(i, cy[m], 0.0, 0.0, &mut places) > 0) as u32;
        blocks += (self.emit(cx[i], p, x1, 0.0, &mut places) > 0) as u32;
        blocks += (self.emit(k, cy[p], x2, y1, &mut places) > 0) as u32;
        blocks += (self.emit(cx[k], m, 0.0, y2, &mut places) > 0) as u32;
        let mid_x = idx_le(xs, l - xs[i] - xs[k]);
        let mid_y = idx_le(ys, w - ys[p] - ys[m]);
        let centre = self.emit(mid_x, mid_y, x1, y1, &mut places);
        let kind = if centre == 0 && blocks == 4 {
            PatternKind::Pinwheel
        } else {
            PatternKind::FiveBlock
        };
        Some(finish(&self.geo, places, kind))
    }
}

fn general(g: &Geo, l: f64, w: f64, ub: u64, try_five: bool) -> Option<Layout> {
    let xs_full = raster_full(l, g.ea, g.eb, ENUM_LIMIT);
    let ys_full = raster_full(w, g.ea, g.eb, ENUM_LIMIT);
    if let (Some(xs), Some(ys)) = (&xs_full, &ys_full) {
        let (nx, ny) = (xs.len() as f64, ys.len() as f64);
        if nx * ny * (nx + ny) / 2.0 <= DP_BUDGET {
            let dp = Dp::build(xs, ys, *g);
            let (i, j) = (xs.len() - 1, ys.len() - 1);
            let mut best = dp.layout(i, j);
            if try_five
                && (best.count as u64) < ub
                && ub <= FIVE_BLOCK_MAX_COUNT
                && xs.len() * ys.len() <= FIVE_BLOCK_MAX_CELLS
            {
                if let Some(f) = dp.five_block(l, w, best.count, ub.min(u32::MAX as u64) as u32) {
                    if f.count > best.count {
                        best = f;
                    }
                }
            }
            return (best.count > 0).then_some(best);
        }
    }
    // Fallback for dense rasters: coarse DP and exact 3-stage slabs, keep the better one.
    let rasters = |max_exact: usize| {
        (
            raster_coarse(l, g.ea, g.eb, NMAX_COARSE, max_exact),
            raster_coarse(w, g.ea, g.eb, NMAX_COARSE, max_exact),
        )
    };
    let work = |xs: &[f64], ys: &[f64]| {
        let (nx, ny) = (xs.len() as f64, ys.len() as f64);
        nx * ny * (nx + ny) / 2.0
    };
    let (mut xs, mut ys) = rasters(usize::MAX);
    if work(&xs, &ys) > DP_BUDGET {
        // one tiny side (e.g. a sheet standing on its edge) gives thousands of exact small
        // values: keep as many as the work budget of the exact DP allows (at most 4 values
        // each always fit: 4 + 2 + NMAX_COARSE points per axis)
        let (mut lo, mut hi) = (4, xs.len().max(ys.len()));
        while lo < hi {
            let mid = (lo + hi).div_ceil(2);
            let (x, y) = rasters(mid);
            if work(&x, &y) <= DP_BUDGET {
                lo = mid;
            } else {
                hi = mid - 1;
            }
        }
        (xs, ys) = rasters(lo);
    }
    let dp = Dp::build(&xs, &ys, *g);
    let mut best = dp.layout(xs.len() - 1, ys.len() - 1);
    for cand in [slabs(g, l, w, false), slabs(g, w, l, true)]
        .into_iter()
        .flatten()
    {
        if cand.count > best.count {
            best = cand;
        }
    }
    (best.count > 0).then_some(best)
}

/// Three-stage pattern: slabs across the full width (depth along x), rows inside each slab,
/// boxes inside each row. `transposed` solves the mirrored problem (x <-> y) and maps back.
fn slabs(g: &Geo, l: f64, w: f64, transposed: bool) -> Option<Layout> {
    // In transposed coordinates a non-rotated box has size (eb, ea).
    let (ea, eb) = if transposed {
        (g.eb, g.ea)
    } else {
        (g.ea, g.eb)
    };
    let cap = (3.0 * ea.max(eb)).min(l);
    let depths: Vec<f64> = raster_full(cap, ea, eb, 2000)?
        .into_iter()
        .filter(|d| *d > EPS)
        .collect();
    // value of a slab of depth d: rows of height eb with fit(d, ea) boxes (not rotated) or rows
    // of height ea with fit(d, eb) boxes (rotated).
    struct Slab {
        d: f64,
        v: u64,
        p: u32,
        q: u32,
        n1: u32,
        n2: u32,
    }
    let mut types: Vec<Slab> = Vec::new();
    for &d in &depths {
        let n1 = fit(d, ea);
        let n2 = fit(d, eb);
        let mut best = (0u64, 0u32, 0u32);
        let pmax = fit(w, eb);
        for p in 0..=pmax {
            let q = if n2 > 0 {
                fit(w - p as f64 * eb, ea)
            } else {
                0
            };
            let v = p as u64 * n1 as u64 + q as u64 * n2 as u64;
            if v > best.0 {
                best = (v, p, q);
            }
        }
        if best.0 > 0 {
            types.push(Slab {
                d,
                v: best.0,
                p: best.1,
                q: best.2,
                n1,
                n2,
            });
        }
    }
    if types.is_empty() {
        return None;
    }
    // unbounded knapsack along l on a fine integer grid (conservative: sizes rounded up)
    let mut unit = 0.1;
    if l / unit > 2.0e5 {
        unit = l / 2.0e5;
    }
    let n = (l / unit + 1e-9).floor() as usize;
    let sizes: Vec<usize> = types
        .iter()
        .map(|t| ((t.d / unit) - 1e-9).ceil().max(1.0) as usize)
        .collect();
    let mut f = vec![0u64; n + 1];
    let mut c = vec![u32::MAX; n + 1];
    for t in 1..=n {
        f[t] = f[t - 1];
        c[t] = u32::MAX;
        for (k, s) in sizes.iter().enumerate() {
            if *s <= t {
                let v = f[t - s] + types[k].v;
                if v > f[t] {
                    f[t] = v;
                    c[t] = k as u32;
                }
            }
        }
    }
    if f[n] == 0 || f[n] as f64 > MAX_BOXES_PER_LAYER {
        return None;
    }
    let mut chosen = Vec::new();
    let mut t = n;
    while t > 0 {
        if c[t] == u32::MAX {
            t -= 1;
        } else {
            let k = c[t] as usize;
            chosen.push(k);
            t -= sizes[k];
        }
    }
    // biggest slabs first for a tidy look
    chosen.sort_by(|a, b| types[*b].d.total_cmp(&types[*a].d).then(a.cmp(b)));
    let mut places = Vec::with_capacity(f[n] as usize);
    let mut x0 = 0.0;
    for k in chosen {
        let s = &types[k];
        for r in 0..s.p {
            for cidx in 0..s.n1 {
                places.push(Place2 {
                    x: x0 + cidx as f64 * ea,
                    y: r as f64 * eb,
                    rot: false,
                });
            }
        }
        let y0 = s.p as f64 * eb;
        for r in 0..s.q {
            for cidx in 0..s.n2 {
                places.push(Place2 {
                    x: x0 + cidx as f64 * eb,
                    y: y0 + r as f64 * ea,
                    rot: true,
                });
            }
        }
        x0 += s.d;
    }
    if transposed {
        for p in &mut places {
            std::mem::swap(&mut p.x, &mut p.y);
        }
    }
    Some(finish(g, places, PatternKind::Guillotine))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(len: f64, wid: f64, a: f64, b: f64) -> LayerSpec {
        LayerSpec {
            len,
            wid,
            a,
            b,
            gap: 0.0,
            allow_rot: true,
            allow_mixed: true,
            five_block: true,
        }
    }

    fn best(s: &LayerSpec) -> Layout {
        let v = solve(s);
        let l = v[0].clone();
        check(&l.places, s.a, s.b, s.len, s.wid).unwrap();
        assert!(l.span[0] <= s.len + 1e-6 && l.span[1] <= s.wid + 1e-6);
        l
    }

    #[test]
    fn classic_counts() {
        assert_eq!(best(&spec(1200.0, 800.0, 285.0, 230.0)).count, 14);
        assert_eq!(best(&spec(1200.0, 800.0, 385.0, 230.0)).count, 10);
        assert_eq!(best(&spec(1200.0, 800.0, 385.0, 285.0)).count, 8);
        assert_eq!(best(&spec(1200.0, 800.0, 310.0, 240.0)).count, 12);
        assert_eq!(best(&spec(1200.0, 800.0, 310.0, 230.0)).count, 12);
        assert_eq!(best(&spec(1200.0, 800.0, 100.0, 125.0)).count, 76);
        assert_eq!(best(&spec(1200.0, 800.0, 100.0, 35.0)).count, 274);
    }

    #[test]
    fn eur_pallets_in_40hc_floor() {
        // full internal floor: 15 crosswise + 10 lengthwise
        assert_eq!(best(&spec(12032.0, 2352.0, 1200.0, 800.0)).count, 25);
    }

    #[test]
    fn gap_and_bad_input() {
        let mut s = spec(1200.0, 800.0, 400.0, 400.0);
        assert_eq!(best(&s).count, 6);
        s.gap = 10.0;
        let l = best(&s);
        assert_eq!(l.count, 2);
        assert!(solve(&spec(100.0, 100.0, 200.0, 200.0)).is_empty());
        assert!(solve(&spec(f64::NAN, 100.0, 20.0, 20.0)).is_empty());
    }

    #[test]
    fn dense_fallback_is_valid_and_fast() {
        let t = std::time::Instant::now();
        let s = spec(11982.0, 2332.0, 35.0, 100.0);
        let l = best(&s);
        let ub = area_bound(s.len, s.wid, s.a, s.b);
        assert!(l.count as f64 >= 0.97 * ub as f64, "{} vs {}", l.count, ub);
        assert!(t.elapsed().as_millis() < 2000);
    }

    #[test]
    fn coarse_raster_respects_the_work_budget() {
        // review E8: one tiny side (a 0.7 mm sheet on its edge) kept every exact raster point up
        // to 2a + b (thousands per axis) and the coarse DP ran without a budget: 2.4 s per layer
        let full = raster_coarse(1200.0, 543.0, 0.7, NMAX_COARSE, usize::MAX);
        assert!(full.len() > 1500, "{}", full.len());
        let thin = raster_coarse(1200.0, 543.0, 0.7, NMAX_COARSE, 50);
        assert!(thin.len() <= 50 + NMAX_COARSE, "{}", thin.len());
        assert_eq!(thin[0], 0.0);
        assert!(thin.windows(2).all(|w| w[0] < w[1]));
        // every point is still a raster point (i * a + j * b), so cuts stay valid
        for x in &thin {
            let ok = (0..=2).any(|i| {
                let r = x - i as f64 * 543.0;
                r > -EPS && ((r / 0.7).round() * 0.7 - r).abs() < 1e-6
            });
            assert!(ok, "{x} is not a raster point");
        }
        assert!(thin.contains(&543.0));
        for (len, wid, a, b) in [
            (1200.0, 800.0, 543.0, 0.7),
            (12032.0, 2352.0, 543.0, 0.7),
            (1200.0, 800.0, 297.0, 1.5),
        ] {
            let t = std::time::Instant::now();
            let s = spec(len, wid, a, b);
            let l = best(&s);
            let ub = area_bound(len, wid, a, b);
            assert!(l.count as f64 >= 0.9 * ub as f64, "{} vs {ub}", l.count);
            if !cfg!(debug_assertions) {
                let ms = t.elapsed().as_millis();
                assert!(ms < 500, "{len}x{wid} {a}x{b}: {ms} ms");
            }
        }
    }
}
