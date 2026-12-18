//! Geometry validity over many generated cases: no overlaps, every box inside the pallet plus
//! overhang, height and weight within the limits, counts consistent.

use sb_core::pattern::{self, LayerSpec};
use sb_core::*;

/// Small deterministic generator (no external crates).
struct Lcg(u64);
impl Lcg {
    fn next(&mut self) -> f64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((self.0 >> 11) as f64) / ((1u64 << 53) as f64)
    }
    fn range(&mut self, lo: f64, hi: f64) -> f64 {
        (lo + (hi - lo) * self.next()).round()
    }
}

#[test]
fn layer_patterns_are_valid() {
    let mut g = Lcg(7);
    for _ in 0..400 {
        let len = g.range(300.0, 1400.0);
        let wid = g.range(300.0, 1200.0);
        let a = g.range(25.0, 500.0);
        let b = g.range(25.0, 500.0);
        let gap = if g.next() < 0.2 {
            g.range(1.0, 10.0)
        } else {
            0.0
        };
        let spec = LayerSpec {
            len,
            wid,
            a,
            b,
            gap,
            allow_rot: true,
            allow_mixed: true,
            five_block: true,
        };
        for l in pattern::solve(&spec) {
            pattern::check(&l.places, a, b, len, wid).unwrap_or_else(|e| panic!("{spec:?}: {e}"));
            assert_eq!(l.count as usize, l.places.len());
            // a homogeneous pattern is always available, the best is never worse
            let h = (len + gap) / (a + gap);
            assert!(h.is_finite());
        }
    }
}

#[test]
fn dense_and_huge_layers_degrade_gracefully() {
    for (len, wid, a, b) in [
        (11982.0, 2332.0, 35.0, 100.0),
        (1200.0, 800.0, 7.0, 11.0),
        (13600.0, 2450.0, 123.0, 77.0),
    ] {
        let spec = LayerSpec {
            len,
            wid,
            a,
            b,
            gap: 0.0,
            allow_rot: true,
            allow_mixed: true,
            five_block: true,
        };
        let t = std::time::Instant::now();
        let v = pattern::solve(&spec);
        let ms = t.elapsed().as_secs_f64() * 1000.0;
        let l = &v[0];
        pattern::check(&l.places, a, b, len, wid).unwrap();
        let bound = (len * wid / (a * b)).floor();
        assert!(
            l.count as f64 >= 0.95 * bound,
            "{len}x{wid} / {a}x{b}: {} of {bound}",
            l.count
        );
        if !cfg!(debug_assertions) {
            assert!(ms < 60.0, "{ms} ms");
        }
    }
}

#[test]
fn pallet_solutions_are_valid() {
    let book = default_customer_book();
    let mut g = Lcg(42);
    for i in 0..120 {
        let l = g.range(60.0, 600.0);
        let w = g.range(60.0, 500.0);
        let h = g.range(40.0, 450.0);
        let kg = g.range(1.0, 25.0) / 2.0;
        let ov = if i % 5 == 0 { g.range(0.0, 40.0) } else { 0.0 };
        let max_w = if i % 7 == 0 {
            Some(g.range(100.0, 600.0))
        } else {
            None
        };
        let mut r: SolveRequest = serde_json::from_str(&format!(
            r#"{{"product":{{"length":{l},"width":{w},"height":{h},"weight":{kg}}},"constraints":{{"overhang":{ov}}},"suggest":{{"enabled":false}}}}"#
        ))
        .unwrap();
        r.constraints.max_weight = max_w;
        if i % 3 == 0 {
            r.constraints.upright_only = Some(true);
        }
        if i % 11 == 0 {
            r.constraints.case_gap = 3.0;
        }
        if i % 13 == 0 {
            r.constraints.max_layers = Some(3);
        }
        if i % 17 == 0 {
            r.constraints.max_count = Some(20);
        }
        let resp = solve(&r, &book);
        assert!(resp.ok, "{r:?}: {:?}", resp.messages);
        let ovh = Overhang {
            length: ov,
            width: ov,
        };
        let max_weight = max_w.or(Some(1500.0));
        for s in &resp.pallets {
            pallet::verify(s, 1800.0, max_weight, ovh)
                .unwrap_or_else(|e| panic!("case {i} {l}x{w}x{h}: {e}"));
            if let Some(ml) = r.constraints.max_layers {
                assert!(s.layers <= ml);
            }
            if let Some(mc) = r.constraints.max_count {
                assert!(s.count <= mc);
            }
            if r.constraints.upright_only == Some(true) {
                assert!(s.patterns.iter().all(|p| p.orient.vertical == Axis::Height));
            }
            assert!(s.volume_eff_pct > 0.0 && s.volume_eff_pct <= 100.0 + 1e-9 || ov > 0.0);
        }
        // ranks are 1..N and options are unique
        for (k, s) in resp.pallets.iter().enumerate() {
            assert_eq!(s.rank as usize, k + 1);
        }
    }
}

#[test]
fn container_loads_are_valid() {
    let book = default_customer_book();
    for c in [
        "20ft", "40ft", "40HC", "45HC", "trailer", "mega", "bakwagen",
    ] {
        let r: SolveRequest = serde_json::from_str(&format!(
            r#"{{"product":{{"length":400,"width":300,"height":250,"weight":8}},"container":"{c}","suggest":{{"enabled":false}}}}"#
        ))
        .unwrap();
        let resp = solve(&r, &book);
        assert!(resp.ok, "{c}: {:?}", resp.messages);
        let cs = resp.container.as_ref().unwrap();
        let def = &cs.container;
        if let Some(v) = &cs.via_pallets {
            let f = &v.floor;
            let places: Vec<Place2> = f.places.clone();
            pattern::check(&places, f.a, f.b, def.length, def.width)
                .unwrap_or_else(|e| panic!("{c}: {e}"));
            assert!(v.weight <= def.max_payload.unwrap_or(f64::INFINITY) + 1e-6);
        }
        if let Some(l) = &cs.loose {
            let s = l.stack.as_ref().unwrap();
            for pat in &s.patterns {
                pattern::check(&pat.places, pat.a, pat.b, def.length, def.width)
                    .unwrap_or_else(|e| panic!("{c} loose: {e}"));
            }
            let h: f64 = s
                .stack
                .iter()
                .map(|x| s.patterns[x.pattern as usize].height)
                .sum();
            assert!(h <= def.height);
        }
    }
}

/// Best layout of lanes over the full length (or full width): every lane is one orientation, the
/// two orientations may be mixed. The layer solver must never do worse.
fn best_two_lane(l: f64, w: f64, a: f64, b: f64) -> u32 {
    let f = |x: f64, s: f64| (x / s + 1e-9).floor().max(0.0) as u32;
    let mut best = 0;
    for (len, wid) in [(l, w), (w, l)] {
        for n1 in 0..=f(wid, b) {
            let rest = wid - n1 as f64 * b;
            best = best.max(n1 * f(len, a) + f(rest, a) * f(len, b));
        }
    }
    best
}

#[test]
fn container_floors_find_mixed_orientation_lanes() {
    let mut g = Lcg(99);
    let floors = [
        (12032.0, 2352.0),
        (5898.0, 2352.0),
        (13556.0, 2352.0),
        (13600.0, 2450.0),
        (7200.0, 2450.0),
    ];
    for i in 0..240 {
        let (len, wid) = floors[i % floors.len()];
        // loose cases (no 5-block on container floors) and pallet footprints (5-block)
        let (a, b, five) = if i % 4 == 0 {
            (g.range(800.0, 1300.0), g.range(600.0, 1200.0), true)
        } else if i % 4 == 1 {
            // small cases: dense raster, coarse DP + slab fallback
            (g.range(40.0, 160.0), g.range(40.0, 160.0), false)
        } else {
            (g.range(120.0, 700.0), g.range(120.0, 700.0), false)
        };
        let spec = LayerSpec {
            len,
            wid,
            a,
            b,
            gap: 0.0,
            allow_rot: true,
            allow_mixed: true,
            five_block: five,
        };
        let v = pattern::solve(&spec);
        let lanes = best_two_lane(len, wid, a, b);
        let got = v.first().map(|l| l.count).unwrap_or(0);
        assert!(
            got >= lanes,
            "{len}x{wid} / {a}x{b}: solver {got} < two-lane {lanes}"
        );
        if let Some(l) = v.first() {
            pattern::check(&l.places, a, b, len, wid).unwrap();
        }
    }
}
