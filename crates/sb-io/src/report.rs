//! Self-contained HTML reports (`rapport.html`): inline SVG plates, KPI tables, print CSS.

use crate::num::{nl, nl_auto};
use crate::svg::{Visual, esc};
use sb_core::{SolveRequest, SolveResponse};
use std::fmt::Write;

/// A block of the report.
#[derive(Debug, Clone)]
pub enum Block {
    Heading(String),
    Text(String),
    /// Key figure tiles.
    Kpis(Vec<(String, String)>),
    KeyValues(Vec<(String, String)>),
    Table {
        headers: Vec<String>,
        rows: Vec<Vec<String>>,
    },
    /// Inline SVG with a caption.
    Plate {
        caption: String,
        svg: String,
    },
    Notes(Vec<String>),
}

#[derive(Debug, Clone, Default)]
pub struct Report {
    pub title: String,
    pub subtitle: String,
    pub blocks: Vec<Block>,
}

const CSS: &str = r#"
:root{--ink:#0f172a;--muted:#64748b;--line:#e2e8f0;--bg:#f1f5f9;--accent:#e11d48;--card:#fff}
*{box-sizing:border-box}
body{margin:0;font-family:'Segoe UI',system-ui,-apple-system,Helvetica,Arial,sans-serif;color:var(--ink);background:var(--bg);line-height:1.45}
header{background:linear-gradient(90deg,#0f172a,#1e3a5f);color:#fff;padding:22px 32px}
header h1{margin:0;font-size:24px;font-weight:700}
header p{margin:4px 0 0;color:#cbd5e1;font-size:14px}
main{max-width:1440px;margin:0 auto;padding:20px 32px 40px}
h2{font-size:18px;margin:28px 0 10px;padding-bottom:6px;border-bottom:2px solid var(--line)}
.kpis{display:grid;grid-template-columns:repeat(auto-fill,minmax(170px,1fr));gap:12px;margin:12px 0}
.kpi{background:var(--card);border:1px solid var(--line);border-radius:12px;padding:12px 14px}
.kpi b{display:block;font-size:22px;font-weight:700}
.kpi span{color:var(--muted);font-size:12px;text-transform:uppercase;letter-spacing:.04em}
table{border-collapse:collapse;width:100%;background:var(--card);border:1px solid var(--line);border-radius:10px;overflow:hidden;font-size:13px}
th{background:#1e293b;color:#fff;text-align:left;padding:8px 10px;font-weight:600;white-space:nowrap}
td{padding:7px 10px;border-top:1px solid var(--line);vertical-align:top}
tr:nth-child(even) td{background:#f8fafc}
td.num,th.num{text-align:right;font-variant-numeric:tabular-nums}
dl{display:grid;grid-template-columns:max-content 1fr;gap:4px 18px;background:var(--card);border:1px solid var(--line);border-radius:10px;padding:12px 16px;font-size:14px}
dt{color:var(--muted)}dd{margin:0;font-weight:600}
figure{margin:14px 0;background:var(--card);border:1px solid var(--line);border-radius:12px;padding:10px;page-break-inside:avoid;break-inside:avoid}
figure svg{width:100%;height:auto;display:block}
figcaption{font-size:13px;color:var(--muted);padding:6px 4px 0}
.notes{background:#fff7ed;border:1px solid #fed7aa;border-radius:10px;padding:10px 16px;font-size:14px}
.notes li{margin:3px 0}
footer{color:var(--muted);font-size:12px;text-align:center;padding:20px}
@media print{
  @page{size:A4 landscape;margin:9mm}
  body{background:#fff}
  header{-webkit-print-color-adjust:exact;print-color-adjust:exact}
  th{-webkit-print-color-adjust:exact;print-color-adjust:exact}
  main{padding:0 4px}
  figure{border:none;padding:0;page-break-before:always;break-before:page}
  h2{page-break-after:avoid;break-after:avoid}
}
"#;

fn is_num(s: &str) -> bool {
    let t = s
        .trim()
        .trim_end_matches('%')
        .trim_end_matches(" mm")
        .trim_end_matches(" kg");
    !t.is_empty()
        && t.chars()
            .all(|c| c.is_ascii_digit() || matches!(c, '.' | ',' | '-' | '+' | ' '))
}

impl Report {
    pub fn new(title: impl Into<String>, subtitle: impl Into<String>) -> Self {
        Report {
            title: title.into(),
            subtitle: subtitle.into(),
            blocks: vec![],
        }
    }
    pub fn push(&mut self, b: Block) -> &mut Self {
        self.blocks.push(b);
        self
    }

    pub fn to_html(&self) -> String {
        let mut o = String::with_capacity(256 * 1024);
        let _ = write!(
            o,
            "<!DOCTYPE html><html lang=\"nl\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><title>{}</title><style>{CSS}</style></head><body><header><h1>{}</h1><p>{}</p></header><main>",
            esc(&self.title),
            esc(&self.title),
            esc(&self.subtitle)
        );
        for b in &self.blocks {
            match b {
                Block::Heading(h) => {
                    let _ = write!(o, "<h2>{}</h2>", esc(h));
                }
                Block::Text(t) => {
                    let _ = write!(o, "<p>{}</p>", esc(t));
                }
                Block::Kpis(k) => {
                    o.push_str("<div class=\"kpis\">");
                    for (label, value) in k {
                        let _ = write!(
                            o,
                            "<div class=\"kpi\"><b>{}</b><span>{}</span></div>",
                            esc(value),
                            esc(label)
                        );
                    }
                    o.push_str("</div>");
                }
                Block::KeyValues(kv) => {
                    o.push_str("<dl>");
                    for (k, v) in kv {
                        let _ = write!(o, "<dt>{}</dt><dd>{}</dd>", esc(k), esc(v));
                    }
                    o.push_str("</dl>");
                }
                Block::Table { headers, rows } => {
                    let numeric: Vec<bool> = (0..headers.len())
                        .map(|c| {
                            let vals: Vec<&String> = rows
                                .iter()
                                .filter_map(|r| r.get(c))
                                .filter(|v| !v.is_empty())
                                .collect();
                            !vals.is_empty() && vals.iter().all(|v| is_num(v))
                        })
                        .collect();
                    o.push_str("<table><thead><tr>");
                    for (i, h) in headers.iter().enumerate() {
                        let _ = write!(
                            o,
                            "<th{}>{}</th>",
                            if numeric[i] { " class=\"num\"" } else { "" },
                            esc(h)
                        );
                    }
                    o.push_str("</tr></thead><tbody>");
                    for r in rows {
                        o.push_str("<tr>");
                        for (i, c) in r.iter().enumerate() {
                            let num = numeric.get(i).copied().unwrap_or(false);
                            let _ = write!(
                                o,
                                "<td{}>{}</td>",
                                if num { " class=\"num\"" } else { "" },
                                esc(c)
                            );
                        }
                        o.push_str("</tr>");
                    }
                    o.push_str("</tbody></table>");
                }
                Block::Plate { caption, svg } => {
                    let _ = write!(
                        o,
                        "<figure>{svg}<figcaption>{}</figcaption></figure>",
                        esc(caption)
                    );
                }
                Block::Notes(n) => {
                    if !n.is_empty() {
                        o.push_str("<ul class=\"notes\">");
                        for x in n {
                            let _ = write!(o, "<li>{}</li>", esc(x));
                        }
                        o.push_str("</ul>");
                    }
                }
            }
        }
        let _ = write!(
            o,
            "</main><footer>{} &middot; {} &middot; maten in mm, gewichten in kg, hoogte inclusief pallet</footer></body></html>",
            esc(sb_core::ENGINE),
            chrono::Local::now().format("%d-%m-%Y %H:%M")
        );
        o
    }
}

/// The option table rows for pallet solutions.
pub fn options_table(resp: &SolveResponse) -> Block {
    let headers = [
        "#",
        "Per pallet",
        "TiHi",
        "Lagen",
        "Hoogte",
        "Gewicht",
        "Lucht",
        "Stapel gevuld",
        "Stabiliteit",
        "Kenmerken",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    let rows = resp
        .pallets
        .iter()
        .map(|p| {
            vec![
                p.rank.to_string(),
                nl(p.count as f64, 0),
                p.ti_hi.clone(),
                p.layers.to_string(),
                format!("{} mm", nl_auto(p.total_height, 0)),
                format!("{} kg", nl_auto(p.total_weight, 1)),
                format!("{}%", nl(p.air_pct, 1)),
                format!("{}%", nl(p.fill_of_stack_pct, 1)),
                format!("{}%", nl(p.stability_pct, 0)),
                p.tags.join(", "),
            ]
        })
        .collect();
    Block::Table { headers, rows }
}

/// A full report for one new-format calculation (used by the API and the CLI).
pub fn solve_report(req: &SolveRequest, resp: &SolveResponse) -> String {
    let name = if req.product.name.is_empty() {
        "Berekening".to_string()
    } else {
        req.product.name.clone()
    };
    let d = req.product.dims;
    let mut r = Report::new(
        format!("StackBuilder: {name}"),
        format!(
            "{} x {} x {} mm{}",
            nl_auto(d.length, 1),
            nl_auto(d.width, 1),
            nl_auto(d.height, 1),
            req.product
                .weight
                .map(|w| format!(", {} kg", nl_auto(w, 3)))
                .unwrap_or_default()
        ),
    );
    if !resp.ok || resp.pallets.is_empty() {
        r.push(Block::Heading("Geen oplossing".into()));
        r.push(Block::Notes(
            resp.messages.iter().map(|m| m.text.clone()).collect(),
        ));
        return r.to_html();
    }
    let t = &resp.totals;
    let mut kpis = vec![
        (
            "Stuks per pallet".to_string(),
            nl(t.units_per_pallet as f64, 0),
        ),
        (
            "Dozen per pallet".to_string(),
            nl(t.cases_per_pallet as f64, 0),
        ),
        ("Stuks per doos".to_string(), nl(t.units_per_case as f64, 0)),
        (
            "Lucht verscheept".to_string(),
            format!("{}%", nl(t.air_shipped_pct, 1)),
        ),
    ];
    if let Some(p) = t.pallets_per_container {
        kpis.push(("Pallets per container".into(), nl(p as f64, 0)));
    }
    if let Some(u) = t.units_per_container_pallets {
        kpis.push(("Stuks per container".into(), nl(u as f64, 0)));
    }
    if let Some(n) = t.pallets_needed {
        kpis.push(("Pallets nodig".into(), nl(n as f64, 0)));
    }
    r.push(Block::Kpis(kpis));
    if resp.chain.len() > 1 {
        r.push(Block::Heading("Verpakkingsopbouw".into()));
        let rows = resp
            .chain
            .iter()
            .map(|l| {
                vec![
                    format!("{:?}", l.level).to_lowercase(),
                    l.name.clone(),
                    format!(
                        "{} x {} x {}",
                        nl_auto(l.dims.length, 1),
                        nl_auto(l.dims.width, 1),
                        nl_auto(l.dims.height, 1)
                    ),
                    nl(l.units as f64, 0),
                    if l.child_count > 0 {
                        nl(l.child_count as f64, 0)
                    } else {
                        String::new()
                    },
                    format!("{} kg", nl_auto(l.weight, 3)),
                    format!("{}%", nl(l.empty_space_pct, 1)),
                ]
            })
            .collect();
        r.push(Block::Table {
            headers: [
                "Niveau",
                "Naam",
                "Maat (mm)",
                "Stuks",
                "Inhoud",
                "Gewicht",
                "Lege ruimte",
            ]
            .iter()
            .map(|s| s.to_string())
            .collect(),
            rows,
        });
    }
    r.push(Block::Heading("Palletopties".into()));
    r.push(options_table(resp));
    for p in resp.pallets.iter().take(3) {
        let v = Visual::pallet(p, &format!("Optie {}", p.rank));
        r.push(Block::Plate {
            caption: format!("Optie {}: {}", p.rank, p.ti_hi),
            svg: v.plate_svg(),
        });
    }
    if let Some(c) = &resp.container {
        r.push(Block::Heading("Container".into()));
        if let Some(v) = Visual::container_pallets(c, resp.pallets.first()) {
            r.push(Block::Plate {
                caption: v.title.clone(),
                svg: v.plate_svg(),
            });
        }
        if let Some(v) = Visual::container_cases(c) {
            r.push(Block::Plate {
                caption: v.title.clone(),
                svg: v.plate_svg(),
            });
        }
    }
    if !resp.suggestions.is_empty() {
        r.push(Block::Heading("Kleine maatwijziging, grote winst".into()));
        let rows = resp
            .suggestions
            .iter()
            .map(|s| {
                vec![
                    s.text.clone(),
                    format!("{}%", nl(s.gain_pct, 1)),
                    s.detail.clone(),
                ]
            })
            .collect();
        r.push(Block::Table {
            headers: vec!["Voorstel".into(), "Winst".into(), "Resultaat".into()],
            rows,
        });
    }
    let notes: Vec<String> = resp
        .messages
        .iter()
        .filter(|m| m.level != "info")
        .map(|m| m.text.clone())
        .collect();
    if !notes.is_empty() {
        r.push(Block::Heading("Meldingen".into()));
        r.push(Block::Notes(notes));
    }
    r.to_html()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_report() {
        let (req, resp) = crate::sample::sample_pair();
        let html = solve_report(&req, &resp);
        assert!(html.starts_with("<!DOCTYPE html>"));
        assert!(html.contains("<svg"));
        assert!(html.contains("Palletopties"));
        assert!(html.contains("@page"));
    }
}
