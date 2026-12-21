//! Pure layout maths mirroring the CSS (`style.css`).

use std::ops::Range;

pub struct GridGeometry {
    pub cols: usize,
    pub card_w: f32,
    pub row_h: f32,
}

/// `padding: 24px clamp(16px, 2.8vw, 40px)` of `.app-shell`.
pub fn shell_padding_x(window_w: f32) -> f32 {
    (0.028 * window_w).clamp(16.0, 40.0)
}

/// Gap of the wallpaper grid and its `minmax(200px, 1fr)` column minimum.
pub const GRID_GAP: f32 = 16.0;
const GRID_MIN_COL: f32 = 200.0;

/// `grid-template-columns: repeat(auto-fill, minmax(200px, 1fr))` with a 16px gap, and the height
/// of one card row (borders, 16:9 thumbnail, name, size line and paddings of `.wallpaper-card`).
pub fn grid_geometry(content_w: f32) -> GridGeometry {
    let cols = (((content_w + GRID_GAP) / (GRID_MIN_COL + GRID_GAP)).floor() as i64).max(1) as usize;
    let card_w = (content_w - (cols as f32 - 1.0) * GRID_GAP) / cols as f32;
    let inner = card_w - 2.0;
    let row_h = 2.0 + inner * 9.0 / 16.0 + 10.0 + 13.6 * 1.5 + 2.0 + 12.0 * 1.5 + 10.0;
    GridGeometry { cols, card_w, row_h }
}

/// Rows (0-based, half-open) that intersect the viewport, widened by `overscan` on both sides and
/// clamped to `total_rows`. `grid_top_in_viewport` is the grid's top edge relative to the
/// viewport's top edge (negative once scrolled past it).
pub fn visible_rows(
    grid_top_in_viewport: f32,
    viewport_h: f32,
    row_h: f32,
    gap: f32,
    total_rows: usize,
    overscan: usize,
) -> Range<usize> {
    let stride = row_h + gap;
    // Visible band in grid coordinates.
    let from = -grid_top_in_viewport;
    let to = from + viewport_h;
    if total_rows == 0 || stride <= 0.0 || to <= 0.0 || from >= total_rows as f32 * stride - gap {
        return 0..0;
    }
    let first = (from / stride).floor().max(0.0) as usize;
    // Rows starting before `to` intersect the band.
    let end = ((to / stride).ceil().max(0.0) as usize).min(total_rows);
    if first >= end {
        return 0..0;
    }
    first.saturating_sub(overscan)..(end + overscan).min(total_rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() < 0.01
    }

    #[test]
    fn shell_padding() {
        assert!(near(shell_padding_x(1380.0), 38.64));
        assert!(near(shell_padding_x(1080.0), 30.24));
        assert!(near(shell_padding_x(2000.0), 40.0));
        assert!(near(shell_padding_x(400.0), 16.0));
    }

    #[test]
    fn grid_cols_auto_fill_minmax_200() {
        let g = grid_geometry(963.0);
        assert_eq!(g.cols, 4);
        assert!(near(g.card_w, (963.0 - 3.0 * 16.0) / 4.0));
        assert_eq!(grid_geometry(431.0).cols, 2);
        assert_eq!(grid_geometry(199.0).cols, 1);
        assert_eq!(grid_geometry(0.0).cols, 1);
    }

    #[test]
    fn row_height() {
        let g = grid_geometry(963.0);
        let inner = g.card_w - 2.0;
        let expect = 2.0 + inner * 9.0 / 16.0 + 10.0 + 13.6 * 1.5 + 2.0 + 12.0 * 1.5 + 10.0;
        assert!(near(g.row_h, expect), "{} vs {}", g.row_h, expect);
    }

    #[test]
    fn visible_rows_only_covers_viewport() {
        // Rows start at 216 * r (relative to the grid). The viewport shows grid y 1000..1800,
        // i.e. rows 4..=8 (row 8 starts at 1728 and is partly visible); overscan 1 adds 3 and 9.
        assert_eq!(visible_rows(-1000.0, 800.0, 200.0, 16.0, 100, 1), 3..10);
        assert_eq!(visible_rows(-1000.0, 800.0, 200.0, 16.0, 100, 0), 4..9);
        // Clamped to the row count.
        assert_eq!(visible_rows(-1000.0, 800.0, 200.0, 16.0, 6, 1), 3..6);
        // Grid top inside the viewport starts at row 0.
        assert_eq!(visible_rows(100.0, 800.0, 200.0, 16.0, 100, 0), 0..4);
        // Grid below the viewport: nothing; likewise scrolled fully past the end.
        assert!(visible_rows(900.0, 800.0, 200.0, 16.0, 100, 1).is_empty());
        assert!(visible_rows(-100000.0, 800.0, 200.0, 16.0, 10, 1).is_empty());
        assert!(visible_rows(0.0, 800.0, 200.0, 16.0, 0, 1).is_empty());
    }
}
