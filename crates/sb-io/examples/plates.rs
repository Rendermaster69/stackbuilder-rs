//! Render the sample plates: `cargo run -p sb-io --release --example plates -- <out dir>`
use sb_io::sample;
use sb_io::svg::{View, Visual};
use std::time::Instant;

fn main() -> anyhow::Result<()> {
    let out = std::path::PathBuf::from(std::env::args().nth(1).unwrap_or_else(|| ".".into()));
    std::fs::create_dir_all(&out)?;
    let resp = sample::sample_response();
    let c = sample::sample_container();
    let mut visuals = vec![
        (
            "optie1".to_string(),
            Visual::pallet(&resp.pallets[0], "Optie 1"),
        ),
        (
            "optie2".to_string(),
            Visual::pallet(&resp.pallets[1], "Optie 2"),
        ),
    ];
    visuals.push((
        "container_pallets".into(),
        Visual::container_pallets(&c, resp.pallets.first()).unwrap(),
    ));
    visuals.push((
        "container_dozen".into(),
        Visual::container_cases(&c).unwrap(),
    ));
    let _ = sb_io::svg_to_png("<svg xmlns='http://www.w3.org/2000/svg' width='2' height='2'/>")?;
    for (name, v) in &visuals {
        let t = Instant::now();
        let svg = v.plate_svg();
        let t_svg = t.elapsed();
        let png = sb_io::svg_to_png(&svg)?;
        println!(
            "{name}: svg {:.1} ms ({} KB), total {:.1} ms, png {} KB",
            t_svg.as_secs_f64() * 1e3,
            svg.len() / 1024,
            t.elapsed().as_secs_f64() * 1e3,
            png.len() / 1024
        );
        std::fs::write(out.join(format!("{name}_overzicht.png")), png)?;
        std::fs::write(out.join(format!("{name}_overzicht.svg")), svg)?;
        for view in View::ALL {
            std::fs::write(
                out.join(format!("{name}_{}.png", view.suffix())),
                sb_io::svg_to_png(&v.view_svg(view))?,
            )?;
        }
    }
    Ok(())
}
