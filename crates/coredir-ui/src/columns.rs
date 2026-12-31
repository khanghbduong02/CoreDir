//! Details-view column layout: order and widths, adjustable by dragging the
//! header (resize, reorder) and saved per view as a settings string
//! (`name:520,type:92,size:88,date:132`). The default (not customized) layout
//! is the adaptive one from `layout::columns_in`.

use crate::layout::{columns_in, Columns, PAD};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ColId {
    Name,
    Type,
    Size,
    Date,
}

impl ColId {
    pub const ALL: [ColId; 4] = [ColId::Name, ColId::Type, ColId::Size, ColId::Date];
    pub fn as_str(self) -> &'static str {
        match self {
            ColId::Name => "name",
            ColId::Type => "type",
            ColId::Size => "size",
            ColId::Date => "date",
        }
    }
    pub fn parse(s: &str) -> Option<ColId> {
        match s.trim().to_ascii_lowercase().as_str() {
            "name" => Some(ColId::Name),
            "type" => Some(ColId::Type),
            "size" => Some(ColId::Size),
            "date" | "modified" => Some(ColId::Date),
            _ => None,
        }
    }
    pub fn index(self) -> usize {
        self as usize
    }
    pub fn from_index(i: usize) -> ColId {
        ColId::ALL[i.min(3)]
    }
}

/// Width limits in DIPs.
pub const MIN_COL_W: f32 = 40.0;
pub const MAX_COL_W: f32 = 4000.0;
/// Default widths when a layout is customized: the Type, Size and Modified
/// columns keep their 1B widths; Name starts at 520 DIP.
pub const DEFAULT_WIDTHS: [f32; 4] = [520.0, 92.0, 88.0, 132.0];

#[derive(Clone, Debug, PartialEq)]
pub struct ColumnLayout {
    /// Left-to-right column order.
    pub order: [ColId; 4],
    /// Widths in DIPs, indexed by `ColId::index`.
    pub widths: [f32; 4],
    /// False = adaptive default layout (the 1B/1C look).
    pub custom: bool,
}

impl Default for ColumnLayout {
    fn default() -> Self {
        Self { order: ColId::ALL, widths: DEFAULT_WIDTHS, custom: false }
    }
}

impl ColumnLayout {
    pub fn new() -> Self {
        Self::default()
    }

    /// Parse a settings string like `name:520,type:92,size:88,date:132`.
    /// Every column must appear exactly once with a width in range.
    pub fn parse(s: &str) -> Option<ColumnLayout> {
        let s = s.trim();
        if s.is_empty() {
            return None;
        }
        let mut order: Vec<ColId> = Vec::with_capacity(4);
        let mut widths = [0f32; 4];
        for part in s.split(',') {
            let (name, w) = part.split_once(':')?;
            let id = ColId::parse(name)?;
            let w: f32 = w.trim().parse().ok()?;
            if !(MIN_COL_W..=MAX_COL_W).contains(&w) || order.contains(&id) {
                return None;
            }
            order.push(id);
            widths[id.index()] = w;
        }
        if order.len() != 4 {
            return None;
        }
        Some(ColumnLayout {
            order: [order[0], order[1], order[2], order[3]],
            widths,
            custom: true,
        })
    }

    pub fn to_setting(&self) -> String {
        let mut out = String::new();
        for (i, id) in self.order.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push_str(id.as_str());
            out.push(':');
            out.push_str(&format!("{:.0}", self.widths[id.index()].round()));
        }
        out
    }

    /// The rects of the four columns inside a pane `x0..x1`. The default
    /// layout is adaptive; a custom layout places the columns left to right
    /// with the stored widths and stretches the last column to the pane edge.
    pub fn layout(&self, x0: f32, x1: f32) -> Columns {
        if !self.custom {
            return columns_in(x0, x1);
        }
        let right_edge = (x1 - PAD).max(x0);
        let mut cols = Columns {
            name_l: right_edge, name_r: right_edge, type_l: right_edge, type_r: right_edge,
            size_l: right_edge, size_r: right_edge, date_l: right_edge, date_r: right_edge,
        };
        let mut x = x0 + PAD;
        for (i, id) in self.order.iter().enumerate() {
            if x >= right_edge {
                break;
            }
            let w = self.widths[id.index()].clamp(MIN_COL_W, MAX_COL_W);
            let l = x + 4.0;
            let r = if i == 3 { right_edge } else { (x + w).min(right_edge) };
            let r = r.max(l + 4.0).min(right_edge);
            match id {
                ColId::Name => { cols.name_l = l; cols.name_r = r; }
                ColId::Type => { cols.type_l = l; cols.type_r = r; }
                ColId::Size => { cols.size_l = l; cols.size_r = r; }
                ColId::Date => { cols.date_l = l; cols.date_r = r; }
            }
            x += w;
        }
        cols
    }

    /// Turn the adaptive layout into a custom layout with the widths it has
    /// right now in a pane `x0..x1` (called before a resize or reorder so the
    /// header does not jump).
    pub fn customize(&mut self, x0: f32, x1: f32) {
        if self.custom {
            return;
        }
        let c = columns_in(x0, x1);
        self.widths = [
            (c.name_r - c.name_l + 12.0).clamp(MIN_COL_W, MAX_COL_W),
            (c.type_r - c.type_l + 12.0).clamp(MIN_COL_W, MAX_COL_W),
            (c.size_r - c.size_l + 12.0).clamp(MIN_COL_W, MAX_COL_W),
            (c.date_r - c.date_l).clamp(MIN_COL_W, MAX_COL_W),
        ];
        self.order = ColId::ALL;
        self.custom = true;
    }

    pub fn resize(&mut self, id: ColId, width: f32) {
        self.widths[id.index()] = width.clamp(MIN_COL_W, MAX_COL_W);
        self.custom = true;
    }

    /// Move the column at order position `from` to position `to`.
    pub fn move_col(&mut self, from: usize, to: usize) -> bool {
        let from = from.min(3);
        let to = to.min(3);
        if from == to {
            return false;
        }
        let id = self.order[from];
        let mut v: Vec<ColId> = self.order.to_vec();
        v.remove(from);
        v.insert(to, id);
        self.order = [v[0], v[1], v[2], v[3]];
        self.custom = true;
        true
    }

    /// Right edge (DIP, pane coordinates) of the column at order position
    /// `pos`, for the resize handle.
    pub fn right_edge_of(&self, pos: usize, x0: f32, x1: f32) -> f32 {
        let c = self.layout(x0, x1);
        let id = self.order[pos.min(3)];
        let edge = match id {
            ColId::Name => c.name_r,
            ColId::Type => c.type_r,
            ColId::Size => c.size_r,
            ColId::Date => c.date_r,
        };
        edge + if self.custom { 4.0 } else { 0.0 }
    }

    /// Left edge of the column at order position `pos`.
    pub fn left_edge_of(&self, pos: usize, x0: f32, x1: f32) -> f32 {
        let c = self.layout(x0, x1);
        let id = self.order[pos.min(3)];
        let edge = match id {
            ColId::Name => c.name_l,
            ColId::Type => c.type_l,
            ColId::Size => c.size_l,
            ColId::Date => c.date_l,
        };
        edge - if self.custom { 4.0 } else { 0.0 }
    }

    /// Order position and id of the header column whose right edge is within
    /// `tol` DIPs of `x` (the resize handle). The last column has no handle.
    pub fn boundary_at(&self, x: f32, x0: f32, x1: f32, tol: f32) -> Option<(usize, ColId)> {
        for pos in 0..3 {
            let e = self.right_edge_of(pos, x0, x1);
            if (x - e).abs() <= tol {
                return Some((pos, self.order[pos]));
            }
        }
        None
    }

    /// Order position and id of the header column at `x`.
    pub fn col_at(&self, x: f32, x0: f32, x1: f32) -> Option<(usize, ColId)> {
        let mut best: Option<(usize, ColId, f32)> = None;
        for pos in 0..4 {
            let l = self.left_edge_of(pos, x0, x1);
            let r = self.right_edge_of(pos, x0, x1);
            if x >= l - 6.0 && x <= r + 6.0 {
                let d = ((l + r) * 0.5 - x).abs();
                if best.map_or(true, |b| d < b.2) {
                    best = Some((pos, self.order[pos], d));
                }
            }
        }
        best.map(|b| (b.0, b.1))
    }

    /// Width to set when fitting a column to its widest text: `widest` DIP
    /// plus padding, clamped. The last column in order keeps stretching, so
    /// fitting it stores the same width and no visual change is forced.
    pub fn fit_width(widest: f32) -> f32 {
        (widest + 24.0).clamp(MIN_COL_W, MAX_COL_W)
    }

    /// Total preferred width of the layout (for tests and diagnostics).
    pub fn total_width(&self) -> f32 {
        self.widths.iter().sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_is_adaptive() {
        let c = ColumnLayout::default();
        assert!(!c.custom);
        let a = c.layout(0.0, 1600.0);
        let b = columns_in(0.0, 1600.0);
        assert_eq!((a.name_l, a.name_r, a.date_l, a.date_r), (b.name_l, b.name_r, b.date_l, b.date_r));
    }

    #[test]
    fn parse_and_format_round_trip() {
        let c = ColumnLayout::parse("name:520,type:92,size:88,date:132").unwrap();
        assert!(c.custom);
        assert_eq!(c.order, ColId::ALL);
        assert_eq!(c.widths, [520.0, 92.0, 88.0, 132.0]);
        assert_eq!(c.to_setting(), "name:520,type:92,size:88,date:132");
        let moved = ColumnLayout::parse("size:100,name:300,date:140,type:70").unwrap();
        assert_eq!(moved.order, [ColId::Size, ColId::Name, ColId::Date, ColId::Type]);
        assert_eq!(moved.widths[ColId::Size.index()], 100.0);
        assert_eq!(moved.to_setting(), "size:100,name:300,date:140,type:70");
        assert!(ColumnLayout::parse("").is_none());
        assert!(ColumnLayout::parse("name:520,type:92,size:88").is_none());
        assert!(ColumnLayout::parse("name:520,name:92,size:88,date:132").is_none());
        assert!(ColumnLayout::parse("name:5,type:92,size:88,date:132").is_none());
        assert!(ColumnLayout::parse("bogus:100,type:92,size:88,date:132").is_none());
    }

    #[test]
    fn custom_layout_positions_and_last_stretch() {
        let mut c = ColumnLayout::parse("name:300,type:100,size:90,date:132").unwrap();
        let l = c.layout(0.0, 1000.0);
        assert_eq!(l.name_l, 12.0);
        assert_eq!(l.name_r, 308.0);
        assert_eq!(l.type_l, 312.0);
        assert_eq!(l.type_r, 408.0);
        assert_eq!(l.size_l, 412.0);
        assert_eq!(l.size_r, 498.0);
        assert_eq!(l.date_l, 502.0);
        assert_eq!(l.date_r, 992.0); // stretched to the pane edge
        assert!(c.move_col(3, 0)); // date first
        assert_eq!(c.order, [ColId::Date, ColId::Name, ColId::Type, ColId::Size]);
        let l = c.layout(0.0, 1000.0);
        assert_eq!(l.date_l, 12.0);
        assert!(l.date_r <= l.name_l);
        assert!(l.name_r <= l.type_l && l.type_r <= l.size_l);
        assert_eq!(l.size_r, 992.0); // last column (size) stretches
        assert!(!c.move_col(1, 1));
    }

    #[test]
    fn duplicate_hits_narrow_layout_safely() {
        let c = ColumnLayout::parse("name:400,type:400,size:400,date:400").unwrap();
        let l = c.layout(0.0, 500.0);
        assert!(l.name_l < l.name_r);
        assert!(l.name_r <= l.type_l + 0.01 || l.type_l >= l.name_r);
        assert!(l.date_r <= 492.0);
        assert!(c.col_at(20.0, 0.0, 500.0).is_some());
        assert!(c.col_at(l.name_r + 2.0, 0.0, 500.0).is_some());
        assert_eq!(c.col_at(2.0, 0.0, 500.0).map(|x| x.1), Some(ColId::Name));
    }

    #[test]
    fn resize_reorder_and_find_handles() {
        let mut c = ColumnLayout::default();
        c.customize(0.0, 1600.0);
        assert!(c.custom);
        assert_eq!(c.order, ColId::ALL);
        // After customize the visible widths equal the adaptive layout.
        let before = columns_in(0.0, 1600.0);
        let after = c.layout(0.0, 1600.0);
        assert!((after.name_r - before.name_r).abs() <= 12.0);
        assert!((after.date_r - before.date_r).abs() <= 12.0);
        c.resize(ColId::Type, 150.0);
        assert_eq!(c.widths[ColId::Type.index()], 150.0);
        c.resize(ColId::Type, 1.0);
        assert_eq!(c.widths[ColId::Type.index()], MIN_COL_W);
        let l = c.layout(0.0, 1600.0);
        let edge = c.right_edge_of(0, 0.0, 1600.0);
        let b = c.boundary_at(edge + 1.0, 0.0, 1600.0, 4.0).unwrap();
        assert_eq!(b, (0, ColId::Name));
        assert!(c.boundary_at(l.name_l + 30.0, 0.0, 1600.0, 4.0).is_none());
        assert_eq!(c.col_at(l.type_l + 10.0, 0.0, 1600.0).map(|x| x.1), Some(ColId::Type));
    }
}
