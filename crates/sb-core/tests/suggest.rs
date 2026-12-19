//! "Small change, big win": finds the right breakpoints, cascades through the chain, and is fast
//! (the old engine needed up to 5 minutes for small blisters).

use std::time::Instant;

use sb_core::*;

fn run(json: &str) -> (SolveResponse, f64) {
    let req: SolveRequest = serde_json::from_str(json).expect("json");
    let book = default_customer_book();
    let _ = solve(&req, &book);
    let t = Instant::now();
    let r = solve(&req, &book);
    let ms = t.elapsed().as_secs_f64() * 1000.0;
    assert!(r.ok, "{json}: {:?}", r.messages);
    (r, ms)
}

#[test]
fn puzzel_width_minus_6_gives_87() {
    // the plugin's optimize fixture: tolerance 6, 40HC
    let (r, _) = run(
        r#"{"product":{"length":310,"width":230,"height":240,"weight":7.1},"container":"40HC","suggest":{"tolerance":[6,6,6]}}"#,
    );
    let s = r
        .suggestions
        .iter()
        .find(|s| s.to.width == 224.0 && s.to.length == 310.0 && s.to.height == 240.0)
        .unwrap_or_else(|| panic!("{:#?}", r.suggestions));
    assert!(s.units_per_pallet_after >= 87, "{}", s.text);
    assert!(s.gain_pct > 0.0 && s.after > s.before);
    // old engine: 25 pallets x 87 = 2175 per 40HC (was 2100)
    assert_eq!(s.before, 2100.0);
    assert!(s.after >= 2175.0, "{}", s.after);
    assert!(
        s.text.contains("breedte 6 mm kleiner (230 → 224 mm)"),
        "{}",
        s.text
    );
    assert!(
        s.text_en.contains("width 6 mm narrower (230 → 224 mm)"),
        "{}",
        s.text_en
    );
    assert_eq!(s.metric, "unitsPerContainer");
    // it is the best suggestion for the least change: first in the list
    assert!(
        r.suggestions[0].after >= 2175.0,
        "{:?}",
        r.suggestions[0].text
    );
}

/// Dutch text without English words and the other way round.
#[test]
fn texts_are_dutch_and_english() {
    let en_words = [
        "smaller", "narrower", "shorter", "lower", "wider", "more", "instead", "becomes", "units",
        "layer ", "cases",
    ];
    let nl_words = [
        "breedte", "lengte", "hoogte", "kleiner", "korter", "lager", "meer", "i.p.v.", "wordt",
        "st.)", "laag", "dozen",
    ];
    for json in [
        r#"{"product":{"length":310,"width":230,"height":240,"weight":7.1},"container":"40HC","suggest":{"tolerance":[6,6,6]}}"#,
        r#"{"product":{"length":100,"width":125,"height":35,"weight":0.12},"container":"40HC"}"#,
        r#"{"product":{"length":385,"width":285,"height":230,"weight":6.4},"suggest":{"tolerance":[10,10,10]}}"#,
        r#"{"product":{"length":80,"width":60,"height":40,"weight":0.1},"inner":{},"outer":{},"container":"40HC"}"#,
    ] {
        let (r, _) = run(json);
        assert!(!r.suggestions.is_empty(), "{json}");
        for s in &r.suggestions {
            let nl = s.text.to_lowercase();
            let en = s.text_en.to_lowercase();
            for w in en_words {
                assert!(!nl.contains(w), "English '{w}' in: {}", s.text);
            }
            for w in nl_words {
                assert!(!en.contains(w), "Dutch '{w}' in: {}", s.text_en);
            }
        }
    }
}

#[test]
fn pareto_front_is_monotonic() {
    let (r, _) = run(
        r#"{"product":{"length":100,"width":125,"height":35,"weight":0.12},"container":"40HC"}"#,
    );
    assert!(!r.suggestions.is_empty());
    for w in r.suggestions.windows(2) {
        // more change only when it buys more
        assert!(w[1].change_mm >= w[0].change_mm);
        assert!(w[1].after > w[0].after);
    }
    for s in &r.suggestions {
        assert!(s.after > s.before);
        let d = s.to.as_array();
        let f = s.from.as_array();
        assert!((0..3).all(|k| (d[k] - f[k]).abs() <= 10.0 + 1e-9));
    }
}

#[test]
fn small_blister_suggestions_are_fast() {
    // the complaint: the old engine took ~5 minutes for this kind of request
    let (r, ms) = run(
        r#"{"product":{"length":100,"width":125,"height":35,"weight":0.12},"container":"40HC","suggest":{"tolerance":[15,15,15]}}"#,
    );
    assert!(!r.suggestions.is_empty());
    if !cfg!(debug_assertions) {
        assert!(ms < 1000.0, "{ms:.0} ms");
    }
    // tiny items in a blister + outer chain
    let (_, ms) = run(
        r#"{"product":{"length":40,"width":30,"height":12,"weight":0.02},"blister":{},"outer":{},"container":"40HC","suggest":{"tolerance":[10,10,10]}}"#,
    );
    if !cfg!(debug_assertions) {
        assert!(ms < 1000.0, "{ms:.0} ms");
    }
}

#[test]
fn cascades_through_designed_outer() {
    let (r, _) = run(
        r#"{"product":{"length":180,"width":120,"height":60,"weight":0.35},"blister":{},"outer":{},"container":"40HC"}"#,
    );
    assert!(!r.suggestions.is_empty());
    let s = &r.suggestions[0];
    assert_eq!(s.level, Level::Product);
    assert!(s.detail.contains("/omdoos"), "{}", s.detail);
}

#[test]
fn shrink_only_and_volume_floor() {
    let (r, _) = run(
        r#"{"product":{"length":310,"width":230,"height":240,"weight":7.1},"suggest":{"direction":"shrink","minVolumeRatio":0.97}}"#,
    );
    for s in &r.suggestions {
        assert!(
            s.to.length <= s.from.length
                && s.to.width <= s.from.width
                && s.to.height <= s.from.height
        );
        assert!(s.to.volume() >= 0.97 * s.from.volume() - 1e-6);
    }
}

#[test]
fn fixed_step_grid_mode() {
    let (r, _) = run(
        r#"{"product":{"length":310,"width":230,"height":240,"weight":7.1},"suggest":{"tolerance":[6,6,6],"step":2}}"#,
    );
    for s in &r.suggestions {
        for (a, b) in s.to.as_array().iter().zip(s.from.as_array()) {
            assert!(((a - b) / 2.0).fract().abs() < 1e-9);
        }
    }
    assert!(r.suggestions.iter().any(|s| s.units_per_pallet_after >= 87));
}

#[test]
fn varies_fixed_blister_by_default() {
    let (r, _) = run(
        r#"{"product":{"length":90,"width":60,"height":30,"weight":0.1},
        "blister":{"dims":{"length":150,"width":110,"height":40}},"outer":{"count":12},"container":"40HC"}"#,
    );
    for s in &r.suggestions {
        assert_eq!(s.level, Level::Blister);
    }
}

/// The request with the suggested size applied, as a user would re-solve it.
fn applied(json: &str, s: &Suggestion) -> SolveRequest {
    let mut req: SolveRequest = serde_json::from_str(json).expect("json");
    let d = match s.level {
        Level::Product => Some(&mut req.product.dims),
        Level::Blister => req.blister.as_mut().and_then(|b| b.dims.as_mut()),
        Level::Inner => req.inner.as_mut().and_then(|c| c.dims.as_mut()),
        Level::Outer => req.outer.as_mut().and_then(|c| c.dims.as_mut()),
        _ => None,
    };
    *d.expect("varied level has dims") = s.to;
    req.suggest = Some(SuggestOptions {
        enabled: false,
        ..Default::default()
    });
    req
}

/// What the main result shows for `metric`.
fn shown(r: &SolveResponse, metric: &str) -> f64 {
    if metric == "unitsPerContainer" {
        r.container
            .as_ref()
            .and_then(|c| c.via_pallets.as_ref())
            .map(|v| v.units as f64)
            .unwrap_or(0.0)
    } else {
        r.pallets[0].units as f64
    }
}

/// Every suggestion's "before" is the main result and its "after" is exactly what solve()
/// reports once the change is applied.
fn assert_reproducible(json: &str) -> SolveResponse {
    let (r, _) = run(json);
    let book = default_customer_book();
    for s in &r.suggestions {
        assert_eq!(s.before, shown(&r, &s.metric), "{json}: {}", s.text);
        let again = solve(&applied(json, s), &book);
        assert!(again.ok, "{json}: {:?}", again.messages);
        assert_eq!(
            shown(&again, &s.metric),
            s.after,
            "{json}: '{}' does not reproduce ({} per pallet, {:?})",
            s.text,
            again.pallets[0].ti_hi,
            again.chain.last().map(|c| c.child_count)
        );
        assert_eq!(
            again.pallets[0].units, s.units_per_pallet_after,
            "{}",
            s.text
        );
        assert!(s.after > s.before, "{}", s.text);
    }
    r
}

#[test]
fn suggestions_reproduce_when_applied() {
    // review E2: the quick pallet ranking (no stability) promised 81 -> 82 for 306 mm, but the
    // full ranking picks the 81 with better interlock; same for the 40HC case (2025 -> 2050)
    let r =
        assert_reproducible(r#"{"product":{"length":309,"width":264,"height":216,"weight":1}}"#);
    assert!(!r.suggestions.is_empty());
    assert!(
        !r.suggestions
            .iter()
            .any(|s| s.to == Dims::new(306.0, 264.0, 216.0) && s.after <= 82.0),
        "{:#?}",
        r.suggestions
    );
    assert_reproducible(
        r#"{"product":{"length":252,"width":221,"height":311,"weight":11},"container":"40HC"}"#,
    );
}

#[test]
fn designed_case_suggestions_reproduce_when_applied() {
    // review E3: designed outer cases; the frozen base design used to promise 1680 (48/omdoos,
    // 7 x 5) while a re-solve designs 40/omdoos at 1600
    let r = assert_reproducible(
        r#"{"product":{"length":143,"width":78,"height":81,"weight":0.45},"outer":{}}"#,
    );
    assert!(!r.suggestions.is_empty());
    assert_reproducible(
        r#"{"product":{"length":136,"width":43,"height":86,"weight":0.205},"outer":{},"container":"40HC"}"#,
    );
    assert_reproducible(
        r#"{"product":{"length":180,"width":120,"height":60,"weight":0.35},"blister":{},"outer":{},"container":"40HC"}"#,
    );
    assert_reproducible(
        r#"{"product":{"length":90,"width":60,"height":30,"weight":0.1},
        "blister":{"dims":{"length":150,"width":110,"height":40}},"outer":{"count":12},"container":"40HC"}"#,
    );
}

#[test]
fn pallet_too_high_for_the_container_counts_from_zero() {
    // review E4: the 1984 mm pallet does not fit a 2000 mm room (30 mm top gap), so the main
    // result has 0 per container. "before" was 64 (units per pallet) against an "after" per
    // container: "+2243,8% (64 -> 1.500 st.)".
    let json = r#"{"product":{"length":400,"width":300,"height":230,"weight":5},"constraints":{"maxHeight":2050},"container":{"length":12032,"width":2352,"height":2000,"maxLoad":26500}}"#;
    let r = assert_reproducible(json);
    assert!(r.messages.iter().any(|m| m.code == "palletTooHigh"));
    assert!(!r.suggestions.is_empty());
    for s in &r.suggestions {
        assert_eq!(s.metric, "unitsPerContainer");
        assert_eq!(s.before, 0.0, "{}", s.text);
        assert!(!s.text.contains('%'), "{}", s.text);
        assert!(s.text.contains("past nu in de container"), "{}", s.text);
        assert!(
            s.text_en.contains("now fits in the container"),
            "{}",
            s.text_en
        );
    }
}

#[test]
fn case_gap_breakpoints_find_the_smallest_change() {
    // review E5: with caseGap 8 the floor breakpoint is 3 * (s + 8) <= 800 + 8, i.e. s <= 261.3,
    // so 1 mm narrower already gives 35. Without the gap in the breakpoints only -9 mm was found.
    let json = r#"{"product":{"length":401,"width":262,"height":299,"weight":2,"orientations":"upright"},"constraints":{"caseGap":8},"suggest":{"tolerance":[0,10,0]}}"#;
    let r = assert_reproducible(json);
    let s = r
        .suggestions
        .first()
        .unwrap_or_else(|| panic!("{:?}", r.messages));
    assert_eq!(s.to.width, 261.0, "{}", s.text);
    assert_eq!(s.after, 35.0, "{}", s.text);
    // the brute-force grid agrees that nothing smaller exists
    let (g, _) = run(
        r#"{"product":{"length":401,"width":262,"height":299,"weight":2,"orientations":"upright"},"constraints":{"caseGap":8},"suggest":{"tolerance":[0,10,0],"step":1}}"#,
    );
    assert_eq!(g.suggestions[0].to.width, 261.0);
}

#[test]
fn thin_sheet_suggestions_stay_within_the_time_budget() {
    // review E8: a 0.7 mm sheet standing on its edge made each layer solve take seconds; the
    // request took 25.8 s with suggestions (12.4 s with a 40HC and no suggestions)
    let (r, ms) = run(r#"{"product":{"length":543,"width":300,"height":0.7,"weight":0.1}}"#);
    assert!(r.pallets[0].count > 10_000);
    let (_, ms2) = run(
        r#"{"product":{"length":543,"width":300,"height":0.7,"weight":0.1},"container":"40HC","suggest":{"enabled":false}}"#,
    );
    if !cfg!(debug_assertions) {
        // the suggestion budget is 4 s; the request should be far below it
        assert!(ms < 4000.0, "{ms:.0} ms");
        assert!(ms2 < 1000.0, "{ms2:.0} ms");
    }
}
