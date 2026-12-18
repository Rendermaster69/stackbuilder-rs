//! Public API behaviour: serde contract, validation (never panic), profiles, determinism,
//! presets, solve_many.

use sb_core::*;

fn book() -> CustomerBook {
    default_customer_book()
}

#[test]
fn minimal_request_round_trip() {
    let json = r#"{"product":{"length":385,"width":285,"height":230}}"#;
    let req: SolveRequest = serde_json::from_str(json).unwrap();
    assert_eq!(req.product.dims, Dims::new(385.0, 285.0, 230.0));
    let back = serde_json::to_string(&req).unwrap();
    let again: SolveRequest = serde_json::from_str(&back).unwrap();
    assert_eq!(again.product.dims, req.product.dims);

    let resp = solve(&req, &book());
    assert!(resp.ok, "{:?}", resp.messages);
    // no weight -> estimated with a warning
    assert!(resp.messages.iter().any(|m| m.code == "weightEstimated"));
    assert_eq!(resp.resolved.pallet.as_ref().unwrap().id, "EUR");
    assert_eq!(resp.resolved.max_height, 1800.0);
    // the response survives a JSON round trip
    let s = serde_json::to_string(&resp).unwrap();
    let r2: SolveResponse = serde_json::from_str(&s).unwrap();
    assert_eq!(r2.pallets[0].count, resp.pallets[0].count);
    assert!(
        s.contains("\"tiHi\"") && s.contains("\"volumeEffPct\"") && s.contains("\"elapsedMs\"")
    );
}

#[test]
fn short_spellings_and_presets() {
    let req: SolveRequest = serde_json::from_str(
        r#"{"product":{"l":300,"w":200,"h":150,"weight":3,"orientations":"upright"},"pallet":"industrie","container":"40hq","priority":"count,stability"}"#,
    )
    .unwrap();
    let r = solve(&req, &book());
    assert!(r.ok, "{:?}", r.messages);
    assert_eq!(r.resolved.pallet.as_ref().unwrap().width, 1000.0);
    assert_eq!(r.resolved.container.as_ref().unwrap().id, "40HC");
    assert!(
        r.pallets
            .iter()
            .all(|p| p.patterns.iter().all(|x| x.orient.vertical == Axis::Height))
    );
    let p = presets();
    assert!(p.pallets.len() >= 8 && p.containers.len() >= 7 && p.flutes.len() == 8);
}

#[test]
fn custom_pallet_and_container() {
    let req: SolveRequest = serde_json::from_str(
        r#"{"product":{"length":300,"width":200,"height":150,"weight":3},
            "pallet":{"length":1000,"width":1000,"height":120,"weight":20,"maxLoad":800},
            "container":{"length":6000,"width":2400,"height":2400,"maxLoad":10000},
            "suggest":{"enabled":false}}"#,
    )
    .unwrap();
    let r = solve(&req, &book());
    assert!(r.ok, "{:?}", r.messages);
    assert!(r.pallets[0].load_weight <= 800.0);
    assert!(r.container.unwrap().via_pallets.unwrap().count >= 10);
}

#[test]
fn bad_input_never_panics() {
    let cases = [
        r#"{"product":{"length":0,"width":285,"height":230}}"#,
        r#"{"product":{"length":-5,"width":285,"height":230}}"#,
        r#"{"product":{"length":1e300,"width":285,"height":230}}"#,
        r#"{"product":{"length":385,"width":285,"height":230,"weight":-1}}"#,
        r#"{"product":{"length":385,"width":285,"height":230},"pallet":"bestaat-niet"}"#,
        r#"{"product":{"length":385,"width":285,"height":230},"container":"ruimteschip"}"#,
        r#"{"product":{"length":385,"width":285,"height":230},"constraints":{"maxHeight":100}}"#,
        r#"{"product":{"length":3000,"width":2850,"height":2300,"weight":5}}"#,
        r#"{"product":{"length":385,"width":285,"height":230,"weight":2000}}"#,
        r#"{"product":{"length":0.001,"width":0.001,"height":0.001,"weight":0.001}}"#,
        r#"{"product":{"length":385,"width":285,"height":230},"outer":{"count":0}}"#,
        r#"{"product":{"length":385,"width":285,"height":230},"outer":{"dims":{"length":10,"width":10,"height":10},"count":4}}"#,
        r#"{"product":{"length":385,"width":285,"height":230},"constraints":{"overhang":-700}}"#,
        r#"{"product":{"length":385,"width":285,"height":230},"pallet":{"length":0,"width":800,"height":144}}"#,
        r#"{"product":{"length":385,"width":285,"height":230},"product2":{}}"#,
        r#"{"product":{"length":385,"width":285,"height":230,"orientations":[false,false,false]}}"#,
        r#"{"product":{"length":385,"width":285,"height":230},"blister":{"units":0}}"#,
        r#"{"product":{"length":385,"width":285,"height":230},"outer":{"count":"veel"}}"#,
        r#"{"product":{"length":385,"width":285,"height":230},"margins":{"outerWall":1e9}}"#,
        r#"{"product":{"length":385,"width":285,"height":230},"suggest":{"tolerance":[1e9,-5,1e300],"step":1e-9}}"#,
    ];
    for c in cases {
        let req: SolveRequest = match serde_json::from_str(c) {
            Ok(r) => r,
            Err(_) => continue, // rejected by the JSON layer is fine too
        };
        let r = solve(&req, &book());
        if !r.ok {
            assert!(
                r.messages.iter().any(|m| m.level == "error"),
                "{c}: {:?}",
                r.messages
            );
        }
        // serialisable whatever happened
        serde_json::to_string(&r).unwrap();
    }
    // the obviously wrong ones must fail
    for c in &cases[..9] {
        let req: SolveRequest = serde_json::from_str(c).unwrap();
        let r = solve(&req, &book());
        if c.contains("2000}")
            || c.contains("1e300")
            || c.contains("-5")
            || c.contains("\"length\":0,")
            || c.contains("weight\":-1")
            || c.contains("bestaat")
            || c.contains("ruimteschip")
            || c.contains("maxHeight")
            || c.contains("3000")
        {
            assert!(!r.ok, "{c} should fail");
        }
    }
}

#[test]
fn customer_profiles() {
    let req: SolveRequest = serde_json::from_str(r#"{"product":{"length":385,"width":285,"height":230,"weight":6.4},"customer":"action","suggest":{"enabled":false}}"#).unwrap();
    let r = solve(&req, &book());
    assert!(r.ok);
    assert_eq!(r.resolved.customer.as_deref(), Some("Action"));
    assert!(
        r.messages
            .iter()
            .any(|m| m.code == "customerNote" && m.text.contains("TODO"))
    );
    // Action has no requirements: defaults apply
    assert_eq!(r.resolved.max_height, 1800.0);

    let req: SolveRequest = serde_json::from_str(r#"{"product":{"length":385,"width":285,"height":230,"weight":6.4},"customer":"Onbekend","suggest":{"enabled":false}}"#).unwrap();
    let r = solve(&req, &book());
    assert!(r.ok && r.messages.iter().any(|m| m.code == "unknownCustomer"));

    // a profile from klanten.json sits between defaults and the request
    let mut b = book();
    b.klanten.insert(
        "Test".into(),
        CustomerProfile {
            pallet: Some("EUR2".into()),
            max_height: Some(1500.0),
            ..Default::default()
        },
    );
    let req: SolveRequest = serde_json::from_str(r#"{"product":{"length":385,"width":285,"height":230,"weight":6.4},"customer":"test","constraints":{"maxHeight":1600},"suggest":{"enabled":false}}"#).unwrap();
    let r = solve(&req, &b);
    assert_eq!(r.resolved.pallet.as_ref().unwrap().id, "EUR2");
    assert_eq!(r.resolved.max_height, 1600.0);
    assert!(r.pallets[0].total_height <= 1600.0);
}

#[test]
fn deterministic() {
    let json = r#"{"product":{"length":180,"width":120,"height":60,"weight":0.35},"blister":{},"outer":{},"container":"40HC","quantity":10000}"#;
    let req: SolveRequest = serde_json::from_str(json).unwrap();
    let mut a = solve(&req, &book());
    let mut b = solve(&req, &book());
    a.elapsed_ms = 0.0;
    b.elapsed_ms = 0.0;
    assert_eq!(
        serde_json::to_string(&a).unwrap(),
        serde_json::to_string(&b).unwrap()
    );
}

#[test]
fn solve_many_keeps_order() {
    let reqs: Vec<SolveRequest> = (0..20)
        .map(|i| serde_json::from_str(&format!(r#"{{"product":{{"length":{},"width":200,"height":150,"weight":2}},"suggest":{{"enabled":false}}}}"#, 200 + i * 10)).unwrap())
        .collect();
    let out = solve_many(&reqs, &book());
    assert_eq!(out.len(), 20);
    for (r, q) in out.iter().zip(&reqs) {
        let single = solve(q, &book());
        assert_eq!(r.pallets[0].count, single.pallets[0].count);
    }
}

#[test]
fn totals_and_costs() {
    let req: SolveRequest = serde_json::from_str(
        r#"{"product":{"length":385,"width":285,"height":230,"weight":6.4},"container":"40HC","quantity":5000,
            "costs":{"containerFreight":3500},"suggest":{"enabled":false}}"#,
    )
    .unwrap();
    let r = solve(&req, &book());
    let t = &r.totals;
    assert_eq!(t.units_per_case, 1);
    assert_eq!(t.units_per_pallet, r.pallets[0].units);
    let upc = t.units_per_container_pallets.unwrap();
    assert_eq!(t.pallets_needed, Some(5000u64.div_ceil(t.units_per_pallet)));
    assert_eq!(t.containers_needed, Some(5000u64.div_ceil(upc)));
    assert!((t.freight_per_unit.unwrap() - 3500.0 / upc as f64).abs() < 0.01);
    assert!(t.co2_g_per_unit.unwrap() > 0.0);
    assert!(r.messages.iter().any(|m| m.code == "co2Estimate"));
    assert!(t.air_shipped_pct > 0.0 && t.air_shipped_pct < 100.0);
}

#[test]
fn extra_fields_pass_through() {
    let req: SolveRequest = serde_json::from_str(
        r#"{"product":{"length":385,"width":285,"height":230,"weight":6.4,"extra":{"crmId":"A-17"}},"extra":{"dealId":99},"suggest":{"enabled":false}}"#,
    )
    .unwrap();
    let r = solve(&req, &book());
    assert_eq!(r.extra.get("dealId").and_then(|v| v.as_i64()), Some(99));
}
