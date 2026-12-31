//! View modes and the pure geometry of the grid and columns (Miller) views.
//! Positions are in DIPs. The details view keeps its own layout in
//! `layout.rs`; these functions only compute cell and column rectangles.

use crate::scene::Rect;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ViewMode {
    #[default]
    Details,
    /// Small-icon list: one compact column with name and size.
    List,
    /// Medium icons with the name and size beside them (D-109).
    Tiles,
    Grid,
    Columns,
}

impl ViewMode {
    pub fn as_str(self) -> &'static str {
        match self {
            ViewMode::Details => "details",
            ViewMode::List => "list",
            ViewMode::Tiles => "tiles",
            ViewMode::Grid => "grid",
            ViewMode::Columns => "columns",
        }
    }

    pub fn parse(s: &str) -> Option<ViewMode> {
        match s.trim().to_ascii_lowercase().as_str() {
            "details" => Some(ViewMode::Details),
            "list" => Some(ViewMode::List),
            "tiles" => Some(ViewMode::Tiles),
            "grid" => Some(ViewMode::Grid),
            "columns" => Some(ViewMode::Columns),
            _ => None,
        }
    }

    /// True for the cell-based icon views (Tiles and Grid).
    pub fn is_icons(self) -> bool {
        matches!(self, ViewMode::Tiles | ViewMode::Grid)
    }

    /// F6 cycles Details -> List -> Tiles -> Grid -> Columns -> Details.
    pub fn next(self) -> ViewMode {
        match self {
            ViewMode::Details => ViewMode::List,
            ViewMode::List => ViewMode::Tiles,
            ViewMode::Tiles => ViewMode::Grid,
            ViewMode::Grid => ViewMode::Columns,
            ViewMode::Columns => ViewMode::Details,
        }
    }
}

pub const GRID_CELL_W: f32 = 112.0;
pub const GRID_CELL_H: f32 = 112.0;
pub const GRID_ICON_SIZE: f32 = 48.0;
pub const TILE_W: f32 = 200.0;
pub const TILE_H: f32 = 72.0;
pub const TILE_ICON_SIZE: f32 = 48.0;
pub const MILLER_MIN_COL_W: f32 = 190.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GridLayout {
    pub cols: usize,
    pub rows: usize,
    pub visible_cells: usize,
}

/// Grid of large-icon cells inside the list body. At least one column and
/// one row so the geometry is always usable.
pub fn grid_layout(body: Rect) -> GridLayout {
    let w = (body.r - body.l).max(0.0);
    let h = (body.b - body.t).max(0.0);
    let cols = ((w / GRID_CELL_W).floor() as usize).max(1);
    let rows = ((h / GRID_CELL_H).floor() as usize).max(1);
    GridLayout { cols, rows, visible_cells: cols * rows }
}

/// Cell rectangle for a slot on the current page (0-based, row-major).
pub fn grid_cell_rect(body: Rect, cols: usize, slot: usize) -> Rect {
    let cols = cols.max(1);
    let col = slot % cols;
    let row = slot / cols;
    let l = body.l + col as f32 * GRID_CELL_W;
    let t = body.t + row as f32 * GRID_CELL_H;
    Rect::new(l, t, (l + GRID_CELL_W).min(body.r.max(l)), (t + GRID_CELL_H).min(body.b.max(t)))
}

/// Slot under the pointer inside the body, or None outside it. A slot can be
/// past the last item; the caller checks the item count.
pub fn grid_cell_at(body: Rect, cols: usize, x: f32, y: f32) -> Option<usize> {
    if x < body.l || x >= body.r || y < body.t || y >= body.b {
        return None;
    }
    let cols = cols.max(1);
    let col = ((x - body.l) / GRID_CELL_W).floor() as usize;
    let row = ((y - body.t) / GRID_CELL_H).floor() as usize;
    Some(row * cols + col.min(cols - 1))
}

/// Layout of an icon view: Grid uses 112 DIP cells, Tiles uses wider 200 x
/// 72 DIP cells with the name beside the icon. Other views return a one-row
/// placeholder layout (the caller only uses this for icon views).
pub fn cell_layout(view: ViewMode, body: Rect) -> GridLayout {
    if view == ViewMode::Tiles {
        let w = (body.r - body.l).max(0.0);
        let h = (body.b - body.t).max(0.0);
        let cols = ((w / TILE_W).floor() as usize).max(1);
        let rows = ((h / TILE_H).floor() as usize).max(1);
        GridLayout { cols, rows, visible_cells: cols * rows }
    } else {
        grid_layout(body)
    }
}

/// Cell rectangle of an icon view (Grid or Tiles).
pub fn cell_rect(view: ViewMode, body: Rect, cols: usize, slot: usize) -> Rect {
    let (cw, ch) = if view == ViewMode::Tiles { (TILE_W, TILE_H) } else { (GRID_CELL_W, GRID_CELL_H) };
    let cols = cols.max(1);
    let col = slot % cols;
    let row = slot / cols;
    let l = body.l + col as f32 * cw;
    let t = body.t + row as f32 * ch;
    Rect::new(l, t, (l + cw).min(body.r.max(l)), (t + ch).min(body.b.max(t)))
}

/// Cell slot under the pointer for an icon view, or None outside the body.
pub fn cell_at(view: ViewMode, body: Rect, cols: usize, x: f32, y: f32) -> Option<usize> {
    if x < body.l || x >= body.r || y < body.t || y >= body.b {
        return None;
    }
    let (cw, ch) = if view == ViewMode::Tiles { (TILE_W, TILE_H) } else { (GRID_CELL_W, GRID_CELL_H) };
    let cols = cols.max(1);
    let col = ((x - body.l) / cw).floor() as usize;
    let row = ((y - body.t) / ch).floor() as usize;
    Some(row * cols + col.min(cols - 1))
}

/// Equal-width columns across the area for the Miller (columns) view. When
/// the area is too narrow for all requested columns, only as many as fit at
/// `MILLER_MIN_COL_W` are returned (at least one). The returned rectangles
/// cover the area from left to right.
pub fn miller_cols(area: Rect, count: usize) -> Vec<Rect> {
    let w = (area.r - area.l).max(0.0);
    if w <= 0.0 || count == 0 {
        return Vec::new();
    }
    let fit = ((w / MILLER_MIN_COL_W).floor() as usize).max(1);
    let shown = count.min(fit);
    let cw = w / shown as f32;
    let mut out = Vec::with_capacity(shown);
    for i in 0..shown {
        let l = area.l + i as f32 * cw;
        let r = if i + 1 == shown { area.r } else { l + cw };
        out.push(Rect::new(l, area.t, r, area.b));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body() -> Rect {
        Rect::new(210.0, 100.0, 1600.0, 900.0)
    }

    #[test]
    fn view_mode_round_trip_and_cycle() {
        assert_eq!(ViewMode::default(), ViewMode::Details);
        assert_eq!(ViewMode::parse("grid"), Some(ViewMode::Grid));
        assert_eq!(ViewMode::parse(" COLUMNS "), Some(ViewMode::Columns));
        assert_eq!(ViewMode::parse("details"), Some(ViewMode::Details));
        assert_eq!(ViewMode::parse("list"), Some(ViewMode::List));
        assert_eq!(ViewMode::parse("tiles"), Some(ViewMode::Tiles));
        assert_eq!(ViewMode::parse("bogus"), None);
        assert_eq!(ViewMode::Details.as_str(), "details");
        assert_eq!(ViewMode::List.as_str(), "list");
        assert_eq!(ViewMode::Tiles.as_str(), "tiles");
        assert_eq!(ViewMode::Details.next(), ViewMode::List);
        assert_eq!(ViewMode::List.next(), ViewMode::Tiles);
        assert_eq!(ViewMode::Tiles.next(), ViewMode::Grid);
        assert_eq!(ViewMode::Grid.next(), ViewMode::Columns);
        assert_eq!(ViewMode::Columns.next(), ViewMode::Details);
        assert!(ViewMode::Tiles.is_icons() && ViewMode::Grid.is_icons());
        assert!(!ViewMode::Details.is_icons() && !ViewMode::List.is_icons() && !ViewMode::Columns.is_icons());
    }

    #[test]
    fn tile_cells_and_hit_testing() {
        let b = body(); // 1390 x 800
        let l = cell_layout(ViewMode::Tiles, b);
        assert_eq!(l.cols, 6); // 1390 / 200 = 6.95
        assert_eq!(l.rows, 11); // 800 / 72 = 11.1
        let c0 = cell_rect(ViewMode::Tiles, b, l.cols, 0);
        assert_eq!(c0, Rect::new(210.0, 100.0, 410.0, 172.0));
        let c1 = cell_rect(ViewMode::Tiles, b, l.cols, 1);
        assert_eq!(c1, Rect::new(410.0, 100.0, 610.0, 172.0));
        assert_eq!(cell_at(ViewMode::Tiles, b, l.cols, 410.0, 100.0), Some(1));
        assert_eq!(cell_at(ViewMode::Tiles, b, l.cols, 409.9, 171.9), Some(0));
        assert_eq!(cell_at(ViewMode::Tiles, b, l.cols, 209.9, 100.0), None);
        // Grid geometry is unchanged through the generic helpers.
        let g = cell_layout(ViewMode::Grid, b);
        assert_eq!(g.cols, grid_layout(b).cols);
        assert_eq!(cell_rect(ViewMode::Grid, b, g.cols, 0), grid_cell_rect(b, g.cols, 0));
        assert_eq!(cell_at(ViewMode::Grid, b, g.cols, 300.0, 150.0), grid_cell_at(b, g.cols, 300.0, 150.0));
    }

    #[test]
    fn grid_layout_and_cell_geometry() {
        let b = body(); // 1390 x 800
        let g = grid_layout(b);
        assert_eq!(g.cols, 12); // 1390 / 112 = 12.41
        assert_eq!(g.rows, 7); // 800 / 112 = 7.14
        assert_eq!(g.visible_cells, 84);
        let c0 = grid_cell_rect(b, g.cols, 0);
        assert_eq!(c0, Rect::new(210.0, 100.0, 322.0, 212.0));
        let c1 = grid_cell_rect(b, g.cols, 1);
        assert_eq!(c1, Rect::new(322.0, 100.0, 434.0, 212.0));
        let c12 = grid_cell_rect(b, g.cols, 12);
        assert_eq!(c12.l, 210.0);
        assert_eq!(c12.t, 212.0);
        // Cells are clamped to the body edge.
        assert!(c1.r <= b.r && c0.b <= b.b);
        // A tiny body still has one column and one row.
        let tiny = grid_layout(Rect::new(0.0, 0.0, 50.0, 40.0));
        assert_eq!((tiny.cols, tiny.rows, tiny.visible_cells), (1, 1, 1));
    }

    #[test]
    fn grid_hit_testing() {
        let b = body();
        let cols = grid_layout(b).cols;
        assert_eq!(grid_cell_at(b, cols, 210.0, 100.0), Some(0));
        assert_eq!(grid_cell_at(b, cols, 321.9, 211.9), Some(0));
        assert_eq!(grid_cell_at(b, cols, 322.0, 100.0), Some(1));
        assert_eq!(grid_cell_at(b, cols, 210.0, 212.0), Some(cols));
        assert_eq!(grid_cell_at(b, cols, 209.9, 100.0), None);
        assert_eq!(grid_cell_at(b, cols, 1600.0, 100.0), None);
        assert_eq!(grid_cell_at(b, cols, 300.0, 900.0), None);
        // Every slot of the page round-trips through its cell center.
        for slot in 0..grid_layout(b).visible_cells {
            let r = grid_cell_rect(b, cols, slot);
            let got = grid_cell_at(b, cols, r.l + 1.0, r.t + 1.0);
            assert_eq!(got, Some(slot), "slot {slot}");
        }
    }

    #[test]
    fn miller_columns_fit_and_share_width() {
        let area = Rect::new(210.0, 150.0, 1410.0, 876.0); // 1200 wide
        let c = miller_cols(area, 3);
        assert_eq!(c.len(), 3);
        assert_eq!(c[0].l, 210.0);
        assert_eq!(c[2].r, 1410.0);
        for (i, r) in c.iter().enumerate() {
            assert!((r.r - r.l - 400.0).abs() < 0.01, "col {i} width");
            assert_eq!(r.t, 150.0);
            assert_eq!(r.b, 876.0);
            if i > 0 {
                assert_eq!(r.l, c[i - 1].r);
            }
        }
        // Narrow area: 500 wide fits only 2 columns of 250.
        let narrow = Rect::new(0.0, 0.0, 500.0, 400.0);
        let c = miller_cols(narrow, 5);
        assert_eq!(c.len(), 2);
        assert!((c[0].r - c[0].l - 250.0).abs() < 0.01);
        assert_eq!(c[1].r, 500.0);
        // Very narrow: at least one column.
        let c = miller_cols(Rect::new(0.0, 0.0, 100.0, 400.0), 3);
        assert_eq!(c.len(), 1);
        assert_eq!(c[0], Rect::new(0.0, 0.0, 100.0, 400.0));
        // Zero columns or empty area: nothing.
        assert!(miller_cols(area, 0).is_empty());
        assert!(miller_cols(Rect::new(10.0, 0.0, 10.0, 100.0), 2).is_empty());
        // Fewer requested than fit: each column takes count shares of the width.
        let c = miller_cols(area, 2);
        assert_eq!(c.len(), 2);
        assert!((c[0].r - c[0].l - 600.0).abs() < 0.01);
    }
}
