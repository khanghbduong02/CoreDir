//! List state for one pane: the row arena, sort order, scroll position,
//! selection and keyboard navigation. No Win32 calls; the app feeds input
//! events in and draws the state through the scene builder.

use crate::format::{fmt_size, fmt_thousands};
use coredir_core::{RowArena, SortSpec};
use std::fmt::Write as _;
use std::time::{Duration, Instant};

/// How long type-to-select remembers its prefix.
const TYPE_TIMEOUT: Duration = Duration::from_millis(800);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LoadState {
    /// No folder open (interactive start without a folder).
    None,
    /// Reading a folder on the worker.
    Loading,
    /// A sort request runs on the worker; the last frame stays on screen.
    Sorting,
    Ready,
    Error(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Nav {
    Up,
    Down,
    PageUp,
    PageDown,
    Home,
    End,
}

pub struct ListState {
    pub arena: RowArena,
    /// Folder being shown or read (display path).
    pub folder: Option<String>,
    pub load: LoadState,
    pub sort: SortSpec,
    /// First visible sorted position.
    pub top: usize,
    /// Selected storage row indexes, ascending and unique.
    pub sel: Vec<u32>,
    /// Storage row index of the focused row (keyboard cursor).
    pub focus: Option<u32>,
    /// Storage row index where a Shift range starts.
    pub anchor: Option<u32>,
    type_buf: String,
    type_deadline: Option<Instant>,
}

impl Default for ListState {
    fn default() -> Self {
        Self::new()
    }
}

impl ListState {
    pub fn new() -> Self {
        Self {
            arena: RowArena::new(),
            folder: None,
            load: LoadState::None,
            sort: SortSpec::default(),
            top: 0,
            sel: Vec::new(),
            focus: None,
            anchor: None,
            type_buf: String::new(),
            type_deadline: None,
        }
    }

    pub fn rows(&self) -> usize {
        self.arena.len()
    }

    pub fn is_row_selected(&self, row: u32) -> bool {
        self.sel.binary_search(&row).is_ok()
    }

    /// Start reading `folder`: the old rows are gone and the selection resets.
    pub fn begin_load(&mut self, folder: String) {
        self.folder = Some(folder);
        self.load = LoadState::Loading;
        self.top = 0;
        self.sel.clear();
        self.focus = None;
        self.anchor = None;
        self.type_buf.clear();
        self.type_deadline = None;
    }

    /// Adopt a newly read folder (selection and scroll reset).
    pub fn adopt_open(&mut self, arena: RowArena, error: Option<String>, rows_visible: usize) {
        self.arena = arena;
        self.top = 0;
        self.sel.clear();
        self.focus = None;
        self.anchor = None;
        self.type_buf.clear();
        self.type_deadline = None;
        self.load = match error {
            Some(e) => LoadState::Error(e),
            None => LoadState::Ready,
        };
        self.clamp_top(rows_visible);
    }

    /// Adopt a re-sorted arena. Selection, focus and scroll survive because
    /// they are storage row indexes, not display positions.
    pub fn adopt_sort(&mut self, arena: RowArena, rows_visible: usize) {
        self.arena = arena;
        self.load = LoadState::Ready;
        self.clamp_top(rows_visible);
    }

    pub fn begin_sort(&mut self) {
        self.load = LoadState::Sorting;
    }

    /// Show an already loaded list (tab switch to a tab on the same folder):
    /// scroll to `top`, clear the selection and the type buffer.
    pub fn reset_view(&mut self, top: usize, rows_visible: usize) {
        self.top = top;
        self.sel.clear();
        self.focus = None;
        self.anchor = None;
        self.type_buf.clear();
        self.type_deadline = None;
        self.clamp_top(rows_visible);
    }

    /// Back to the empty state (blank tab, no folder).
    pub fn reset_none(&mut self) {
        self.arena = RowArena::new();
        self.folder = None;
        self.load = LoadState::None;
        self.top = 0;
        self.sel.clear();
        self.focus = None;
        self.anchor = None;
        self.type_buf.clear();
        self.type_deadline = None;
    }

    /// Refresh: keep the selection, focus and anchor on the rows whose names
    /// still exist in the new arena. Names that are gone are dropped.
    pub fn restore_keep(&mut self, keep: &KeepSel) {
        self.sel.clear();
        let mut focus = None;
        let mut anchor = None;
        if !keep.names.is_empty() {
            for pos in 0..self.arena.len() {
                let row = self.arena.row_at(pos);
                let name = self.arena.name(row as usize);
                if keep.names.binary_search_by(|n| n.as_str().cmp(name)).is_ok() {
                    self.sel.push(row);
                }
                if let Some(f) = &keep.focus {
                    if f.as_str() == name {
                        focus = Some(row);
                    }
                }
                if let Some(a) = &keep.anchor {
                    if a.as_str() == name {
                        anchor = Some(row);
                    }
                }
            }
        }
        self.sel.sort_unstable();
        self.focus = focus;
        self.anchor = anchor;
    }

    pub fn clamp_top(&mut self, rows_visible: usize) {
        let max_top = self.arena.len().saturating_sub(rows_visible.max(1));
        if self.top > max_top {
            self.top = max_top;
        }
    }

    /// Display position of a storage row index in the current order.
    pub fn pos_of(&self, row: u32) -> Option<usize> {
        self.arena.order().iter().position(|&r| r == row)
    }

    fn ensure_visible(&mut self, pos: usize, rows_visible: usize) {
        let visible = rows_visible.max(1);
        if pos < self.top {
            self.top = pos;
        } else if pos >= self.top + visible {
            self.top = pos + 1 - visible;
        }
        self.clamp_top(rows_visible);
    }

    pub fn select_only(&mut self, row: u32) {
        self.sel.clear();
        self.sel.push(row);
        self.focus = Some(row);
        self.anchor = Some(row);
    }

    pub fn toggle(&mut self, row: u32) {
        match self.sel.binary_search(&row) {
            Ok(i) => {
                self.sel.remove(i);
            }
            Err(i) => {
                self.sel.insert(i, row);
            }
        }
        self.anchor = Some(row);
        self.focus = if self.is_row_selected(row) {
            Some(row)
        } else {
            self.sel.first().copied()
        };
    }

    /// Select the display range from `anchor_row` to `target_row` (inclusive).
    pub fn select_range(&mut self, anchor_row: u32, target_row: u32) {
        let (Some(pa), Some(pt)) = (self.pos_of(anchor_row), self.pos_of(target_row)) else {
            self.select_only(target_row);
            return;
        };
        let (lo, hi) = if pa <= pt { (pa, pt) } else { (pt, pa) };
        self.sel.clear();
        for pos in lo..=hi {
            self.sel.push(self.arena.row_at(pos));
        }
        self.sel.sort_unstable();
        self.sel.dedup();
        self.focus = Some(target_row);
        // The anchor stays where the Shift range started.
    }

    pub fn select_all(&mut self) {
        let n = self.arena.len();
        self.sel.clear();
        if n == 0 {
            self.focus = None;
            self.anchor = None;
            return;
        }
        self.sel.extend(0..n as u32);
        if self.focus.is_none() {
            self.focus = Some(self.arena.row_at(self.top.min(n - 1)));
        }
        // A later Shift+click extends from the focus row, not an old anchor.
        self.anchor = self.focus;
    }

    pub fn clear_selection(&mut self) {
        self.sel.clear();
        self.focus = None;
        self.anchor = None;
    }

    /// Mouse click at a display position. `pos = None` means the empty area
    /// below the last row (clears the selection unless Ctrl/Shift is held).
    pub fn click(&mut self, pos: Option<usize>, ctrl: bool, shift: bool) {
        let Some(pos) = pos.filter(|&p| p < self.arena.len()) else {
            if !ctrl && !shift {
                self.clear_selection();
            }
            return;
        };
        let row = self.arena.row_at(pos);
        if shift {
            match self.anchor {
                Some(a) => self.select_range(a, row),
                None => self.select_only(row),
            }
        } else if ctrl {
            self.toggle(row);
        } else {
            self.select_only(row);
        }
    }

    /// Keyboard move. With `extend` (Shift) the selection becomes the display
    /// range from the anchor to the new focus row.
    pub fn nav(&mut self, nav: Nav, extend: bool, rows_visible: usize) -> bool {
        let total = self.arena.len();
        if total == 0 {
            return false;
        }
        let visible = rows_visible.max(1);
        let last = total - 1;
        let target = match self.focus.and_then(|r| self.pos_of(r)) {
            Some(cur) => match nav {
                Nav::Up => cur.saturating_sub(1),
                Nav::Down => (cur + 1).min(last),
                Nav::PageUp => cur.saturating_sub(visible),
                Nav::PageDown => (cur + visible).min(last),
                Nav::Home => 0,
                Nav::End => last,
            },
            // No focus yet: Down/Home/PageUp start at the first visible row,
            // Up/End at the last row, PageDown one page below the top.
            None => match nav {
                Nav::Up | Nav::End => last,
                Nav::PageDown => (self.top + visible).min(last),
                Nav::Down | Nav::Home | Nav::PageUp => self.top.min(last),
            },
        };
        let row = self.arena.row_at(target);
        if extend {
            match self.anchor {
                Some(a) => self.select_range(a, row),
                None => self.select_only(row),
            }
        } else {
            self.select_only(row);
        }
        self.ensure_visible(target, rows_visible);
        true
    }

    /// Marquee: select the rows at display positions `first..=last` (plus
    /// `base` when the drag is additive). Returns true when the selection
    /// changed.
    pub fn select_band(&mut self, first: usize, last: usize, additive: bool, base: &[u32]) -> bool {
        let total = self.arena.len();
        let mut sel: Vec<u32> = if additive { base.to_vec() } else { Vec::new() };
        if total > 0 && first <= last && first < total {
            let end = last.min(total - 1);
            for pos in first..=end {
                sel.push(self.arena.row_at(pos));
            }
        }
        sel.sort_unstable();
        sel.dedup();
        if sel == self.sel {
            return false;
        }
        self.sel = sel;
        if additive {
            if self.focus.is_none() {
                self.focus = self.sel.first().copied();
            }
        } else {
            self.focus = if first < total { Some(self.arena.row_at(first)) } else { None };
            self.anchor = self.focus;
        }
        true
    }

    /// Type-to-select: extend the prefix and jump to the next name that starts
    /// with it (case-insensitive), wrapping around. A repeated key cycles
    /// through matches. Returns true when the selection moved.
    pub fn type_select(&mut self, ch: char, now: Instant, rows_visible: usize) -> bool {
        if ch.is_control() || self.arena.is_empty() {
            return false;
        }
        let expired = self.type_deadline.map_or(true, |d| now >= d);
        if expired {
            self.type_buf.clear();
        }
        for lc in ch.to_lowercase() {
            self.type_buf.push(lc);
        }
        self.type_deadline = Some(now + TYPE_TIMEOUT);
        let total = self.arena.len();
        let start = match self.focus.and_then(|r| self.pos_of(r)) {
            Some(p) => (p + 1) % total,
            None => self.top.min(total - 1),
        };
        for k in 0..total {
            let pos = (start + k) % total;
            let row = self.arena.row_at(pos);
            if prefix_matches(self.arena.name(row as usize), &self.type_buf) {
                self.select_only(row);
                self.ensure_visible(pos, rows_visible);
                return true;
            }
        }
        false
    }

    pub fn clear_type_buf(&mut self) {
        self.type_buf.clear();
        self.type_deadline = None;
    }

    /// Status bar text: item count, selected count and total size of the
    /// selected files.
    pub fn status_left(&self, out: &mut String) {
        out.clear();
        match &self.load {
            LoadState::None => {
                out.push_str("No folder open");
                return;
            }
            LoadState::Loading => {
                out.push_str("Reading folder...");
                return;
            }
            LoadState::Error(_) => {
                out.push_str("Cannot open folder");
                return;
            }
            LoadState::Sorting | LoadState::Ready => {}
        }
        if self.load == LoadState::Sorting && self.arena.is_empty() {
            // The worker owns the row list while it sorts; old row indexes are stale.
            out.push_str("Sorting...");
            return;
        }
        let n = self.arena.len();
        fmt_thousands(n, out);
        out.push_str(if n == 1 { " item" } else { " items" });
        if !self.sel.is_empty() {
            let _ = write!(out, "  |  {} selected  |  ", self.sel.len());
            fmt_size(self.selected_bytes(), out);
        }
    }

    /// Total size of the selected files (folders count as 0).
    pub fn selected_bytes(&self) -> u64 {
        self.sel
            .iter()
            .filter(|&&r| (r as usize) < self.arena.len())
            .map(|&r| {
                let m = self.arena.meta(r as usize);
                if m.is_dir() {
                    0
                } else {
                    m.size
                }
            })
            .sum()
    }
}

/// Selection remembered across a refresh: the selected names (sorted by
/// bytes) and the focused / anchor names. Captured before the reload because
/// the old arena (and its row indexes) is gone afterwards.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct KeepSel {
    pub names: Vec<String>,
    pub focus: Option<String>,
    pub anchor: Option<String>,
}

impl KeepSel {
    pub fn capture(list: &ListState) -> Self {
        let mut names: Vec<String> = list
            .sel
            .iter()
            .map(|&r| list.arena.name(r as usize).to_string())
            .collect();
        names.sort_unstable();
        names.dedup();
        let focus = list.focus.map(|r| list.arena.name(r as usize).to_string());
        let anchor = list.anchor.map(|r| list.arena.name(r as usize).to_string());
        Self { names, focus, anchor }
    }
}

fn prefix_matches(name: &str, prefix_lower: &str) -> bool {
    let mut name_chars = name.chars();
    for p in prefix_lower.chars() {
        let Some(c) = name_chars.next() else {
            return false;
        };
        let lc = c.to_lowercase().next().unwrap_or(c);
        if lc != p {
            return false;
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use coredir_core::{RowArena, SortKey, FLAG_DIR};

    fn arena() -> RowArena {
        // Deliberately unsorted names; display order after name sort:
        // 0 alpha.txt (10 B), 1 beta.txt (30 B), 2 docs (dir), 3 gamma.txt (20 B), 4 zebra.txt (5 B)
        let mut a = RowArena::new();
        a.push("gamma.txt", 20, 0, 0);
        a.push("zebra.txt", 5, 0, 0);
        a.push("beta.txt", 30, 0, 0);
        a.push("docs", 0, 0, FLAG_DIR);
        a.push("alpha.txt", 10, 0, 0);
        a.sort(SortSpec::default());
        a
    }

    fn ready() -> ListState {
        let mut l = ListState::new();
        l.begin_load("D:\\work".into());
        l.adopt_open(arena(), None, 3);
        l
    }

    fn selected_names(l: &ListState) -> Vec<&str> {
        let mut v: Vec<&str> = l.sel.iter().map(|&r| l.arena.name(r as usize)).collect();
        v.sort_unstable();
        v
    }

    #[test]
    fn click_ctrl_shift_and_select_all() {
        let mut l = ready();
        let order: Vec<&str> = l.arena.order().iter().map(|&r| l.arena.name(r as usize)).collect();
        assert_eq!(order, ["docs", "alpha.txt", "beta.txt", "gamma.txt", "zebra.txt"]);

        l.click(Some(1), false, false);
        assert_eq!(selected_names(&l), ["alpha.txt"]);

        l.click(Some(3), false, true);
        assert_eq!(selected_names(&l), ["alpha.txt", "beta.txt", "gamma.txt"]);

        // Shift+click upwards keeps the anchor.
        l.click(Some(2), false, true);
        assert_eq!(selected_names(&l), ["alpha.txt", "beta.txt"]);

        l.click(Some(0), true, false);
        assert_eq!(selected_names(&l), ["alpha.txt", "beta.txt", "docs"]);

        l.click(Some(0), true, false);
        assert_eq!(selected_names(&l), ["alpha.txt", "beta.txt"]);

        l.click(None, false, false);
        assert!(l.sel.is_empty());

        l.select_all();
        assert_eq!(l.sel.len(), 5);
        assert_eq!(l.focus, Some(l.arena.row_at(l.top.min(4))));
        assert_eq!(l.anchor, l.focus);
    }

    #[test]
    fn keyboard_navigation_and_shift_range() {
        let mut l = ready();
        assert!(l.nav(Nav::Down, false, 3));
        // No focus yet: starts at the top row.
        assert_eq!(selected_names(&l), ["docs"]);
        assert_eq!(l.top, 0);

        l.nav(Nav::Down, false, 3);
        l.nav(Nav::Down, false, 3);
        assert_eq!(selected_names(&l), ["beta.txt"]);
        assert_eq!(l.top, 0); // the third row is still visible

        l.nav(Nav::Down, true, 3);
        assert_eq!(selected_names(&l), ["beta.txt", "gamma.txt"]);

        l.nav(Nav::End, false, 3);
        assert_eq!(selected_names(&l), ["zebra.txt"]);
        assert_eq!(l.top, 2);

        l.nav(Nav::Home, false, 3);
        assert_eq!(selected_names(&l), ["docs"]);
        assert_eq!(l.top, 0);

        l.nav(Nav::PageDown, false, 3);
        assert_eq!(selected_names(&l), ["gamma.txt"]);
    }

    #[test]
    fn selection_is_row_indexes_and_survives_sort() {
        let mut l = ready();
        l.click(Some(1), false, false); // alpha.txt
        let row = l.focus.unwrap();
        let mut sorted = arena();
        // Re-sort by size descending; rows keep their storage indexes.
        sorted.sort(SortSpec { key: SortKey::Size, descending: true, folders_first: true });
        l.begin_sort();
        l.adopt_sort(sorted, 3);
        assert_eq!(l.sel, vec![row]);
        assert_eq!(l.arena.name(row as usize), "alpha.txt");
        assert_eq!(l.status_left_line(), "5 items  |  1 selected  |  10 B");
    }

    #[test]
    fn type_to_select_matches_prefix_and_cycles() {
        let mut l = ready();
        let t0 = Instant::now();
        assert!(l.type_select('b', t0, 3));
        assert_eq!(selected_names(&l), ["beta.txt"]);
        // Typing more letters narrows the prefix ("be").
        assert!(l.type_select('e', t0, 3));
        assert_eq!(selected_names(&l), ["beta.txt"]);
        // Same single letter after the timeout cycles to the next match.
        let t1 = t0 + Duration::from_secs(1);
        assert!(l.type_select('a', t1, 3));
        assert_eq!(selected_names(&l), ["alpha.txt"]);
        // "a" again within the timeout becomes "aa": no match, selection stays.
        assert!(!l.type_select('a', t1, 3));
        assert_eq!(selected_names(&l), ["alpha.txt"]);
    }

    #[test]
    fn marquee_band_selects_rows_and_adds_with_ctrl() {
        let mut l = ready();
        let base = Vec::new();
        assert!(l.select_band(1, 2, false, &base));
        assert_eq!(selected_names(&l), ["alpha.txt", "beta.txt"]);
        assert!(!l.select_band(1, 2, false, &base)); // unchanged
        let base = l.sel.clone();
        assert!(l.select_band(0, 0, true, &base));
        assert_eq!(selected_names(&l), ["alpha.txt", "beta.txt", "docs"]);
        assert!(l.select_band(3, 99, false, &base)); // clamps to the last row
        assert_eq!(selected_names(&l), ["gamma.txt", "zebra.txt"]);
    }

    #[test]
    fn status_bar_counts_and_sizes() {
        let mut l = ListState::new();
        let mut s = String::new();
        l.status_left(&mut s);
        assert_eq!(s, "No folder open");

        l.begin_load("D:\\work".into());
        l.status_left(&mut s);
        assert_eq!(s, "Reading folder...");

        l.adopt_open(arena(), None, 3);
        l.status_left(&mut s);
        assert_eq!(s, "5 items");

        l.click(Some(0), false, false); // docs (folder: 0 B)
        l.status_left(&mut s);
        assert_eq!(s, "5 items  |  1 selected  |  0 B");

        l.click(Some(1), true, false); // Ctrl+click adds alpha.txt (10 B)
        l.click(Some(4), true, false); // Ctrl+click adds zebra.txt (5 B)
        l.status_left(&mut s);
        assert_eq!(s, "5 items  |  3 selected  |  15 B");

        l.adopt_open(RowArena::new(), Some("Access is denied".into()), 3);
        l.status_left(&mut s);
        assert_eq!(s, "Cannot open folder");
    }

    #[test]
    fn refresh_keeps_selection_by_name_and_drops_missing_rows() {
        let mut l = ready();
        l.click(Some(1), false, false); // alpha.txt
        l.click(Some(3), false, true); // + beta.txt, gamma.txt (anchor alpha.txt)
        let keep = KeepSel::capture(&l);
        assert_eq!(keep.names, vec!["alpha.txt", "beta.txt", "gamma.txt"]);
        assert_eq!(keep.focus.as_deref(), Some("gamma.txt"));
        assert_eq!(keep.anchor.as_deref(), Some("alpha.txt"));

        // New arena: beta.txt is gone, a new file appeared, the order is a
        // fresh name sort (rows are renumbered).
        let mut fresh = RowArena::new();
        fresh.push("zebra.txt", 5, 0, 0);
        fresh.push("alpha.txt", 10, 0, 0);
        fresh.push("gamma.txt", 20, 0, 0);
        fresh.push("new.txt", 1, 0, 0);
        fresh.sort(SortSpec::default());
        l.begin_load("D:\\work".into());
        l.adopt_open(fresh, None, 3);
        assert!(l.sel.is_empty()); // adopt_open resets
        l.restore_keep(&keep);
        assert_eq!(selected_names(&l), ["alpha.txt", "gamma.txt"]);
        assert_eq!(l.arena.name(l.focus.unwrap() as usize), "gamma.txt");
        assert_eq!(l.arena.name(l.anchor.unwrap() as usize), "alpha.txt");
        assert!(l.pos_of(l.focus.unwrap()).is_some());

        // Focus and anchor gone too.
        let mut keep2 = keep.clone();
        keep2.focus = Some("beta.txt".into());
        keep2.anchor = Some("missing.txt".into());
        keep2.names = vec!["beta.txt".into()];
        l.restore_keep(&keep2);
        assert!(l.sel.is_empty());
        assert_eq!(l.focus, None);
        assert_eq!(l.anchor, None);
    }

    #[test]
    fn reset_view_and_reset_none() {
        let mut l = ready();
        l.click(Some(1), false, false);
        l.nav(Nav::End, false, 3);
        assert_eq!(l.top, 2);
        l.reset_view(4, 3); // clamped to rows - visible = 2
        assert!(l.sel.is_empty());
        assert_eq!(l.focus, None);
        assert_eq!(l.top, 2);
        l.reset_view(1, 3);
        assert_eq!(l.top, 1);
        l.reset_none();
        assert_eq!(l.load, LoadState::None);
        assert_eq!(l.folder, None);
        assert_eq!(l.rows(), 0);
        assert_eq!(l.top, 0);
    }

    #[test]
    fn one_item_is_singular() {
        let mut l = ListState::new();
        let mut a = RowArena::new();
        a.push("only.txt", 0, 0, 0);
        l.adopt_open(a, None, 3);
        let mut s = String::new();
        l.status_left(&mut s);
        assert_eq!(s, "1 item");
    }

    impl ListState {
        fn status_left_line(&self) -> String {
            let mut s = String::new();
            self.status_left(&mut s);
            s
        }
    }
}
