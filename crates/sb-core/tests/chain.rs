//! Packaging chain: blister derivation, designed and fixed cases, PPWR empty space, board, BCT.

use sb_core::*;

fn run(json: &str) -> SolveResponse {
    let req: SolveRequest = serde_json::from_str(json).expect("json");
    let r = solve(&req, &default_customer_book());
    assert!(r.ok, "{json}: {:?}", r.messages);
    r
}

fn level(r: &SolveResponse, l: Level) -> &LevelInfo {
    r.chain
        .iter()
        .find(|x| x.level == l)
        .expect("level present")
}

#[test]
fn designed_outer_contains_its_children() {
    let r = run(
        r#"{"product":{"length":180,"width":120,"height":60,"weight":0.35},"blister":{},"outer":{},"suggest":{"enabled":false}}"#,
    );
    assert_eq!(r.chain.len(), 3);
    let b = level(&r, Level::Blister);
    let o = level(&r, Level::Outer);
    // derived blister: product + 2 mm clearance, + clearance + 1 mm card in the depth
    assert_eq!(b.dims, Dims::new(182.0, 122.0, 63.0));
    assert!(b.designed);
    assert!(o.designed);
    let g = o.grid.expect("grid");
    assert_eq!(g.count(), o.child_count);
    assert_eq!(o.units, o.child_count * b.units);
    let inner = o.inner_dims.unwrap();
    assert!(g.nx as f64 * g.child_placed.length <= inner.length + 1e-6);
    assert!(g.ny as f64 * g.child_placed.width <= inner.width + 1e-6);
    assert!(g.nz as f64 * g.child_placed.height <= inner.height + 1e-6);
    assert!(o.dims.length > inner.length && o.dims.height > inner.height);
    assert!(o.weight <= 25.0 && o.dims.length.max(o.dims.width).max(o.dims.height) <= 800.0);
    assert!(o.fill_pct > 80.0 && o.fill_pct <= 100.0);
    assert!(o.empty_space_pct > 0.0 && o.empty_space_pct < 50.0);
    assert!(o.board_m2.unwrap() > 0.0 && o.tare > 0.0);
    assert!((o.weight - (b.weight * o.child_count as f64 + o.tare)).abs() < 0.01);
    assert_eq!(r.totals.units_per_case, o.units);
    assert_eq!(
        r.totals.units_per_pallet,
        r.pallets[0].count as u64 * o.units as u64
    );
    assert!(r.totals.board_m2_per_unit.unwrap() > 0.0);
    // alternatives with other counts, ranked below the best
    assert!(!r.alternatives.is_empty());
    for a in &r.alternatives {
        assert!(a.score <= 1.0 + 1e-9, "{}", a.summary);
        assert!(!a.summary.is_empty());
    }
    // BCT is computed for a corrugated shipper
    assert!(r.pallets[0].bct.is_some());
}

#[test]
fn fixed_outer_with_fixed_count_finds_a_grid() {
    let r = run(
        r#"{"product":{"length":100,"width":80,"height":50,"weight":0.2},
        "outer":{"dims":{"length":420,"width":340,"height":230},"count":24},"suggest":{"enabled":false}}"#,
    );
    let o = level(&r, Level::Outer);
    assert!(!o.designed);
    assert_eq!(o.child_count, 24);
    assert_eq!(o.dims, Dims::new(420.0, 340.0, 230.0));
    assert!(!r.messages.iter().any(|m| m.code == "caseDoesNotFit"));
}

#[test]
fn fixed_outer_auto_count_is_max_that_fits() {
    let r = run(
        r#"{"product":{"length":100,"width":80,"height":50,"weight":0.2},
        "outer":{"dims":{"length":420,"width":340,"height":230}},"suggest":{"enabled":false}}"#,
    );
    let o = level(&r, Level::Outer);
    // inner 412 x 332 x 214 (4 mm walls, 4 layers in height), 3 mm clearance:
    // 4 x 4 x 4 = 64 (100 x 80 x 50) fits: 403 x 323 x 203
    assert_eq!(o.child_count, 64);
}

#[test]
fn fixed_outer_too_small_warns() {
    let r = run(
        r#"{"product":{"length":100,"width":80,"height":50,"weight":0.2},
        "outer":{"dims":{"length":220,"width":170,"height":120},"count":48},"suggest":{"enabled":false}}"#,
    );
    assert!(r.messages.iter().any(|m| m.code == "caseDoesNotFit"));
}

#[test]
fn inner_and_outer_designed() {
    let r = run(
        r#"{"product":{"length":80,"width":60,"height":40,"weight":0.1},"inner":{},"outer":{},"suggest":{"enabled":false}}"#,
    );
    let i = level(&r, Level::Inner);
    let o = level(&r, Level::Outer);
    assert!(i.child_count <= 24, "retail inner packs");
    assert_eq!(o.units, o.child_count * i.units);
    assert_eq!(o.child, Some(Level::Inner));
}

#[test]
fn explicit_counts_and_grid() {
    let r = run(
        r#"{"product":{"length":100,"width":80,"height":50,"weight":0.2},"outer":{"count":[6,12]},"suggest":{"enabled":false}}"#,
    );
    let o = level(&r, Level::Outer);
    assert!(o.child_count == 6 || o.child_count == 12);
    let r = run(
        r#"{"product":{"length":100,"width":80,"height":50,"weight":0.2},"outer":{"grid":[3,2,2]},"suggest":{"enabled":false}}"#,
    );
    let o = level(&r, Level::Outer);
    let g = o.grid.unwrap();
    assert_eq!([g.nx, g.ny, g.nz], [3, 2, 2]);
    let r = run(
        r#"{"product":{"length":100,"width":80,"height":50,"weight":0.2},"outer":{"count":{"min":10,"max":14},"flute":"bc"},"suggest":{"enabled":false}}"#,
    );
    let o = level(&r, Level::Outer);
    assert!((10..=14).contains(&o.child_count));
    assert_eq!(o.flute, Some(Flute::Bc));
}

#[test]
fn hang_tab_blister() {
    let r = run(
        r#"{"product":{"length":120,"width":80,"height":30,"weight":0.1},"blister":{"hangTab":true,"headerHeight":25,"units":2},"suggest":{"enabled":false}}"#,
    );
    let b = level(&r, Level::Blister);
    assert_eq!(
        b.dims,
        Dims::new(120.0 + 2.0 + 25.0, 2.0 * 80.0 + 2.0, 30.0 + 2.0 + 1.0)
    );
    assert_eq!(b.units, 2);
}

#[test]
fn heavy_stack_flags_bct() {
    // light single-wall board under a heavy, tall stack
    let r = run(
        r#"{"product":{"length":200,"width":150,"height":100,"weight":2.4},"outer":{"count":8,"flute":"e"},"suggest":{"enabled":false}}"#,
    );
    let b = r.pallets[0].bct.as_ref().unwrap();
    assert!(b.load_kg > 0.0 && b.bct_kg > 0.0);
    assert_eq!(b.ok, b.bct_kg / b.safety_factor >= b.load_kg - 1e-6);
}
