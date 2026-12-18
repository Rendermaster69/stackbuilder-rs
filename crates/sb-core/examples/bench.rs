//! Timings for typical requests. Run with:
//! `cargo run -p sb-core --release --example bench`

use std::time::Instant;

use sb_core::*;

fn req(json: &str) -> SolveRequest {
    serde_json::from_str(json).expect("valid request json")
}

fn time<F: FnMut() -> SolveResponse>(runs: u32, mut f: F) -> (SolveResponse, f64, f64) {
    let mut best = f64::INFINITY;
    let mut total = 0.0;
    let mut last = None;
    for _ in 0..runs {
        let t = Instant::now();
        let r = f();
        let ms = t.elapsed().as_secs_f64() * 1000.0;
        best = best.min(ms);
        total += ms;
        last = Some(r);
    }
    (last.expect("at least one run"), best, total / runs as f64)
}

fn main() {
    let book = default_customer_book();
    let cases: Vec<(&str, &str)> = vec![
        (
            "Knuffel 385x285x230 6.4kg EUR 1800 (pallet only)",
            r#"{"product":{"length":385,"width":285,"height":230,"weight":6.4},"suggest":{"enabled":false}}"#,
        ),
        (
            "Knuffel + 40HC + suggestions",
            r#"{"product":{"length":385,"width":285,"height":230,"weight":6.4},"container":"40HC","quantity":1200}"#,
        ),
        (
            "Puzzel 310x230x240 7.1kg (pallet only)",
            r#"{"product":{"length":310,"width":230,"height":240,"weight":7.1},"suggest":{"enabled":false}}"#,
        ),
        (
            "Puzzel + 40HC + suggestions tol 6",
            r#"{"product":{"length":310,"width":230,"height":240,"weight":7.1},"container":"40HC","suggest":{"tolerance":[6,6,6]}}"#,
        ),
        (
            "Blister 100x125x35 0.12kg (pallet only)",
            r#"{"product":{"length":100,"width":125,"height":35,"weight":0.12},"suggest":{"enabled":false}}"#,
        ),
        (
            "Blister 100x125x35 + 40HC + suggestions",
            r#"{"product":{"length":100,"width":125,"height":35,"weight":0.12},"container":"40HC"}"#,
        ),
        (
            "Product 180x120x60 -> blister -> designed outer, 40HC + suggestions",
            r#"{"product":{"length":180,"width":120,"height":60,"weight":0.35},"blister":{},"outer":{},"container":"40HC"}"#,
        ),
        (
            "Product -> designed inner -> designed outer, 40HC",
            r#"{"product":{"length":80,"width":60,"height":40,"weight":0.1},"inner":{},"outer":{},"container":"40HC"}"#,
        ),
    ];
    println!("{:<70} {:>9} {:>9}  result", "case", "best ms", "avg ms");
    for (name, json) in &cases {
        let r = req(json);
        let (resp, best, avg) = time(5, || solve(&r, &book));
        let p = resp.pallets.first();
        let mut line = format!(
            "{} | {}",
            p.map(|p| format!("{} cases ({}) h {} mm", p.count, p.ti_hi, p.total_height))
                .unwrap_or_else(|| "-".into()),
            resp.totals.units_per_pallet
        );
        if let Some(c) = &resp.container {
            line.push_str(&format!(
                " | container: {} pallets = {} units, loose {} units",
                c.via_pallets.as_ref().map(|v| v.count).unwrap_or(0),
                c.via_pallets.as_ref().map(|v| v.units).unwrap_or(0),
                c.loose.as_ref().map(|v| v.units).unwrap_or(0)
            ));
        }
        println!("{:<70} {:>9.2} {:>9.2}  {}", name, best, avg, line);
        if !resp.ok {
            for m in &resp.messages {
                println!("    {} {} {}", m.level, m.code, m.text);
            }
        }
        if resp.chain.len() > 1 {
            for l in &resp.chain {
                println!(
                    "    {:?}: {}x{}x{} mm, {} kg, {} units, fill {}%",
                    l.level,
                    l.dims.length,
                    l.dims.width,
                    l.dims.height,
                    l.weight,
                    l.units,
                    l.fill_pct
                );
            }
        }
        for s in resp.suggestions.iter().take(4) {
            println!("    -> {}", s.text);
        }
    }

    // batch throughput
    let mut batch = Vec::new();
    for i in 0..500u32 {
        let l = 200.0 + (i % 37) as f64 * 7.0;
        let w = 150.0 + (i % 23) as f64 * 5.0;
        let h = 100.0 + (i % 19) as f64 * 9.0;
        batch.push(req(&format!(
            r#"{{"product":{{"length":{l},"width":{w},"height":{h},"weight":4.2}},"container":"40HC"}}"#
        )));
    }
    let t = Instant::now();
    let out = solve_many(&batch, &book);
    let ms = t.elapsed().as_secs_f64() * 1000.0;
    let ok = out.iter().filter(|r| r.ok).count();
    println!(
        "batch: {} requests (pallet + 40HC + suggestions) in {:.0} ms ({:.2} ms/request, {} ok)",
        batch.len(),
        ms,
        ms / batch.len() as f64,
        ok
    );
}
