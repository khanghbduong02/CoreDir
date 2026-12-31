//! Tabs, per-tab history, the recent-folder list and the small text editor
//! used by the address bar and tab rename. Pure logic, no Win32 calls.
//!
//! A tab does not own rows: it keeps its folder, sort order, scroll position,
//! title and history. One list (the pane's `ListState`) shows the active tab.

use coredir_core::path::{last_component, parent_folder, trim_folder};
use coredir_core::SortSpec;

/// Maximum entries kept in a tab's back or forward history.
pub const HISTORY_CAP: usize = 50;
/// Maximum folders kept in the recent-folder list (address bar suggestions).
pub const RECENT_CAP: usize = 30;
/// Maximum suggestions shown under the address bar.
pub const SUGGESTION_LIMIT: usize = 8;

#[derive(Clone, Debug, PartialEq)]
pub struct Tab {
    /// Folder shown by this tab (display path); `None` = blank tab.
    pub folder: Option<String>,
    pub sort: SortSpec,
    /// Saved scroll position (first visible sorted row).
    pub top: usize,
    /// Custom title from a tab rename; `None` = derived from the folder.
    pub title: Option<String>,
    /// Folders to go back to; the last one is the nearest.
    pub back: Vec<String>,
    /// Folders to go forward to; the last one is the nearest.
    pub forward: Vec<String>,
}

impl Tab {
    pub fn new(folder: Option<String>, sort: SortSpec) -> Self {
        Self { folder, sort, top: 0, title: None, back: Vec::new(), forward: Vec::new() }
    }

    /// Title from the folder path ("work" for `D:\work`, "C:" for `C:\`).
    pub fn default_title(&self) -> String {
        self.folder
            .as_deref()
            .and_then(last_component)
            .unwrap_or_else(|| "New tab".to_string())
    }

    pub fn display_title(&self) -> String {
        match &self.title {
            Some(t) => t.clone(),
            None => self.default_title(),
        }
    }

    /// Navigate to `folder` as a new step: the old folder goes to the back
    /// history and the forward history is cleared. Navigating to the folder
    /// that is already shown changes nothing (the caller decides whether to
    /// reload). Returns true when the folder changed.
    pub fn navigate_to(&mut self, folder: &str) -> bool {
        let folder = trim_folder(folder);
        if self.folder.as_deref() == Some(folder.as_str()) {
            return false;
        }
        if let Some(cur) = self.folder.replace(folder) {
            self.back.push(cur);
            if self.back.len() > HISTORY_CAP {
                self.back.remove(0);
            }
        }
        self.forward.clear();
        self.top = 0;
        true
    }

    pub fn can_back(&self) -> bool {
        !self.back.is_empty()
    }

    pub fn can_forward(&self) -> bool {
        !self.forward.is_empty()
    }

    /// Step back in history and return the folder to open.
    pub fn back(&mut self) -> Option<String> {
        let target = self.back.pop()?;
        if let Some(cur) = self.folder.replace(target.clone()) {
            if cur != target {
                self.forward.push(cur);
                if self.forward.len() > HISTORY_CAP {
                    self.forward.remove(0);
                }
            }
        }
        self.top = 0;
        Some(target)
    }

    /// Step forward in history and return the folder to open.
    pub fn forward(&mut self) -> Option<String> {
        let target = self.forward.pop()?;
        if let Some(cur) = self.folder.replace(target.clone()) {
            if cur != target {
                self.back.push(cur);
                if self.back.len() > HISTORY_CAP {
                    self.back.remove(0);
                }
            }
        }
        self.top = 0;
        Some(target)
    }

    /// Go to the parent folder (a new navigation: it is added to the back
    /// history and clears the forward history). `None` at a root.
    pub fn up(&mut self) -> Option<String> {
        let cur = self.folder.clone()?;
        let parent = parent_folder(&cur)?;
        self.navigate_to(&parent);
        Some(parent)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CloseResult {
    /// The closed tab was the only one; `tabs` is empty now.
    pub was_last: bool,
    /// The active tab changed and the pane must sync its list to it.
    pub active_changed: bool,
}

/// The tab strip of one pane.
#[derive(Clone, Debug)]
pub struct Tabs {
    pub tabs: Vec<Tab>,
    pub active: usize,
}

impl Tabs {
    pub fn new(folder: Option<String>, sort: SortSpec) -> Self {
        Self { tabs: vec![Tab::new(folder, sort)], active: 0 }
    }

    pub fn len(&self) -> usize {
        self.tabs.len()
    }

    pub fn is_empty(&self) -> bool {
        self.tabs.is_empty()
    }

    pub fn active(&self) -> &Tab {
        &self.tabs[self.active]
    }

    pub fn active_mut(&mut self) -> &mut Tab {
        &mut self.tabs[self.active]
    }

    /// New tab after the active one: same folder and sort, top 0, no history
    /// and no custom title. Becomes the active tab. Returns its index.
    pub fn new_tab(&mut self) -> usize {
        let cur = self.active().clone();
        let tab = Tab::new(cur.folder, cur.sort);
        let idx = self.active + 1;
        self.tabs.insert(idx, tab);
        self.active = idx;
        idx
    }

    /// Duplicate the active tab after it: folder, sort, scroll position,
    /// title and history are copied. Becomes the active tab. Returns its index.
    pub fn duplicate(&mut self) -> usize {
        let copy = self.active().clone();
        let idx = self.active + 1;
        self.tabs.insert(idx, copy);
        self.active = idx;
        idx
    }

    /// Close tab `idx`. The active tab stays the same unless the active tab
    /// itself was closed (then the next tab to the right, or the new last
    /// tab, becomes active).
    pub fn close(&mut self, idx: usize) -> CloseResult {
        if idx >= self.tabs.len() {
            return CloseResult { was_last: false, active_changed: false };
        }
        let was_active = idx == self.active;
        self.tabs.remove(idx);
        if self.tabs.is_empty() {
            self.active = 0;
            return CloseResult { was_last: true, active_changed: true };
        }
        if idx < self.active {
            self.active -= 1;
        } else if was_active {
            self.active = self.active.min(self.tabs.len() - 1);
        }
        CloseResult { was_last: false, active_changed: was_active }
    }

    /// Rename tab `idx`: an empty name or the folder-derived default clears
    /// the custom title.
    pub fn rename(&mut self, idx: usize, name: &str) {
        if idx >= self.tabs.len() {
            return;
        }
        let t = &mut self.tabs[idx];
        let name = name.trim();
        if name.is_empty() || name == t.default_title() {
            t.title = None;
        } else {
            t.title = Some(name.to_string());
        }
    }

    /// Move a tab from `from` to `to` (both clamped to the strip). The active
    /// tab stays the same tab. Returns true when the order changed.
    pub fn move_tab(&mut self, from: usize, to: usize) -> bool {
        let n = self.tabs.len();
        if n < 2 || from >= n {
            return false;
        }
        let to = to.min(n - 1);
        if from == to {
            return false;
        }
        let active = self.active;
        let tab = self.tabs.remove(from);
        self.tabs.insert(to, tab);
        self.active = if active == from {
            to
        } else if from < active && to >= active {
            active - 1
        } else if from > active && to <= active {
            active + 1
        } else {
            active
        };
        true
    }

    /// Make tab `idx` active. Returns true when the active tab changed.
    pub fn select(&mut self, idx: usize) -> bool {
        if idx < self.tabs.len() && idx != self.active {
            self.active = idx;
            true
        } else {
            false
        }
    }

    pub fn next(&mut self) -> bool {
        if self.tabs.len() < 2 {
            return false;
        }
        self.active = (self.active + 1) % self.tabs.len();
        true
    }

    pub fn prev(&mut self) -> bool {
        if self.tabs.len() < 2 {
            return false;
        }
        self.active = (self.active + self.tabs.len() - 1) % self.tabs.len();
        true
    }

    /// Move the active tab one place left (dir < 0) or right (dir > 0).
    pub fn shift_active(&mut self, dir: i32) -> bool {
        let n = self.tabs.len();
        if n < 2 || dir == 0 {
            return false;
        }
        let to = if dir < 0 { self.active.saturating_sub(1) } else { (self.active + 1).min(n - 1) };
        self.move_tab(self.active, to)
    }

    /// Replace the strip with one blank tab (used when the last tab of a
    /// single pane is closed).
    pub fn reset_blank(&mut self, sort: SortSpec) {
        self.tabs = vec![Tab::new(None, sort)];
        self.active = 0;
    }
}

/// Session folder history used for address bar suggestions, newest first.
#[derive(Clone, Debug, Default)]
pub struct Recent {
    pub folders: Vec<String>,
}

impl Recent {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add(&mut self, folder: &str) {
        let f = trim_folder(folder);
        if f.is_empty() {
            return;
        }
        if let Some(i) = self.folders.iter().position(|x| x == &f) {
            self.folders.remove(i);
        }
        self.folders.insert(0, f);
        self.folders.truncate(RECENT_CAP);
    }

    /// Suggestions for typed text, newest first within each group: folders
    /// whose path starts with the text, then folders whose name (last
    /// component) starts with it, then folders that contain it anywhere.
    /// Empty text shows the most recent folders.
    pub fn suggest(&self, typed: &str, limit: usize) -> Vec<String> {
        let t = typed.trim();
        if t.is_empty() {
            return self.folders.iter().take(limit).cloned().collect();
        }
        let lower = t.to_lowercase();
        let mut out = Vec::new();
        let mut name_prefix = Vec::new();
        let mut rest = Vec::new();
        for f in &self.folders {
            let fl = f.to_lowercase();
            if fl.starts_with(&lower) {
                out.push(f.clone());
            } else if last_component(f).unwrap_or_default().to_lowercase().starts_with(&lower) {
                name_prefix.push(f.clone());
            } else if fl.contains(&lower) {
                rest.push(f.clone());
            }
        }
        out.extend(name_prefix);
        out.extend(rest);
        out.truncate(limit);
        out
    }
}

/// One-line text buffer with a byte caret. `select_all` marks the whole text
/// as selected: the first typed character replaces it.
#[derive(Clone, Debug, PartialEq)]
pub struct TextEdit {
    buf: String,
    caret: usize,
    pub select_all: bool,
}

impl TextEdit {
    pub fn new(text: &str) -> Self {
        Self { buf: text.to_string(), caret: text.len(), select_all: true }
    }

    /// Start with the caret at byte `caret` and nothing selected (the in-place
    /// row rename keeps the extension unselected).
    pub fn new_at(text: &str, caret: usize) -> Self {
        let mut caret = caret.min(text.len());
        while caret > 0 && !text.is_char_boundary(caret) {
            caret -= 1;
        }
        Self { buf: text.to_string(), caret, select_all: false }
    }

    pub fn text(&self) -> &str {
        &self.buf
    }

    pub fn caret(&self) -> usize {
        self.caret
    }

    /// Text before the caret (for measuring the caret position).
    pub fn before_caret(&self) -> &str {
        &self.buf[..self.caret]
    }

    pub fn insert(&mut self, c: char) {
        if self.select_all {
            self.buf.clear();
            self.caret = 0;
            self.select_all = false;
        }
        self.buf.insert(self.caret, c);
        self.caret += c.len_utf8();
    }

    pub fn backspace(&mut self) {
        if self.select_all {
            self.buf.clear();
            self.caret = 0;
            self.select_all = false;
            return;
        }
        if self.caret > 0 {
            let prev = self.buf[..self.caret].char_indices().next_back().map(|(i, _)| i).unwrap_or(0);
            self.buf.remove(prev);
            self.caret = prev;
        }
    }

    pub fn delete(&mut self) {
        if self.select_all {
            self.buf.clear();
            self.caret = 0;
            self.select_all = false;
            return;
        }
        if self.caret < self.buf.len() {
            self.buf.remove(self.caret);
        }
    }

    pub fn left(&mut self) {
        if self.select_all {
            self.select_all = false;
            self.caret = 0;
        } else if self.caret > 0 {
            self.caret = self.buf[..self.caret].char_indices().next_back().map(|(i, _)| i).unwrap_or(0);
        }
    }

    pub fn right(&mut self) {
        if self.select_all {
            self.select_all = false;
            self.caret = self.buf.len();
        } else if self.caret < self.buf.len() {
            let c = self.buf[self.caret..].chars().next().map(|c| c.len_utf8()).unwrap_or(0);
            self.caret += c;
        }
    }

    pub fn home(&mut self) {
        self.select_all = false;
        self.caret = 0;
    }

    pub fn end(&mut self) {
        self.select_all = false;
        self.caret = self.buf.len();
    }

    /// Replace the text and put the caret at the end (no selection).
    pub fn set_text(&mut self, s: &str) {
        self.buf.clear();
        self.buf.push_str(s);
        self.caret = self.buf.len();
        self.select_all = false;
    }
}

/// Address bar edit state: text buffer, folder-history suggestions and the
/// folder matches from the name index (D-097) shown below the bar.
#[derive(Clone, Debug)]
pub struct AddressEdit {
    pub edit: TextEdit,
    pub suggestions: Vec<String>,
    pub sel: Option<usize>,
    /// Folder matches from the name index for `index_query`.
    pub index_suggestions: Vec<String>,
    /// Text the index matches were computed for (empty = none yet).
    pub index_query: String,
}

impl AddressEdit {
    pub fn new(current: Option<&str>, recent: &Recent) -> Self {
        let mut e = Self {
            edit: TextEdit::new(current.unwrap_or("")),
            suggestions: Vec::new(),
            sel: None,
            index_suggestions: Vec::new(),
            index_query: String::new(),
        };
        e.refresh(recent);
        e
    }

    /// Folder matches from the name index for the typed text `typed`: they
    /// join the history suggestions (history first, no repeats, limit 8).
    /// Returns false when the edit text has changed in the meantime.
    pub fn set_index_suggestions(&mut self, typed: &str, items: Vec<String>, recent: &Recent) -> bool {
        // The worker receives the trimmed text; compare the same way so a
        // trailing space does not discard matches.
        if self.edit.text().trim() != typed {
            return false;
        }
        self.index_query = typed.to_string();
        self.index_suggestions = items;
        self.refresh(recent);
        true
    }

    pub fn refresh(&mut self, recent: &Recent) {
        let mut out = recent.suggest(self.edit.text(), SUGGESTION_LIMIT);
        if !self.index_query.is_empty() && self.index_query == self.edit.text().trim() {
            for s in &self.index_suggestions {
                if out.len() >= SUGGESTION_LIMIT {
                    break;
                }
                if !out.iter().any(|x| x.eq_ignore_ascii_case(s)) {
                    out.push(s.clone());
                }
            }
        }
        self.suggestions = out;
        if let Some(i) = self.sel {
            if i >= self.suggestions.len() {
                self.sel = None;
            }
        }
    }

    pub fn insert(&mut self, c: char, recent: &Recent) {
        self.edit.insert(c);
        self.sel = None;
        self.refresh(recent);
    }

    pub fn backspace(&mut self, recent: &Recent) {
        self.edit.backspace();
        self.sel = None;
        self.refresh(recent);
    }

    pub fn delete(&mut self, recent: &Recent) {
        self.edit.delete();
        self.sel = None;
        self.refresh(recent);
    }

    pub fn down(&mut self) {
        let n = self.suggestions.len();
        if n == 0 {
            return;
        }
        self.sel = Some(match self.sel {
            None => 0,
            Some(i) => (i + 1) % n,
        });
    }

    pub fn up(&mut self) {
        let n = self.suggestions.len();
        if n == 0 {
            return;
        }
        self.sel = Some(match self.sel {
            None => n - 1,
            Some(i) => (i + n - 1) % n,
        });
    }

    /// Tab: put the selected (or first) suggestion into the text buffer.
    pub fn complete(&mut self) -> bool {
        let s = match self.sel {
            Some(i) => match self.suggestions.get(i) {
                Some(s) => s.clone(),
                None => return false,
            },
            None => match self.suggestions.first() {
                Some(s) => s.clone(),
                None => return false,
            },
        };
        self.edit.set_text(&s);
        self.sel = None;
        true
    }

    /// Text the Enter key or a click on a suggestion navigates to.
    pub fn accepted(&self) -> String {
        match self.sel.and_then(|i| self.suggestions.get(i)) {
            Some(s) => s.clone(),
            None => self.edit.text().to_string(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use coredir_core::SortKey;

    fn sort(key: SortKey) -> SortSpec {
        SortSpec { key, descending: false, folders_first: true }
    }

    fn strip() -> Tabs {
        let mut t = Tabs::new(Some("D:\\Work".into()), SortSpec::default());
        t.new_tab();
        t
    }

    #[test]
    fn new_tab_inherits_folder_and_sort_but_not_scroll() {
        let mut t = Tabs::new(Some("D:\\Work".into()), sort(SortKey::Size));
        t.tabs[0].top = 42;
        t.tabs[0].title = Some("Custom".into());
        t.tabs[0].back.push("D:\\".into());
        let idx = t.new_tab();
        assert_eq!(idx, 1);
        assert_eq!(t.active, 1);
        let n = t.active();
        assert_eq!(n.folder.as_deref(), Some("D:\\Work"));
        assert_eq!(n.sort.key, SortKey::Size);
        assert_eq!(n.top, 0);
        assert_eq!(n.title, None);
        assert!(n.back.is_empty());
        assert_eq!(t.len(), 2);
        assert_eq!(t.tabs[0].top, 42);
    }

    #[test]
    fn duplicate_copies_scroll_title_and_history() {
        let mut t = Tabs::new(Some("D:\\Work\\Sub".into()), SortSpec::default());
        t.active_mut().navigate_to("D:\\Other");
        t.active_mut().top = 7;
        t.active_mut().title = Some("Mine".into());
        let idx = t.duplicate();
        assert_eq!(idx, 1);
        let d = t.active();
        assert_eq!(d.folder.as_deref(), Some("D:\\Other"));
        assert_eq!(d.top, 7);
        assert_eq!(d.title.as_deref(), Some("Mine"));
        assert_eq!(d.back, vec!["D:\\Work\\Sub".to_string()]);
        assert_eq!(t.tabs[0].folder.as_deref(), Some("D:\\Other"));
        // Changing the copy's history does not touch the original.
        t.active_mut().navigate_to("D:\\Third");
        assert_eq!(t.tabs[0].back, vec!["D:\\Work\\Sub".to_string()]);
        assert_eq!(t.tabs[1].back.len(), 2);
    }

    #[test]
    fn close_rules_and_last_tab() {
        let mut t = strip(); // [Work, Work], active 1
        let r = t.close(0);
        assert_eq!(r, CloseResult { was_last: false, active_changed: false });
        assert_eq!(t.active, 0);
        assert_eq!(t.len(), 1);
        let r = t.close(0);
        assert_eq!(r, CloseResult { was_last: true, active_changed: true });
        assert!(t.is_empty());
        t.reset_blank(SortSpec::default());
        assert_eq!(t.len(), 1);
        assert_eq!(t.active().folder, None);
        assert_eq!(t.active().default_title(), "New tab");

        // Closing the active tab picks the next one to the right.
        let mut t = Tabs::new(Some("C:\\".into()), SortSpec::default());
        t.new_tab(); // "C:\"
        t.tabs[1].folder = Some("D:\\A".into());
        t.new_tab();
        t.tabs[2].folder = Some("D:\\B".into());
        t.select(1);
        let r = t.close(1);
        assert!(r.active_changed && !r.was_last);
        assert_eq!(t.active, 1);
        assert_eq!(t.active().folder.as_deref(), Some("D:\\B"));
        t.select(0);
        let r = t.close(1); // close background tab after active
        assert!(!r.active_changed);
        assert_eq!(t.active, 0);
        assert_eq!(t.len(), 1);
    }

    #[test]
    fn reorder_keeps_the_active_tab() {
        let mut t = Tabs::new(Some("D:\\A".into()), SortSpec::default());
        t.new_tab();
        t.tabs[1].folder = Some("D:\\B".into());
        t.new_tab();
        t.tabs[2].folder = Some("D:\\C".into());
        t.select(1); // B active
        assert!(t.move_tab(1, 2));
        let order: Vec<&str> = t.tabs.iter().map(|x| x.folder.as_deref().unwrap()).collect();
        assert_eq!(order, ["D:\\A", "D:\\C", "D:\\B"]);
        assert_eq!(t.active().folder.as_deref(), Some("D:\\B"));
        assert_eq!(t.active, 2);
        // Move the active tab to the front.
        assert!(t.move_tab(2, 0));
        let order: Vec<&str> = t.tabs.iter().map(|x| x.folder.as_deref().unwrap()).collect();
        assert_eq!(order, ["D:\\B", "D:\\A", "D:\\C"]);
        assert_eq!(t.active, 0);
        assert!(!t.move_tab(0, 0));
        // Keyboard move one step: the active tab (B) moves right and stays active.
        assert!(t.shift_active(1));
        assert_eq!(t.active, 1);
        assert_eq!(t.active().folder.as_deref(), Some("D:\\B"));
        let order: Vec<&str> = t.tabs.iter().map(|x| x.folder.as_deref().unwrap()).collect();
        assert_eq!(order, ["D:\\A", "D:\\B", "D:\\C"]);
        assert!(t.next());
        assert_eq!(t.active().folder.as_deref(), Some("D:\\C"));
        assert!(t.next()); // wraps
        assert_eq!(t.active, 0);
        assert!(t.prev()); // wraps back
        assert_eq!(t.active, 2);
    }

    #[test]
    fn rename_sets_custom_title_or_resets_to_default() {
        let mut t = Tabs::new(Some("D:\\Work\\Sub".into()), SortSpec::default());
        assert_eq!(t.active().display_title(), "Sub");
        t.rename(0, "  Project  ");
        assert_eq!(t.active().title.as_deref(), Some("Project"));
        assert_eq!(t.active().display_title(), "Project");
        t.rename(0, "");
        assert_eq!(t.active().title, None);
        assert_eq!(t.active().display_title(), "Sub");
        t.rename(0, "Sub");
        assert_eq!(t.active().title, None);
        t.rename(0, "Other");
        assert_eq!(t.active().display_title(), "Other");
    }

    #[test]
    fn history_back_forward_up_and_cap() {
        let mut t = Tab::new(Some("D:\\A".into()), SortSpec::default());
        assert!(t.navigate_to("D:\\A\\B")); // -> B, back [A]
        assert!(t.navigate_to("D:\\A\\B\\C")); // -> C, back [A, B]
        assert!(!t.navigate_to("D:\\A\\B\\C")); // same folder: no history change
        assert_eq!(t.back.len(), 2);
        assert_eq!(t.back(), Some("D:\\A\\B".into()));
        assert_eq!(t.forward(), Some("D:\\A\\B\\C".into()));
        assert_eq!(t.back(), Some("D:\\A\\B".into()));
        assert_eq!(t.back(), Some("D:\\A".into()));
        assert_eq!(t.back(), None);
        assert_eq!(t.forward(), Some("D:\\A\\B".into()));
        // A new navigation clears the forward history.
        assert!(t.navigate_to("D:\\X"));
        assert!(t.forward.is_empty());
        assert_eq!(t.back(), Some("D:\\A\\B".into()));
        // Up goes to the parent as a new navigation.
        let mut t = Tab::new(Some("D:\\A\\B".into()), SortSpec::default());
        assert_eq!(t.up(), Some("D:\\A".into()));
        assert_eq!(t.folder.as_deref(), Some("D:\\A"));
        assert_eq!(t.back, vec!["D:\\A\\B".to_string()]);
        let mut root = Tab::new(Some("D:\\".into()), SortSpec::default());
        assert_eq!(root.up(), None);
        // History is capped.
        let mut t = Tab::new(Some("D:\\0".into()), SortSpec::default());
        for i in 1..=80 {
            t.navigate_to(&format!("D:\\{i}"));
        }
        assert_eq!(t.back.len(), HISTORY_CAP);
        assert_eq!(t.back.last().unwrap(), "D:\\79");
    }

    #[test]
    fn recent_suggestions_rank_prefix_then_substring() {
        let mut r = Recent::new();
        r.add("D:\\Work\\Reports");
        r.add("D:\\Docs\\work-notes");
        r.add("D:\\Work");
        r.add("D:\\Docs\\work-notes"); // re-add moves to front
        assert_eq!(r.folders[0], "D:\\Docs\\work-notes");
        let s = r.suggest("work", 8);
        // Name-prefix matches first (newest first), then "contains" matches.
        assert_eq!(s, vec!["D:\\Docs\\work-notes", "D:\\Work", "D:\\Work\\Reports"]);
        // A typed path prefix ranks above name matches.
        assert_eq!(r.suggest("d:\\work", 8), vec!["D:\\Work", "D:\\Work\\Reports"]);
        assert_eq!(r.suggest("docs", 1), vec!["D:\\Docs\\work-notes"]);
        assert_eq!(r.suggest("", 2), vec!["D:\\Docs\\work-notes", "D:\\Work"]);
        assert!(r.suggest("zzz", 8).is_empty());
        for i in 0..40 {
            r.add(&format!("C:\\f{i}"));
        }
        assert_eq!(r.folders.len(), RECENT_CAP);
        assert_eq!(r.folders[0], "C:\\f39");
    }

    #[test]
    fn text_edit_basics() {
        let mut e = TextEdit::new("abc");
        assert!(e.select_all);
        assert_eq!(e.caret(), 3);
        e.insert('x'); // replaces the selection
        assert_eq!(e.text(), "x");
        assert!(!e.select_all);
        e.insert('y');
        assert_eq!(e.text(), "xy");
        e.left();
        e.insert('z');
        assert_eq!(e.text(), "xzy");
        e.backspace();
        assert_eq!(e.text(), "xy");
        e.home();
        e.delete();
        assert_eq!(e.text(), "y");
        e.end();
        e.right();
        assert_eq!(e.caret(), 1);
        e.set_text("héllo");
        assert_eq!(e.text(), "héllo");
        e.backspace();
        assert_eq!(e.text(), "héll");
        assert_eq!(e.before_caret(), "héll");
        // Backspace on select-all clears the buffer.
        let mut e = TextEdit::new("abc");
        e.backspace();
        assert_eq!(e.text(), "");
        assert_eq!(e.caret(), 0);
    }

    #[test]
    fn address_edit_suggestions_keys_and_accept() {
        let mut r = Recent::new();
        r.add("D:\\Work\\Reports");
        r.add("D:\\Work");
        r.add("D:\\Docs");
        let mut a = AddressEdit::new(Some("D:\\Work"), &r);
        assert!(a.edit.select_all);
        assert_eq!(a.suggestions, vec!["D:\\Work", "D:\\Work\\Reports"]);
        // Typing replaces the selected text and filters (recent first).
        a.insert('d', &r);
        assert_eq!(a.edit.text(), "d");
        assert_eq!(a.suggestions, vec!["D:\\Docs", "D:\\Work", "D:\\Work\\Reports"]);
        a.down();
        assert_eq!(a.sel, Some(0));
        a.down();
        assert_eq!(a.sel, Some(1));
        a.down();
        assert_eq!(a.sel, Some(2));
        a.down(); // wraps
        assert_eq!(a.sel, Some(0));
        a.up(); // wraps to the last
        assert_eq!(a.sel, Some(2));
        assert_eq!(a.accepted(), "D:\\Work\\Reports");
        assert!(a.complete());
        assert_eq!(a.edit.text(), "D:\\Work\\Reports");
        assert_eq!(a.sel, None);
        assert_eq!(a.accepted(), "D:\\Work\\Reports");
        a.backspace(&r);
        assert_eq!(a.edit.text(), "D:\\Work\\Report");
        assert_eq!(a.suggestions, vec!["D:\\Work\\Reports"]);
        // Enter with no highlighted suggestion takes the typed text.
        let mut a = AddressEdit::new(None, &r);
        for c in "D:\\Wo".chars() {
            a.insert(c, &r);
        }
        assert_eq!(a.suggestions, vec!["D:\\Work", "D:\\Work\\Reports"]);
        a.down();
        assert_eq!(a.accepted(), "D:\\Work");
        a.up();
        assert_eq!(a.accepted(), "D:\\Work\\Reports");
    }

    #[test]
    fn address_edit_merges_index_matches_with_history() {
        let mut r = Recent::new();
        r.add("D:\\Work\\Report");
        let mut a = AddressEdit::new(None, &r);
        for c in "D:\\Wo".chars() {
            a.insert(c, &r);
        }
        assert_eq!(a.suggestions, vec!["D:\\Work\\Report"]);
        // Index matches join the history list, history first, no repeats.
        let items = vec![
            "D:\\Work".to_string(),
            "d:\\work\\report".to_string(),
            "D:\\Work\\Reports".to_string(),
        ];
        assert!(a.set_index_suggestions("D:\\Wo", items, &r));
        assert_eq!(a.suggestions, vec!["D:\\Work\\Report", "D:\\Work", "D:\\Work\\Reports"]);
        // Matches for other text are refused; typing clears old index matches.
        assert!(!a.set_index_suggestions("D:\\Wor", vec!["D:\\X".into()], &r));
        a.insert('r', &r);
        assert_eq!(a.suggestions, vec!["D:\\Work\\Report"]);
        // The list stays capped at 8 rows.
        let many: Vec<String> = (0..12).map(|i| format!("D:\\Work\\Report-{i}")).collect();
        assert!(a.set_index_suggestions("D:\\Wor", many, &r));
        assert_eq!(a.suggestions.len(), SUGGESTION_LIMIT);
        assert_eq!(a.suggestions[0], "D:\\Work\\Report");
        // Tab completes with the index match.
        a.down();
        assert!(a.complete());
        assert_eq!(a.edit.text(), "D:\\Work\\Report");
        // A trailing space in the edit still accepts matches for the trimmed
        // text sent to the worker (D-097).
        let empty = Recent::new();
        let mut b = AddressEdit::new(None, &empty);
        for c in "D:\\Wor ".chars() {
            b.insert(c, &empty);
        }
        assert!(b.set_index_suggestions("D:\\Wor", vec!["D:\\Work\\Reports".into()], &empty));
        assert_eq!(b.suggestions, vec!["D:\\Work\\Reports"]);
    }
}
