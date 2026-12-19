//! SVG -> PNG with resvg. Fonts are loaded once (a few known system fonts first, which is
//! fast; the full system font scan only when none of them exist).

use resvg::{tiny_skia, usvg};
use std::path::Path;
use std::sync::{Arc, OnceLock};

static FONTS: OnceLock<Arc<usvg::FontdbResolver>> = OnceLock::new();

const FONT_FILES: &[&str] = &[
    // Windows
    "C:/Windows/Fonts/segoeui.ttf",
    "C:/Windows/Fonts/segoeuib.ttf",
    "C:/Windows/Fonts/seguisb.ttf",
    "C:/Windows/Fonts/arial.ttf",
    "C:/Windows/Fonts/arialbd.ttf",
    // macOS
    "/System/Library/Fonts/Helvetica.ttc",
    "/System/Library/Fonts/HelveticaNeue.ttc",
    "/System/Library/Fonts/Supplemental/Arial.ttf",
    "/System/Library/Fonts/Supplemental/Arial Bold.ttf",
    "/Library/Fonts/Arial.ttf",
    // Linux
    "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
    "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
    "/usr/share/fonts/TTF/DejaVuSans.ttf",
    "/usr/share/fonts/TTF/DejaVuSans-Bold.ttf",
    "/usr/share/fonts/dejavu/DejaVuSans.ttf",
    "/usr/share/fonts/dejavu/DejaVuSans-Bold.ttf",
    "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
    "/usr/share/fonts/truetype/liberation/LiberationSans-Bold.ttf",
    "/usr/share/fonts/liberation-sans/LiberationSans-Regular.ttf",
    "/usr/share/fonts/liberation-sans/LiberationSans-Bold.ttf",
];

fn load_fonts() -> usvg::fontdb::Database {
    let mut db = usvg::fontdb::Database::new();
    if let Ok(dir) = std::env::var("STACKBUILDER_FONTS") {
        db.load_fonts_dir(dir);
    }
    for f in FONT_FILES {
        let p = Path::new(f);
        if p.is_file() {
            let _ = db.load_font_file(p);
        }
    }
    if db.is_empty() {
        db.load_system_fonts();
    }
    let family = db
        .faces()
        .next()
        .and_then(|f| f.families.first())
        .map(|(n, _)| n.clone());
    if let Some(family) = family {
        db.set_sans_serif_family(family);
    }
    db
}

fn fonts() -> Arc<usvg::FontdbResolver> {
    FONTS
        .get_or_init(|| Arc::new(usvg::FontdbResolver::new(load_fonts)))
        .clone()
}

/// Start loading fonts in the background (call at program start to hide the first-use cost).
pub fn warm_up() {
    std::thread::spawn(|| {
        let _ = svg_to_png(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="4" height="4"><text x="0" y="3" font-size="3">a</text></svg>"#,
        );
    });
}

/// Render an SVG document to PNG bytes (opaque white background, fast PNG compression).
pub fn svg_to_png(svg: &str) -> anyhow::Result<Vec<u8>> {
    svg_to_png_scaled(svg, 1.0)
}

/// Largest PNG we render, in pixels (16 MP = 64 MB of RGBA, e.g. 4000 x 4000). A thumbnail
/// with `w=h=4000` at `scale=4` would otherwise allocate a 1 GB pixmap per request.
pub const MAX_PNG_PIXELS: f64 = 16_000_000.0;

/// Render at `scale` (e.g. 2.0 for high-DPI). The scale is lowered when the image would exceed
/// [`MAX_PNG_PIXELS`].
pub fn svg_to_png_scaled(svg: &str, scale: f32) -> anyhow::Result<Vec<u8>> {
    let fonts = fonts();
    let opt = usvg::Options {
        font_family: "Arial".into(),
        ..usvg::Options::default()
    };
    let resolvers = usvg::Resolvers {
        font: fonts.as_ref(),
        ..usvg::Resolvers::default()
    };
    let tree =
        usvg::Tree::from_str(svg, &opt, &resolvers).map_err(|e| anyhow::anyhow!("SVG: {e}"))?;
    let base = tree.size();
    let area = f64::from(base.width()) * f64::from(base.height());
    let mut scale = scale;
    if area * f64::from(scale) * f64::from(scale) > MAX_PNG_PIXELS {
        scale = (MAX_PNG_PIXELS / area).sqrt() as f32;
    }
    let size = tree
        .size()
        .to_int_size()
        .scale_by(scale)
        .ok_or_else(|| anyhow::anyhow!("invalid scale"))?;
    let mut pixmap = tiny_skia::Pixmap::new(size.width(), size.height())
        .ok_or_else(|| anyhow::anyhow!("image too large or empty"))?;
    pixmap.fill(tiny_skia::Color::WHITE);
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    encode_png(pixmap.width(), pixmap.height(), pixmap.data())
}

fn encode_png(w: u32, h: u32, rgba: &[u8]) -> anyhow::Result<Vec<u8>> {
    let mut buf = Vec::with_capacity(rgba.len() / 8);
    {
        let mut enc = png::Encoder::new(&mut buf, w, h);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        enc.set_compression(png::Compression::Fast);
        let mut wr = enc.write_header()?;
        wr.write_image_data(rgba)?;
        wr.finish()?;
    }
    Ok(buf)
}

/// Render and write to a file.
pub fn write_png(svg: &str, path: &Path) -> anyhow::Result<()> {
    let png = svg_to_png(svg)?;
    std::fs::write(path, png).map_err(|e| anyhow::anyhow!("{}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sample;
    use crate::svg::{View, Visual};

    #[test]
    fn renders_png_fast() {
        let v = Visual::pallet(&sample::sample_pallet_solution(), "Optie 1");
        let svg = v.plate_svg();
        let _ = svg_to_png(&svg).unwrap(); // warm fonts
        let t = std::time::Instant::now();
        let png = svg_to_png(&svg).unwrap();
        let ms = t.elapsed().as_secs_f64() * 1000.0;
        assert!(png.starts_with(&[0x89, b'P', b'N', b'G']));
        eprintln!("pallet plate: {ms:.1} ms, {} KB", png.len() / 1024);
        let c = sample::sample_container();
        let cv = Visual::container_cases(&c).unwrap();
        let t = std::time::Instant::now();
        let svg = cv.plate_svg();
        let png = svg_to_png(&svg).unwrap();
        eprintln!(
            "container plate (2728 cases): {:.1} ms, svg {} KB, png {} KB",
            t.elapsed().as_secs_f64() * 1000.0,
            svg.len() / 1024,
            png.len() / 1024
        );
        assert!(!png.is_empty());
        let _ = svg_to_png(&v.view_svg(View::Iso)).unwrap();
    }

    #[test]
    fn png_size_is_capped() {
        let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="4000" height="4000"><rect width="10" height="10"/></svg>"#;
        let png = svg_to_png_scaled(svg, 4.0).unwrap();
        // IHDR: width and height (big endian) at bytes 16..24
        let w = u32::from_be_bytes(png[16..20].try_into().unwrap());
        let h = u32::from_be_bytes(png[20..24].try_into().unwrap());
        assert!(
            f64::from(w) * f64::from(h) <= MAX_PNG_PIXELS * 1.01,
            "{w}x{h}"
        );
        assert!(w >= 3900, "{w}");
    }
}
