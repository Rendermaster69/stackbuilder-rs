//! A flat list of axis-aligned boxes for a loaded pallet or container, built from the engine's
//! layer patterns and stack. Shared by the SVG plates; also handy for any other renderer.
//!
//! Coordinates follow the model: x = length, y = width, z = up, millimetres, origin at the
//! lower-left-front corner of the carrier.

use sb_core::{Axis, ContainerDef, ContainerLoad, PalletDef, PalletSolution, Place2};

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
}

impl Scene {
    pub fn has_tipped(&self) -> bool {
        self.boxes.iter().any(|b| b.mat == Material::CaseTipped)
    }
    pub fn case_count(&self) -> usize {
        self.boxes
            .iter()
            .filter(|b| matches!(b.mat, Material::Case | Material::CaseTipped))
            .count()
    }
}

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

/// The cases of a pallet solution, `z0` = height of the pallet deck.
pub fn load_boxes(sol: &PalletSolution, z0: f64) -> Vec<Box3> {
    let mut out = Vec::with_capacity(sol.count as usize);
    for layer in &sol.stack {
        let Some(pat) = sol.patterns.get(layer.pattern as usize) else {
            continue;
        };
        if pat.places.is_empty() {
            continue;
        }
        let tipped = pat.orient.vertical != Axis::Height;
        let mut minx = f64::MAX;
        let mut maxx = f64::MIN;
        let mut miny = f64::MAX;
        let mut maxy = f64::MIN;
        for pl in &pat.places {
            let (w, d) = footprint(pat.a, pat.b, pl);
            minx = minx.min(pl.x);
            maxx = maxx.max(pl.x + w);
            miny = miny.min(pl.y);
            maxy = maxy.max(pl.y + d);
        }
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
                mat: if tipped {
                    Material::CaseTipped
                } else {
                    Material::Case
                },
            });
        }
    }
    out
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
    let tiers = load.tiers.max(1);
    let floor = &load.floor;
    let positions = floor.places.len();
    let detailed =
        pallet.is_some_and(|p| p.count as usize * positions * tiers as usize <= DETAIL_LIMIT);
    let unit_h = pallet
        .map(|p| p.total_height)
        .filter(|h| *h > 0.0)
        .unwrap_or(floor.height.max(1.0));
    let template_load = pallet.map(|p| load_boxes(p, 0.0)).unwrap_or_default();
    for pl in &floor.places {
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
    }
}

/// Loose cases in the container (`load.kind == "cases"`).
pub fn container_cases_scene(c: &ContainerDef, load: &ContainerLoad) -> Scene {
    let boxes = match &load.stack {
        Some(sol) => {
            let z0 = if sol.pallet.height > 0.0 && sol.pallet.height < 300.0 {
                sol.pallet.height
            } else {
                0.0
            };
            load_boxes(sol, z0)
        }
        None => {
            let floor = &load.floor;
            let tipped = floor.orient.vertical != Axis::Height;
            let mut v = Vec::new();
            for t in 0..load.tiers.max(1) {
                for pl in &floor.places {
                    let (w, d) = footprint(floor.a, floor.b, pl);
                    v.push(Box3 {
                        min: [pl.x, pl.y, t as f64 * floor.height],
                        size: [w, d, floor.height],
                        mat: if tipped {
                            Material::CaseTipped
                        } else {
                            Material::Case
                        },
                    });
                }
            }
            v
        }
    };
    Scene {
        boxes,
        container: Some([c.length, c.width, c.height]),
        dims: [c.length, c.width, c.height],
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
}
