//! SVG overview plates: a header bar with the key figures and four views (isometric 3D, front,
//! side, top), drawn from the engine's patterns and stack. Upright cases are brown, tipped cases
//! blue, like the old plugin. Pure string building: fast and dependency free.
//!
//! Hidden boxes are culled (only the visible shell of a stack is emitted) and the isometric view
//! uses an exact painter's order (topological sort on "behind" relations), so even a container
//! with thousands of cases stays small and renders quickly.

use crate::num::{nl, nl_auto};
use crate::scene::{
    Box3, Material, Scene, container_cases_scene, container_pallets_scene, pallet_scene,
};
use sb_core::{ContainerSolution, PalletSolution};
use std::collections::{BTreeMap, HashMap};
use std::fmt::Write;

pub const PLATE_W: f64 = 1400.0;
pub const PLATE_H: f64 = 1136.0;
pub const VIEW_W: f64 = 960.0;
pub const VIEW_H: f64 = 760.0;
const HEADER_H: f64 = 56.0;
const FONT: &str =
    "'Segoe UI', 'Helvetica Neue', Arial, Helvetica, 'Liberation Sans', 'DejaVu Sans', sans-serif";
const COS30: f64 = 0.866_025_403_784_438_6;
const SIN30: f64 = 0.5;
const EPS: f64 = 0.01;

/// The four views of a plate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum View {
    Iso,
    Front,
    Side,
    Top,
}

impl View {
    pub const ALL: [View; 4] = [View::Iso, View::Front, View::Side, View::Top];
    /// File-name suffix used by the plugin: `iso`, `voor`, `zij`, `boven`.
    pub fn suffix(self) -> &'static str {
        match self {
            View::Iso => "iso",
            View::Front => "voor",
            View::Side => "zij",
            View::Top => "boven",
        }
    }
    pub fn title(self) -> &'static str {
        match self {
            View::Iso => "3D-aanzicht",
            View::Front => "Vooraanzicht",
            View::Side => "Zijaanzicht",
            View::Top => "Bovenaanzicht",
        }
    }
}

struct Palette {
    top: &'static str,
    left: &'static str,
    right: &'static str,
    stroke: &'static str,
}

fn palette(m: Material) -> Palette {
    match m {
        Material::Case | Material::Load => Palette {
            top: "#E3B47E",
            left: "#B07842",
            right: "#C99157",
            stroke: "#5E3B1C",
        },
        Material::CaseTipped => Palette {
            top: "#A5D0F5",
            left: "#4C86C4",
            right: "#6BA4DD",
            stroke: "#1D4A75",
        },
        Material::Wood => Palette {
            top: "#DDC690",
            left: "#A08350",
            right: "#BEA06A",
            stroke: "#6F5830",
        },
    }
}

/// Escape text for SVG/HTML.
pub fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            '\'' => o.push_str("&#39;"),
            _ => o.push(c),
        }
    }
    o
}

// ------------------------------------------------------------------------------------------
// Drawing items in projected millimetres
// ------------------------------------------------------------------------------------------

enum Item {
    Poly {
        pts: [(f64, f64); 4],
        fill: &'static str,
        stroke: &'static str,
        opacity: f64,
    },
    Line {
        a: (f64, f64),
        b: (f64, f64),
        color: &'static str,
        width: f64,
        dash: bool,
    },
    Text {
        at: (f64, f64),
        text: String,
        anchor: &'static str,
        color: &'static str,
        size: f64,
        dx: f64,
        dy: f64,
    },
}

#[derive(Default)]
struct Drawing {
    items: Vec<Item>,
}

impl Drawing {
    fn poly(&mut self, pts: [(f64, f64); 4], fill: &'static str, stroke: &'static str) {
        self.items.push(Item::Poly {
            pts,
            fill,
            stroke,
            opacity: 1.0,
        });
    }
    fn line(&mut self, a: (f64, f64), b: (f64, f64), color: &'static str, width: f64, dash: bool) {
        self.items.push(Item::Line {
            a,
            b,
            color,
            width,
            dash,
        });
    }
    fn text(&mut self, at: (f64, f64), text: String, anchor: &'static str, dx: f64, dy: f64) {
        self.items.push(Item::Text {
            at,
            text,
            anchor,
            color: DIM_TEXT,
            size: 13.0,
            dx,
            dy,
        });
    }
    fn bounds(&self) -> Option<(f64, f64, f64, f64)> {
        let mut b = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
        let mut add = |p: (f64, f64)| {
            b.0 = b.0.min(p.0);
            b.1 = b.1.min(p.1);
            b.2 = b.2.max(p.0);
            b.3 = b.3.max(p.1);
        };
        for it in &self.items {
            match it {
                Item::Poly { pts, .. } => pts.iter().for_each(|p| add(*p)),
                Item::Line { a, b, .. } => {
                    add(*a);
                    add(*b);
                }
                Item::Text { at, .. } => add(*at),
            }
        }
        (b.0 <= b.2 && b.1 <= b.3).then_some(b)
    }

    /// Fit into the pixel rectangle and write SVG elements.
    fn emit(&self, out: &mut String, x: f64, y: f64, w: f64, h: f64) {
        let Some((minx, miny, maxx, maxy)) = self.bounds() else {
            return;
        };
        let pad = 34.0;
        let bw = (maxx - minx).max(1.0);
        let bh = (maxy - miny).max(1.0);
        let k = ((w - 2.0 * pad) / bw).min((h - 2.0 * pad) / bh).max(1e-6);
        let ox = x + (w - bw * k) / 2.0 - minx * k;
        let oy = y + (h - bh * k) / 2.0 - miny * k;
        let sw = (k * 2.4).clamp(0.25, 1.0);
        let _ = write!(out, r#"<g stroke-width="{sw:.2}" stroke-linejoin="round">"#);
        for it in &self.items {
            match it {
                Item::Poly {
                    pts,
                    fill,
                    stroke,
                    opacity,
                } => {
                    out.push_str("<polygon points=\"");
                    for (i, p) in pts.iter().enumerate() {
                        if i > 0 {
                            out.push(' ');
                        }
                        let _ = write!(out, "{:.1},{:.1}", ox + p.0 * k, oy + p.1 * k);
                    }
                    let _ = write!(out, "\" fill=\"{fill}\" stroke=\"{stroke}\"");
                    if *opacity < 1.0 {
                        let _ = write!(out, " fill-opacity=\"{opacity:.2}\"");
                    }
                    out.push_str("/>");
                }
                Item::Line {
                    a,
                    b,
                    color,
                    width,
                    dash,
                } => {
                    let _ = write!(
                        out,
                        r#"<line x1="{:.1}" y1="{:.1}" x2="{:.1}" y2="{:.1}" stroke="{color}" stroke-width="{width}"{}/>"#,
                        ox + a.0 * k,
                        oy + a.1 * k,
                        ox + b.0 * k,
                        oy + b.1 * k,
                        if *dash {
                            r#" stroke-dasharray="6 4""#
                        } else {
                            ""
                        }
                    );
                }
                Item::Text {
                    at,
                    text,
                    anchor,
                    color,
                    size,
                    dx,
                    dy,
                } => {
                    let _ = write!(
                        out,
                        r#"<text x="{:.1}" y="{:.1}" text-anchor="{anchor}" fill="{color}" font-size="{size}" font-weight="600" stroke="none">{}</text>"#,
                        ox + at.0 * k + dx,
                        oy + at.1 * k + dy,
                        esc(text)
                    );
                }
            }
        }
        out.push_str("</g>");
    }
}

const DIM_LINE: &str = "#E11D48";
const DIM_TEXT: &str = "#BE123C";

fn mm(v: f64) -> String {
    nl_auto(v, 0)
}

// ------------------------------------------------------------------------------------------
// Culling and ordering
// ------------------------------------------------------------------------------------------

fn zkey(b: &Box3) -> (i64, i64) {
    (
        (b.min[2] * 10.0).round() as i64,
        (b.max()[2] * 10.0).round() as i64,
    )
}

fn interval_covered(lo: f64, hi: f64, mut iv: Vec<(f64, f64)>) -> bool {
    if iv.is_empty() {
        return false;
    }
    iv.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut cur = lo;
    for (s, e) in iv {
        if s > cur + 0.5 {
            break;
        }
        cur = cur.max(e);
        if cur >= hi - 0.5 {
            return true;
        }
    }
    cur >= hi - 0.5
}

/// Indices of boxes that can be seen in the isometric view (viewer at -x, -y, +z).
fn cull_iso(boxes: &[Box3]) -> Vec<usize> {
    let mut by_layer: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
    let mut by_minz: HashMap<i64, Vec<usize>> = HashMap::new();
    for (i, b) in boxes.iter().enumerate() {
        if b.is_load() {
            by_layer.entry(zkey(b)).or_default().push(i);
            by_minz.entry(zkey(b).0).or_default().push(i);
        }
    }
    let mut vis = Vec::with_capacity(boxes.len() / 2);
    for (i, b) in boxes.iter().enumerate() {
        if !b.is_load() {
            vis.push(i);
            continue;
        }
        let mx = b.max();
        // top face covered by boxes resting on it?
        let top_cov = by_minz.get(&zkey(b).1).is_some_and(|above| {
            let ix = (b.size[0] * 0.02).max(0.5);
            let iy = (b.size[1] * 0.02).max(0.5);
            let pts = [
                ((b.min[0] + mx[0]) / 2.0, (b.min[1] + mx[1]) / 2.0),
                (b.min[0] + ix, b.min[1] + iy),
                (mx[0] - ix, b.min[1] + iy),
                (b.min[0] + ix, mx[1] - iy),
                (mx[0] - ix, mx[1] - iy),
            ];
            pts.iter().all(|p| {
                above.iter().any(|&j| {
                    let o = &boxes[j];
                    let om = o.max();
                    p.0 >= o.min[0] - EPS
                        && p.0 <= om[0] + EPS
                        && p.1 >= o.min[1] - EPS
                        && p.1 <= om[1] + EPS
                })
            })
        });
        if !top_cov {
            vis.push(i);
            continue;
        }
        let same = &by_layer[&zkey(b)];
        let xface: Vec<(f64, f64)> = same
            .iter()
            .filter(|&&j| j != i && (boxes[j].max()[0] - b.min[0]).abs() < 0.5)
            .map(|&j| (boxes[j].min[1], boxes[j].max()[1]))
            .filter(|(s, e)| *e > b.min[1] && *s < mx[1])
            .collect();
        if !interval_covered(b.min[1], mx[1], xface) {
            vis.push(i);
            continue;
        }
        let yface: Vec<(f64, f64)> = same
            .iter()
            .filter(|&&j| j != i && (boxes[j].max()[1] - b.min[1]).abs() < 0.5)
            .map(|&j| (boxes[j].min[0], boxes[j].max()[0]))
            .filter(|(s, e)| *e > b.min[0] && *s < mx[0])
            .collect();
        if !interval_covered(b.min[0], mx[0], yface) {
            vis.push(i);
        }
    }
    vis
}

fn iso_pt(x: f64, y: f64, z: f64) -> (f64, f64) {
    ((x - y) * COS30, -(x + y) * SIN30 - z)
}

fn iso_bbox(b: &Box3) -> (f64, f64, f64, f64) {
    let m = b.max();
    (
        (b.min[0] - m[1]) * COS30,
        -(m[0] + m[1]) * SIN30 - m[2],
        (m[0] - b.min[1]) * COS30,
        -(b.min[0] + b.min[1]) * SIN30 - b.min[2],
    )
}

/// `a` must be painted before `b` (a is behind b for a viewer at -x, -y, +z).
fn behind(a: &Box3, b: &Box3) -> bool {
    let am = a.max();
    let bm = b.max();
    a.min[0] >= bm[0] - EPS || a.min[1] >= bm[1] - EPS || am[2] <= b.min[2] + EPS
}

/// Painter's order for the isometric view: groups of overlapping height ranges bottom-up,
/// topological sort inside a group.
fn iso_order(boxes: &[Box3], idx: Vec<usize>) -> Vec<usize> {
    let mut idx = idx;
    idx.sort_by(|&a, &b| {
        let (ba, bb) = (&boxes[a], &boxes[b]);
        ba.min[2]
            .total_cmp(&bb.min[2])
            .then((bb.min[0] + bb.min[1]).total_cmp(&(ba.min[0] + ba.min[1])))
    });
    // merge overlapping z ranges into groups
    let mut groups: Vec<Vec<usize>> = Vec::new();
    let mut gmax = f64::MIN;
    for i in idx {
        let b = &boxes[i];
        if groups.is_empty() || b.min[2] >= gmax - EPS {
            groups.push(vec![i]);
            gmax = b.max()[2];
        } else {
            if let Some(g) = groups.last_mut() {
                g.push(i);
            }
            gmax = gmax.max(b.max()[2]);
        }
    }
    let mut out = Vec::new();
    for g in groups {
        if g.len() <= 1 {
            out.extend(g);
            continue;
        }
        let n = g.len();
        let bbs: Vec<_> = g.iter().map(|&i| iso_bbox(&boxes[i])).collect();
        let mut indeg = vec![0u32; n];
        let mut adj: Vec<Vec<u32>> = vec![Vec::new(); n];
        for a in 0..n {
            for b in (a + 1)..n {
                let (p, q) = (bbs[a], bbs[b]);
                if p.0 >= q.2 - EPS || q.0 >= p.2 - EPS || p.1 >= q.3 - EPS || q.1 >= p.3 - EPS {
                    continue; // screen boxes do not overlap
                }
                let (ba, bb) = (&boxes[g[a]], &boxes[g[b]]);
                let ab = behind(ba, bb);
                let ba_ = behind(bb, ba);
                if ab && !ba_ {
                    adj[a].push(b as u32);
                    indeg[b] += 1;
                } else if ba_ && !ab {
                    adj[b].push(a as u32);
                    indeg[a] += 1;
                }
            }
        }
        let mut queue: std::collections::VecDeque<usize> =
            (0..n).filter(|&i| indeg[i] == 0).collect();
        let mut done = vec![false; n];
        let mut count = 0;
        while let Some(i) = queue.pop_front() {
            done[i] = true;
            count += 1;
            out.push(g[i]);
            for &j in &adj[i] {
                indeg[j as usize] -= 1;
                if indeg[j as usize] == 0 {
                    queue.push_back(j as usize);
                }
            }
        }
        if count < n {
            // overlapping boxes (bad data): keep the remaining ones in their sorted order
            out.extend((0..n).filter(|&i| !done[i]).map(|i| g[i]));
        }
    }
    out
}

/// Ortho culling: per height layer, nearest first; keep a box if its span is not hidden by nearer
/// boxes of the same layer. `depth`/`span` are axis indices. Returns far-to-near order.
fn cull_ortho(boxes: &[Box3], depth: usize, span: usize) -> Vec<usize> {
    let mut layers: BTreeMap<(i64, i64), Vec<usize>> = BTreeMap::new();
    for (i, b) in boxes.iter().enumerate() {
        layers.entry(zkey(b)).or_default().push(i);
    }
    let mut vis = Vec::new();
    for (_, mut ids) in layers {
        ids.sort_by(|&a, &b| boxes[a].min[depth].total_cmp(&boxes[b].min[depth]));
        let mut covered: Vec<(f64, f64)> = Vec::new();
        for i in ids {
            let b = &boxes[i];
            let (lo, hi) = (b.min[span], b.max()[span]);
            let inside: Vec<(f64, f64)> = covered
                .iter()
                .copied()
                .filter(|(s, e)| *e > lo && *s < hi)
                .collect();
            if !interval_covered(lo, hi, inside) {
                vis.push(i);
            }
            // insert (kept sorted, no full re-sort) and merge
            let at = covered.partition_point(|c| c.0 <= lo);
            covered.insert(at, (lo, hi));
            let mut merged: Vec<(f64, f64)> = Vec::with_capacity(covered.len());
            for (s, e) in covered.drain(..) {
                match merged.last_mut() {
                    Some(last) if s <= last.1 + 0.5 => last.1 = last.1.max(e),
                    _ => merged.push((s, e)),
                }
            }
            covered = merged;
        }
    }
    vis.sort_by(|&a, &b| boxes[b].min[depth].total_cmp(&boxes[a].min[depth]));
    vis
}

/// Top view culling by sampling five points of each top face against higher boxes.
fn cull_top(boxes: &[Box3]) -> Vec<usize> {
    if boxes.is_empty() {
        return vec![];
    }
    let mut order: Vec<usize> = (0..boxes.len()).collect();
    order.sort_by(|&a, &b| boxes[b].max()[2].total_cmp(&boxes[a].max()[2]));
    let (mut minx, mut miny, mut maxx, mut maxy) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
    let mut dims: Vec<f64> = Vec::with_capacity(boxes.len());
    for b in boxes {
        minx = minx.min(b.min[0]);
        miny = miny.min(b.min[1]);
        maxx = maxx.max(b.max()[0]);
        maxy = maxy.max(b.max()[1]);
        dims.push(b.size[0].min(b.size[1]));
    }
    dims.sort_by(|a, b| a.total_cmp(b));
    let mut cs = dims[dims.len() / 2].max(1.0);
    while ((maxx - minx) / cs + 1.0) * ((maxy - miny) / cs + 1.0) > 250_000.0 {
        cs *= 2.0;
    }
    // Every box is registered in each cell it covers: with many boxes far larger than the
    // median that would be boxes x cells entries, so grow the cells until the total is bounded.
    let entries = |cs: f64| -> f64 {
        boxes
            .iter()
            .map(|b| ((b.size[0] / cs).floor() + 2.0) * ((b.size[1] / cs).floor() + 2.0))
            .sum()
    };
    while entries(cs) > 4_000_000.0 && cs.is_finite() {
        cs *= 2.0;
    }
    let nx = ((maxx - minx) / cs).floor() as usize + 1;
    let ny = ((maxy - miny) / cs).floor() as usize + 1;
    let cell = |x: f64, y: f64| -> usize {
        let cx = (((x - minx) / cs).floor().max(0.0) as usize).min(nx - 1);
        let cy = (((y - miny) / cs).floor().max(0.0) as usize).min(ny - 1);
        cy * nx + cx
    };
    let mut grid: Vec<Vec<u32>> = vec![Vec::new(); nx * ny];
    let mut vis = Vec::new();
    for &i in &order {
        let b = &boxes[i];
        let m = b.max();
        let top = m[2];
        let ix = (b.size[0] * 0.02).max(0.5);
        let iy = (b.size[1] * 0.02).max(0.5);
        let pts = [
            ((b.min[0] + m[0]) / 2.0, (b.min[1] + m[1]) / 2.0),
            (b.min[0] + ix, b.min[1] + iy),
            (m[0] - ix, b.min[1] + iy),
            (b.min[0] + ix, m[1] - iy),
            (m[0] - ix, m[1] - iy),
        ];
        let covered = pts.iter().all(|p| {
            grid[cell(p.0, p.1)].iter().any(|&j| {
                let o = &boxes[j as usize];
                let om = o.max();
                om[2] > top + EPS
                    && p.0 >= o.min[0] - EPS
                    && p.0 <= om[0] + EPS
                    && p.1 >= o.min[1] - EPS
                    && p.1 <= om[1] + EPS
            })
        });
        if !covered {
            vis.push(i);
        }
        let (c0, c1) = (cell(b.min[0], b.min[1]), cell(m[0], m[1]));
        let (x0, y0, x1, y1) = (c0 % nx, c0 / nx, c1 % nx, c1 / nx);
        for cy in y0..=y1 {
            for cx in x0..=x1 {
                grid[cy * nx + cx].push(i as u32);
            }
        }
    }
    vis.sort_by(|&a, &b| boxes[a].max()[2].total_cmp(&boxes[b].max()[2]));
    vis
}

// ------------------------------------------------------------------------------------------
// Views
// ------------------------------------------------------------------------------------------

fn scene_extent(scene: &Scene) -> ([f64; 3], [f64; 3]) {
    let mut lo = [0.0f64; 3];
    let mut hi = scene.dims;
    for b in &scene.boxes {
        let m = b.max();
        for a in 0..3 {
            lo[a] = lo[a].min(b.min[a]);
            hi[a] = hi[a].max(m[a]);
        }
    }
    (lo, hi)
}

fn draw_iso(scene: &Scene) -> Drawing {
    let mut d = Drawing::default();
    let [l, w, h] = scene.dims;
    if let Some([cl, cw, ch]) = scene.container {
        let floor = [
            iso_pt(0.0, 0.0, 0.0),
            iso_pt(cl, 0.0, 0.0),
            iso_pt(cl, cw, 0.0),
            iso_pt(0.0, cw, 0.0),
        ];
        d.poly(floor, "#E2E8F0", "#94A3B8");
        let back_x = [
            iso_pt(cl, 0.0, 0.0),
            iso_pt(cl, cw, 0.0),
            iso_pt(cl, cw, ch),
            iso_pt(cl, 0.0, ch),
        ];
        let back_y = [
            iso_pt(0.0, cw, 0.0),
            iso_pt(cl, cw, 0.0),
            iso_pt(cl, cw, ch),
            iso_pt(0.0, cw, ch),
        ];
        d.items.push(Item::Poly {
            pts: back_x,
            fill: "#CBD5E1",
            stroke: "#94A3B8",
            opacity: 0.45,
        });
        d.items.push(Item::Poly {
            pts: back_y,
            fill: "#CBD5E1",
            stroke: "#94A3B8",
            opacity: 0.35,
        });
    }
    let vis = cull_iso(&scene.boxes);
    for i in iso_order(&scene.boxes, vis) {
        let b = &scene.boxes[i];
        let p = palette(b.mat);
        let (x0, y0, z0) = (b.min[0], b.min[1], b.min[2]);
        let [x1, y1, z1] = b.max();
        d.poly(
            [
                iso_pt(x0, y0, z0),
                iso_pt(x0, y1, z0),
                iso_pt(x0, y1, z1),
                iso_pt(x0, y0, z1),
            ],
            p.left,
            p.stroke,
        );
        d.poly(
            [
                iso_pt(x0, y0, z0),
                iso_pt(x1, y0, z0),
                iso_pt(x1, y0, z1),
                iso_pt(x0, y0, z1),
            ],
            p.right,
            p.stroke,
        );
        d.poly(
            [
                iso_pt(x0, y0, z1),
                iso_pt(x1, y0, z1),
                iso_pt(x1, y1, z1),
                iso_pt(x0, y1, z1),
            ],
            p.top,
            p.stroke,
        );
    }
    if let Some([cl, cw, ch]) = scene.container {
        let c = "#64748B";
        for (x, y) in [(0.0, 0.0), (cl, 0.0), (0.0, cw)] {
            d.line(iso_pt(x, y, 0.0), iso_pt(x, y, ch), c, 1.0, true);
        }
        let top = [(0.0, 0.0), (cl, 0.0), (cl, cw), (0.0, cw), (0.0, 0.0)];
        for s in top.windows(2) {
            d.line(
                iso_pt(s[0].0, s[0].1, ch),
                iso_pt(s[1].0, s[1].1, ch),
                c,
                1.0,
                true,
            );
        }
    }
    // dimension lines: length along the y=0 edge, width along the x=0 edge, height at the left
    let off = 0.07 * l.max(w).max(h * 0.5);
    d.line(
        iso_pt(0.0, -off, 0.0),
        iso_pt(l, -off, 0.0),
        DIM_LINE,
        1.0,
        false,
    );
    d.line(
        iso_pt(0.0, 0.0, 0.0),
        iso_pt(0.0, -off * 1.2, 0.0),
        DIM_LINE,
        0.6,
        false,
    );
    d.line(
        iso_pt(l, 0.0, 0.0),
        iso_pt(l, -off * 1.2, 0.0),
        DIM_LINE,
        0.6,
        false,
    );
    d.text(iso_pt(l / 2.0, -off, 0.0), mm(l), "start", 6.0, 16.0);
    d.line(
        iso_pt(-off, 0.0, 0.0),
        iso_pt(-off, w, 0.0),
        DIM_LINE,
        1.0,
        false,
    );
    d.line(
        iso_pt(0.0, 0.0, 0.0),
        iso_pt(-off * 1.2, 0.0, 0.0),
        DIM_LINE,
        0.6,
        false,
    );
    d.line(
        iso_pt(0.0, w, 0.0),
        iso_pt(-off * 1.2, w, 0.0),
        DIM_LINE,
        0.6,
        false,
    );
    d.text(iso_pt(-off, w / 2.0, 0.0), mm(w), "end", -6.0, 16.0);
    d.line(
        iso_pt(-off, w, 0.0),
        iso_pt(-off, w, h),
        DIM_LINE,
        1.0,
        false,
    );
    d.line(
        iso_pt(0.0, w, h),
        iso_pt(-off * 1.2, w, h),
        DIM_LINE,
        0.6,
        false,
    );
    d.text(iso_pt(-off, w, h / 2.0), mm(h), "end", -8.0, 4.0);
    d
}

fn rect(
    d: &mut Drawing,
    u0: f64,
    v0: f64,
    u1: f64,
    v1: f64,
    fill: &'static str,
    stroke: &'static str,
) {
    d.poly([(u0, v0), (u1, v0), (u1, v1), (u0, v1)], fill, stroke);
}

fn draw_ortho(scene: &Scene, view: View) -> Drawing {
    let mut d = Drawing::default();
    let [l, w, h] = scene.dims;
    let (lo, hi) = scene_extent(scene);
    match view {
        View::Front => {
            // viewer at -x: screen u = -y, v = -z
            if let Some([_, cw, ch]) = scene.container {
                rect(&mut d, -cw, -ch, 0.0, 0.0, "#F1F5F9", "#94A3B8");
            }
            for i in cull_ortho(&scene.boxes, 0, 1) {
                let b = &scene.boxes[i];
                let m = b.max();
                let p = palette(b.mat);
                rect(&mut d, -m[1], -m[2], -b.min[1], -b.min[2], p.left, p.stroke);
            }
            let off = 0.06 * w.max(h);
            let base = -lo[2] + off;
            d.line((-w, base), (0.0, base), DIM_LINE, 1.0, false);
            d.text((-w / 2.0, base), mm(w), "middle", 0.0, 17.0);
            let side = -lo[1] + off;
            d.line((side, 0.0), (side, -h), DIM_LINE, 1.0, false);
            d.text((side, -h / 2.0), mm(h), "start", 6.0, 4.0);
            let _ = hi;
        }
        View::Side => {
            // viewer at -y: u = x, v = -z
            if let Some([cl, _, ch]) = scene.container {
                rect(&mut d, 0.0, -ch, cl, 0.0, "#F1F5F9", "#94A3B8");
            }
            for i in cull_ortho(&scene.boxes, 1, 0) {
                let b = &scene.boxes[i];
                let m = b.max();
                let p = palette(b.mat);
                rect(&mut d, b.min[0], -m[2], m[0], -b.min[2], p.right, p.stroke);
            }
            let off = 0.06 * l.max(h);
            let base = -lo[2] + off;
            d.line((0.0, base), (l, base), DIM_LINE, 1.0, false);
            d.text((l / 2.0, base), mm(l), "middle", 0.0, 17.0);
            let side = lo[0] - off;
            d.line((side, 0.0), (side, -h), DIM_LINE, 1.0, false);
            d.text((side, -h / 2.0), mm(h), "end", -6.0, 4.0);
        }
        View::Top | View::Iso => {
            // viewer at +z: u = x, v = -y
            if let Some([cl, cw, _]) = scene.container {
                rect(&mut d, 0.0, -cw, cl, 0.0, "#F1F5F9", "#94A3B8");
            }
            for i in cull_top(&scene.boxes) {
                let b = &scene.boxes[i];
                let m = b.max();
                let p = palette(b.mat);
                rect(&mut d, b.min[0], -m[1], m[0], -b.min[1], p.top, p.stroke);
            }
            let off = 0.05 * l.max(w);
            let base = -lo[1] + off;
            d.line((0.0, base), (l, base), DIM_LINE, 1.0, false);
            d.text((l / 2.0, base), mm(l), "middle", 0.0, 17.0);
            let side = hi[0] + off;
            d.line((side, 0.0), (side, -w), DIM_LINE, 1.0, false);
            d.text((side, -w / 2.0), mm(w), "start", 6.0, 4.0);
        }
    }
    d
}

fn draw(scene: &Scene, view: View) -> Drawing {
    match view {
        View::Iso => draw_iso(scene),
        v => draw_ortho(scene, v),
    }
}

// ------------------------------------------------------------------------------------------
// Plates
// ------------------------------------------------------------------------------------------

/// Something to draw: a scene with a title and key-figure chips for the header bar.
#[derive(Debug, Clone)]
pub struct Visual {
    pub scene: Scene,
    pub title: String,
    pub chips: Vec<String>,
}

fn approx_text_w(s: &str, size: f64) -> f64 {
    s.chars()
        .map(|c| {
            if c.is_ascii_uppercase() || c == 'm' || c == 'w' {
                0.66
            } else if c == ' ' {
                0.3
            } else {
                0.55
            }
        })
        .sum::<f64>()
        * size
}

impl Visual {
    /// A pallet option. `label` e.g. "Optie 1" or "Pallet".
    pub fn pallet(sol: &PalletSolution, label: &str) -> Visual {
        let pallet_name = if sol.pallet.id.is_empty() {
            sol.pallet.name.clone()
        } else {
            sol.pallet.id.clone()
        };
        let title = if pallet_name.is_empty() {
            format!("{label}: {} st", nl(sol.count as f64, 0))
        } else {
            format!("{label}: {} st op {pallet_name}", nl(sol.count as f64, 0))
        };
        let mut chips = vec![
            sol.ti_hi.clone(),
            format!("{} mm", mm(sol.total_height)),
            format!("{} kg", nl_auto(sol.total_weight, 0)),
            format!("lucht {}%", nl(sol.air_pct, 1)),
        ];
        if sol.units != sol.count as u64 && sol.units > 0 {
            chips.insert(1, format!("{} producten", nl(sol.units as f64, 0)));
        }
        chips.retain(|c| !c.trim().is_empty());
        Visual {
            scene: pallet_scene(sol),
            title,
            chips,
        }
    }

    /// Pallets in a container (None when there is no pallet load).
    pub fn container_pallets(
        c: &ContainerSolution,
        pallet: Option<&PalletSolution>,
    ) -> Option<Visual> {
        let load = c.via_pallets.as_ref()?;
        if load.floor.places.is_empty() {
            return None;
        }
        let id = if c.container.id.is_empty() {
            c.container.name.clone()
        } else {
            c.container.id.clone()
        };
        let title = format!("Container {id}: {} pallets", nl(load.count as f64, 0));
        let mut chips = vec![
            format!("{} st", nl(load.units as f64, 0)),
            format!("{} kg", nl_auto(load.weight, 0)),
            format!("vulling {}%", nl(load.volume_eff_pct, 1)),
        ];
        if load.tiers > 1 {
            chips.push(format!("{} hoog gestapeld", load.tiers));
        }
        Some(Visual {
            scene: container_pallets_scene(&c.container, load, pallet),
            title,
            chips,
        })
    }

    /// Loose cases in a container (None when there is no loose load).
    pub fn container_cases(c: &ContainerSolution) -> Option<Visual> {
        let load = c.loose.as_ref()?;
        if load.count == 0 {
            return None;
        }
        let id = if c.container.id.is_empty() {
            c.container.name.clone()
        } else {
            c.container.id.clone()
        };
        let title = format!("Container {id}: {} dozen los", nl(load.count as f64, 0));
        let mut chips = vec![
            format!("{} kg", nl_auto(load.weight, 0)),
            format!("vulling {}%", nl(load.volume_eff_pct, 1)),
        ];
        if let Some(s) = &load.stack {
            chips.insert(0, format!("{} lagen", s.layers));
        }
        Some(Visual {
            scene: container_cases_scene(&c.container, load),
            title,
            chips,
        })
    }

    fn subtitle(&self, view: View) -> String {
        let [l, w, h] = self.scene.dims;
        match view {
            View::Iso => {
                let n = self.scene.case_count();
                if n > 0 {
                    format!("{} dozen", nl(n as f64, 0))
                } else {
                    String::new()
                }
            }
            View::Front => format!("breedte {} x hoogte {} mm", mm(w), mm(h)),
            View::Side => format!("lengte {} x hoogte {} mm", mm(l), mm(h)),
            View::Top => format!("lengte {} x breedte {} mm", mm(l), mm(w)),
        }
    }

    fn panel(&self, out: &mut String, view: View, x: f64, y: f64, w: f64, h: f64) {
        let _ = write!(
            out,
            r##"<rect x="{x:.1}" y="{y:.1}" width="{w:.1}" height="{h:.1}" rx="10" fill="#FFFFFF" stroke="#E2E8F0"/>"##
        );
        let _ = write!(
            out,
            r##"<text x="{:.1}" y="{:.1}" font-size="15" font-weight="700" fill="#0F172A">{}<tspan font-weight="400" fill="#64748B" dx="10">{}</tspan></text>"##,
            x + 16.0,
            y + 27.0,
            view.title(),
            esc(&self.subtitle(view))
        );
        let d = draw(&self.scene, view);
        d.emit(out, x + 6.0, y + 38.0, w - 12.0, h - 44.0);
        if view == View::Top && self.scene.has_tipped() {
            let lx = x + 16.0;
            let ly = y + h - 20.0;
            let up = palette(Material::Case);
            let tp = palette(Material::CaseTipped);
            let _ = write!(
                out,
                r##"<g font-size="12" fill="#475569"><rect x="{lx:.1}" y="{:.1}" width="12" height="12" rx="2" fill="{}" stroke="{}"/><text x="{:.1}" y="{ly:.1}">rechtop</text><rect x="{:.1}" y="{:.1}" width="12" height="12" rx="2" fill="{}" stroke="{}"/><text x="{:.1}" y="{ly:.1}">gekanteld</text></g>"##,
                ly - 10.0,
                up.top,
                up.stroke,
                lx + 18.0,
                lx + 82.0,
                ly - 10.0,
                tp.top,
                tp.stroke,
                lx + 100.0
            );
        }
    }

    fn header(&self, out: &mut String, width: f64) {
        let _ = write!(
            out,
            r##"<defs><linearGradient id="hdr" x1="0" y1="0" x2="1" y2="0"><stop offset="0" stop-color="#0F172A"/><stop offset="1" stop-color="#1E3A5F"/></linearGradient></defs><rect x="0" y="0" width="{width}" height="{HEADER_H}" fill="url(#hdr)"/>"##
        );
        let _ = write!(
            out,
            r##"<text x="20" y="37" font-size="22" font-weight="700" fill="#FFFFFF">{}</text>"##,
            esc(&self.title)
        );
        let mut cx = 20.0 + approx_text_w(&self.title, 22.0) + 22.0;
        for chip in &self.chips {
            let cw = approx_text_w(chip, 15.0) + 24.0;
            if cx + cw > width - 150.0 {
                break;
            }
            let _ = write!(
                out,
                r##"<rect x="{cx:.1}" y="13" width="{cw:.1}" height="30" rx="15" fill="#FFFFFF" fill-opacity="0.10" stroke="#FFFFFF" stroke-opacity="0.25"/><text x="{:.1}" y="33.5" font-size="15" font-weight="600" fill="#F1F5F9" text-anchor="middle">{}</text>"##,
                cx + cw / 2.0,
                esc(chip)
            );
            cx += cw + 10.0;
        }
        let _ = write!(
            out,
            r##"<text x="{:.1}" y="35" font-size="13" font-weight="600" fill="#94A3B8" text-anchor="end">StackBuilder RS</text>"##,
            width - 20.0
        );
    }

    /// The 4-view overview plate (1400 x 1136 px).
    pub fn plate_svg(&self) -> String {
        let mut out = String::with_capacity(64 * 1024);
        let _ = write!(
            out,
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="{PLATE_W}" height="{PLATE_H}" viewBox="0 0 {PLATE_W} {PLATE_H}" font-family="{FONT}"><rect width="100%" height="100%" fill="#F1F5F9"/>"##
        );
        self.header(&mut out, PLATE_W);
        let gap = 10.0;
        let pw = (PLATE_W - 3.0 * gap) / 2.0;
        let ph = (PLATE_H - HEADER_H - 3.0 * gap) / 2.0;
        let views = [
            (View::Iso, 0, 0),
            (View::Front, 1, 0),
            (View::Side, 0, 1),
            (View::Top, 1, 1),
        ];
        for (v, cx, cy) in views {
            let x = gap + cx as f64 * (pw + gap);
            let y = HEADER_H + gap + cy as f64 * (ph + gap);
            self.panel(&mut out, v, x, y, pw, ph);
        }
        out.push_str("</svg>");
        out
    }

    /// One view on its own (960 x 760 px) with the title bar.
    pub fn view_svg(&self, view: View) -> String {
        let mut out = String::with_capacity(32 * 1024);
        let _ = write!(
            out,
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="{VIEW_W}" height="{VIEW_H}" viewBox="0 0 {VIEW_W} {VIEW_H}" font-family="{FONT}"><rect width="100%" height="100%" fill="#F1F5F9"/>"##
        );
        self.header(&mut out, VIEW_W);
        self.panel(
            &mut out,
            view,
            10.0,
            HEADER_H + 10.0,
            VIEW_W - 20.0,
            VIEW_H - HEADER_H - 20.0,
        );
        out.push_str("</svg>");
        out
    }

    /// Just the isometric drawing, no header (for inline report thumbnails).
    pub fn thumb_svg(&self, w: f64, h: f64) -> String {
        let mut out = String::with_capacity(16 * 1024);
        let _ = write!(
            out,
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="0 0 {w} {h}" font-family="{FONT}">"#
        );
        let mut d = draw_iso(&self.scene);
        d.items.retain(|i| !matches!(i, Item::Text { .. }));
        d.emit(&mut out, 0.0, 0.0, w, h);
        out.push_str("</svg>");
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sample;

    #[test]
    fn pallet_plate_is_valid_svg() {
        let v = Visual::pallet(&sample::sample_pallet_solution(), "Optie 1");
        let s = v.plate_svg();
        assert!(s.starts_with("<svg"));
        assert!(s.ends_with("</svg>"));
        assert!(s.contains("Optie 1: 44 st op EUR"));
        assert!(s.contains("7 x 5 + 9 x 1"));
        assert!(s.contains("Vooraanzicht"));
        assert!(s.contains("gekanteld"));
        for v2 in View::ALL {
            assert!(v.view_svg(v2).contains(v2.title()));
        }
    }

    #[test]
    fn culling_keeps_only_the_shell() {
        let c = sample::sample_container();
        let v = Visual::container_cases(&c).unwrap();
        let n = v.scene.boxes.len();
        let vis = cull_iso(&v.scene.boxes);
        assert!(vis.len() < n / 3, "{} of {n}", vis.len());
        // all top-layer boxes stay visible
        let top = v.scene.boxes.iter().map(|b| b.max()[2]).fold(0.0, f64::max);
        let tops = v
            .scene
            .boxes
            .iter()
            .enumerate()
            .filter(|(_, b)| (b.max()[2] - top).abs() < 1e-6)
            .count();
        assert!(
            vis.iter()
                .filter(|&&i| (v.scene.boxes[i].max()[2] - top).abs() < 1e-6)
                .count()
                == tops
        );
        let front = cull_ortho(&v.scene.boxes, 0, 1);
        assert_eq!(front.len(), 8 * 11);
        let topv = cull_top(&v.scene.boxes);
        assert_eq!(topv.len(), 248);
    }

    #[test]
    fn iso_order_respects_behind() {
        let s = pallet_scene(&sample::sample_pallet_solution());
        let order = iso_order(&s.boxes, (0..s.boxes.len()).collect());
        assert_eq!(order.len(), s.boxes.len());
        let pos: HashMap<usize, usize> = order.iter().enumerate().map(|(p, i)| (*i, p)).collect();
        for a in 0..s.boxes.len() {
            for b in 0..s.boxes.len() {
                let (ba, bb) = (&s.boxes[a], &s.boxes[b]);
                let (p, q) = (iso_bbox(ba), iso_bbox(bb));
                let overlap =
                    !(p.0 >= q.2 - EPS || q.0 >= p.2 - EPS || p.1 >= q.3 - EPS || q.1 >= p.3 - EPS);
                if a != b && overlap && behind(ba, bb) && !behind(bb, ba) {
                    assert!(pos[&a] < pos[&b], "{ba:?} must be drawn before {bb:?}");
                }
            }
        }
    }

    #[test]
    fn container_plates() {
        let c = sample::sample_container();
        let p = sample::sample_pallet_solution();
        let v = Visual::container_pallets(&c, Some(&p)).unwrap();
        assert!(v.plate_svg().contains("25 pallets"));
        let v = Visual::container_cases(&c).unwrap();
        assert!(v.plate_svg().contains("2.728 dozen los"));
    }
}
