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
