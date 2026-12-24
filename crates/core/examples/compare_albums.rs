//! Compare two locally published PDF albums in publication order.
//! cargo run -p openarchistudio-core --example compare_albums -- original.pdf result.pdf differences 96
use hayro::{hayro_syntax::Pdf, vello_cpu::color::palette::css::WHITE};
use serde_json::json;
use std::{env, fs, path::Path};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn read(path: &str) -> Result<Pdf> {
    Ok(Pdf::new(fs::read(path)?).map_err(|e| format!("{path} PDF error {e:?}"))?)
}

fn main() -> Result<()> {
    let args: Vec<_> = env::args().skip(1).collect();
    let [a, b, out, dpi] = args.as_slice() else { return Err("expected reference.pdf output.pdf directory dpi".into()) };
    let dpi: u32 = dpi.parse()?;
    if !(1..=600).contains(&dpi) {
        return Err("dpi outside 1..600".into());
    }
    let out = Path::new(out);
    fs::create_dir_all(out)?;
    let (a, b) = (read(a)?, read(b)?);
    let scale = dpi as f32 / 72.;
    let settings = hayro::PixmapSettings { x_scale: scale, y_scale: scale, bg_color: WHITE };
    let mut report = Vec::new();
    let mut html = String::from(
        r#"<!doctype html><meta charset="utf-8"><title>Сравнение альбомов</title>
<style>body{background:#17191e;color:#eee;font:16px system-ui;margin:3vw}a{color:#8edcff}header{position:sticky;top:0;padding:10px;background:#17191e}article{display:flex;gap:1%}img{width:100%}article a{width:32.66%}h2{font-size:18px}</style>
<header>Слева эталон, в центре экспорт, справа разница. Красный показывает потери, голубой добавления, жёлтый изменения цвета. Щелчок открывает PNG.</header>"#,
    );
    for i in 0..a.pages().len().max(b.pages().len()) {
        let number = i + 1;
        let mut pair = Vec::new();
        let mut dims = Vec::new();
        let (mut width, mut height) = (0, 0);
        for (pdf, label) in [(&a, "reference"), (&b, "output")] {
            let Some(page) = pdf.pages().get(i) else {
                dims.push(None);
                pair.push(None);
                continue;
            };
            let (w, h) = page.render_dimensions();
            if !(w >= 1. && h >= 1. && w.max(h) * scale <= 16000. && w * h * scale * scale <= 32_000_000.) {
                return Err(format!("page {number} exceeds the pixel budget").into());
            }
            dims.push(Some([w * 25.4 / 72., h * 25.4 / 72.]));
            let pix = hayro::render(page, &hayro::RenderCache::new(), &Default::default(), &Default::default(), &settings);
            width = width.max(pix.width() as usize);
            height = height.max(pix.height() as usize);
            let image = tiny_skia::Pixmap::from_vec(
                pix.data_as_u8_slice().to_vec(),
                tiny_skia::IntSize::from_wh(pix.width() as u32, pix.height() as u32).ok_or("page has no area")?,
            )
            .ok_or("pixel format")?;
            image.save_png(out.join(format!("{number:03}-{label}.png")))?;
            pair.push(Some(image));
        }
        if width * height > 32_000_000 {
            return Err(format!("page {number} difference too large").into());
        }
        let mut diff = tiny_skia::Pixmap::new(width as u32, height as u32).ok_or("empty page")?;
        let (mut union, mut changed, mut absent, mut added, mut total) = (0_u64, 0_u64, 0_u64, 0_u64, 0_u64);
        for (i, pixel) in diff.data_mut().as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let color = |index: usize| {
                pair[index]
                    .as_ref()
                    .and_then(|pix| pix.pixel((i % width) as u32, (i / width) as u32))
                    .map(|px| [px.red(), px.green(), px.blue()])
                    .unwrap_or([255; 3])
            };
            let (a, b) = (color(0), color(1));
            let ink = |c: [u8; 3]| c.into_iter().any(|v| v < 239);
            let (before, after) = (ink(a), ink(b));
            let delta = a.into_iter().zip(b).map(|(x, y)| x.abs_diff(y)).max().unwrap_or(0);
            union += u64::from(before || after);
            total += u64::from(delta);
            let heat = delta.saturating_mul(2);
            let rgb = if delta <= 16 {
                [0; 3]
            } else {
                changed += 1;
                match (before, after) {
                    (true, false) => {
                        absent += 1;
                        [heat, 0, 0]
                    }
                    (false, true) => {
                        added += 1;
                        [0, heat, heat]
                    }
                    _ => [heat, heat, 0],
                }
            };
            pixel.copy_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
        }
        diff.save_png(out.join(format!("{number:03}-diff.png")))?;
        let percent = if union > 0 { Some(100. * changed as f64 / union as f64) } else { None };
        let same_size = matches!((dims[0],dims[1]),(Some(a),Some(b)) if (a[0]-b[0]).abs()<0.1 && (a[1]-b[1]).abs()<0.1);
        report.push(json!({"page":number,"paper_mm":dims,"same_paper":same_size,"pixels":[width,height],"ink_union":union,"changed":changed,"lost":absent,"added":added,"changed_ink_percent":percent,"mean_max_channel_delta":total as f64/(width*height) as f64}));
        let amount = percent.map_or_else(|| "—".into(), |v| format!("{v:.2}%"));
        html.push_str(&format!(
            "<h2>Лист {number} · {amount} различий на графике · утрачено {absent} пикс. · добавлено {added} пикс. {}</h2><article>",
            if same_size { "" } else { " · проверьте формат или отсутствие страницы" }
        ));
        for (label, present) in [("reference", pair[0].is_some()), ("output", pair[1].is_some()), ("diff", true)] {
            if present {
                html.push_str(&format!(
                    r#"<a href="{number:03}-{label}.png"><img loading="lazy" alt="{number} {label}" src="{number:03}-{label}.png"></a>"#
                ));
            } else {
                html.push_str("<a>Страница отсутствует</a>");
            }
        }
        html.push_str("</article>");
        eprintln!("{number} {amount}");
    }
    fs::write(out.join("index.html"), html)?;
    fs::write(out.join("report.json"), serde_json::to_vec_pretty(&json!({"dpi":dpi,"delta_threshold":16,"pages":report}))?)?;
    if a.pages().is_empty() || a.pages().len() != b.pages().len() {
        return Err("album page counts differ or are empty".into());
    }
    Ok(())
}
