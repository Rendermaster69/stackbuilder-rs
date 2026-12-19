//! A flat list of axis-aligned boxes for a loaded pallet or container, built from the engine's
//! layer patterns and stack. Shared by the SVG plates; also handy for any other renderer.
//!
//! Coordinates follow the model: x = length, y = width, z = up, millimetres, origin at the
//! lower-left-front corner of the carrier.

use sb_core::{Axis, ContainerDef, ContainerLoad, LayerPattern, PalletDef, PalletSolution, Place2};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Material {
    /// Case standing upright (brown, like the plugin).
    Case,
    /// Case tipped on a side (blue, like the plugin).
    CaseTipped,
    /// Pallet timber.
    Wood,
    /// A whole pallet load drawn as one block (container overviews).
    Load,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Box3 {
    pub min: [f64; 3],
    pub size: [f64; 3],
    pub mat: Material,
}

impl Box3 {
    pub fn max(&self) -> [f64; 3] {
        [
            self.min[0] + self.size[0],
            self.min[1] + self.size[1],
            self.min[2] + self.size[2],
        ]
    }
    pub fn is_load(&self) -> bool {
        self.mat != Material::Wood
    }
}

#[derive(Debug, Clone, Default)]
pub struct Scene {
    pub boxes: Vec<Box3>,
    /// Internal container size, drawn as a wireframe.
    pub container: Option<[f64; 3]>,
    /// Size shown in the dimension lines and view titles: length, width, height.
    pub dims: [f64; 3],
    /// Number of cases when they are drawn as layer blocks (None: one box per case).
    pub cases: Option<usize>,
}

impl Scene {
    pub fn has_tipped(&self) -> bool {
        self.boxes.iter().any(|b| b.mat == Material::CaseTipped)
    }
    pub fn case_count(&self) -> usize {
        self.cases.unwrap_or_else(|| {
            self.boxes
                .iter()
                .filter(|b| matches!(b.mat, Material::Case | Material::CaseTipped))
                .count()
        })
    }
}

/// Most cases of one pallet load (or one loose container load) drawn one by one; above it each
/// layer is drawn as one block. Keeps culling and painter's order (quadratic per layer) fast,
/// also for a 5 mm cube with millions of cases or a client-supplied solution.
pub const CASE_DETAIL_LIMIT: usize = 10_000;
/// Most layer blocks; above it the whole load is one block.
pub const LAYER_LIMIT: usize = 2_000;
/// Most pallet positions x tiers drawn in a container.
pub const UNIT_LIMIT: usize = 500;

/// Timber of a pallet: bottom boards, blocks and top deck boards. `rot` turns it 90 degrees.
pub fn pallet_boxes(p: &PalletDef, origin: [f64; 3], rot: bool) -> Vec<Box3> {
    let (l, w) = if rot {
        (p.width, p.length)
    } else {
        (p.length, p.width)
    };
    let h = p.height;
    let mut out = Vec::new();
    if l <= 0.0 || w <= 0.0 || h <= 0.0 {
        return out;
    }
    let mk = |x: f64, y: f64, z: f64, sx: f64, sy: f64, sz: f64| Box3 {
        min: [origin[0] + x, origin[1] + y, origin[2] + z],
        size: [sx, sy, sz],
        mat: Material::Wood,
    };
    if h < 40.0 {
        out.push(mk(0.0, 0.0, 0.0, l, w, h));
        return out;
    }
    let along_x = l >= w;
    let (long, short) = if along_x { (l, w) } else { (w, l) };
    let tb = 22.0f64.min(h * 0.2);
    let bb = 22.0f64.min(h * 0.15);
    let bh = h - tb - bb;
    let board_w = (short * 0.12).max(20.0);
    let block_l = (long * 0.12).max(20.0);
    let across = [0.0, (short - board_w) / 2.0, short - board_w];
    let along = [0.0, (long - block_l) / 2.0, long - block_l];
    // (along, across, z, size along, size across, size z) -> box
    let push = |out: &mut Vec<Box3>, a: f64, c: f64, z: f64, sa: f64, sc: f64, sz: f64| {
        if along_x {
            out.push(mk(a, c, z, sa, sc, sz))
        } else {
            out.push(mk(c, a, z, sc, sa, sz))
        }
    };
    for c in across {
        push(&mut out, 0.0, c, 0.0, long, board_w, bb);
    }
    for c in across {
        for a in along {
            push(&mut out, a, c, bb, block_l, board_w, bh);
        }
    }
    let top_w = (short * 0.14).max(20.0);
    for i in 0..5 {
        let c = i as f64 * (short - top_w) / 4.0;
        push(&mut out, 0.0, c, bb + bh, long, top_w, tb);
    }
    out
}

fn footprint(pat_a: f64, pat_b: f64, pl: &Place2) -> (f64, f64) {
    if pl.rot {
        (pat_b, pat_a)
    } else {
        (pat_a, pat_b)
    }
}

/// Number of cases the stack of `sol` really places, counted from its patterns. Never taken
/// from `sol.count`: a client may send any solution to the export routes.
pub fn stack_case_count(sol: &PalletSolution) -> usize {
    sol.stack
        .iter()
        .map(|l| {
            sol.patterns
                .get(l.pattern as usize)
                .map_or(0, |p| p.places.len())
        })
        .fold(0, usize::saturating_add)
}

/// Bounding box (min x, min y, max x, max y) of a layer pattern.
fn pattern_bounds(pat: &LayerPattern) -> (f64, f64, f64, f64) {
    let mut b = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
    for pl in &pat.places {
        let (w, d) = footprint(pat.a, pat.b, pl);
        b.0 = b.0.min(pl.x);
        b.1 = b.1.min(pl.y);
        b.2 = b.2.max(pl.x + w);
        b.3 = b.3.max(pl.y + d);
    }
    b
}

fn case_mat(pat: &LayerPattern) -> Material {
    if pat.orient.vertical != Axis::Height {
        Material::CaseTipped
    } else {
        Material::Case
    }
}

/// The cases of a pallet solution, `z0` = height of the pallet deck. Up to
/// [`CASE_DETAIL_LIMIT`] cases one box per case, above it one block per layer, and above
/// [`LAYER_LIMIT`] layers one block for the whole load, so the work stays bounded whatever the
/// solution holds.
pub fn load_boxes(sol: &PalletSolution, z0: f64) -> Vec<Box3> {
    let n = stack_case_count(sol);
    if n > CASE_DETAIL_LIMIT {
        return load_blocks(sol, z0);
    }
    let mut out = Vec::with_capacity(n);
    for layer in &sol.stack {
        let Some(pat) = sol.patterns.get(layer.pattern as usize) else {
            continue;
        };
        if pat.places.is_empty() {
            continue;
        }
        let mat = case_mat(pat);
        let (minx, miny, maxx, maxy) = pattern_bounds(pat);
        for pl in &pat.places {
            let (w, d) = footprint(pat.a, pat.b, pl);
            let mut x = pl.x;
            let mut y = pl.y;
            if layer.flip_x {
                x = minx + maxx - (x + w);
            }
            if layer.flip_y {
                y = miny + maxy - (y + d);
            }
            out.push(Box3 {
                min: [x, y, z0 + layer.z],
                size: [w, d, pat.height],
                mat,
            });
        }
    }
    out
}

/// A large load: one block per layer (the layer's footprint), or one block in all when there
/// are more than [`LAYER_LIMIT`] layers.
fn load_blocks(sol: &PalletSolution, z0: f64) -> Vec<Box3> {
    // bounds once per pattern: many layers may share one huge pattern
    let bounds: Vec<Option<(f64, f64, f64, f64)>> = sol
        .patterns
        .iter()
        .map(|p| (!p.places.is_empty()).then(|| pattern_bounds(p)))
        .collect();
    let layers = sol.stack.iter().filter_map(|l| {
        let i = l.pattern as usize;
        Some((l, sol.patterns.get(i)?, bounds.get(i).copied().flatten()?))
    });
    if sol.stack.len() <= LAYER_LIMIT {
        return layers
            .map(|(l, pat, (x0, y0, x1, y1))| Box3 {
                min: [x0, y0, z0 + l.z],
                size: [x1 - x0, y1 - y0, pat.height],
                mat: case_mat(pat),
            })
            .collect();
    }
    let mut lo = [f64::MAX; 3];
    let mut hi = [f64::MIN; 3];
    for (l, pat, (x0, y0, x1, y1)) in layers {
        lo = [lo[0].min(x0), lo[1].min(y0), lo[2].min(l.z)];
        hi = [hi[0].max(x1), hi[1].max(y1), hi[2].max(l.z + pat.height)];
    }
    if lo[0] > hi[0] {
        return vec![];
    }
    vec![Box3 {
        min: [lo[0], lo[1], z0 + lo[2]],
        size: [hi[0] - lo[0], hi[1] - lo[1], hi[2] - lo[2]],
        mat: Material::Case,
    }]
}

/// `Some(count)` when [`load_boxes`] draws the load as blocks.
fn block_count(sol: &PalletSolution) -> Option<usize> {
    let n = stack_case_count(sol);
    (n > CASE_DETAIL_LIMIT).then_some(n)
}

/// A loaded pallet.
pub fn pallet_scene(sol: &PalletSolution) -> Scene {
    let mut boxes = pallet_boxes(&sol.pallet, [0.0, 0.0, 0.0], false);
    boxes.extend(load_boxes(sol, sol.pallet.height));
    let total = if sol.total_height > 0.0 {
        sol.total_height
    } else {
        boxes.iter().map(|b| b.max()[2]).fold(0.0, f64::max)
    };
    let (mut l, mut w) = (sol.pallet.length, sol.pallet.width);
    if l <= 0.0 || w <= 0.0 {
        l = sol.load_dims.length;
        w = sol.load_dims.width;
    }
    Scene {
        boxes,
        container: None,
        dims: [l, w, total],
        cases: block_count(sol),
    }
}

/// Maximum number of individual cases drawn in a container overview; above it each pallet load
/// is drawn as one block.
pub const DETAIL_LIMIT: usize = 6000;

/// Pallets on the container floor (`load.kind == "pallets"`).
pub fn container_pallets_scene(
    c: &ContainerDef,
    load: &ContainerLoad,
    pallet: Option<&PalletSolution>,
) -> Scene {
    let mut boxes = Vec::new();
    let floor = &load.floor;
    // positions x tiers is bounded (a client-supplied load may claim billions of tiers)
    let positions = floor.places.len().min(UNIT_LIMIT);
    let tiers = (load.tiers.max(1) as usize).min((UNIT_LIMIT / positions.max(1)).max(1));
    let detailed = pallet.is_some_and(|p| {
        stack_case_count(p)
            .saturating_mul(positions)
            .saturating_mul(tiers)
            <= DETAIL_LIMIT
    });
    let unit_h = pallet
        .map(|p| p.total_height)
        .filter(|h| *h > 0.0)
        .unwrap_or(floor.height.max(1.0));
    let template_load = match pallet {
        Some(p) if detailed => load_boxes(p, 0.0),
        _ => vec![],
    };
    for pl in floor.places.iter().take(positions) {
        let (fw, fd) = footprint(floor.a, floor.b, pl);
        for t in 0..tiers {
            let z = t as f64 * unit_h;
            match pallet {
                Some(sol) => {
                    let pdef = &sol.pallet;
                    let (pw, pd) = if pl.rot {
                        (pdef.width, pdef.length)
                    } else {
                        (pdef.length, pdef.width)
                    };
                    let ox = pl.x + (fw - pw) / 2.0;
                    let oy = pl.y + (fd - pd) / 2.0;
                    boxes.extend(pallet_boxes(pdef, [ox, oy, z], pl.rot));
                    let deck = z + pdef.height;
                    if detailed {
                        for b in &template_load {
                            let (bx, by, sx, sy) = if pl.rot {
                                (b.min[1], b.min[0], b.size[1], b.size[0])
                            } else {
                                (b.min[0], b.min[1], b.size[0], b.size[1])
                            };
                            boxes.push(Box3 {
                                min: [ox + bx, oy + by, deck + b.min[2]],
                                size: [sx, sy, b.size[2]],
                                mat: b.mat,
                            });
                        }
                    } else {
                        let ld = sol.load_dims;
                        let (lw, ldp) = if pl.rot {
                            (ld.width, ld.length)
                        } else {
                            (ld.length, ld.width)
                        };
                        let lh = if ld.height > 0.0 {
                            ld.height
                        } else {
                            (unit_h - pdef.height).max(1.0)
                        };
                        boxes.push(Box3 {
                            min: [ox + (pw - lw) / 2.0, oy + (pd - ldp) / 2.0, deck],
                            size: [lw, ldp, lh],
                            mat: Material::Load,
                        });
                    }
                }
                None => {
                    boxes.push(Box3 {
                        min: [pl.x, pl.y, z],
                        size: [fw, fd, unit_h],
                        mat: Material::Load,
                    });
                }
            }
        }
    }
    Scene {
        boxes,
        container: Some([c.length, c.width, c.height]),
        dims: [c.length, c.width, c.height],
        cases: None,
    }
}

/// Loose cases in the container (`load.kind == "cases"`).
pub fn container_cases_scene(c: &ContainerDef, load: &ContainerLoad) -> Scene {
    let (boxes, cases) = match &load.stack {
        Some(sol) => {
            let z0 = if sol.pallet.height > 0.0 && sol.pallet.height < 300.0 {
                sol.pallet.height
            } else {
                0.0
            };
            (load_boxes(sol, z0), block_count(sol))
        }
        None => {
            let floor = &load.floor;
            let mat = case_mat(floor);
            let tiers = load.tiers.max(1) as usize;
            let n = floor.places.len().saturating_mul(tiers);
            let mut v = Vec::new();
            if n <= CASE_DETAIL_LIMIT {
                for t in 0..tiers {
                    for pl in &floor.places {
                        let (w, d) = footprint(floor.a, floor.b, pl);
                        v.push(Box3 {
                            min: [pl.x, pl.y, t as f64 * floor.height],
                            size: [w, d, floor.height],
                            mat,
                        });
                    }
                }
            } else if !floor.places.is_empty() {
                // one block per tier, or one block in all
                let (x0, y0, x1, y1) = pattern_bounds(floor);
                let (count, h) = if tiers <= LAYER_LIMIT {
                    (tiers, floor.height)
                } else {
                    (1, floor.height * tiers as f64)
                };
                for t in 0..count {
                    v.push(Box3 {
                        min: [x0, y0, t as f64 * h],
                        size: [x1 - x0, y1 - y0, h],
                        mat,
                    });
                }
            }
            (v, (n > CASE_DETAIL_LIMIT).then_some(n))
        }
    };
    Scene {
        boxes,
        container: Some([c.length, c.width, c.height]),
        dims: [c.length, c.width, c.height],
        cases,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sample;

    #[test]
    fn builds_pallet_scene() {
        let sol = sample::sample_pallet_solution();
        let s = pallet_scene(&sol);
        assert_eq!(s.case_count(), 44);
        assert!(s.has_tipped());
        assert_eq!(s.dims, [1200.0, 800.0, 1579.0]);
        // flipped layers stay inside the pattern bounding box
        let cases: Vec<_> = s.boxes.iter().filter(|b| b.is_load()).collect();
        for b in cases {
            assert!(b.min[0] >= 22.0 && b.max()[0] <= 1178.0, "{b:?}");
        }
        let top = s.boxes.iter().map(|b| b.max()[2]).fold(0.0, f64::max);
        assert!((top - 1579.0).abs() < 1e-6);
    }

    #[test]
    fn builds_container_scenes() {
        let c = sample::sample_container();
        let pal = sample::sample_pallet_solution();
        let s = container_pallets_scene(&c.container, c.via_pallets.as_ref().unwrap(), Some(&pal));
        assert_eq!(s.case_count(), 25 * 44);
        let s2 = container_cases_scene(&c.container, c.loose.as_ref().unwrap());
        assert_eq!(s2.case_count(), 2728);
    }

    #[test]
    fn client_counts_do_not_size_the_scene() {
        // a client may send any `count`; only the real places are drawn
        let mut sol = sample::sample_pallet_solution();
        sol.count = u32::MAX;
        assert_eq!(load_boxes(&sol, 0.0).len(), 44);
        assert_eq!(pallet_scene(&sol).case_count(), 44);

        // many layers on one pattern: blocks, then one block
        let layer = sol.stack[0];
        sol.stack = vec![layer; 1500];
        let s = pallet_scene(&sol);
        assert!(s.case_count() > CASE_DETAIL_LIMIT);
        assert_eq!(s.boxes.iter().filter(|b| b.is_load()).count(), 1500);
        let layer = sol.stack[0];
        sol.stack = vec![layer; 100_000];
        let s = pallet_scene(&sol);
        assert_eq!(s.boxes.iter().filter(|b| b.is_load()).count(), 1);
        assert_eq!(s.case_count(), stack_case_count(&sol));

        // a container that claims u32::MAX tiers
        let c = sample::sample_container();
        let mut load = c.via_pallets.clone().unwrap();
        load.tiers = u32::MAX;
        let s =
            container_pallets_scene(&c.container, &load, Some(&sample::sample_pallet_solution()));
        assert!(s.boxes.len() <= UNIT_LIMIT * 40, "{}", s.boxes.len());
        let mut loose = c.loose.clone().unwrap();
        loose.stack = None;
        loose.tiers = u32::MAX;
        let s = container_cases_scene(&c.container, &loose);
        assert_eq!(s.boxes.len(), 1);
        assert!(s.case_count() > CASE_DETAIL_LIMIT);

        // one huge pattern shared by every layer: its bounds are computed once, not per layer
        let mut big = sample::sample_pallet_solution();
        let mut pat = big.patterns[0].clone();
        pat.places = (0..200_000)
            .map(|i| Place2 {
                x: (i % 1000) as f64,
                y: (i / 1000) as f64,
                rot: false,
            })
            .collect();
        big.patterns = vec![pat];
        let mut layer = big.stack[0];
        layer.pattern = 0;
        big.stack = vec![layer; LAYER_LIMIT];
        let t = std::time::Instant::now();
        let s = pallet_scene(&big);
        assert!(t.elapsed().as_secs_f64() < 2.0, "{:?}", t.elapsed());
        assert_eq!(s.boxes.iter().filter(|b| b.is_load()).count(), LAYER_LIMIT);
        assert_eq!(s.case_count(), 200_000 * LAYER_LIMIT);
    }

    #[test]
    fn tiny_cases_are_drawn_per_layer() {
        // 12 x 8 per layer, 160 layers = 15,360 cases: one block per layer
        let mut sol = sample::sample_pallet_solution();
        let mut pat = sol.patterns[0].clone();
        pat.a = 100.0;
        pat.b = 100.0;
        pat.height = 10.0;
        pat.places = (0..96)
            .map(|i| Place2 {
                x: (i % 12) as f64 * 100.0,
                y: (i / 12) as f64 * 100.0,
                rot: false,
            })
            .collect();
        sol.patterns = vec![pat];
        let mut layer = sol.stack[0];
        layer.pattern = 0;
        sol.stack = (0..160)
            .map(|i| {
                let mut l = layer;
                l.z = i as f64 * 10.0;
                l
            })
            .collect();
        let s = pallet_scene(&sol);
        assert_eq!(s.case_count(), 96 * 160);
        let loads: Vec<_> = s.boxes.iter().filter(|b| b.is_load()).collect();
        assert_eq!(loads.len(), 160);
        assert_eq!(loads[0].size, [1200.0, 800.0, 10.0]);
    }
}
