//! The cases the old plugin engine (treeDiM StackBuilder) was measured on. We must match or beat it.

use std::time::Instant;

use sb_core::*;

fn req(json: &str) -> SolveRequest {
    serde_json::from_str(json).expect("request json")
}

fn solve_json(json: &str) -> SolveResponse {
    let r = solve(&req(json), &default_customer_book());
    assert!(r.ok, "{:?}", r.messages);
    r
}

fn best_count(r: &SolveResponse) -> u32 {
    r.pallets.iter().map(|p| p.count).max().unwrap_or(0)
}

#[test]
fn knuffel_385x285x230_at_least_58() {
    let r = solve_json(r#"{"product":{"length":385,"width":285,"height":230,"weight":6.4},"suggest":{"enabled":false}}"#);
    assert!(r.pallets[0].count >= 58, "old engine: 58 (14 x 2 + 10 x 3), got {}", r.pallets[0].count);
    assert!(r.pallets[0].total_height <= 1800.0);
    // the old engine's exact answer is among the options or beaten
    assert!(best_count(&r) >= 58);
}

#[test]
fn puzzel_310x230x240_single_type_84() {
    // 84 = 12 x 7 is optimal for these dims: 13 boxes of 310x230 cannot fit 1200x800 (every
    // cross-section wastes >= 30 mm -> >= 36000 mm2 > the 33100 mm2 spare), 16 of 230x240 neither.
    // The plugin's "87 (15 x 1 + 12 x 6)" was computed for the 310x224x240 variant; the
    // suggestion search must find that one (see suggest tests).
    let r = solve_json(r#"{"product":{"length":310,"width":230,"height":240,"weight":7.1},"suggest":{"enabled":false}}"#);
    assert!(r.pallets[0].count >= 84, "got {}", r.pallets[0].count);
    assert!(r.pallets.iter().any(|p| p.layer_types == 1 && p.count >= 84));
    let r = solve_json(r#"{"product":{"length":310,"width":230,"height":240,"weight":7.1},"constraints":{"allowMixedLayers":false},"suggest":{"enabled":false}}"#);
    assert!(r.pallets[0].count >= 84 && r.pallets[0].layer_types == 1);
}

#[test]
fn puzzel_224_variant_reaches_87() {
    let r = solve_json(r#"{"product":{"length":310,"width":224,"height":240,"weight":7.1},"priority":"count","suggest":{"enabled":false}}"#);
    assert!(r.pallets[0].count >= 87, "got {} ({})", r.pallets[0].count, r.pallets[0].ti_hi);
}

#[test]
fn blister_100x125x35_at_least_3562_fast() {
    let json = r#"{"product":{"length":100,"width":125,"height":35,"weight":0.12},"suggest":{"enabled":false}}"#;
    let request = req(json);
    let book = default_customer_book();
    let _ = solve(&request, &book); // warm-up (thread pool)
    let t = Instant::now();
    let r = solve(&request, &book);
    let ms = t.elapsed().as_secs_f64() * 1000.0;
    assert!(r.ok);
    assert!(r.pallets[0].count >= 3562, "got {}", r.pallets[0].count);
    assert!(best_count(&r) >= 3600, "mixed layers should beat the plugin: {}", best_count(&r));
    if !cfg!(debug_assertions) {
        assert!(ms < 100.0, "pallet solve took {ms:.1} ms");
    }
    // priority count picks the maximum
    let r = solve_json(r#"{"product":{"length":100,"width":125,"height":35,"weight":0.12},"priority":"count","suggest":{"enabled":false}}"#);
    assert!(r.pallets[0].count >= 3600);
}

#[test]
fn eur_pallets_in_40hc() {
    let r = solve_json(r#"{"product":{"length":385,"width":285,"height":230,"weight":6.4},"container":"40HC","suggest":{"enabled":false}}"#);
    let via = r.container.as_ref().and_then(|c| c.via_pallets.as_ref()).expect("via pallets");
    assert!(via.count >= 24, "got {}", via.count);
    let loose = r.container.as_ref().and_then(|c| c.loose.as_ref()).expect("loose");
    assert!(loose.units > via.units);
    // without door margin the full 25 (15 crosswise + 10 lengthwise) fit, like StackBuilder
    let r = solve_json(
        r#"{"product":{"length":385,"width":285,"height":230,"weight":6.4},"container":"40HC",
            "margins":{"containerDoorGap":0,"containerSideGap":0},"suggest":{"enabled":false}}"#,
    );
    assert_eq!(r.container.unwrap().via_pallets.unwrap().count, 25);
}

#[test]
fn smart_prefers_simple_within_two_percent() {
    // 3562 (one layer type) is within 2% of 3622 (two types): smart puts it first
    let r = solve_json(r#"{"product":{"length":100,"width":125,"height":35,"weight":0.12},"suggest":{"enabled":false}}"#);
    let first = &r.pallets[0];
    let max = best_count(&r);
    assert!(first.count as f64 >= 0.98 * max as f64);
    assert_eq!(first.layer_types, 1);
    // knuffel: 56 (one type) is 3.4% below 58 -> the 58 ranks first
    let r = solve_json(r#"{"product":{"length":385,"width":285,"height":230,"weight":6.4},"suggest":{"enabled":false}}"#);
    assert_eq!(r.pallets[0].count, 58);
}
