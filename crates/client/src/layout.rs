//! Pure layout calculation: menu bar, panel width, cell size, grid centering.

use crate::menu::MENU_BAR_LOGICAL_H;

/// Inputs for a single layout pass (physical pixels unless noted).
#[derive(Debug, Clone, Copy)]
pub struct LayoutInput {
    pub window_w: u32,
    pub window_h: u32,
    /// DPI scale factor (logical → physical).
    pub scale_factor: f64,
    /// Screen columns (e.g. 80).
    pub cols: u32,
    /// Rows including the OIA status line (e.g. 25 for 24×80).
    pub rows: u32,
    pub panel_visible: bool,
    pub panel_ratio: f64,
    /// Minimum panel width in logical pixels.
    pub panel_min_logical: f64,
    /// Margin around the grid in logical pixels.
    pub margin_logical: f64,
    /// Show the top menu bar (normally true).
    pub menu_visible: bool,
}

/// Computed layout with integer physical-pixel sizes and offsets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Layout {
    pub window_w: u32,
    pub window_h: u32,
    pub menu_h: u32,
    pub content_y: u32,
    pub content_h: u32,
    pub grid_area_x: u32,
    pub grid_area_y: u32,
    pub grid_area_w: u32,
    pub grid_area_h: u32,
    pub panel_x: u32,
    pub panel_y: u32,
    pub panel_w: u32,
    pub panel_h: u32,
    pub panel_visible: bool,
    pub font_size: u32,
    pub cell_w: u32,
    pub cell_h: u32,
    pub grid_x: u32,
    pub grid_y: u32,
    pub grid_w: u32,
    pub grid_h: u32,
    pub cols: u32,
    pub rows: u32,
}

/// Default monospace estimate when no real font metrics are available (tests).
#[cfg(test)]
pub fn estimate_cell_metrics(font_size_px: u32) -> (u32, u32) {
    let size = font_size_px.max(1);
    let cell_w = ((size as f64) * 0.6).round().max(1.0) as u32;
    let cell_h = ((size as f64) * 1.2).round().max(1.0) as u32;
    (cell_w, cell_h)
}

/// Compute the largest integer font size that fits, with integer cell sizes and centered grid.
pub fn compute_layout(input: LayoutInput, metrics: impl Fn(u32) -> (u32, u32)) -> Layout {
    let scale = if input.scale_factor.is_finite() && input.scale_factor > 0.0 {
        input.scale_factor
    } else {
        1.0
    };
    let cols = input.cols.max(1);
    let rows = input.rows.max(1);
    let window_w = input.window_w;
    let window_h = input.window_h;

    let menu_h = if input.menu_visible {
        (MENU_BAR_LOGICAL_H * scale).round().max(1.0) as u32
    } else {
        0
    };
    let menu_h = menu_h.min(window_h.saturating_sub(1));
    let content_y = menu_h;
    let content_h = window_h.saturating_sub(menu_h);

    let panel_min_phys = (input.panel_min_logical * scale).round().max(0.0) as u32;
    let margin = (input.margin_logical * scale).round().max(0.0) as u32;

    // Keep at least a minimal grid area when the panel is open.
    let (panel_w, grid_area_w, panel_x) = if input.panel_visible && window_w > 0 {
        let desired = ((input.panel_ratio.clamp(0.0, 1.0) * window_w as f64).round() as u32)
            .max(panel_min_phys)
            .min(window_w);
        let max_panel = window_w.saturating_sub(cols); // leave ≥1 px per column
        let ratio_w = desired.min(max_panel);
        let grid_w = window_w.saturating_sub(ratio_w);
        (ratio_w, grid_w, grid_w)
    } else {
        (0, window_w, window_w)
    };

    let grid_area_h = content_h;
    let grid_area_y = content_y;
    let available_w = grid_area_w.saturating_sub(margin.saturating_mul(2));
    let available_h = grid_area_h.saturating_sub(margin.saturating_mul(2));

    let mut best_font = 1u32;
    let mut best_cell = metrics(1);
    let mut found = false;

    let max_font = available_w.max(available_h).max(1) + 4;
    for font_size in 1..=max_font {
        let (cw, ch) = metrics(font_size);
        let cw = cw.max(1);
        let ch = ch.max(1);
        let need_w = cw.saturating_mul(cols);
        let need_h = ch.saturating_mul(rows);
        if need_w <= available_w && need_h <= available_h {
            best_font = font_size;
            best_cell = (cw, ch);
            found = true;
        } else if found && font_size > best_font + 8 {
            break;
        }
    }

    // If even the smallest font overflows (tiny window), clamp cells to fit.
    let (mut cell_w, mut cell_h) = (best_cell.0.max(1), best_cell.1.max(1));
    if !found {
        cell_w = available_w.max(1) / cols;
        cell_h = available_h.max(1) / rows;
        cell_w = cell_w.max(1);
        cell_h = cell_h.max(1);
        best_font = 1;
    }
    let grid_w = cell_w.saturating_mul(cols);
    let grid_h = cell_h.saturating_mul(rows);
    let grid_w = grid_w.min(grid_area_w);
    let grid_h = grid_h.min(grid_area_h);
    let cell_w = grid_w.checked_div(cols).unwrap_or(1).max(1);
    let cell_h = grid_h.checked_div(rows).unwrap_or(1).max(1);
    let grid_w = cell_w.saturating_mul(cols).min(grid_area_w);
    let grid_h = cell_h.saturating_mul(rows).min(grid_area_h);
    let grid_x = grid_area_w.saturating_sub(grid_w) / 2;
    let grid_y = grid_area_h.saturating_sub(grid_h) / 2;

    Layout {
        window_w,
        window_h,
        menu_h,
        content_y,
        content_h,
        grid_area_x: 0,
        grid_area_y,
        grid_area_w,
        grid_area_h,
        panel_x,
        panel_y: content_y,
        panel_w,
        panel_h: content_h,
        panel_visible: input.panel_visible,
        font_size: best_font,
        cell_w,
        cell_h,
        // Absolute positions within the window:
        grid_x: grid_area_x_abs(0) + grid_x,
        grid_y: grid_area_y + grid_y,
        grid_w,
        grid_h,
        cols,
        rows,
    }
}

fn grid_area_x_abs(x: u32) -> u32 {
    x
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn fits(layout: &Layout) {
        assert!(layout.grid_x + layout.grid_w <= layout.window_w);
        assert!(layout.grid_y + layout.grid_h <= layout.window_h);
        assert_eq!(layout.content_y, layout.menu_h);
        assert_eq!(layout.menu_h + layout.content_h, layout.window_h);
        if layout.panel_visible {
            assert_eq!(layout.grid_area_w + layout.panel_w, layout.window_w);
        } else {
            assert_eq!(layout.grid_area_w, layout.window_w);
            assert_eq!(layout.panel_w, 0);
        }
        assert_eq!(layout.grid_w, layout.cell_w * layout.cols);
        assert_eq!(layout.grid_h, layout.cell_h * layout.rows);
    }

    fn base_input(menu: bool, panel: bool) -> LayoutInput {
        LayoutInput {
            window_w: 1600,
            window_h: 900,
            scale_factor: 1.0,
            cols: 80,
            rows: 25,
            panel_visible: panel,
            panel_ratio: 0.32,
            panel_min_logical: 280.0,
            margin_logical: 8.0,
            menu_visible: menu,
        }
    }

    #[test]
    fn basic_fit_24x80() {
        let layout = compute_layout(base_input(true, false), estimate_cell_metrics);
        fits(&layout);
        assert_eq!(layout.menu_h, MENU_BAR_LOGICAL_H as u32);
        assert!(layout.font_size >= 1);
    }

    #[test]
    fn menu_reserves_vertical_space() {
        let with = compute_layout(base_input(true, false), estimate_cell_metrics);
        let without = compute_layout(base_input(false, false), estimate_cell_metrics);
        fits(&with);
        fits(&without);
        assert!(with.menu_h > 0);
        assert_eq!(without.menu_h, 0);
        assert!(without.content_h > with.content_h);
    }

    #[test]
    fn panel_reserves_space() {
        let open = compute_layout(base_input(true, true), estimate_cell_metrics);
        let closed = compute_layout(base_input(true, false), estimate_cell_metrics);
        fits(&open);
        fits(&closed);
        assert!(open.panel_w >= 280);
        assert!(closed.font_size >= open.font_size);
    }

    proptest! {
        #[test]
        fn never_overflows(
            w in 200u32..4000,
            h in 150u32..3000,
            scale in 1.0f64..3.0,
            panel in any::<bool>(),
            menu in any::<bool>(),
            cols in 40u32..132,
            rows in 10u32..28,
        ) {
            let layout = compute_layout(
                LayoutInput {
                    window_w: w,
                    window_h: h,
                    scale_factor: scale,
                    cols,
                    rows,
                    panel_visible: panel,
                    panel_ratio: 0.32,
                    panel_min_logical: 280.0,
                    margin_logical: 8.0,
                    menu_visible: menu,
                },
                estimate_cell_metrics,
            );
            fits(&layout);
            prop_assert_eq!(layout.grid_w, layout.cell_w.saturating_mul(cols));
            prop_assert_eq!(layout.grid_h, layout.cell_h.saturating_mul(rows));
        }

        #[test]
        fn larger_area_never_smaller_font(
            w in 400u32..2000,
            h in 300u32..1500,
            dw in 0u32..800,
            dh in 0u32..600,
            panel in any::<bool>(),
        ) {
            let small = compute_layout(
                LayoutInput {
                    window_w: w,
                    window_h: h,
                    scale_factor: 1.0,
                    cols: 80,
                    rows: 25,
                    panel_visible: panel,
                    panel_ratio: 0.32,
                    panel_min_logical: 280.0,
                    margin_logical: 8.0,
                    menu_visible: true,
                },
                estimate_cell_metrics,
            );
            let big = compute_layout(
                LayoutInput {
                    window_w: w + dw,
                    window_h: h + dh,
                    scale_factor: 1.0,
                    cols: 80,
                    rows: 25,
                    panel_visible: panel,
                    panel_ratio: 0.32,
                    panel_min_logical: 280.0,
                    margin_logical: 8.0,
                    menu_visible: true,
                },
                estimate_cell_metrics,
            );
            prop_assert!(big.font_size >= small.font_size);
        }
    }
}
