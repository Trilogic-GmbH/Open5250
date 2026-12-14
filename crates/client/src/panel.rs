//! Side panel: Afterglow document view + developer mode.

use proto5250::aid_name;

use crate::afterglow::{AfterglowClient, PanelDoc};
use crate::layout::Layout;
use crate::panel_doc::{blit_rgba, ensure_raster};
use crate::render::Renderer;
use crate::screen::Screen;

#[derive(Debug, Clone, Default)]
pub struct PanelState {
    pub developer: bool,
    pub afterglow_enabled: bool,
}

#[allow(clippy::too_many_arguments)]
pub fn draw_panel(
    renderer: &mut Renderer,
    buf: &mut [u32],
    stride: usize,
    layout: &Layout,
    panel: &PanelState,
    ag: &mut AfterglowClient,
    screen: &Screen,
    last_aid: Option<u8>,
    recent_frames: &[String],
) {
    let x = layout.panel_x as i32;
    let y = layout.panel_y as i32;
    let w = layout.panel_w as i32;
    let h = layout.panel_h as i32;
    if w <= 0 || h <= 0 {
        return;
    }

    let bg = renderer.colors.panel_bg;
    fill(
        buf,
        stride,
        layout.window_w,
        layout.window_h,
        x,
        y,
        w,
        h,
        bg,
    );
    fill(
        buf,
        stride,
        layout.window_w,
        layout.window_h,
        x,
        y,
        1,
        h,
        renderer.colors.white,
    );

    let ascent = renderer.ascent(layout.font_size);
    let pad = 8i32;
    let text_x = x + pad;
    let mut text_y = y + pad;

    if panel.developer {
        let title = "Panel – Entwickleransicht";
        renderer.draw_text_line(
            buf,
            stride,
            layout,
            text_x,
            text_y,
            title,
            renderer.colors.white,
            bg,
            ascent,
        );
        text_y += layout.cell_h as i32 + 4;
    } else if let Some(err) = &ag.error {
        renderer.draw_text_line(
            buf,
            stride,
            layout,
            text_x,
            text_y,
            "Afterglow",
            renderer.colors.white,
            bg,
            ascent,
        );
        text_y += layout.cell_h as i32 + 4;
        renderer.draw_text_line(
            buf,
            stride,
            layout,
            text_x,
            text_y,
            err,
            renderer.colors.red,
            bg,
            ascent,
        );
        return;
    } else if let Some((recv, total)) = ag.transfer {
        renderer.draw_text_line(
            buf,
            stride,
            layout,
            text_x,
            text_y,
            "Übertragung…",
            renderer.colors.white,
            bg,
            ascent,
        );
        text_y += layout.cell_h as i32 + 4;
        let pct = recv.saturating_mul(100).checked_div(total).unwrap_or(0);
        renderer.draw_text_line(
            buf,
            stride,
            layout,
            text_x,
            text_y,
            &format!("{recv} / {total}  ({pct}%)"),
            renderer.colors.green,
            bg,
            ascent,
        );
        return;
    } else if let Some(doc) = ag.panel_doc.as_mut() {
        draw_document(
            renderer, buf, stride, layout, doc, text_x, text_y, ascent, bg,
        );
        return;
    } else {
        let title = crate::afterglow::panel_placeholder(panel.afterglow_enabled || ag.active());
        renderer.draw_text_line(
            buf,
            stride,
            layout,
            text_x,
            text_y,
            title,
            renderer.colors.white,
            bg,
            ascent,
        );
        return;
    }

    let mut lines: Vec<String> = Vec::new();
    lines.push(format!(
        "Cursor {:02}/{:03}",
        screen.cursor_row, screen.cursor_col
    ));
    if let Some(idx) = screen.active_field() {
        let f = &screen.fields[idx];
        lines.push(format!(
            "Feld r{} c{} len{} attr {:02X}",
            f.row, f.col, f.length, f.attr
        ));
        lines.push(format!(
            "FFW {:02X}{:02X} MDT={} prot={}",
            f.ffw[0], f.ffw[1], f.mdt, f.protected
        ));
        lines.push(format!(
            "FFW bypass={} mono={} shift={}",
            f.ffw[0] & 0x20 != 0,
            f.monocase(),
            f.shift()
        ));
    } else {
        lines.push("Kein Feld unter Cursor".into());
    }
    if let Some(aid) = last_aid {
        lines.push(format!("Letzte AID: {} ({aid:#04X})", aid_name(aid)));
    }
    lines.push("Letzte Records:".into());
    for dump in recent_frames.iter().rev().take(10) {
        let short: String = dump.chars().take(48).collect();
        lines.push(short);
    }

    for l in lines {
        if text_y + layout.cell_h as i32 > y + h {
            break;
        }
        renderer.draw_text_line(
            buf,
            stride,
            layout,
            text_x,
            text_y,
            &l,
            renderer.colors.green,
            bg,
            ascent,
        );
        text_y += layout.cell_h as i32;
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_document(
    renderer: &mut Renderer,
    buf: &mut [u32],
    stride: usize,
    layout: &Layout,
    doc: &mut PanelDoc,
    text_x: i32,
    mut text_y: i32,
    ascent: i32,
    bg: u32,
) {
    renderer.draw_text_line(
        buf,
        stride,
        layout,
        text_x,
        text_y,
        &doc.title,
        renderer.colors.white,
        bg,
        ascent,
    );
    text_y += layout.cell_h as i32 + 2;
    if let Some(sub) = &doc.subtitle {
        renderer.draw_text_line(
            buf,
            stride,
            layout,
            text_x,
            text_y,
            sub,
            renderer.colors.green,
            bg,
            ascent,
        );
        text_y += layout.cell_h as i32 + 2;
    }
    let acts = if doc.acts.is_empty() {
        String::new()
    } else {
        format!("[{}]", doc.acts.join(", "))
    };
    renderer.draw_text_line(
        buf,
        stride,
        layout,
        text_x,
        text_y,
        &format!(
            "Seite {}/{}  {}  {}",
            doc.page + 1,
            doc.page_count.max(1),
            doc.media_type,
            acts
        ),
        renderer.colors.green,
        bg,
        ascent,
    );
    text_y += layout.cell_h as i32 + 6;
    let max_w = layout.panel_w.saturating_sub(16).max(64);
    ensure_raster(doc, max_w);
    if let Some(r) = &doc.raster {
        blit_rgba(
            buf,
            stride,
            layout.window_w,
            layout.window_h,
            text_x,
            text_y,
            r,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn fill(
    buf: &mut [u32],
    stride: usize,
    win_w: u32,
    win_h: u32,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    color: u32,
) {
    for dy in 0..h {
        for dx in 0..w {
            let px = x + dx;
            let py = y + dy;
            if px < 0 || py < 0 || px >= win_w as i32 || py >= win_h as i32 {
                continue;
            }
            let idx = py as usize * stride + px as usize;
            if idx < buf.len() {
                buf[idx] = color;
            }
        }
    }
}
