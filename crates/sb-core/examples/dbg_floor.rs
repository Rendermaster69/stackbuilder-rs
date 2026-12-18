use sb_core::*;
fn main() {
    let book = default_customer_book();
    let j = std::env::args().nth(1).unwrap();
    let r: SolveRequest = serde_json::from_str(&j).unwrap();
    let mut resp = solve(&r, &book);
    for p in &mut resp.pallets {
        for pat in &mut p.patterns {
            pat.places.truncate(2);
        }
    }
    if let Some(c) = &mut resp.container {
        if let Some(v) = &mut c.via_pallets {
            v.floor.places.truncate(2);
        }
        if let Some(l) = &mut c.loose {
            l.floor.places.truncate(2);
            if let Some(s) = &mut l.stack {
                for pat in &mut s.patterns {
                    pat.places.truncate(1);
                }
            }
        }
    }
    println!("{}", serde_json::to_string_pretty(&resp).unwrap());
}
