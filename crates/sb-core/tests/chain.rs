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

/// The product axis that points up when the shipping unit stands with its own axis `top` up:
/// walks down the chain through each case's grid orientation (the axis mapping of
/// `Orient::placed`). A blister without a grid holds the product with its axes along its own.
fn product_up(r: &SolveResponse, mut top: Axis) -> Axis {
    for info in r.chain.iter().rev() {
        if info.level == Level::Product {
            break;
        }
        let o = info.grid.map(|g| g.orient).unwrap_or(Orient::UPRIGHT);
        let (i, j) = match o.vertical {
            Axis::Length => (1, 2),
            Axis::Width => (0, 2),
            Axis::Height => (0, 1),
        };
        let (x, y) = if o.swapped { (j, i) } else { (i, j) };
        top = Axis::ALL[match top {
            Axis::Length => x,
            Axis::Width => y,
            Axis::Height => o.vertical.index(),
        }];
    }
    top
}

/// Every pallet option keeps one of the product's allowed axes up, at every level of the chain.
fn assert_product_kept(r: &SolveResponse, allowed: &[Axis], what: &str) {
    assert!(!r.pallets.is_empty(), "{what}");
    for p in &r.pallets {
        for pat in &p.patterns {
            let up = product_up(r, pat.orient.vertical);
            assert!(
                allowed.contains(&up),
                "{what}: option {} puts the product with its {up:?} up (case {:?} up), chain {:?}",
                p.ti_hi,
                pat.orient.vertical,
                r.chain
                    .iter()
                    .map(|c| (c.level, c.grid.map(|g| g.orient)))
                    .collect::<Vec<_>>()
            );
        }
    }
}

#[test]
fn upright_product_stays_upright_through_the_chain() {
    // review E1: the product's own orientation limit must hold for every level above it
    for json in [
        // designed outer: was 17 x 4 with the outer (and the product) on its side
        r#"{"product":{"length":300,"width":200,"height":150,"weight":3,"orientations":"upright"},"outer":{},"suggest":{"enabled":false}}"#,
        // fixed outer: was 6 x 2 + 2 x 1 with a layer of outers on their length
        r#"{"product":{"length":300,"width":200,"height":150,"weight":3,"orientations":"upright"},"outer":{"dims":{"length":620,"width":420,"height":320},"count":4},"suggest":{"enabled":false}}"#,
        // blister + inner + outer: the blister lay on its side in the inner, the inner again
        r#"{"product":{"length":120,"width":80,"height":200,"weight":0.3,"orientations":"upright"},"blister":{},"inner":{},"outer":{},"suggest":{"enabled":false}}"#,
        r#"{"product":{"length":120,"width":80,"height":200,"weight":0.3,"orientations":"upright"},"blister":{},"inner":{},"outer":{},"constraints":{"uprightOnly":true},"suggest":{"enabled":false}}"#,
        r#"{"product":{"length":120,"width":80,"height":200,"weight":0.3,"orientations":"upright"},"blister":{},"suggest":{"enabled":false}}"#,
        r#"{"product":{"length":120,"width":80,"height":200,"weight":0.3,"orientations":"upright"},"inner":{"dims":{"length":250,"width":170,"height":215}},"outer":{},"suggest":{"enabled":false}}"#,
    ] {
        let r = run(json);
        assert_product_kept(&r, &[Axis::Height], json);
        // and the shipping case is never tagged as tipped
        assert!(
            r.pallets[0].tags.iter().all(|t| t != "Gekanteld"),
            "{json}: {:?}",
            r.pallets[0].tags
        );
    }
    // "flat" (height or width up) may lie on the matching side, never on its length
    let json = r#"{"product":{"length":300,"width":200,"height":150,"weight":3,"orientations":"flat"},"outer":{},"inner":{},"suggest":{"enabled":false}}"#;
    assert_product_kept(&run(json), &[Axis::Width, Axis::Height], json);
    // an outer that must stand upright itself, holding a product that may only lie flat on its
    // width side: the product is turned inside the case
    let json = r#"{"product":{"length":300,"width":200,"height":150,"weight":3,"orientations":[false,true,false]},"outer":{"orientations":"upright"},"suggest":{"enabled":false}}"#;
    let r = run(json);
    assert_product_kept(&r, &[Axis::Width], json);
    assert!(
        r.pallets
            .iter()
            .all(|p| p.patterns.iter().all(|x| x.orient.vertical == Axis::Height))
    );
}

#[test]
fn products_without_limits_still_turn_freely() {
    // the free product keeps its best designed result (it may lie in the case and on the pallet)
    let r = run(
        r#"{"product":{"length":80,"width":60,"height":40,"weight":0.1},"outer":{},"suggest":{"enabled":false}}"#,
    );
    assert_eq!(r.totals.units_per_pallet, 6720, "{}", r.pallets[0].ti_hi);
}

#[test]
fn designer_keeps_units_per_pallet_when_no_pallet_fits_the_container() {
    // review E6: a container lower than every loaded pallet scores every design 0 per container;
    // the designer must then still pick by units per pallet (it fell back to board per unit and
    // chose 80/omdoos at 6000 per pallet instead of 96/omdoos at 6720)
    let free = run(
        r#"{"product":{"length":80,"width":60,"height":40,"weight":0.1},"outer":{},"suggest":{"enabled":false}}"#,
    );
    let low = run(
        r#"{"product":{"length":80,"width":60,"height":40,"weight":0.1},"outer":{},"container":{"length":6000,"width":2400,"height":1200},"suggest":{"enabled":false}}"#,
    );
    assert!(low.messages.iter().any(|m| m.code == "palletTooHigh"));
    assert_eq!(
        level(&low, Level::Outer).child_count,
        level(&free, Level::Outer).child_count
    );
    assert_eq!(low.pallets[0].units, free.pallets[0].units);
}

#[test]
fn huge_automatic_case_count_is_refused_not_wrapped() {
    // review E7: 1978 x 1378 x 1962 half-millimetre cubes do not fit a u32; the count used to wrap
    // (release) or panic (debug). Now a clear error asks for a count.
    let req: SolveRequest = serde_json::from_str(
        r#"{"product":{"length":0.5,"width":0.5,"height":0.5,"weight":0},"outer":{"dims":{"length":1000,"width":700,"height":1000}},"suggest":{"enabled":false}}"#,
    )
    .unwrap();
    let r = solve(&req, &default_customer_book());
    assert!(!r.ok);
    let e = r.messages.iter().find(|m| m.level == "error").unwrap();
    assert_eq!(e.code, "noFit", "{}", e.text);
    assert!(e.text.contains("geef een aantal op"), "{}", e.text);
    // a count the engine handles still works, and the numbers add up
    let r = run(
        r#"{"product":{"length":2,"width":2,"height":2,"weight":0},"outer":{"dims":{"length":100,"width":80,"height":60}},"suggest":{"enabled":false}}"#,
    );
    let o = level(&r, Level::Outer);
    let g = o.grid.unwrap();
    assert_eq!(
        o.child_count as u64,
        g.nx as u64 * g.ny as u64 * g.nz as u64
    );
    assert_eq!(o.units, o.child_count);
    assert!(o.fill_pct > 50.0 && o.fill_pct <= 100.0, "{}", o.fill_pct);
}
