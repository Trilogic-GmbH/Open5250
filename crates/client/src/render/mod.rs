//! CPU framebuffer rendering with fontdue glyph cache.

use std::collections::HashMap;

use fontdue::{Font, FontSettings};

use crate::afterglow::AfterglowClient;
use crate::clipboard_ops::Selection;
use crate::config::{parse_hex_color, ColorConfig, DisplayConfig};
use crate::layout::Layout;
use crate::menu::{MenuBar, MenuHits, MenuItemKind, ToggleState};
use crate::panel::{self, PanelState};
use crate::screen::{
    attr_color_key, is_nondisplay, is_reverse, is_underscore, KeyboardState, Screen,
};

// Re-export Layout fields used by connect dialog helper above.

pub const FONT_REGULAR: &[u8] = include_bytes!("../../assets/fonts/IBMPlexMono-Regular.otf");
pub const FONT_BOLD: &[u8] = include_bytes!("../../assets/fonts/IBMPlexMono-Bold.otf");

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct GlyphKey {
    ch: char,
    size: u32,
    bold: bool,
}

struct Glyph {
    width: usize,
    height: usize,
    xmin: i32,
    ymin: i32,
    coverage: Vec<u8>,
}

pub struct Renderer {
    regular: Font,
    bold: Font,
    cache: HashMap<GlyphKey, Glyph>,
    pub colors: Palette,
}

#[derive(Debug, Clone)]
pub struct Palette {
    pub background: u32,
    pub green: u32,
    pub white: u32,
    pub red: u32,
    pub blue: u32,
    pub turquoise: u32,
    pub yellow: u32,
    pub pink: u32,
    pub active_field_bg: u32,
    pub panel_bg: u32,
}

impl Palette {
    pub fn from_config(c: &ColorConfig) -> Self {
        Self {
            background: parse_hex_color(&c.background),
            green: parse_hex_color(&c.green),
            white: parse_hex_color(&c.white),
            red: parse_hex_color(&c.red),
            blue: parse_hex_color(&c.blue),
            turquoise: parse_hex_color(&c.turquoise),
            yellow: parse_hex_color(&c.yellow),
            pink: parse_hex_color(&c.pink),
            active_field_bg: parse_hex_color(&c.active_field_bg),
            panel_bg: parse_hex_color(&c.panel_bg),
        }
    }

    pub fn fg_for_attr(&self, attr: u8) -> u32 {
        match attr_color_key(attr) {
            "white" => self.white,
            "red" => self.red,
            "blue" => self.blue,
            "turquoise" => self.turquoise,
            "yellow" => self.yellow,
            "pink" => self.pink,
            _ => self.green,
        }
    }
}

impl Renderer {
    pub fn new(colors: &ColorConfig) -> anyhow::Result<Self> {
        let regular = Font::from_bytes(FONT_REGULAR, FontSettings::default())
            .map_err(|e| anyhow::anyhow!("font regular: {e}"))?;
        let bold = Font::from_bytes(FONT_BOLD, FontSettings::default())
            .map_err(|e| anyhow::anyhow!("font bold: {e}"))?;
        Ok(Self {
            regular,
            bold,
            cache: HashMap::new(),
            colors: Palette::from_config(colors),
        })
    }

    pub fn clear_glyph_cache(&mut self) {
        self.cache.clear();
    }

    pub fn ascent(&self, font_size: u32) -> i32 {
        let px = font_size.max(1) as f32;
        self.regular
            .horizontal_line_metrics(px)
            .map(|l| l.ascent.round() as i32)
            .unwrap_or(((font_size as i32) * 4) / 5)
    }

    /// Cell metrics for a physical font size in pixels.
    pub fn cell_metrics(&self, font_size: u32) -> (u32, u32) {
        let px = font_size.max(1) as f32;
        let font = &self.regular;
        let metrics = font.metrics('M', px);
        let line = font.horizontal_line_metrics(px);
        let cell_w = metrics.advance_width.round().max(1.0) as u32;
        let cell_h = if let Some(lm) = line {
            (lm.ascent - lm.descent + lm.line_gap).round().max(1.0) as u32
        } else {
            (px * 1.25).round().max(1.0) as u32
        };
        (cell_w, cell_h)
    }

    fn glyph(&mut self, ch: char, size: u32, bold: bool) -> &Glyph {
        let key = GlyphKey { ch, size, bold };
        if !self.cache.contains_key(&key) {
            let font = if bold { &self.bold } else { &self.regular };
            let (metrics, bitmap) = font.rasterize(ch, size.max(1) as f32);
            self.cache.insert(
                key,
                Glyph {
                    width: metrics.width,
                    height: metrics.height,
                    xmin: metrics.xmin,
                    ymin: metrics.ymin,
                    coverage: bitmap,
                },
            );
        }
        self.cache.get(&key).unwrap()
    }

    #[allow(clippy::too_many_arguments)]
    pub fn render(
        &mut self,
        buf: &mut [u32],
        stride: usize,
        layout: &Layout,
        screen: &Screen,
        display: &DisplayConfig,
        conn_status: &str,
        terminal_type: &str,
        panel: &PanelState,
        ag: &mut AfterglowClient,
        hover_cell: Option<(u8, u8)>,
        last_aid: Option<u8>,
        recent_frames: &[String],
        selection: &Selection,
    ) {
        let bg = self.colors.background;
        for px in buf.iter_mut() {
            *px = bg;
        }

        let active = screen.active_field();
        let font_size = layout.font_size;
        let cell_w = layout.cell_w as i32;
        let cell_h = layout.cell_h as i32;
        let underline_h = ((layout.cell_h as f64) / 16.0).round().max(1.0) as i32;
        let sel_rect = selection.rect();

        // Baseline from font metrics.
        let line = self
            .regular
            .horizontal_line_metrics(font_size.max(1) as f32);
        let ascent = line
            .map(|l| l.ascent.round() as i32)
            .unwrap_or(cell_h * 4 / 5);

        for row in 0..screen.rows {
            for col in 0..screen.cols {
                let cell = &screen.cells[(row * screen.cols + col) as usize];
                let x0 = layout.grid_x as i32 + col as i32 * cell_w;
                let y0 = layout.grid_y as i32 + row as i32 * cell_h;
                let r1 = (row + 1) as u8;
                let c1 = (col + 1) as u8;

                let in_active = active
                    .and_then(|fi| screen.fields.get(fi))
                    .is_some_and(|f| display.highlight_active_field && f.contains_pos(r1, c1));
                let in_sel = sel_rect
                    .is_some_and(|(r0, c0, r2, c2)| r1 >= r0 && r1 <= r2 && c1 >= c0 && c1 <= c2);

                let mut fg = self.colors.fg_for_attr(cell.attr);
                let mut cell_bg = if in_sel {
                    0x00_1A_3A_5C
                } else if in_active {
                    self.colors.active_field_bg
                } else {
                    bg
                };
                if is_reverse(cell.attr) {
                    std::mem::swap(&mut fg, &mut cell_bg);
                }

                fill_rect(
                    buf,
                    stride,
                    layout.window_w,
                    layout.window_h,
                    x0,
                    y0,
                    cell_w,
                    cell_h,
                    cell_bg,
                );

                let show_char = !is_nondisplay(cell.attr);
                let is_cursor =
                    screen.cursor_row == (row + 1) as u8 && screen.cursor_col == (col + 1) as u8;

                // Skip blanks and non-printables (EBCDIC null → U+0000 used to tofu).
                let draw_ch = cell.ch;
                if show_char && !draw_ch.is_whitespace() && !draw_ch.is_control() {
                    let draw_fg = if is_cursor && !screen.insert_mode {
                        cell_bg
                    } else {
                        fg
                    };
                    self.blit_glyph(
                        buf,
                        stride,
                        layout.window_w,
                        layout.window_h,
                        x0,
                        y0,
                        cell_w,
                        cell_h,
                        ascent,
                        draw_ch,
                        font_size,
                        false,
                        draw_fg,
                        cell_bg,
                    );
                }

                let field_idx = cell.field;
                // Attribute marker cells store 0x20..=0x3F in `raw` and must not
                // paint the underscore — that belongs to following content only.
                let is_attr_marker = (0x20..=0x3F).contains(&cell.raw);
                let ref_hit = ag
                    .ref_map
                    .as_ref()
                    .and_then(|m| m.hit(r1 as u16, c1 as u16));
                // Underline whole ref region when hovered or cursor sits on a ref.
                let underline_ref = ref_hit.is_some()
                    && (hover_cell.is_some_and(|(hr, hc)| {
                        ag.ref_map
                            .as_ref()
                            .and_then(|m| m.hit(hr as u16, hc as u16))
                            .is_some_and(|h| matches_same_ref(&h, ref_hit.as_ref().unwrap()))
                    }) || ag
                        .ref_map
                        .as_ref()
                        .and_then(|m| m.hit(screen.cursor_row as u16, screen.cursor_col as u16))
                        .is_some_and(|h| matches_same_ref(&h, ref_hit.as_ref().unwrap())));
                let underline = !is_attr_marker
                    && (is_underscore(cell.attr)
                        || underline_ref
                        || (display.underline_input_fields
                            && field_idx.is_some_and(|i| {
                                screen.fields.get(i).is_some_and(|f| !f.protected)
                            })));
                if underline {
                    fill_rect(
                        buf,
                        stride,
                        layout.window_w,
                        layout.window_h,
                        x0,
                        y0 + cell_h - underline_h,
                        cell_w,
                        underline_h,
                        if underline_ref { self.colors.white } else { fg },
                    );
                }

                if is_cursor {
                    if screen.insert_mode {
                        fill_rect(
                            buf,
                            stride,
                            layout.window_w,
                            layout.window_h,
                            x0,
                            y0 + cell_h - underline_h.max(2),
                            cell_w,
                            underline_h.max(2),
                            self.colors.white,
                        );
                    } else {
                        // Block cursor outline / fill already inverted glyph.
                        fill_rect(
                            buf,
                            stride,
                            layout.window_w,
                            layout.window_h,
                            x0,
                            y0,
                            cell_w,
                            cell_h,
                            self.colors.green,
                        );
                        if show_char {
                            self.blit_glyph(
                                buf,
                                stride,
                                layout.window_w,
                                layout.window_h,
                                x0,
                                y0,
                                cell_w,
                                cell_h,
                                ascent,
                                cell.ch,
                                font_size,
                                false,
                                bg,
                                self.colors.green,
                            );
                        }
                    }
                }
            }
        }

        // OIA row (last layout row).
        let oia_row = layout.rows.saturating_sub(1);
        let oia_y = layout.grid_y as i32 + oia_row as i32 * cell_h;
        // Separator line above OIA.
        if oia_row > 0 {
            fill_rect(
                buf,
                stride,
                layout.window_w,
                layout.window_h,
                layout.grid_x as i32,
                oia_y - 1,
                layout.grid_w as i32,
                1,
                self.colors.white,
            );
        }
        let f2_hint = {
            let hover_hint = hover_cell.and_then(|(r, c)| ag.f2_hint_at(r as u16, c as u16));
            hover_hint.or_else(|| ag.f2_hint_at(screen.cursor_row as u16, screen.cursor_col as u16))
        };
        let oia = build_oia(
            screen,
            conn_status,
            terminal_type,
            layout.cols as usize,
            ag.active(),
            f2_hint.as_deref(),
        );
        self.draw_text_line(
            buf,
            stride,
            layout,
            layout.grid_x as i32,
            oia_y,
            &oia,
            self.colors.white,
            bg,
            ascent,
        );

        if layout.panel_visible {
            panel::draw_panel(
                self,
                buf,
                stride,
                layout,
                panel,
                ag,
                screen,
                last_aid,
                recent_frames,
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn blit_glyph(
        &mut self,
        buf: &mut [u32],
        stride: usize,
        win_w: u32,
        win_h: u32,
        x0: i32,
        y0: i32,
        cell_w: i32,
        cell_h: i32,
        ascent: i32,
        ch: char,
        font_size: u32,
        bold: bool,
        fg: u32,
        bg: u32,
    ) {
        let g = self.glyph(ch, font_size, bold);
        let gx = x0 + g.xmin;
        // fontdue ymin is distance from baseline to bottom of glyph bbox.
        let baseline = y0 + ascent;
        let gy = baseline - g.height as i32 - g.ymin;
        let _ = (cell_w, cell_h);
        for row in 0..g.height {
            for col in 0..g.width {
                let cover = g.coverage[row * g.width + col];
                if cover == 0 {
                    continue;
                }
                let px = gx + col as i32;
                let py = gy + row as i32;
                if px < 0 || py < 0 || px >= win_w as i32 || py >= win_h as i32 {
                    continue;
                }
                let idx = py as usize * stride + px as usize;
                if idx < buf.len() {
                    buf[idx] = blend_gamma(bg, fg, cover);
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw_text_line(
        &mut self,
        buf: &mut [u32],
        stride: usize,
        layout: &Layout,
        x0: i32,
        y0: i32,
        text: &str,
        fg: u32,
        bg: u32,
        ascent: i32,
    ) {
        let cell_w = layout.cell_w as i32;
        let cell_h = layout.cell_h as i32;
        for (i, ch) in text.chars().enumerate() {
            let x = x0 + i as i32 * cell_w;
            if ch != ' ' {
                self.blit_glyph(
                    buf,
                    stride,
                    layout.window_w,
                    layout.window_h,
                    x,
                    y0,
                    cell_w,
                    cell_h,
                    ascent,
                    ch,
                    layout.font_size,
                    false,
                    fg,
                    bg,
                );
            }
        }
    }

    /// Draw the top menu bar and optional open dropdown.
    /// Returns title x-ranges and dropdown item y-ranges for hit-testing.
    pub fn render_menu_bar(
        &mut self,
        buf: &mut [u32],
        stride: usize,
        layout: &Layout,
        scale: f64,
        menu: &MenuBar,
        toggles: &ToggleState,
    ) -> MenuHits {
        let menu_h = layout.menu_h as i32;
        let win_w = layout.window_w;
        let win_h = layout.window_h;
        if menu_h <= 0 {
            return MenuHits::default();
        }

        // Classic flat menubar: dark chrome, green selection (matches 5250 palette).
        let bar_bg = 0x00_1A_1A_1A;
        let bar_fg = self.colors.white;
        let hover_bg = 0x00_2E_2E_2E;
        let drop_bg = 0x00_24_24_24;
        let drop_border = 0x00_55_55_55;
        let focus_bg = self.colors.green;
        let focus_fg = self.colors.background;
        let shortcut_fg = 0x00_9A_9A_9A;
        let shortcut_focus_fg = 0x00_1A_3A_1A;

        fill_rect(
            buf,
            stride,
            win_w,
            win_h,
            0,
            0,
            win_w as i32,
            menu_h,
            bar_bg,
        );
        fill_rect(
            buf,
            stride,
            win_w,
            win_h,
            0,
            menu_h - 1,
            win_w as i32,
            1,
            drop_border,
        );

        let font_size = ((13.0 * scale).round() as u32).clamp(12, 20);
        let (cw, ch) = self.cell_metrics(font_size);
        let cell_w = cw as i32;
        let cell_h = ch as i32;
        let ascent = self.ascent(font_size);
        let pad = ((10.0 * scale).round() as i32).max(6);
        let text_y = ((menu_h - cell_h) / 2).max(0);

        let menu_layout = Layout {
            window_w: win_w,
            window_h: win_h,
            menu_h: layout.menu_h,
            content_y: layout.content_y,
            content_h: layout.content_h,
            grid_area_x: 0,
            grid_area_y: 0,
            grid_area_w: win_w,
            grid_area_h: win_h,
            panel_x: win_w,
            panel_y: 0,
            panel_w: 0,
            panel_h: win_h,
            panel_visible: false,
            font_size,
            cell_w: cw,
            cell_h: ch,
            grid_x: 0,
            grid_y: 0,
            grid_w: win_w,
            grid_h: win_h,
            cols: 80,
            rows: 25,
        };

        let mut title_ranges = Vec::new();
        let mut x = pad / 2;
        for (i, m) in menu.menus.iter().enumerate() {
            let label = m.title;
            let inner_w = label.chars().count() as i32 * cell_w;
            let w = inner_w + pad;
            let open = menu.open == Some(i);
            let hovered = menu.hover_menu == Some(i);
            let title_bg = if open || hovered { hover_bg } else { bar_bg };
            if open || hovered {
                fill_rect(buf, stride, win_w, win_h, x, 0, w, menu_h - 1, title_bg);
            }
            let tx = x + pad / 2;
            self.draw_text_line(
                buf,
                stride,
                &menu_layout,
                tx,
                text_y,
                label,
                bar_fg,
                title_bg,
                ascent,
            );
            // Underline mnemonic letter when present in the title.
            if let Some(pos) = label
                .char_indices()
                .find(|(_, c)| c.to_ascii_lowercase() == m.mnemonic)
                .map(|(byte_i, _)| label[..byte_i].chars().count())
            {
                let ux = tx + pos as i32 * cell_w;
                let uy = text_y + cell_h - 2;
                fill_rect(
                    buf,
                    stride,
                    win_w,
                    win_h,
                    ux,
                    uy,
                    cell_w,
                    1,
                    self.colors.turquoise,
                );
            }
            title_ranges.push((x, x + w));
            x += w;
        }

        let mut item_rects = Vec::new();
        if let Some(open_idx) = menu.open {
            let (tx0, _) = title_ranges[open_idx];
            let items = &menu.menus[open_idx].items;
            const CHECK_COLS: usize = 2; // "✓ " / "  "
            let max_label = items
                .iter()
                .map(|it| it.label.chars().count())
                .max()
                .unwrap_or(8);
            let max_sc = items
                .iter()
                .map(|it| it.shortcut.chars().count())
                .max()
                .unwrap_or(0);
            let gap_cols = if max_sc > 0 { 4 } else { 1 };
            let content_cols = CHECK_COLS + max_label + gap_cols + max_sc;
            let dropdown_w = (content_cols as i32 * cell_w + pad * 2)
                .max(180)
                .min(win_w as i32 - tx0 - 4);
            // Keep dropdown on-screen if the title is near the right edge.
            let drop_x = if tx0 + dropdown_w > win_w as i32 - 2 {
                (win_w as i32 - dropdown_w - 2).max(0)
            } else {
                tx0
            };
            let row_h = (cell_h + 4).max(cell_h);
            let drop_h = items.len() as i32 * row_h + 4;

            fill_rect(
                buf, stride, win_w, win_h, drop_x, menu_h, dropdown_w, drop_h, drop_bg,
            );
            // 1px border
            fill_rect(
                buf,
                stride,
                win_w,
                win_h,
                drop_x,
                menu_h,
                dropdown_w,
                1,
                drop_border,
            );
            fill_rect(
                buf,
                stride,
                win_w,
                win_h,
                drop_x,
                menu_h + drop_h - 1,
                dropdown_w,
                1,
                drop_border,
            );
            fill_rect(
                buf,
                stride,
                win_w,
                win_h,
                drop_x,
                menu_h,
                1,
                drop_h,
                drop_border,
            );
            fill_rect(
                buf,
                stride,
                win_w,
                win_h,
                drop_x + dropdown_w - 1,
                menu_h,
                1,
                drop_h,
                drop_border,
            );

            for (i, item) in items.iter().enumerate() {
                let iy0 = menu_h + 2 + i as i32 * row_h;
                let iy1 = iy0 + row_h;
                item_rects.push((iy0, iy1));
                match item.kind {
                    MenuItemKind::Separator => {
                        fill_rect(
                            buf,
                            stride,
                            win_w,
                            win_h,
                            drop_x + 8,
                            iy0 + row_h / 2,
                            dropdown_w - 16,
                            1,
                            drop_border,
                        );
                    }
                    _ => {
                        let focused = menu.item_focus == i;
                        let item_bg = if focused { focus_bg } else { drop_bg };
                        let item_fg = if focused { focus_fg } else { bar_fg };
                        let sc_fg = if focused {
                            shortcut_focus_fg
                        } else {
                            shortcut_fg
                        };
                        if focused {
                            fill_rect(
                                buf,
                                stride,
                                win_w,
                                win_h,
                                drop_x + 1,
                                iy0,
                                dropdown_w - 2,
                                row_h,
                                item_bg,
                            );
                        }
                        let mark = match item.kind {
                            MenuItemKind::Toggle { id, .. } if toggles.get(id) => "✓ ",
                            MenuItemKind::Toggle { .. } => "  ",
                            _ => "  ",
                        };
                        let text_y_item = iy0 + (row_h - cell_h) / 2;
                        let label_x = drop_x + pad;
                        self.draw_text_line(
                            buf,
                            stride,
                            &menu_layout,
                            label_x,
                            text_y_item,
                            &format!("{mark}{}", item.label),
                            item_fg,
                            item_bg,
                            ascent,
                        );
                        if !item.shortcut.is_empty() {
                            let sc_w = item.shortcut.chars().count() as i32 * cell_w;
                            let sc_x = drop_x + dropdown_w - pad - sc_w;
                            // Ensure shortcut stays to the right of the label.
                            let label_end = label_x
                                + (CHECK_COLS + item.label.chars().count()) as i32 * cell_w
                                + cell_w;
                            let sc_x = sc_x.max(label_end);
                            if sc_x + sc_w <= drop_x + dropdown_w - 2 {
                                self.draw_text_line(
                                    buf,
                                    stride,
                                    &menu_layout,
                                    sc_x,
                                    text_y_item,
                                    item.shortcut,
                                    sc_fg,
                                    item_bg,
                                    ascent,
                                );
                            }
                        }
                    }
                }
            }

            return MenuHits {
                title_ranges,
                item_rects,
                dropdown_x: Some(drop_x),
                dropdown_w: Some(dropdown_w),
            };
        }

        if let Some(msg) = &menu.status_message {
            let sy = menu_h;
            fill_rect(
                buf,
                stride,
                win_w,
                win_h,
                0,
                sy,
                win_w as i32,
                cell_h + 4,
                0x00_12_24_12,
            );
            self.draw_text_line(
                buf,
                stride,
                &menu_layout,
                pad,
                sy + 2,
                msg,
                self.colors.turquoise,
                0x00_12_24_12,
                ascent,
            );
        }

        MenuHits {
            title_ranges,
            item_rects,
            dropdown_x: None,
            dropdown_w: None,
        }
    }

    /// Connection dialog in the content area below the menu bar.
    #[allow(clippy::too_many_arguments)]
    pub fn render_connect_dialog(
        &mut self,
        buf: &mut [u32],
        stride: usize,
        win_w: u32,
        win_h: u32,
        content_y: u32,
        scale: f64,
        form: &crate::connect_ui::ConnectForm,
        conn_status: &str,
    ) -> Vec<crate::connect_ui::ConnectHit> {
        use crate::connect_ui::{ConnectField, ConnectHit, DialogRow};

        let bg = self.colors.background;
        // Only clear content area; menu is drawn separately.
        fill_rect(
            buf,
            stride,
            win_w,
            win_h,
            0,
            content_y as i32,
            win_w as i32,
            win_h.saturating_sub(content_y) as i32,
            bg,
        );

        let content_h_px = win_h.saturating_sub(content_y) as i32;
        let rows = form.rows();
        let label_w = 12;
        let field_w = 36;
        let margin = ((24.0 * scale).round() as i32).max(12);
        // Keep all controls and the validation/confirmation message in the viewport.
        let preferred = ((16.0 * scale).round() as u32).clamp(14, 28);
        let font_size = (8..=preferred)
            .rev()
            .find(|&size| {
                let (w, h) = self.cell_metrics(size);
                margin + (label_w + field_w) as i32 * w as i32 + 2 <= win_w as i32
                    && h as i32 * (rows.len() as i32 + 4) <= content_h_px
            })
            .unwrap_or(8);
        let (cell_w, cell_h) = self.cell_metrics(font_size);
        let cell_w = cell_w as i32;
        let cell_h = cell_h as i32;
        let ascent = self.ascent(font_size);
        let form_h = rows.len() as i32 * cell_h + 2 * cell_h;
        let mut y = content_y as i32 + ((content_h_px - form_h) / 2).max(cell_h);

        let dummy_layout = Layout {
            window_w: win_w,
            window_h: win_h,
            menu_h: content_y,
            content_y,
            content_h: win_h.saturating_sub(content_y),
            grid_area_x: 0,
            grid_area_y: content_y,
            grid_area_w: win_w,
            grid_area_h: win_h.saturating_sub(content_y),
            panel_x: win_w,
            panel_y: content_y,
            panel_w: 0,
            panel_h: win_h.saturating_sub(content_y),
            panel_visible: false,
            font_size,
            cell_w: cell_w as u32,
            cell_h: cell_h as u32,
            grid_x: 0,
            grid_y: content_y,
            grid_w: win_w,
            grid_h: win_h.saturating_sub(content_y),
            cols: 80,
            rows: 25,
        };

        self.draw_text_line(
            buf,
            stride,
            &dummy_layout,
            margin,
            content_y as i32,
            conn_status,
            if conn_status == "VERBINDUNGSFEHLER" {
                self.colors.red
            } else {
                self.colors.white
            },
            bg,
            ascent,
        );
        y = y.max(content_y as i32 + cell_h);
        let mut hits = Vec::new();
        for row in rows {
            let x0 = margin;
            match row {
                DialogRow::Title(t) => {
                    self.draw_text_line(
                        buf,
                        stride,
                        &dummy_layout,
                        x0,
                        y,
                        t,
                        self.colors.white,
                        bg,
                        ascent,
                    );
                }
                DialogRow::Spacer => {}
                DialogRow::Hint(t) => {
                    self.draw_text_line(
                        buf,
                        stride,
                        &dummy_layout,
                        x0,
                        y,
                        t,
                        self.colors.blue,
                        bg,
                        ascent,
                    );
                }
                DialogRow::Field {
                    id,
                    label,
                    value,
                    hint,
                }
                | DialogRow::Choice {
                    id,
                    label,
                    value,
                    hint,
                } => {
                    let active = form.focus == id;
                    let label_fg = if active {
                        self.colors.yellow
                    } else {
                        self.colors.green
                    };
                    let label_text = format!("{label:<label_w$}");
                    self.draw_text_line(
                        buf,
                        stride,
                        &dummy_layout,
                        x0,
                        y,
                        &label_text,
                        label_fg,
                        bg,
                        ascent,
                    );
                    let field_x = x0 + label_w as i32 * cell_w;
                    hits.push(ConnectHit {
                        field: id,
                        x: x0,
                        y,
                        width: (label_w + field_w) as i32 * cell_w + 2,
                        height: cell_h,
                        text_origin: matches!(
                            id,
                            ConnectField::ProfileName
                                | ConnectField::Host
                                | ConnectField::Port
                                | ConnectField::Device
                        )
                        .then_some((field_x, cell_w)),
                    });
                    let field_bg = if active {
                        self.colors.active_field_bg
                    } else {
                        0x00_12_12_12
                    };
                    fill_rect(
                        buf,
                        stride,
                        win_w,
                        win_h,
                        field_x - 2,
                        y,
                        field_w as i32 * cell_w + 4,
                        cell_h,
                        field_bg,
                    );
                    let mut shown: String = value.chars().take(field_w).collect();
                    if active
                        && matches!(
                            id,
                            ConnectField::ProfileName
                                | ConnectField::Host
                                | ConnectField::Port
                                | ConnectField::Device
                        )
                    {
                        // caret
                        let caret = form.caret.min(shown.chars().count());
                        let mut with_caret = String::new();
                        for (i, ch) in shown.chars().enumerate() {
                            if i == caret {
                                with_caret.push('▌');
                            }
                            with_caret.push(ch);
                        }
                        if caret >= shown.chars().count() {
                            with_caret.push('▌');
                        }
                        shown = with_caret.chars().take(field_w).collect();
                    }
                    self.draw_text_line(
                        buf,
                        stride,
                        &dummy_layout,
                        field_x,
                        y,
                        &shown,
                        self.colors.white,
                        field_bg,
                        ascent,
                    );
                    if !hint.is_empty() && active {
                        let hx = field_x + (field_w as i32 + 2) * cell_w;
                        self.draw_text_line(
                            buf,
                            stride,
                            &dummy_layout,
                            hx,
                            y,
                            hint,
                            self.colors.turquoise,
                            bg,
                            ascent,
                        );
                    }
                }
                DialogRow::Button { id, label } => {
                    let active = form.focus == id;
                    let text = format!("[ {label} ]");
                    let width = text.chars().count() as i32 * cell_w;
                    hits.push(ConnectHit {
                        field: id,
                        x: x0,
                        y,
                        width,
                        height: cell_h,
                        text_origin: None,
                    });
                    let fg = if active {
                        self.colors.background
                    } else {
                        self.colors.green
                    };
                    let btn_bg = if active { self.colors.green } else { bg };
                    if active {
                        fill_rect(buf, stride, win_w, win_h, x0, y, width, cell_h, btn_bg);
                    }
                    self.draw_text_line(
                        buf,
                        stride,
                        &dummy_layout,
                        x0,
                        y,
                        &text,
                        fg,
                        btn_bg,
                        ascent,
                    );
                }
            }
            y += cell_h;
        }

        if !form.error.is_empty() {
            self.draw_text_line(
                buf,
                stride,
                &dummy_layout,
                margin,
                y + cell_h,
                &form.error,
                self.colors.red,
                bg,
                ascent,
            );
        }
        hits
    }
}

/// Map a physical pixel to a 1-based screen cell, if inside the grid.
pub fn pixel_to_cell(layout: &Layout, screen_rows: u32, x: f64, y: f64) -> Option<(u8, u8)> {
    let gx = layout.grid_x as f64;
    let gy = layout.grid_y as f64;
    let cw = layout.cell_w as f64;
    let ch = layout.cell_h as f64;
    if cw < 1.0 || ch < 1.0 {
        return None;
    }
    if x < gx || y < gy {
        return None;
    }
    let col = ((x - gx) / cw).floor() as i32;
    let row = ((y - gy) / ch).floor() as i32;
    if col < 0 || row < 0 || col as u32 >= layout.cols || row as u32 >= screen_rows {
        return None;
    }
    Some(((row + 1) as u8, (col + 1) as u8))
}

fn matches_same_ref(a: &afterglow::refs::Hit, b: &afterglow::refs::Hit) -> bool {
    use afterglow::refs::Hit;
    match (a, b) {
        (Hit::Region(r1), Hit::Region(r2)) => r1.ref_id == r2.ref_id,
        (Hit::Field(f1), Hit::Field(f2)) => f1.row == f2.row && f1.col == f2.col,
        _ => false,
    }
}

fn build_oia(
    screen: &Screen,
    conn: &str,
    term: &str,
    cols: usize,
    ag: bool,
    f2_hint: Option<&str>,
) -> String {
    let left_owned = if ag {
        format!("{conn} AG")
    } else {
        conn.to_string()
    };
    let mid = match screen.keyboard {
        KeyboardState::Locked => "X SYSTEM".to_string(),
        KeyboardState::Error => {
            if screen.error_text.is_empty() {
                "X FEHLER".to_string()
            } else {
                format!("X FEHLER {}", screen.error_text)
            }
        }
        KeyboardState::Unlocked => {
            if !screen.warning_text.is_empty() {
                screen.warning_text.clone()
            } else if let Some(hint) = f2_hint {
                hint.to_string()
            } else {
                String::new()
            }
        }
    };
    let insert = if screen.insert_mode { "EINF" } else { "    " };
    let right = format!(
        "{insert} {:02}/{:03} {term}",
        screen.cursor_row, screen.cursor_col
    );

    let mut line = vec![' '; cols];
    let right_start = cols.saturating_sub(right.chars().count());
    // Reserve room for the connection label before the host, warnings, and right-hand fields.
    let left_capacity = right_start.min((cols / 2).max(32));
    let critical = left_owned.chars().take(left_capacity).count();
    let left_end = critical.saturating_add(1).min(right_start);
    let mid_start = ((cols.saturating_sub(mid.chars().count())) / 2).clamp(left_end, right_start);
    put_str(&mut line[..left_capacity], &left_owned);
    put_str(&mut line[mid_start..right_start], &mid);
    put_str(&mut line[right_start..], &right);
    line.into_iter().collect()
}

fn put_str(line: &mut [char], s: &str) {
    for (cell, ch) in line.iter_mut().zip(s.chars()) {
        *cell = ch;
    }
}

#[cfg(test)]
mod profile_layout_tests {
    use super::*;
    use crate::config::{ColorConfig, ConnectionConfig};
    use crate::connect_ui::{ConnectField, ConnectForm};

    #[test]
    fn minimum_viewport_keeps_profile_controls_reachable() {
        let mut renderer = Renderer::new(&ColorConfig::default()).unwrap();
        let form = ConnectForm::from_config(&ConnectionConfig::default());
        for (w, h, bar, scale) in [(480, 400, 26, 1.0), (960, 800, 52, 2.0)] {
            let mut pixels = vec![0; (w * h) as usize];
            let hits = renderer.render_connect_dialog(
                &mut pixels,
                w as usize,
                w,
                h,
                bar,
                scale,
                &form,
                "GETRENNT",
            );
            for field in [
                ConnectField::Profile,
                ConnectField::SaveProfile,
                ConnectField::DeleteProfile,
            ] {
                let hit = hits.iter().find(|hit| hit.field == field).unwrap();
                assert!(hit.x >= 0 && hit.y >= bar as i32);
                assert!(hit.x + hit.width <= w as i32 && hit.y + hit.height <= h as i32);
            }
        }
    }

    #[test]
    fn a_long_host_and_keyboard_error_cannot_cover_transport_label() {
        let mut screen = Screen::new(80, 24, proto5250::CodePage::Cp273);
        screen.keyboard = KeyboardState::Error;
        screen.error_text = "Fehler aus dem Host ".repeat(20);
        for label in ["VERBUNDEN · TLS VERIFIZIERT", "VERBUNDEN · UNVERSCHLÜSSELT"] {
            let conn = format!("{label} · {}:992", "some-long-hostname.".repeat(12));
            let oia = build_oia(&screen, &conn, "IBM-3179-2", 80, false, None);
            assert!(oia.starts_with(label), "{oia}");
            assert!(oia.contains("X FEHLER"));
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn fill_rect(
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

/// Gamma-aware grayscale blend of coverage onto background.
fn blend_gamma(bg: u32, fg: u32, cover: u8) -> u32 {
    if cover == 0 {
        return bg;
    }
    if cover == 255 {
        return fg;
    }
    let t = (cover as f32) / 255.0;
    // Approximate sRGB gamma blend in linear space.
    let blend_ch = |b: u8, f: u8| -> u8 {
        let bl = srgb_to_linear(b);
        let fl = srgb_to_linear(f);
        linear_to_srgb(bl + (fl - bl) * t)
    };
    let br = ((bg >> 16) & 0xFF) as u8;
    let bg_ = ((bg >> 8) & 0xFF) as u8;
    let bb = (bg & 0xFF) as u8;
    let fr = ((fg >> 16) & 0xFF) as u8;
    let fg_ = ((fg >> 8) & 0xFF) as u8;
    let fb = (fg & 0xFF) as u8;
    let r = blend_ch(br, fr) as u32;
    let g = blend_ch(bg_, fg_) as u32;
    let b = blend_ch(bb, fb) as u32;
    (r << 16) | (g << 8) | b
}

fn srgb_to_linear(c: u8) -> f32 {
    let x = c as f32 / 255.0;
    if x <= 0.04045 {
        x / 12.92
    } else {
        ((x + 0.055) / 1.055).powf(2.4)
    }
}

fn linear_to_srgb(c: f32) -> u8 {
    let x = c.clamp(0.0, 1.0);
    let s = if x <= 0.0031308 {
        x * 12.92
    } else {
        1.055 * x.powf(1.0 / 2.4) - 0.055
    };
    (s * 255.0).round() as u8
}
