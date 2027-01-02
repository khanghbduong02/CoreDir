//! Layout in DIPs (device-independent pixels; 1 DIP = 1 px at 96 DPI).
//! The scene builder and both renderers use these numbers.
//!
//! Window: [notice banner] | sidebar | pane(s). One pane:
//! tab strip (28) / address bar (28) / column header (26) / list body /
//! status bar (24). Dual pane: two panes side by side with a 4 DIP divider,
//! each with its own strip, address bar, header, body and status bar.

use crate::scene::Rect;
use crate::sidebar::{Sidebar, SidebarRow, SidebarRowKind};
use coredir_core::path::breadcrumbs;
use coredir_core::SortKey;

pub const HEADER_H: f32 = 26.0;
pub const ROW_H: f32 = 24.0;
pub const STATUS_H: f32 = 24.0;
pub const NOTICE_H: f32 = 30.0;
pub const PAD: f32 = 8.0;

pub const TABSTRIP_H: f32 = 28.0;
pub const ADDRESS_H: f32 = 28.0;
pub const SIDEBAR_W: f32 = 210.0;
pub const SIDEBAR_ROW_H: f32 = 24.0;
pub const SPLIT_W: f32 = 4.0;
pub const TAB_MIN_W: f32 = 44.0;
pub const TAB_MAX_W: f32 = 170.0;
pub const TAB_PAD: f32 = 8.0;
pub const TAB_CLOSE_W: f32 = 18.0;
pub const PLUS_W: f32 = 26.0;
pub const CRUMB_PAD: f32 = 5.0;
pub const CRUMB_SEP_W: f32 = 12.0;
pub const CRUMB_ELLIPSIS_W: f32 = 16.0;
pub const SUGGESTION_ROW_H: f32 = 24.0;

const TYPE_W: f32 = 92.0;
const SIZE_W: f32 = 88.0;
const DATE_W: f32 = 132.0;
const TYPE_MIN_W: f32 = 64.0;
const SIZE_MIN_W: f32 = 60.0;
const DATE_MIN_W: f32 = 108.0;
const NAME_MIN_W: f32 = 150.0;
const COL_GAP: f32 = 12.0;

#[derive(Clone, Copy, Debug)]
pub struct Columns {
    pub name_l: f32,
    pub name_r: f32,
    pub type_l: f32,
    pub type_r: f32,
    pub size_l: f32,
    pub size_r: f32,
    pub date_l: f32,
    pub date_r: f32,
}

/// Column rectangles inside the pane area `x0..x1`. The three detail
/// columns shrink towards their minimum widths in a narrow pane (dual pane,
/// small window) so the name column keeps room for names.
pub fn columns_in(x0: f32, x1: f32) -> Columns {
    let date_r = (x1 - PAD).max(x0);
    let name_l = x0 + PAD;
    let avail = (date_r - name_l - 3.0 * COL_GAP).max(0.0);
    let want = TYPE_W + SIZE_W + DATE_W;
    let mins = TYPE_MIN_W + SIZE_MIN_W + DATE_MIN_W;
    let (type_w, size_w, date_w) = if avail >= NAME_MIN_W + want {
        (TYPE_W, SIZE_W, DATE_W)
    } else if avail >= NAME_MIN_W + mins {
        let f = ((avail - NAME_MIN_W - mins) / (want - mins)).clamp(0.0, 1.0);
        (
            TYPE_MIN_W + (TYPE_W - TYPE_MIN_W) * f,
            SIZE_MIN_W + (SIZE_W - SIZE_MIN_W) * f,
            DATE_MIN_W + (DATE_W - DATE_MIN_W) * f,
        )
    } else if avail >= mins {
        (TYPE_MIN_W, SIZE_MIN_W, DATE_MIN_W)
    } else {
        let f = (avail / mins).clamp(0.0, 1.0);
        (TYPE_MIN_W * f, SIZE_MIN_W * f, DATE_MIN_W * f)
    };
    let date_l = date_r - date_w;
    let size_r = date_l - COL_GAP;
    let size_l = size_r - size_w;
    let type_r = size_l - COL_GAP;
    let type_l = type_r - type_w;
    let name_r = (type_l - COL_GAP).max(name_l + 40.0);
    Columns { name_l, name_r, type_l, type_r, size_l, size_r, date_l, date_r }
}

/// Column rectangles for a pane starting at x = 0.
pub fn columns(width: f32) -> Columns {
    columns_in(0.0, width)
}

/// Header column under the pointer at `x` DIPs inside a pane `x0..x1`. Gaps
/// belong to the column nearer to the pointer (split at the midpoint).
pub fn header_sort_at_in(x: f32, x0: f32, x1: f32) -> SortKey {
    let c = columns_in(x0, x1);
    if x < (c.name_r + c.type_l) * 0.5 {
        SortKey::Name
    } else if x < (c.type_r + c.size_l) * 0.5 {
        SortKey::Type
    } else if x < (c.size_r + c.date_l) * 0.5 {
        SortKey::Size
    } else {
        SortKey::DateModified
    }
}

/// Header column under the pointer for a pane starting at x = 0.
pub fn header_sort_at(x: f32, width: f32) -> SortKey {
    header_sort_at_in(x, 0.0, width)
}

/// Top of the window content: below the optional notice banner.
pub fn content_top(has_notice: bool) -> f32 {
    if has_notice {
        NOTICE_H
    } else {
        0.0
    }
}

/// Number of list rows that fit in a pane body.
pub fn visible_rows_in(l: &PaneLayout) -> usize {
    ((l.body_bottom - l.body_top).max(0.0) / ROW_H).floor() as usize
}

/// Sidebar width for a window of `view_w` DIPs.
pub fn sidebar_width(view_w: f32) -> f32 {
    SIDEBAR_W.min((view_w * 0.4).max(0.0))
}

/// Sidebar rectangle; spans the full height below the notice banner.
pub fn sidebar_rect(view_w: f32, view_h: f32, top: f32) -> Rect {
    Rect::new(0.0, top, sidebar_width(view_w), view_h)
}

/// Pane rectangles (1 or 2). The right pane takes the remaining width.
pub fn pane_rects(view_w: f32, view_h: f32, top: f32, sidebar_visible: bool, count: usize) -> Vec<Rect> {
    let left = if sidebar_visible { sidebar_width(view_w) } else { 0.0 };
    let n = count.max(1) as f32;
    let avail = (view_w - left).max(0.0);
    if n <= 1.0 {
        return vec![Rect::new(left, top, view_w, view_h)];
    }
    let w = ((avail - SPLIT_W * (n - 1.0)) / n).max(0.0);
    let mut out = Vec::with_capacity(n as usize);
    for i in 0..n as usize {
        let x0 = left + i as f32 * (w + SPLIT_W);
        let x1 = if i + 1 == n as usize { view_w } else { x0 + w };
        out.push(Rect::new(x0, top, x1, view_h));
    }
    out
}

/// Vertical geometry of one pane.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PaneLayout {
    pub x0: f32,
    pub x1: f32,
    pub top: f32,
    pub tabs_top: f32,
    pub tabs_bottom: f32,
    pub address_top: f32,
    pub address_bottom: f32,
    pub header_top: f32,
    pub header_bottom: f32,
    pub body_top: f32,
    pub body_bottom: f32,
    pub status_top: f32,
    pub status_bottom: f32,
}

pub fn pane_layout(x0: f32, x1: f32, top: f32, height: f32) -> PaneLayout {
    let tabs_top = top;
    let tabs_bottom = tabs_top + TABSTRIP_H;
    let address_top = tabs_bottom;
    let address_bottom = address_top + ADDRESS_H;
    let header_top = address_bottom;
    let header_bottom = header_top + HEADER_H;
    let status_bottom = top + height;
    let status_top = (status_bottom - STATUS_H).max(header_bottom);
    PaneLayout {
        x0,
        x1,
        top,
        tabs_top,
        tabs_bottom,
        address_top,
        address_bottom,
        header_top,
        header_bottom,
        body_top: header_bottom,
        body_bottom: status_top,
        status_top,
        status_bottom,
    }
}

/// Height of the preview pane title band.
pub const PREVIEW_TITLE_H: f32 = 26.0;

/// Preview pane rectangle at the right edge of the window (Phase 2C).
/// Keeps at least 260 DIP for the file list.
pub fn preview_rect(view_w: f32, view_h: f32, top: f32) -> Rect {
    let max_w = (view_w - 260.0).max(0.0);
    let w = (view_w * 0.36).clamp(260.0, 620.0).min(max_w).max(0.0);
    Rect::new(view_w - w, top, view_w, view_h)
}

/// Content area of the preview pane below its title band.
pub fn preview_content_rect(r: Rect) -> Rect {
    Rect::new(r.l + 1.0, r.t + PREVIEW_TITLE_H, r.r, r.b)
}

/// Box of the search field at the right end of a pane's address bar (max
/// 260 DIP or 38% of the pane width; same band as the address box, so the
/// vertical pane geometry and the visible row count do not change).
pub fn search_box(l: &PaneLayout) -> Rect {
    let right = (l.x1 - PAD).max(l.x0 + PAD);
    let avail = (right - (l.x0 + PAD)).max(0.0);
    let w = ((l.x1 - l.x0) * 0.38).clamp(120.0, 260.0).min(avail);
    Rect::new(right - w, l.address_top + 3.0, right, l.address_bottom - 4.0)
}

/// Box of the editable address field inside a pane's address bar (the part
/// left of the search box).
pub fn address_box(l: &PaneLayout) -> Rect {
    let right = (search_box(l).l - 4.0).max(l.x0 + PAD);
    Rect::new(l.x0 + PAD, l.address_top + 3.0, right, l.address_bottom - 4.0)
}

/// One tab in the strip: full tab, title text area and close button areas.
#[derive(Clone, Copy, Debug, Default)]
pub struct TabBox {
    pub rect: Rect,
    pub title: Rect,
    pub close: Rect,
}

/// Lay out the tab strip `x0..x1` between `y0` and `y1`. Tabs are as wide as
/// their title plus padding (clamped to `TAB_MIN_W..TAB_MAX_W`); when the
/// strip is too narrow all tabs shrink together. Tabs that still do not fit
/// are dropped from the strip (they stay reachable with the keyboard). The
/// "+" button follows the last tab, up to `PLUS_W` before the right edge.
pub fn tab_boxes(
    x0: f32,
    x1: f32,
    y0: f32,
    y1: f32,
    titles: &[String],
    measure: &mut dyn FnMut(&str) -> f32,
) -> (Vec<TabBox>, Rect) {
    let mut widths: Vec<f32> = titles
        .iter()
        .map(|t| (measure(t) + 2.0 * TAB_PAD + TAB_CLOSE_W).clamp(TAB_MIN_W, TAB_MAX_W))
        .collect();
    let avail = (x1 - x0 - PLUS_W).max(0.0);
    let sum: f32 = widths.iter().sum();
    if sum > avail && sum > 0.0 {
        let scale = avail / sum;
        for w in &mut widths {
            *w = (*w * scale).max(20.0);
        }
    }
    let mut boxes = Vec::with_capacity(titles.len());
    let mut x = x0;
    for w in widths {
        if x >= x1 || x + 12.0 > x1 {
            break;
        }
        let r = (x + w).min(x1);
        let close_l = (r - TAB_CLOSE_W).max(x + 12.0).min(r);
        boxes.push(TabBox {
            rect: Rect::new(x, y0, r, y1),
            title: Rect::new(x + TAB_PAD, y0, (close_l - 2.0).max(x + TAB_PAD), y1),
            close: Rect::new(close_l, y0, r, y1),
        });
        x = r;
    }
    let px = (x + 2.0).min((x1 - PLUS_W).max(x0));
    let plus = Rect::new(px, y0, (px + PLUS_W).min(x1), y1);
    (boxes, plus)
}

/// One clickable breadcrumb segment.
#[derive(Clone, Debug, PartialEq)]
pub struct Crumb {
    pub label: String,
    pub target: String,
    pub rect: Rect,
}

/// Lay out breadcrumb segments `x0..x1` between `y0` and `y1`. When the path
/// is too long the leading segments are dropped and `ellipsis` is true.
pub fn crumb_boxes(
    x0: f32,
    x1: f32,
    y0: f32,
    y1: f32,
    folder: &str,
    measure: &mut dyn FnMut(&str) -> f32,
) -> (Vec<Crumb>, bool) {
    let segs = breadcrumbs(folder);
    if segs.is_empty() {
        return (Vec::new(), false);
    }
    let inner_l = x0 + PAD;
    let inner_r = (x1 - PAD).max(inner_l);
    let avail = inner_r - inner_l;
    let widths: Vec<f32> = segs.iter().map(|(label, _)| measure(label) + 2.0 * CRUMB_PAD).collect();
    let mut start = 0usize;
    loop {
        let count = segs.len() - start;
        let total: f32 = widths[start..].iter().sum::<f32>()
            + CRUMB_SEP_W * (count.saturating_sub(1)) as f32
            + if start > 0 { CRUMB_ELLIPSIS_W } else { 0.0 };
        if total <= avail || start + 1 == segs.len() {
            break;
        }
        start += 1;
    }
    let mut out = Vec::with_capacity(segs.len() - start);
    let mut x = inner_l + if start > 0 { CRUMB_ELLIPSIS_W } else { 0.0 };
    for (i, (label, target)) in segs.iter().enumerate().skip(start) {
        if i > start {
            x += CRUMB_SEP_W;
        }
        let w = widths[i];
        let r = (x + w).min(inner_r);
        if r > x + 2.0 {
            out.push(Crumb { label: label.clone(), target: target.clone(), rect: Rect::new(x, y0, r, y1) });
        }
        x += w;
    }
    (out, start > 0)
}

/// Sidebar rows: "Quick Access" header, pins, "This PC" node, drives when
/// open, then Network and Recycle Bin. Rows that do not fit are dropped.
pub fn sidebar_rows(rect: Rect, sb: &Sidebar) -> Vec<SidebarRow> {
    let mut rows: Vec<SidebarRow> = Vec::new();
    if rect.b <= rect.t || rect.r <= rect.l {
        return rows;
    }
    let mut y = rect.t + 6.0;
    let mut add = |indent: f32, kind: SidebarRowKind, label: String, detail: String| {
        if y + SIDEBAR_ROW_H > rect.b {
            return;
        }
        rows.push(SidebarRow {
            rect: Rect::new(rect.l, y, rect.r - 1.0, y + SIDEBAR_ROW_H),
            indent,
            kind,
            label,
            detail,
        });
        y += SIDEBAR_ROW_H;
    };
    add(8.0, SidebarRowKind::Home, "Home".to_string(), String::new());
    add(8.0, SidebarRowKind::Shelf, "Shelf".to_string(), String::new());
    add(8.0, SidebarRowKind::Tags, "Tags".to_string(), String::new());
    add(8.0, SidebarRowKind::Workspaces, "Workspaces".to_string(), String::new());
    add(8.0, SidebarRowKind::Convert, "Convert file...".to_string(), String::new());
    add(8.0, SidebarRowKind::GroupBy, "Group by...".to_string(), String::new());
    add(8.0, SidebarRowKind::ZipEdit, "Edit ZIP...".to_string(), String::new());
    add(8.0, SidebarRowKind::NetworkTree, "Network tree...".to_string(), String::new());
    add(8.0, SidebarRowKind::ShellFolders, "Shell folders...".to_string(), String::new());
    add(10.0, SidebarRowKind::HeaderQuickAccess, "Quick Access".to_string(), String::new());
    let pins = sb.all_pins();
    for (i, pin) in pins.iter().enumerate() {
        add(16.0, SidebarRowKind::Pin(i), pin.label.clone(), String::new());
    }
    if !sb.libraries.is_empty() {
        add(10.0, SidebarRowKind::HeaderLibraries, "Libraries".to_string(), String::new());
        for (i, lib) in sb.libraries.iter().enumerate() {
            add(16.0, SidebarRowKind::Library(i), lib.label.clone(), String::new());
        }
    }
    let arrow = if sb.drives_open { "\u{25BE}" } else { "\u{25B8}" };
    add(8.0, SidebarRowKind::ThisPc, format!("{arrow} This PC"), String::new());
    if sb.drives_open {
        for (i, d) in sb.drives.iter().enumerate() {
            add(22.0, SidebarRowKind::Drive(i), d.label.clone(), d.free_text.clone());
        }
    }
    if !sb.cloud.is_empty() {
        add(10.0, SidebarRowKind::HeaderCloud, "Cloud".to_string(), String::new());
        for (i, c) in sb.cloud.iter().enumerate() {
            add(16.0, SidebarRowKind::Cloud(i), c.label.clone(), String::new());
        }
    }
    add(8.0, SidebarRowKind::Network, "Network".to_string(), String::new());
    for (i, n) in sb.network.iter().enumerate() {
        add(22.0, SidebarRowKind::NetworkShare(i), n.label.clone(), String::new());
    }
    add(22.0, SidebarRowKind::MapNetwork, "Map network drive...".to_string(), String::new());
    add(8.0, SidebarRowKind::RecycleBin, "Recycle Bin".to_string(), String::new());
    add(8.0, SidebarRowKind::ControlPanel, "Control Panel".to_string(), String::new());
    let updates_label = if sb.update_new { "Updates (new)" } else { "Updates" };
    add(8.0, SidebarRowKind::Updates, updates_label.to_string(), String::new());
    add(8.0, SidebarRowKind::Settings, "Settings".to_string(), String::new());
    let vault_label = if sb.vault_on {
        format!("Delete Vault ({})", sb.vault_entries.len())
    } else {
        "Delete Vault (off)".to_string()
    };
    add(10.0, SidebarRowKind::VaultHeader, vault_label, String::new());
    for (i, e) in sb.vault_entries.iter().enumerate() {
        add(22.0, SidebarRowKind::VaultEntry(i), e.label.clone(), e.detail.clone());
    }
    rows
}

/// Overlay panel layout (Phase 3 UI: Versions, Jobs, Vault, Content).
pub const OVERLAY_ROW_H: f32 = 26.0;
pub const OVERLAY_INPUT_H: f32 = 30.0;

/// Centered panel rectangle, clamped to the window.
pub fn overlay_rect(view_w: f32, view_h: f32) -> Rect {
    let w = (view_w - 80.0).clamp(420.0, 760.0);
    let h = (view_h - 100.0).clamp(260.0, 560.0);
    let l = ((view_w - w) * 0.5).max(20.0);
    let t = ((view_h - h) * 0.5).max(20.0);
    Rect::new(l, t, l + w, t + h)
}

/// Rows area below the title, subtitle and input fields.
pub fn overlay_rows_rect(r: Rect, inputs: usize) -> Rect {
    Rect::new(r.l + 16.0, r.t + 64.0 + inputs as f32 * OVERLAY_INPUT_H, r.r - 16.0, (r.b - 114.0).max(r.t + 64.0))
}

pub fn overlay_row_rect(r: Rect, inputs: usize, i: usize) -> Rect {
    let a = overlay_rows_rect(r, inputs);
    let y = a.t + i as f32 * OVERLAY_ROW_H;
    Rect::new(a.l, y, a.r, y + OVERLAY_ROW_H)
}

pub fn overlay_input_rect(r: Rect, i: usize) -> Rect {
    let y = r.t + 64.0 + i as f32 * OVERLAY_INPUT_H;
    Rect::new(r.l + 16.0, y + 1.0, r.r - 16.0, y + 28.0)
}

pub fn overlay_buttons_rect(r: Rect) -> Rect {
    Rect::new(r.l + 16.0, r.b - 84.0, r.r - 16.0, r.b - 46.0)
}

pub fn overlay_button_rects(r: Rect, n: usize) -> Vec<Rect> {
    let a = overlay_buttons_rect(r);
    if n == 0 {
        return Vec::new();
    }
    let gap = 6.0;
    let w = ((a.r - a.l) - gap * (n as f32 - 1.0)) / n as f32;
    (0..n)
        .map(|i| {
            let x = a.l + i as f32 * (w + gap);
            Rect::new(x, a.t, x + w, a.b)
        })
        .collect()
}

/// Sidebar row under the pointer, if any.
pub fn sidebar_hit(rows: &[SidebarRow], x: f32, y: f32) -> Option<SidebarRowKind> {
    rows.iter()
        .find(|r| x >= r.rect.l && x < r.rect.r + 1.0 && y >= r.rect.t && y < r.rect.b)
        .map(|r| r.kind)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sidebar::{SidebarDrive, SidebarPin};
    use crate::sidebar::SidebarRowKind;

    fn approx(a: f32) -> f32 {
        (a * 7.0 + 6.0).round() // fake text measure: 7 DIP per char + padding
    }

    #[test]
    fn bench_window_shows_37_rows_single_pane() {
        let l = pane_layout(0.0, 1600.0, 0.0, 1000.0);
        assert_eq!(visible_rows_in(&l), 37); // 1000 - 28 - 28 - 26 - 24 = 894 -> 37 rows
        let l = pane_layout(210.0, 1600.0, 30.0, 970.0);
        assert_eq!(visible_rows_in(&l), 36); // notice banner takes 30 DIP: 836 rows -> 34
        let l = pane_layout(0.0, 400.0, 0.0, 60.0);
        assert_eq!(visible_rows_in(&l), 0);
    }

    #[test]
    fn dual_pane_split_geometry() {
        let r = pane_rects(1600.0, 1000.0, 0.0, true, 2);
        assert_eq!(r.len(), 2);
        assert_eq!(r[0].l, 210.0);
        assert_eq!(r[1].r, 1600.0);
        let w0 = r[0].r - r[0].l;
        let w1 = r[1].r - r[1].l;
        assert!((w0 - w1).abs() < 0.01, "{w0} vs {w1}");
        assert!((r[1].l - r[0].r - SPLIT_W).abs() < 0.01);
        let one = pane_rects(1600.0, 1000.0, 0.0, false, 1);
        assert_eq!(one[0], Rect::new(0.0, 0.0, 1600.0, 1000.0));
    }

    #[test]
    fn columns_do_not_overlap() {
        let c = columns(1600.0);
        assert!(c.name_l < c.name_r);
        assert!(c.name_r < c.type_l);
        assert!(c.type_l < c.type_r);
        assert!(c.type_r < c.size_l);
        assert!(c.size_l < c.size_r);
        assert!(c.size_r < c.date_l);
        assert!(c.date_l < c.date_r);
        let narrow = columns_in(210.0, 600.0);
        assert!(narrow.name_l < narrow.name_r && narrow.date_r <= 600.0);
        assert!(narrow.name_r < narrow.type_l && narrow.type_r < narrow.size_l && narrow.size_r < narrow.date_l);
        // Wide pane: the 1B column widths are unchanged (name gets 1236 DIP).
        let wide = columns(1600.0);
        assert_eq!(wide.name_l, 8.0);
        assert_eq!(wide.name_r, 1244.0);
        // Dual pane at 1100 DIP (sidebar 210, 4 DIP split): each pane is 443 DIP
        // wide and the name column keeps at least 149 DIP.
        let dual = columns_in(210.0, 653.0);
        assert!(dual.name_r - dual.name_l >= 149.0, "name width {}", dual.name_r - dual.name_l);
        assert!(dual.name_r < dual.type_l && dual.type_r < dual.size_l && dual.size_r < dual.date_l);
        assert!(dual.date_r <= 653.0);
        assert!(dual.date_r - dual.date_l >= 107.0 && dual.size_r - dual.size_l >= 59.0 && dual.type_r - dual.type_l >= 63.0);
    }

    #[test]
    fn header_hit_test_covers_each_column() {
        let c = columns(1600.0);
        assert_eq!(header_sort_at(c.name_l + 1.0, 1600.0), SortKey::Name);
        assert_eq!(header_sort_at(c.type_l + 1.0, 1600.0), SortKey::Type);
        assert_eq!(header_sort_at(c.size_l + 1.0, 1600.0), SortKey::Size);
        assert_eq!(header_sort_at(c.date_l + 1.0, 1600.0), SortKey::DateModified);
        assert_eq!(header_sort_at(1599.0, 1600.0), SortKey::DateModified);
        let c2 = columns_in(810.0, 1600.0);
        assert_eq!(header_sort_at_in(c2.name_l + 1.0, 810.0, 1600.0), SortKey::Name);
        assert_eq!(header_sort_at_in(c2.size_l + 1.0, 810.0, 1600.0), SortKey::Size);
    }

    #[test]
    fn tab_boxes_layout_shrink_and_plus() {
        let titles: Vec<String> = vec!["empty".into(), "work".into(), "This PC".into()];
        let (b, plus) = tab_boxes(0.0, 800.0, 0.0, 28.0, &titles, &mut |s: &str| approx(s.chars().count() as f32));
        assert_eq!(b.len(), 3);
        assert_eq!(b[0].rect.l, 0.0);
        assert!(b[0].rect.r <= b[1].rect.l + 0.01);
        assert!(b[0].close.l >= b[0].rect.l + 12.0);
        assert!(plus.l >= b[2].rect.r && plus.r <= 800.0);
        assert!(b.iter().all(|x| x.rect.r - x.rect.l >= TAB_MIN_W));

        // Ten tabs of "empty" fit a 1404 DIP pane at their natural width.
        let ten: Vec<String> = vec!["empty".to_string(); 10];
        let (b, plus) = tab_boxes(0.0, 1404.0, 0.0, 28.0, &ten, &mut |s: &str| approx(s.chars().count() as f32));
        assert_eq!(b.len(), 10);
        assert!(plus.r <= 1404.0);
        assert!(b[9].rect.r <= 1404.0 - PLUS_W + 0.01);

        // Too many tabs shrink; tabs beyond the strip are dropped, not drawn
        // outside the pane.
        let many: Vec<String> = vec!["a long folder name".to_string(); 30];
        let (b, _) = tab_boxes(0.0, 400.0, 0.0, 28.0, &many, &mut |s: &str| approx(s.chars().count() as f32));
        assert!(b.len() < 30);
        assert!(b.iter().all(|x| x.rect.r <= 400.0));
    }

    #[test]
    fn crumbs_fit_and_drop_leading_segments() {
        let (c, ell) = crumb_boxes(0.0, 800.0, 0.0, 28.0, "D:\\Work\\Sub\\Deep", &mut |s: &str| approx(s.chars().count() as f32));
        assert!(!ell);
        assert_eq!(c.len(), 4);
        assert_eq!(c[0].label, "D:");
        assert_eq!(c[0].target, "D:\\");
        assert_eq!(c[3].target, "D:\\Work\\Sub\\Deep");
        assert!(c.windows(2).all(|w| w[0].rect.r < w[1].rect.l));

        let (c, ell) = crumb_boxes(0.0, 160.0, 0.0, 28.0, "D:\\VeryLongFolderName\\AnotherLongOne\\End", &mut |s: &str| approx(s.chars().count() as f32));
        assert!(ell);
        assert!(c.last().unwrap().label == "End");
        assert!(c.iter().all(|x| x.rect.r <= 160.0 - PAD + 0.01));
    }

    #[test]
    fn search_box_sits_at_the_right_end_without_changing_pane_heights() {
        let l = pane_layout(0.0, 1600.0, 0.0, 1000.0);
        let sb = search_box(&l);
        assert_eq!(sb.r, 1600.0 - PAD);
        assert_eq!(sb.r - sb.l, 260.0); // clamped to 260 DIP
        assert_eq!(sb.t, l.address_top + 3.0);
        assert_eq!(sb.b, l.address_bottom - 4.0);
        let ab = address_box(&l);
        assert_eq!(ab.l, PAD);
        assert!(ab.r <= sb.l - 4.0 + 0.01);
        // The vertical band is unchanged: still 37 visible rows at 1600x1000.
        assert_eq!(visible_rows_in(&l), 37);
        // Narrow pane: 38% of the pane width, at least 120 DIP when it fits.
        let narrow = pane_layout(0.0, 420.0, 0.0, 700.0);
        let ns = search_box(&narrow);
        assert!((ns.r - ns.l - 420.0 * 0.38).abs() < 0.01);
        assert!(address_box(&narrow).r <= ns.l - 4.0 + 0.01);
        let tiny = pane_layout(0.0, 120.0, 0.0, 200.0);
        let ts = search_box(&tiny);
        assert!(ts.l >= PAD - 0.01 && ts.r <= 120.0 - PAD + 0.01);
    }

    #[test]
    fn sidebar_rows_order_and_hit_test() {
        let mut sb = Sidebar::new();
        sb.apply(crate::sidebar::SidebarData {
            pins: vec![SidebarPin { label: "Desktop".into(), path: "C:\\Users\\u\\Desktop".into() }],
            drives: vec![
                SidebarDrive { label: "OS (C:)".into(), free_text: "100 GB free".into(), path: "C:\\".into() },
                SidebarDrive { label: "Data (D:)".into(), free_text: "50 GB free".into(), path: "D:\\".into() },
            ],
            cloud: Vec::new(),
            network: Vec::new(),
            libraries: vec![SidebarPin { label: "Documents".into(), path: "C:\\Users\\u\\Documents".into() }],
        });
        let r = sidebar_rect(1600.0, 1000.0, 0.0);
        let rows = sidebar_rows(r, &sb);
        let kinds: Vec<SidebarRowKind> = rows.iter().map(|x| x.kind).collect();
        assert_eq!(
            kinds,
            vec![
                SidebarRowKind::Home,
                SidebarRowKind::Shelf,
                SidebarRowKind::Tags,
                SidebarRowKind::Workspaces,
                SidebarRowKind::Convert,
                SidebarRowKind::GroupBy,
                SidebarRowKind::ZipEdit,
                SidebarRowKind::NetworkTree,
                SidebarRowKind::ShellFolders,
                SidebarRowKind::HeaderQuickAccess,
                SidebarRowKind::Pin(0),
                SidebarRowKind::HeaderLibraries,
                SidebarRowKind::Library(0),
                SidebarRowKind::ThisPc,
                SidebarRowKind::Drive(0),
                SidebarRowKind::Drive(1),
                SidebarRowKind::Network,
                SidebarRowKind::MapNetwork,
                SidebarRowKind::RecycleBin,
                SidebarRowKind::ControlPanel,
                SidebarRowKind::Updates,
                SidebarRowKind::Settings,
                SidebarRowKind::VaultHeader,
            ]
        );
        assert_eq!(rows[13].label, "\u{25BE} This PC");
        assert_eq!(rows[14].detail, "100 GB free");
        let hit = sidebar_hit(&rows, 20.0, rows[14].rect.t + 4.0);
        assert_eq!(hit, Some(SidebarRowKind::Drive(0)));
        assert_eq!(sidebar_hit(&rows, 20.0, rows[0].rect.t + 4.0), Some(SidebarRowKind::Home));
        assert_eq!(sidebar_hit(&rows, 20.0, r.b - 2.0), None);
        // Collapsed "This PC": the drives disappear from the sidebar.
        sb.drives_open = false;
        let rows = sidebar_rows(r, &sb);
        let kinds: Vec<SidebarRowKind> = rows.iter().map(|x| x.kind).collect();
        assert_eq!(
            kinds,
            vec![
                SidebarRowKind::Home,
                SidebarRowKind::Shelf,
                SidebarRowKind::Tags,
                SidebarRowKind::Workspaces,
                SidebarRowKind::Convert,
                SidebarRowKind::GroupBy,
                SidebarRowKind::ZipEdit,
                SidebarRowKind::NetworkTree,
                SidebarRowKind::ShellFolders,
                SidebarRowKind::HeaderQuickAccess,
                SidebarRowKind::Pin(0),
                SidebarRowKind::HeaderLibraries,
                SidebarRowKind::Library(0),
                SidebarRowKind::ThisPc,
                SidebarRowKind::Network,
                SidebarRowKind::MapNetwork,
                SidebarRowKind::RecycleBin,
                SidebarRowKind::ControlPanel,
                SidebarRowKind::Updates,
                SidebarRowKind::Settings,
                SidebarRowKind::VaultHeader,
            ]
        );
        assert_eq!(rows[13].label, "\u{25B8} This PC");
    }
}
