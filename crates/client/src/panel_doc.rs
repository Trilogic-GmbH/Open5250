//! Rasterize Afterglow documents for the side panel.
//!
//! PDFs are rendered with [hayro](https://github.com/LaurenzV/hayro) (pure Rust,
//! MIT/Apache-2.0) — no native Pdfium DLL/SO.

use std::sync::Arc;

use crate::afterglow::{PanelDoc, Raster};
use tracing::warn;

/// Refresh `doc.raster` for the current page/zoom into roughly `max_w` pixels wide.
pub fn ensure_raster(doc: &mut PanelDoc, max_w: u32) {
    let max_w = max_w.clamp(1, 4096);
    let key = (doc.page, (doc.zoom * 1000.0) as u32, max_w);
    if doc.raster_key == Some(key) && doc.raster.is_some() {
        return;
    }
    doc.raster = None;
    let mut ok = false;

    if doc.media_type.starts_with("image/") {
        if let Ok(img) = decode_image(&doc.bytes) {
            let img = img.to_rgba8();
            let (w, h) = img.dimensions();
            let scale = (max_w as f32 / w as f32).min(1.0) * doc.zoom.max(0.25);
            let nw = ((w as f32) * scale).round().max(1.0) as u32;
            let nh = ((h as f32) * scale).round().max(1.0) as u32;
            if !valid_size(nw, nh) {
                doc.raster = Some(placeholder(max_w, false));
                doc.raster_key = Some(key);
                return;
            }
            let resized =
                image::imageops::resize(&img, nw, nh, image::imageops::FilterType::Triangle);
            doc.page_count = 1;
            doc.raster = Some(Raster {
                width: nw,
                height: nh,
                rgba: resized.into_raw(),
            });
            ok = true;
        }
    } else if doc.media_type == "application/pdf" {
        match render_pdf_page(&doc.bytes, doc.page, max_w, doc.zoom) {
            Ok(r) => {
                doc.page_count = r.1.max(1);
                doc.raster = Some(r.0);
                ok = true;
            }
            Err(e) => {
                warn!(error = %e, "PDF render failed");
                doc.subtitle = Some(format!("PDF-Fehler: {e}"));
            }
        }
    }

    if !ok {
        doc.raster = Some(placeholder(
            max_w,
            doc.media_type.starts_with("application/pdf"),
        ));
        if doc.page_count == 0 {
            doc.page_count = 1;
        }
    }
    doc.raster_key = Some(key);
}

fn placeholder(max_w: u32, pdf: bool) -> Raster {
    let w = max_w.max(120);
    let h = (w as f32 * 1.414).round() as u32;
    let mut rgba = vec![0xE8u8; (w * h * 4) as usize];
    for px in rgba.as_chunks_mut::<4>().0 {
        px[0] = 0xE8;
        px[1] = 0xE8;
        px[2] = 0xE8;
        px[3] = 0xFF;
    }
    let (r, g, b) = if pdf {
        (0xCC, 0x66, 0x00)
    } else {
        (0x00, 0xAE, 0xEF)
    };
    for y in 0..28.min(h) {
        for x in 0..w {
            let i = ((y * w + x) * 4) as usize;
            rgba[i] = r;
            rgba[i + 1] = g;
            rgba[i + 2] = b;
        }
    }
    Raster {
        width: w,
        height: h,
        rgba,
    }
}

fn render_pdf_page(
    bytes: &[u8],
    page: usize,
    max_w: u32,
    zoom: f32,
) -> Result<(Raster, usize), String> {
    use hayro::hayro_interpret::InterpreterSettings;
    use hayro::hayro_syntax::Pdf;
    use hayro::vello_cpu::color::palette::css::WHITE;
    use hayro::{render, PixmapSettings, RenderCache, RenderSettings};

    let pdf = Pdf::new(Arc::new(bytes.to_vec())).map_err(|e| format!("parse: {e:?}"))?;
    let pages = pdf.pages();
    let page_count = pages.len();
    if page_count == 0 {
        return Err("keine Seiten".into());
    }
    let page_idx = page.min(page_count - 1);
    let page = pages
        .get(page_idx)
        .ok_or_else(|| format!("Seite {page_idx} fehlt"))?;

    let (pw, ph) = page.render_dimensions();
    let scale = ((max_w as f32) / pw.max(1.0) * zoom.max(0.25)).clamp(0.1, 8.0);

    if !valid_size((pw * scale).ceil() as u32, (ph * scale).ceil() as u32) {
        return Err("invalid raster size".into());
    }
    let cache = RenderCache::new();
    let pixmap = render(
        page,
        &cache,
        &InterpreterSettings::default(),
        &RenderSettings::default(),
        &PixmapSettings {
            x_scale: scale,
            y_scale: scale,
            bg_color: WHITE,
        },
    );

    let w = pixmap.width() as u32;
    let h = pixmap.height() as u32;
    // Premultiplied RGBA; with opaque white background this is fine for softbuffer.
    let rgba = pixmap.data_as_u8_slice().to_vec();
    Ok((
        Raster {
            width: w,
            height: h,
            rgba,
        },
        page_count,
    ))
}

pub fn blit_rgba(
    buf: &mut [u32],
    stride: usize,
    win_w: u32,
    win_h: u32,
    x0: i32,
    y0: i32,
    raster: &Raster,
) {
    for y in 0..raster.height {
        for x in 0..raster.width {
            let dx = x0 + x as i32;
            let dy = y0 + y as i32;
            if dx < 0 || dy < 0 || dx as u32 >= win_w || dy as u32 >= win_h {
                continue;
            }
            let i = ((y * raster.width + x) * 4) as usize;
            if i + 3 >= raster.rgba.len() {
                continue;
            }
            let r = raster.rgba[i] as u32;
            let g = raster.rgba[i + 1] as u32;
            let b = raster.rgba[i + 2] as u32;
            let pix = 0xFF00_0000 | (r << 16) | (g << 8) | b;
            let idx = dy as usize * stride + dx as usize;
            if idx < buf.len() {
                buf[idx] = pix;
            }
        }
    }
}

fn valid_size(w: u32, h: u32) -> bool {
    (1..=8192).contains(&w) && (1..=8192).contains(&h) && w * h <= 16 * 1024 * 1024
}
fn decode_image(bytes: &[u8]) -> image::ImageResult<image::DynamicImage> {
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(64 * 1024 * 1024);
    reader.limits(limits);
    reader.decode()
}
