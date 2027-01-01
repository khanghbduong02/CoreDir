//! One frame as a flat list of fill and text items, built from the list
//! state. Both renderers (GDI and Direct2D) draw the same scene, so layout,
//! row virtualization and the painted-row count cannot drift apart. Only
//! visible rows are formatted and added.
//!
//! The window frame is: optional notice banner, sidebar, then one or two
//! panes. Each pane draws a tab strip, an address bar (breadcrumb or edit
//! box with suggestions), column headers, the virtual list, the marquee, a
//! rename overlay and its status bar.

use crate::columns::ColumnLayout;
use crate::format::{fmt_filetime, fmt_size, fmt_type};
use crate::icons::IconImage;
use crate::layout::*;
use crate::views::{cell_layout, cell_rect, miller_cols, ViewMode, GRID_ICON_SIZE, TILE_ICON_SIZE};
use coredir_core::{push_utf8_as_utf16, RowArena, SortKey, SortSpec};
use std::sync::Arc;

/// Color roles from the theme token table.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Role {
    Bg,
    HeaderBg,
    Text,
    Muted,
    Selected,
    Line,
    NoticeBg,
    NoticeText,
    Accent,
    Hover,
}

impl Role {
    pub const COUNT: usize = 10;
    pub const ALL: [Role; Role::COUNT] = [
        Role::Bg,
        Role::HeaderBg,
        Role::Text,
        Role::Muted,
        Role::Selected,
        Role::Line,
        Role::NoticeBg,
        Role::NoticeText,
        Role::Accent,
        Role::Hover,
    ];
    #[inline]
    pub fn index(self) -> usize {
        self as usize
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Align {
    Left,
    Right,
    Center,
}

/// Rectangle in DIPs.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub l: f32,
    pub t: f32,
    pub r: f32,
    pub b: f32,
}

impl Rect {
    pub fn new(l: f32, t: f32, r: f32, b: f32) -> Self {
        Self { l, t, r, b }
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.l && x < self.r && y >= self.t && y < self.b
    }
}

/// `Item::icon` value for items that are not icons.
pub const NO_ICON: u32 = u32::MAX;
/// `Item::image` value for items that are not images.
pub const NO_IMAGE: u32 = u32::MAX;

#[derive(Clone, Copy, Debug)]
pub struct Item {
    pub rect: Rect,
    pub role: Role,
    pub align: Align,
    /// True = filled rectangle; false = one line of text from `Scene::text`,
    /// an icon from `Scene::icons` when `icon != NO_ICON`, or a preview
    /// image from `Scene::images` when `image != NO_IMAGE`.
    pub fill: bool,
    /// With `fill`: draw the rectangle as a 1 DIP rounded outline instead.
    pub outline: bool,
    /// Corner radius in DIPs of a fill or outline (0 = square corners).
    pub radius: f32,
    pub text_start: u32,
    pub text_len: u32,
    /// Index into `Scene::icons`, or `NO_ICON`.
    pub icon: u32,
    /// Index into `Scene::images`, or `NO_IMAGE`.
    pub image: u32,
}

/// One icon used by this frame. `key` identifies the icon class (stable
/// across frames) so renderers can cache device objects for it.
pub struct SceneIcon {
    pub key: u64,
    pub image: Arc<IconImage>,
}

/// One opaque BGRA image of this frame (the preview pane picture). `key`
/// changes when the pixels change, so renderers rebuild their bitmap.
pub struct SceneImage {
    pub key: u64,
    pub width: u32,
    pub height: u32,
    pub bgra: Arc<Vec<u8>>,
}

/// Preview pane shown at the right edge of the window (Phase 2C): a title
/// band, the picture drawn into the content rect, or a message instead.
pub struct PreviewView<'a> {
    pub rect: Rect,
    /// Content area below the title band.
    pub content: Rect,
    pub title: &'a str,
    /// Small right-aligned text in the title band (page number, size).
    pub info: &'a str,
    /// Message shown in the content area when there is no picture.
    pub message: Option<&'a str>,
    /// Picture pixels (BGRA, opaque) and their size in pixels.
    pub image: Option<(&'a Arc<Vec<u8>>, u32, u32)>,
}

/// One row of an overlay panel (Phase 3 UI).
pub struct OverlayRowView<'a> {
    pub rect: Rect,
    pub label: &'a str,
    pub detail: &'a str,
    pub selected: bool,
    pub header: bool,
}

/// One button of an overlay panel.
pub struct OverlayButtonView<'a> {
    pub rect: Rect,
    pub label: &'a str,
    pub primary: bool,
    pub active: bool,
}

/// One text input field of an overlay panel.
pub struct OverlayInputView<'a> {
    pub rect: Rect,
    pub label: &'a str,
    pub text: &'a str,
    pub focused: bool,
}

/// Centered overlay panel drawn above the panes (Versions, Jobs, Vault,
/// Content search settings).
pub struct OverlayView<'a> {
    pub rect: Rect,
    pub title: &'a str,
    pub subtitle: &'a str,
    pub rows: &'a [OverlayRowView<'a>],
    pub buttons: &'a [OverlayButtonView<'a>],
    pub inputs: &'a [OverlayInputView<'a>],
    pub message: Option<&'a str>,
    pub footer: &'a str,
    /// Progress bar fraction for the file operation dialog.
    pub progress: Option<f32>,
}

#[derive(Default)]
pub struct Scene {
    pub width: f32,
    pub height: f32,
    pub items: Vec<Item>,
    pub text: Vec<u16>,
    pub icons: Vec<SceneIcon>,
    pub images: Vec<SceneImage>,
    /// Rows drawn in this frame (all panes).
    pub painted_rows: usize,
    /// True when the last frame drew the preview picture.
    pub preview_painted: bool,
    scratch: String,
}

pub struct ListView<'a> {
    pub arena: &'a RowArena,
    pub top: usize,
    /// Selected storage row indexes, ascending.
    pub selected: &'a [u32],
}

pub enum Content<'a> {
    /// Interactive start without a folder.
    NoFolder,
    /// Two lines: a folder path and a message ("Reading folder...", error).
    Message { line1: &'a str, line2: &'a str },
    List(ListView<'a>),
}

/// One tab in the strip, with the hit rectangles computed by `layout::tab_boxes`.
pub struct TabView<'a> {
    pub rect: Rect,
    pub title_rect: Rect,
    pub close_rect: Rect,
    pub title: &'a str,
    pub active: bool,
}

/// One breadcrumb segment.
pub struct CrumbView<'a> {
    pub rect: Rect,
    pub label: &'a str,
}

pub struct AddressEditView<'a> {
    pub rect: Rect,
    pub text: &'a str,
    pub caret_x: f32,
    pub selected_all: bool,
    pub suggestions: &'a [String],
    pub suggestion_sel: Option<usize>,
}

/// Search box at the right end of the address bar.
#[derive(Clone, Copy)]
pub struct SearchView<'a> {
    pub rect: Rect,
    pub text: &'a str,
    pub caret_x: f32,
    pub focused: bool,
    pub selected_all: bool,
    pub suggestions: &'a [String],
    pub suggestion_sel: Option<usize>,
}

pub enum AddressView<'a> {
    Empty,
    Breadcrumb { crumbs: &'a [CrumbView<'a>], ellipsis: bool },
    Edit(AddressEditView<'a>),
}

pub struct RenameView<'a> {
    pub rect: Rect,
    pub text: &'a str,
    pub caret_x: f32,
    pub selected_all: bool,
}

/// One column of the Miller columns view. Column 0 is the pane's own list;
/// deeper columns are folders opened from the column to their left.
pub struct MillerColView<'a> {
    pub rect: Rect,
    pub arena: Option<&'a RowArena>,
    pub message: Option<&'a str>,
    /// First visible sorted position.
    pub top: usize,
    /// Selected storage row index in this column.
    pub sel_row: Option<u32>,
    /// Icons for the visible rows, indexed by `pos - top`.
    pub icons: &'a [Option<Arc<IconImage>>],
    /// Scene icon key prefix for this column.
    pub key_prefix: u64,
}

pub struct MillerView<'a> {
    pub cols: &'a [MillerColView<'a>],
    /// Active (rightmost opened) column.
    pub active: usize,
}

pub struct PaneView<'a> {
    pub layout: PaneLayout,
    pub focused: bool,
    pub tabs: &'a [TabView<'a>],
    pub plus: Rect,
    pub address: AddressView<'a>,
    /// Search box of the pane (drawn at the right end of the address bar).
    pub search: SearchView<'a>,
    pub sort: SortSpec,
    pub content: Content<'a>,
    pub status_left: &'a str,
    pub status_right: &'a str,
    /// Marquee rectangle in DIPs (already clamped to this pane's list body).
    pub marquee: Option<Rect>,
    pub rename: Option<RenameView<'a>>,
    /// In-place rename editor over one list row.
    pub row_rename: Option<RenameView<'a>>,
    /// Current view mode of the pane.
    pub view: ViewMode,
    /// Details-view column order and widths.
    pub columns: &'a ColumnLayout,
    /// Small icons for the visible rows of `content` (indexed by item offset
    /// from the first visible item: `pos - top` in details view, `pos -
    /// top * cols` in grid view).
    pub row_icons: &'a [Option<Arc<IconImage>>],
    /// Miller columns when `view == ViewMode::Columns`.
    pub miller: Option<MillerView<'a>>,
}

pub struct SidebarRowView<'a> {
    pub rect: Rect,
    pub indent: f32,
    pub header: bool,
    pub label: &'a str,
    pub detail: &'a str,
}

pub struct SidebarView<'a> {
    pub rect: Rect,
    pub rows: &'a [SidebarRowView<'a>],
}

pub struct SceneInput<'a> {
    pub width: f32,
    pub height: f32,
    pub notice: Option<&'a str>,
    pub sidebar: Option<SidebarView<'a>>,
    pub panes: &'a [PaneView<'a>],
    /// Preview pane overlay at the right edge (Phase 2C).
    pub preview: Option<PreviewView<'a>>,
    /// Centered Phase 3 overlay panel (drawn above the panes).
    pub overlay: Option<OverlayView<'a>>,
    /// Pointer position in DIPs while it is over the window (hover fills).
    pub hover: Option<(f32, f32)>,
}

fn push_fill(items: &mut Vec<Item>, rect: Rect, role: Role) {
    items.push(Item {
        rect,
        role,
        align: Align::Left,
        fill: true,
        outline: false,
        radius: 0.0,
        text_start: 0,
        text_len: 0,
        icon: NO_ICON,
        image: NO_IMAGE,
    });
}

/// One rounded filled rectangle; degenerate rectangles are skipped.
fn push_fill_rounded(items: &mut Vec<Item>, rect: Rect, role: Role, radius: f32) {
    if rect.r <= rect.l || rect.b <= rect.t {
        return;
    }
    items.push(Item {
        rect,
        role,
        align: Align::Left,
        fill: true,
        outline: false,
        radius,
        text_start: 0,
        text_len: 0,
        icon: NO_ICON,
        image: NO_IMAGE,
    });
}

fn push_text(
    items: &mut Vec<Item>,
    text: &mut Vec<u16>,
    rect: Rect,
    role: Role,
    align: Align,
    s: &str,
) {
    if s.is_empty() {
        return;
    }
    let start = text.len() as u32;
    push_utf8_as_utf16(s, text);
    let len = text.len() as u32 - start;
    items.push(Item { rect, role, align, fill: false, outline: false, radius: 0.0, text_start: start, text_len: len, icon: NO_ICON, image: NO_IMAGE });
}

/// Add an icon to the frame. The dedupe key follows the image pixels, so a
/// renderer cache keyed by `SceneIcon::key` never mixes two icons.
fn push_icon(items: &mut Vec<Item>, icons: &mut Vec<SceneIcon>, rect: Rect, image: &Arc<IconImage>) {
    let key = (image.bgra.as_ptr() as usize as u64)
        ^ ((image.width as u64) << 56)
        ^ ((image.height as u64) << 48)
        ^ (image.bgra.len() as u64);
    let idx = match icons.iter().position(|i| i.key == key) {
        Some(i) => i,
        None => {
            icons.push(SceneIcon { key, image: Arc::clone(image) });
            icons.len() - 1
        }
    };
    items.push(Item {
        rect,
        role: Role::Text,
        align: Align::Left,
        fill: false,
        outline: false,
        radius: 0.0,
        text_start: 0,
        text_len: 0,
        icon: idx as u32,
        image: NO_IMAGE,
    });
}

/// One rounded box outline (1 DIP stroke, 4 DIP corners).
fn push_outline(items: &mut Vec<Item>, r: Rect, role: Role) {
    items.push(Item {
        rect: r,
        role,
        align: Align::Left,
        fill: true,
        outline: true,
        radius: 5.0,
        text_start: 0,
        text_len: 0,
        icon: NO_ICON,
        image: NO_IMAGE,
    });
}

impl Scene {
    pub fn new() -> Self {
        Self::default()
    }

    /// Rebuild the scene for one frame. Returns the number of rows painted.
    pub fn build(&mut self, input: &SceneInput) -> usize {
        let Scene { width, height, items, text, icons, images, painted_rows, preview_painted, scratch } = self;
        *width = input.width;
        *height = input.height;
        items.clear();
        text.clear();
        icons.clear();
        images.clear();
        *painted_rows = 0;
        *preview_painted = false;
        let w = input.width;
        let h = input.height;

        push_fill(items, Rect::new(0.0, 0.0, w, h), Role::Bg);

        // Notice banner across the top of the window.
        if let Some(notice) = input.notice {
            let nb = NOTICE_H;
            push_fill(items, Rect::new(0.0, 0.0, w, nb), Role::NoticeBg);
            push_fill(items, Rect::new(0.0, nb - 1.0, w, nb), Role::Line);
            push_text(
                items,
                text,
                Rect::new(PAD, 0.0, (w - PAD).max(PAD), nb - 1.0),
                Role::NoticeText,
                Align::Left,
                notice,
            );
        }

        // Sidebar: Quick Access pins, This PC drives, Network, Recycle Bin.
        if let Some(sb) = &input.sidebar {
            push_fill(items, sb.rect, Role::HeaderBg);
            push_fill(items, Rect::new(sb.rect.r - 1.0, sb.rect.t, sb.rect.r, sb.rect.b), Role::Line);
            for row in sb.rows {
                if !row.header {
                    if let Some((hx, hy)) = input.hover {
                        if row.rect.contains(hx, hy) {
                            let hr = Rect::new(row.rect.l + 4.0, row.rect.t + 1.0, row.rect.r - 4.0, row.rect.b - 1.0);
                            push_fill_rounded(items, hr, Role::Hover, 4.0);
                        }
                    }
                }
                let tx = row.rect.l + row.indent;
                let tr = Rect::new(tx, row.rect.t, (row.rect.r - 6.0).max(tx), row.rect.b);
                if row.header {
                    push_text(items, text, tr, Role::Muted, Align::Left, row.label);
                } else {
                    push_text(items, text, tr, Role::Text, Align::Left, row.label);
                    if !row.detail.is_empty() {
                        let dr = Rect::new(row.rect.l + 100.0, row.rect.t, row.rect.r - 8.0, row.rect.b);
                        push_text(items, text, dr, Role::Muted, Align::Right, row.detail);
                    }
                }
            }
        }

        let mut painted = 0usize;
        for pane in input.panes {
            painted += build_pane(items, text, icons, scratch, pane, input.hover);
        }
        // ---- Preview pane (overlay at the right edge) ----
        if let Some(pv) = &input.preview {
            let r = pv.rect;
            if r.r > r.l && r.b > r.t {
                push_fill(items, r, Role::Bg);
                push_fill(items, Rect::new(r.l, r.t, r.l + 1.0, r.b), Role::Line);
                let band = Rect::new(r.l + 12.0, r.t, (r.r - 12.0).max(r.l + 12.0), (r.t + PREVIEW_TITLE_H).min(r.b));
                push_text(items, text, band, Role::Text, Align::Left, pv.title);
                if !pv.info.is_empty() {
                    push_text(items, text, band, Role::Muted, Align::Right, pv.info);
                }
                let sep = (r.t + PREVIEW_TITLE_H - 1.0).min(r.b);
                if sep > r.t {
                    push_fill(items, Rect::new(r.l, sep, r.r, sep + 1.0), Role::Line);
                }
                if let Some((bgra, w, h)) = &pv.image {
                    if *w > 0 && *h > 0 && bgra.len() >= (*w as usize) * (*h as usize) * 4 {
                        let key = (bgra.as_ptr() as usize as u64)
                            ^ ((*w as u64) << 48)
                            ^ ((*h as u64) << 32)
                            ^ (bgra.len() as u64);
                        images.push(SceneImage { key, width: *w, height: *h, bgra: Arc::clone(bgra) });
                        items.push(Item {
                            rect: pv.content,
                            role: Role::Text,
                            align: Align::Left,
                            fill: false,
                            outline: false,
                            radius: 0.0,
                            text_start: 0,
                            text_len: 0,
                            icon: NO_ICON,
                            image: (images.len() - 1) as u32,
                        });
                        *preview_painted = true;
                    }
                }
                if let Some(msg) = pv.message {
                    let mr = Rect::new(r.l + 16.0, pv.content.t, (r.r - 16.0).max(r.l + 16.0), pv.content.b);
                    push_text(items, text, mr, Role::Muted, Align::Center, msg);
                }
            }
        }
        // ---- Phase 3 overlay panel (Versions, Jobs, Vault, Content) ----
        if let Some(ov) = &input.overlay {
            let r = ov.rect;
            if r.r > r.l && r.b > r.t {
                push_fill(items, r, Role::HeaderBg);
                push_outline(items, r, Role::Line);
                push_fill(items, Rect::new(r.l, r.t, r.r, r.t + 3.0), Role::Accent);
                let tr = Rect::new(r.l + 16.0, r.t + 10.0, (r.r - 16.0).max(r.l + 16.0), r.t + 32.0);
                push_text(items, text, tr, Role::Text, Align::Left, ov.title);
                if !ov.subtitle.is_empty() {
                    let sr = Rect::new(r.l + 16.0, r.t + 32.0, (r.r - 16.0).max(r.l + 16.0), r.t + 52.0);
                    push_text(items, text, sr, Role::Muted, Align::Left, ov.subtitle);
                }
                push_fill(items, Rect::new(r.l, r.t + 58.0, r.r, r.t + 59.0), Role::Line);
                for row in ov.rows {
                    if row.selected {
                        let hr = Rect::new(row.rect.l, row.rect.t + 1.0, row.rect.r, row.rect.b - 1.0);
                        push_fill_rounded(items, hr, Role::Selected, 4.0);
                    }
                    let rr = Rect::new(row.rect.l + 6.0, row.rect.t, (row.rect.r - 6.0).max(row.rect.l + 6.0), row.rect.b);
                    if row.header {
                        push_text(items, text, rr, Role::Muted, Align::Left, row.label);
                    } else {
                        push_text(items, text, rr, Role::Text, Align::Left, row.label);
                        if !row.detail.is_empty() {
                            let mid = row.rect.l + (row.rect.r - row.rect.l) * 0.45;
                            push_text(items, text, Rect::new(mid, row.rect.t, row.rect.r - 6.0, row.rect.b), Role::Muted, Align::Right, row.detail);
                        }
                    }
                }
                for inp in ov.inputs {
                    let lr = Rect::new(inp.rect.l, inp.rect.t, inp.rect.l + 64.0, inp.rect.b);
                    push_text(items, text, lr, Role::Muted, Align::Left, inp.label);
                    let br = Rect::new(inp.rect.l + 68.0, inp.rect.t, inp.rect.r, inp.rect.b);
                    push_fill_rounded(items, br, Role::Bg, 4.0);
                    push_outline(items, br, if inp.focused { Role::Accent } else { Role::Line });
                    let tx = Rect::new(br.l + 6.0, br.t, (br.r - 6.0).max(br.l + 6.0), br.b);
                    push_text(items, text, tx, Role::Text, Align::Left, inp.text);
                }
                for b in ov.buttons {
                    if b.primary || b.active {
                        push_fill_rounded(items, b.rect, Role::Selected, 5.0);
                    } else {
                        push_fill_rounded(items, b.rect, Role::Hover, 5.0);
                    }
                    push_outline(items, b.rect, if b.active { Role::Accent } else { Role::Line });
                    let br = Rect::new(b.rect.l + 4.0, b.rect.t, (b.rect.r - 4.0).max(b.rect.l + 4.0), b.rect.b);
                    push_text(items, text, br, Role::Text, Align::Center, b.label);
                }
                if let Some(msg) = ov.message {
                    let mr = Rect::new(r.l + 16.0, r.b - 112.0, (r.r - 16.0).max(r.l + 16.0), r.b - 88.0);
                    push_text(items, text, mr, Role::Text, Align::Left, msg);
                }
                if let Some(frac) = ov.progress {
                    let bar = Rect::new(r.l + 16.0, r.b - 110.0, (r.r - 16.0).max(r.l + 16.0), r.b - 94.0);
                    push_fill_rounded(items, bar, Role::Bg, 4.0);
                    push_outline(items, bar, Role::Line);
                    let frac = frac.clamp(0.0, 1.0);
                    let fill = Rect::new(bar.l + 1.0, bar.t + 1.0, bar.l + 1.0 + ((bar.r - bar.l - 2.0) * frac).max(0.0), bar.b - 1.0);
                    if fill.r > fill.l {
                        push_fill_rounded(items, fill, Role::Accent, 3.0);
                    }
                }
                if !ov.footer.is_empty() {
                    let fr = Rect::new(r.l + 16.0, r.b - 36.0, (r.r - 16.0).max(r.l + 16.0), r.b - 10.0);
                    push_text(items, text, fr, Role::Muted, Align::Left, ov.footer);
                }
            }
        }
        *painted_rows = painted;
        *painted_rows
    }
}

fn build_pane(
    items: &mut Vec<Item>,
    text: &mut Vec<u16>,
    icons: &mut Vec<SceneIcon>,
    scratch: &mut String,
    pane: &PaneView,
    hover: Option<(f32, f32)>,
) -> usize {
    let l = &pane.layout;
    let c = pane.columns.layout(l.x0, l.x1);
    let over = |r: Rect| hover.map_or(false, |(x, y)| r.contains(x, y));

    // ---- Tab strip ----
    push_fill(items, Rect::new(l.x0, l.tabs_top, l.x1, l.tabs_bottom), Role::HeaderBg);
    push_fill(items, Rect::new(l.x0, l.tabs_bottom - 1.0, l.x1, l.tabs_bottom), Role::Line);
    for t in pane.tabs {
        let pill = Rect::new(t.rect.l + 2.0, t.rect.t + 3.0, (t.rect.r - 2.0).max(t.rect.l + 2.0), t.rect.b - 3.0);
        if t.active {
            // Active tab: a rounded card that floats in the strip with a
            // short accent underline.
            push_fill_rounded(items, pill, Role::Bg, 5.0);
            let bar = Rect::new(pill.l + 8.0, pill.b - 4.0, (pill.r - 8.0).max(pill.l + 8.0), pill.b - 2.0);
            if bar.r - bar.l >= 4.0 {
                push_fill_rounded(items, bar, Role::Accent, 1.0);
            }
        } else if over(t.rect) {
            push_fill_rounded(items, pill, Role::Hover, 5.0);
        }
        if t.close_rect.r - t.close_rect.l >= 12.0 {
            if over(t.close_rect) {
                let cr = Rect::new(t.close_rect.l + 3.0, t.close_rect.t + 6.0, t.close_rect.r - 3.0, t.close_rect.b - 6.0);
                push_fill_rounded(items, cr, Role::Hover, 4.0);
            }
            push_text(items, text, t.close_rect, Role::Muted, Align::Center, "\u{00D7}");
        }
        push_text(items, text, t.title_rect, if t.active { Role::Text } else { Role::Muted }, Align::Left, t.title);
    }
    if pane.plus.r > pane.plus.l && over(pane.plus) {
        let pr = Rect::new(pane.plus.l + 2.0, pane.plus.t + 3.0, pane.plus.r - 2.0, pane.plus.b - 3.0);
        push_fill_rounded(items, pr, Role::Hover, 5.0);
    }
    push_text(items, text, pane.plus, Role::Muted, Align::Center, "+");

    // ---- Address bar ----
    push_fill(items, Rect::new(l.x0, l.address_top, l.x1, l.address_bottom), Role::Bg);
    push_fill(items, Rect::new(l.x0, l.address_bottom - 1.0, l.x1, l.address_bottom), Role::Line);
    match &pane.address {
        AddressView::Empty => {}
        AddressView::Breadcrumb { crumbs, ellipsis } => {
            if *ellipsis {
                if let Some(first) = crumbs.first() {
                    let er = Rect::new(l.x0 + PAD, l.address_top, first.rect.l, l.address_bottom - 1.0);
                    push_text(items, text, er, Role::Muted, Align::Center, "\u{2026}");
                }
            }
            let mut prev_r: Option<f32> = None;
            for cr in *crumbs {
                if over(cr.rect) {
                    let hr = Rect::new(cr.rect.l, cr.rect.t + 4.0, cr.rect.r, cr.rect.b - 4.0);
                    push_fill_rounded(items, hr, Role::Hover, 4.0);
                }
                if let Some(pr) = prev_r {
                    if cr.rect.l > pr {
                        let sr = Rect::new(pr, l.address_top, cr.rect.l, l.address_bottom - 1.0);
                        push_text(items, text, sr, Role::Muted, Align::Center, "\u{203A}");
                    }
                }
                push_text(items, text, cr.rect, Role::Text, Align::Left, cr.label);
                prev_r = Some(cr.rect.r);
            }
        }
        AddressView::Edit(e) => {
            push_fill_rounded(items, e.rect, Role::Bg, 5.0);
            push_outline(items, e.rect, Role::Accent);
            let tr = Rect::new(e.rect.l + 6.0, e.rect.t + 2.0, e.rect.r - 6.0, e.rect.b - 2.0);
            if e.selected_all && !e.text.is_empty() {
                push_fill(items, tr, Role::Selected);
            }
            push_text(items, text, tr, Role::Text, Align::Left, e.text);
            if !e.selected_all {
                push_fill(items, Rect::new(e.caret_x, e.rect.t + 4.0, e.caret_x + 1.0, e.rect.b - 4.0), Role::Text);
            }
        }
    }

    // ---- Search box (right end of the address bar) ----
    {
        let s = pane.search;
        if s.rect.r > s.rect.l {
            push_fill_rounded(items, s.rect, Role::Bg, 5.0);
            let edge = if s.focused {
                Role::Accent
            } else if over(s.rect) {
                Role::Muted
            } else {
                Role::Line
            };
            push_outline(items, s.rect, edge);
            let tr = Rect::new(s.rect.l + 6.0, s.rect.t + 2.0, s.rect.r - 6.0, s.rect.b - 2.0);
            if s.text.is_empty() {
                if !s.focused {
                    push_text(items, text, tr, Role::Muted, Align::Left, "Search");
                }
            } else {
                if s.selected_all {
                    push_fill(items, tr, Role::Selected);
                }
                push_text(items, text, tr, Role::Text, Align::Left, s.text);
            }
            if s.focused && !s.selected_all {
                push_fill(items, Rect::new(s.caret_x, s.rect.t + 4.0, s.caret_x + 1.0, s.rect.b - 4.0), Role::Text);
            }
        }
    }

    // ---- Column header (details view only) ----
    push_fill(items, Rect::new(l.x0, l.header_top, l.x1, l.header_bottom), Role::HeaderBg);
    push_fill(items, Rect::new(l.x0, l.header_bottom - 1.0, l.x1, l.header_bottom), Role::Line);
    let mut label = String::with_capacity(16);
    if pane.view == ViewMode::List {
        // List view: one Name column and a right-aligned Size column.
        push_text(items, text, Rect::new(c.name_l, l.header_top, c.name_r, l.header_bottom - 1.0), Role::Muted, Align::Left, "Name");
        push_text(items, text, Rect::new(c.size_l, l.header_top, c.size_r, l.header_bottom - 1.0), Role::Muted, Align::Right, "Size");
    } else if pane.view == ViewMode::Details {
        for id in pane.columns.order {
            let (key, name, rect, align) = match id {
                crate::columns::ColId::Name => (SortKey::Name, "Name", Rect::new(c.name_l, l.header_top, c.name_r, l.header_bottom - 1.0), Align::Left),
                crate::columns::ColId::Type => (SortKey::Type, "Type", Rect::new(c.type_l, l.header_top, c.type_r, l.header_bottom - 1.0), Align::Left),
                crate::columns::ColId::Size => (SortKey::Size, "Size", Rect::new(c.size_l, l.header_top, c.size_r, l.header_bottom - 1.0), Align::Right),
                crate::columns::ColId::Date => (SortKey::DateModified, "Modified", Rect::new(c.date_l, l.header_top, c.date_r, l.header_bottom - 1.0), Align::Left),
            };
            if over(rect) {
                let hr = Rect::new(rect.l + 1.0, rect.t + 3.0, rect.r - 1.0, rect.b - 3.0);
                push_fill_rounded(items, hr, Role::Hover, 4.0);
            }
            label.clear();
            label.push_str(name);
            if key == pane.sort.key {
                label.push_str(if pane.sort.descending { " \u{25BC}" } else { " \u{25B2}" });
            }
            push_text(items, text, rect, Role::Muted, align, &label);
        }
    }

    // ---- List content ----
    let btop = l.body_top;
    let bend = l.body_bottom;
    let mut painted = 0usize;
    let show_list = !(pane.view == ViewMode::Columns && pane.miller.is_some());
    if let (ViewMode::Columns, Some(mi)) = (pane.view, &pane.miller) {
        painted += build_miller(items, text, icons, l, mi);
    }
    if show_list {
    match &pane.content {
        Content::NoFolder => {
            let l1 = btop + PAD;
            push_text(items, text, Rect::new(l.x0 + PAD, l1, l.x1 - PAD, l1 + ROW_H), Role::Muted, Align::Left, "No folder open");
            push_text(
                items,
                text,
                Rect::new(l.x0 + PAD, l1 + ROW_H, l.x1 - PAD, l1 + 2.0 * ROW_H),
                Role::Muted,
                Align::Left,
                "Start with: coredir.exe <folder>",
            );
        }
        Content::Message { line1, line2 } => {
            let l1 = btop + PAD;
            push_text(items, text, Rect::new(l.x0 + PAD, l1, l.x1 - PAD, l1 + ROW_H), Role::Text, Align::Left, line1);
            push_text(items, text, Rect::new(l.x0 + PAD, l1 + ROW_H, l.x1 - PAD, l1 + 2.0 * ROW_H), Role::Muted, Align::Left, line2);
        }
        Content::List(v) => {
            let total = v.arena.len();
            if total == 0 {
                let l1 = btop + PAD;
                push_text(items, text, Rect::new(l.x0 + PAD, l1, l.x1 - PAD, l1 + ROW_H), Role::Muted, Align::Left, "This folder is empty");
            } else if pane.view.is_icons() {
                let body = Rect::new(l.x0, btop, l.x1, bend);
                let gl = cell_layout(pane.view, body);
                let page_start = v.top;
                for slot in 0..gl.visible_cells {
                    let pos = page_start + slot;
                    if pos >= total {
                        break;
                    }
                    let row = v.arena.row_at(pos) as usize;
                    let cell = cell_rect(pane.view, body, gl.cols, slot);
                    let card = Rect::new(cell.l + 3.0, cell.t + 2.0, cell.r - 3.0, cell.b - 2.0);
                    if v.selected.binary_search(&(row as u32)).is_ok() {
                        push_fill_rounded(items, card, Role::Selected, 6.0);
                    } else if over(cell) {
                        push_fill_rounded(items, card, Role::Hover, 6.0);
                    }
                    let meta = *v.arena.meta(row);
                    if pane.view == ViewMode::Tiles {
                        // Tile: icon on the left, name and type/size beside it.
                        if let Some(Some(img)) = pane.row_icons.get(slot) {
                            let iy = cell.t + ((cell.b - cell.t - TILE_ICON_SIZE) * 0.5).max(4.0);
                            let ix = cell.l + 10.0;
                            push_icon(items, icons, Rect::new(ix, iy, ix + TILE_ICON_SIZE, iy + TILE_ICON_SIZE), img);
                        }
                        let tl = cell.l + 10.0 + TILE_ICON_SIZE + 8.0;
                        let tr = (cell.r - 6.0).max(tl + 10.0);
                        push_text(items, text, Rect::new(tl, cell.t + 10.0, tr, cell.t + 32.0), Role::Text, Align::Left, v.arena.name(row));
                        scratch.clear();
                        fmt_type(meta.is_dir(), v.arena.ext(row), scratch);
                        if !meta.is_dir() {
                            let mut sz = String::new();
                            fmt_size(meta.size, &mut sz);
                            scratch.push_str(" · ");
                            scratch.push_str(&sz);
                        }
                        push_text(items, text, Rect::new(tl, cell.t + 34.0, tr, cell.t + 56.0), Role::Muted, Align::Left, scratch);
                    } else {
                        if let Some(Some(img)) = pane.row_icons.get(slot) {
                            let ix = cell.l + ((cell.r - cell.l - GRID_ICON_SIZE) * 0.5).max(0.0);
                            push_icon(items, icons, Rect::new(ix, cell.t + 10.0, ix + GRID_ICON_SIZE, cell.t + 10.0 + GRID_ICON_SIZE), img);
                        }
                        push_text(
                            items,
                            text,
                            Rect::new(cell.l + 4.0, cell.t + 66.0, cell.r - 4.0, cell.b - 4.0),
                            Role::Text,
                            Align::Center,
                            v.arena.name(row),
                        );
                    }
                    painted += 1;
                }
            } else {
                let visible = ((bend - btop).max(0.0) / ROW_H).floor() as usize;
                // Row under the pointer (hover fill), if any.
                let hover_pos = hover.and_then(|(hx, hy)| {
                    if hx < l.x0 || hx >= l.x1 || hy < btop || hy >= bend {
                        return None;
                    }
                    let i = ((hy - btop) / ROW_H).floor().max(0.0) as usize;
                    let pos = v.top + i;
                    (pos < total).then_some(pos)
                });
                for i in 0..visible {
                    let pos = v.top + i;
                    if pos >= total {
                        break;
                    }
                    let row = v.arena.row_at(pos) as usize;
                    let y0 = btop + i as f32 * ROW_H;
                    let y1 = y0 + ROW_H;
                    let meta = *v.arena.meta(row);
                    let row_rect = Rect::new(l.x0 + 2.0, y0 + 1.0, l.x1 - 2.0, y1 - 1.0);
                    if v.selected.binary_search(&(row as u32)).is_ok() {
                        push_fill_rounded(items, row_rect, Role::Selected, 4.0);
                    } else if hover_pos == Some(pos) {
                        push_fill_rounded(items, row_rect, Role::Hover, 4.0);
                    }
                    let mut name_l = c.name_l;
                    if let Some(Some(img)) = pane.row_icons.get(i) {
                        push_icon(items, icons, Rect::new(c.name_l, y0 + (ROW_H - 16.0) * 0.5, c.name_l + 16.0, y0 + (ROW_H + 16.0) * 0.5), img);
                        name_l = c.name_l + 22.0;
                    }
                    if pane.view == ViewMode::List {
                        // List view: small icons, one compact column, name and size.
                        let size_l = (l.x1 - 96.0).max(name_l + 60.0);
                        push_text(items, text, Rect::new(name_l, y0, size_l - 8.0, y1), Role::Text, Align::Left, v.arena.name(row));
                        if !meta.is_dir() {
                            scratch.clear();
                            fmt_size(meta.size, scratch);
                            push_text(items, text, Rect::new(size_l, y0, l.x1 - PAD, y1), Role::Muted, Align::Right, scratch);
                        }
                    } else {
                        push_text(items, text, Rect::new(name_l, y0, c.name_r.max(name_l + 8.0), y1), Role::Text, Align::Left, v.arena.name(row));
                        scratch.clear();
                        fmt_type(meta.is_dir(), v.arena.ext(row), scratch);
                        push_text(items, text, Rect::new(c.type_l, y0, c.type_r, y1), Role::Muted, Align::Left, scratch);
                        if !meta.is_dir() {
                            scratch.clear();
                            fmt_size(meta.size, scratch);
                            push_text(items, text, Rect::new(c.size_l, y0, c.size_r, y1), Role::Muted, Align::Right, scratch);
                        }
                        scratch.clear();
                        fmt_filetime(meta.mtime, scratch);
                        push_text(items, text, Rect::new(c.date_l, y0, c.date_r, y1), Role::Muted, Align::Left, scratch);
                    }
                    painted += 1;
                }
            }
        }
    }
    }

    // ---- Marquee outline: four 1 DIP fills ----
    if let Some(m) = pane.marquee {
        if m.r > m.l && m.b > m.t {
            push_fill(items, Rect::new(m.l, m.t, m.r, m.t + 1.0), Role::Selected);
            push_fill(items, Rect::new(m.l, m.b - 1.0, m.r, m.b), Role::Selected);
            push_fill(items, Rect::new(m.l, m.t, m.l + 1.0, m.b), Role::Selected);
            push_fill(items, Rect::new(m.r - 1.0, m.t, m.r, m.b), Role::Selected);
        }
    }

    // ---- Search suggestions (overlay under the search box) ----
    {
        let s = pane.search;
        let n = s.suggestions.len();
        let max_y = l.status_top;
        for (i, txt) in s.suggestions.iter().enumerate() {
            let y0 = s.rect.b + i as f32 * SUGGESTION_ROW_H;
            let y1 = y0 + SUGGESTION_ROW_H;
            if y0 >= max_y {
                break;
            }
            let y1 = y1.min(max_y);
            let r = Rect::new(s.rect.l, y0, s.rect.r, y1);
            push_fill(items, r, if s.suggestion_sel == Some(i) { Role::Selected } else { Role::Bg });
            push_text(items, text, Rect::new(r.l + 6.0, y0, r.r - 6.0, y1), Role::Text, Align::Left, txt);
        }
        if n > 0 {
            let bottom = (s.rect.b + n as f32 * SUGGESTION_ROW_H).min(max_y);
            if bottom > s.rect.b + 0.5 {
                push_fill(items, Rect::new(s.rect.l, s.rect.b, s.rect.l + 1.0, bottom), Role::Line);
                push_fill(items, Rect::new(s.rect.r - 1.0, s.rect.b, s.rect.r, bottom), Role::Line);
                push_fill(items, Rect::new(s.rect.l, bottom - 1.0, s.rect.r, bottom), Role::Line);
            }
        }
    }

    // ---- Address suggestions (overlay over header and list) ----
    if let AddressView::Edit(e) = &pane.address {
        let n = e.suggestions.len();
        let max_y = l.status_top;
        for (i, s) in e.suggestions.iter().enumerate() {
            let y0 = e.rect.b + i as f32 * SUGGESTION_ROW_H;
            let y1 = y0 + SUGGESTION_ROW_H;
            if y0 >= max_y {
                break;
            }
            let y1 = y1.min(max_y);
            let r = Rect::new(e.rect.l + 1.0, y0, e.rect.r - 1.0, y1);
            push_fill(items, r, if e.suggestion_sel == Some(i) { Role::Selected } else { Role::Bg });
            push_text(items, text, Rect::new(r.l + 6.0, y0, r.r - 6.0, y1), Role::Text, Align::Left, s);
        }
        if n > 0 {
            let bottom = (e.rect.b + n as f32 * SUGGESTION_ROW_H).min(max_y);
            if bottom > e.rect.b + 0.5 {
                push_fill(items, Rect::new(e.rect.l, e.rect.b, e.rect.l + 1.0, bottom), Role::Line);
                push_fill(items, Rect::new(e.rect.r - 1.0, e.rect.b, e.rect.r, bottom), Role::Line);
                push_fill(items, Rect::new(e.rect.l, bottom - 1.0, e.rect.r, bottom), Role::Line);
            }
        }
    }

    // ---- Tab rename overlay ----
    if let Some(r) = &pane.rename {
        push_fill_rounded(items, r.rect, Role::Bg, 4.0);
        push_outline(items, r.rect, Role::Accent);
        let tr = Rect::new(r.rect.l + 5.0, r.rect.t + 1.0, r.rect.r - 5.0, r.rect.b - 1.0);
        if r.selected_all && !r.text.is_empty() {
            push_fill(items, tr, Role::Selected);
        }
        push_text(items, text, tr, Role::Text, Align::Left, r.text);
        if !r.selected_all {
            push_fill(items, Rect::new(r.caret_x, r.rect.t + 3.0, r.caret_x + 1.0, r.rect.b - 3.0), Role::Text);
        }
    }

    // ---- Row rename overlay ----
    if let Some(r) = &pane.row_rename {
        push_fill_rounded(items, r.rect, Role::Bg, 4.0);
        push_outline(items, r.rect, Role::Accent);
        let tr = Rect::new(r.rect.l + 4.0, r.rect.t + 1.0, r.rect.r - 4.0, r.rect.b - 1.0);
        if r.selected_all && !r.text.is_empty() {
            push_fill(items, tr, Role::Selected);
        }
        push_text(items, text, tr, Role::Text, Align::Left, r.text);
        if !r.selected_all {
            push_fill(items, Rect::new(r.caret_x, r.rect.t + 3.0, r.caret_x + 1.0, r.rect.b - 3.0), Role::Text);
        }
    }

    // ---- Status bar ----
    let st = l.status_top;
    push_fill(items, Rect::new(l.x0, st, l.x1, st + 1.0), Role::Line);
    push_fill(items, Rect::new(l.x0, st + 1.0, l.x1, l.status_bottom), Role::HeaderBg);
    let srect = Rect::new(l.x0 + PAD, st + 1.0, (l.x1 - PAD).max(l.x0 + PAD), l.status_bottom);
    push_text(items, text, srect, Role::Muted, Align::Left, pane.status_left);
    push_text(items, text, srect, Role::Muted, Align::Right, pane.status_right);

    painted
}

/// Miller columns: one narrow list of names per column, each column a folder.
fn build_miller(items: &mut Vec<Item>, text: &mut Vec<u16>, icons: &mut Vec<SceneIcon>, l: &PaneLayout, mi: &MillerView) -> usize {
    let body = Rect::new(l.x0, l.body_top, l.x1, l.body_bottom);
    let rects = miller_cols(body, mi.cols.len());
    let mut painted = 0usize;
    for (ci, col) in mi.cols.iter().enumerate() {
        let Some(crect) = rects.get(ci) else { break };
        let crect = *crect;
        push_fill(items, crect, if ci % 2 == 0 { Role::Bg } else { Role::HeaderBg });
        push_fill(items, Rect::new(crect.l, crect.t, crect.l + 1.0, crect.b), Role::Line);
        if ci == mi.active {
            push_fill(items, Rect::new(crect.l, crect.t, crect.r, crect.t + 2.0), Role::Accent);
        }
        match col.arena {
            Some(arena) => {
                let total = arena.len();
                let visible = ((crect.b - crect.t - 4.0).max(0.0) / ROW_H).floor() as usize;
                if total == 0 {
                    push_text(items, text, Rect::new(crect.l + 8.0, crect.t + 4.0, crect.r - 4.0, crect.t + 4.0 + ROW_H), Role::Muted, Align::Left, "This folder is empty");
                }
                for i in 0..visible {
                    let pos = col.top + i;
                    if pos >= total {
                        break;
                    }
                    let row = arena.row_at(pos) as usize;
                    let y0 = crect.t + 2.0 + i as f32 * ROW_H;
                    let y1 = y0 + ROW_H;
                    if col.sel_row == Some(row as u32) {
                        push_fill_rounded(items, Rect::new(crect.l + 3.0, y0 + 1.0, crect.r - 2.0, y1 - 1.0), Role::Selected, 4.0);
                    }
                    let mut name_l = crect.l + 8.0;
                    if let Some(Some(img)) = col.icons.get(pos - col.top) {
                        push_icon(items, icons, Rect::new(crect.l + 6.0, y0 + 4.0, crect.l + 22.0, y0 + 20.0), img);
                        name_l = crect.l + 26.0;
                    }
                    push_text(items, text, Rect::new(name_l, y0, (crect.r - 4.0).max(name_l + 8.0), y1), Role::Text, Align::Left, arena.name(row));
                    painted += 1;
                }
            }
            None => {
                let m = col.message.unwrap_or("Reading folder...");
                push_text(items, text, Rect::new(crect.l + 8.0, crect.t + 4.0, crect.r - 4.0, crect.t + 4.0 + ROW_H), Role::Muted, Align::Left, m);
            }
        }
    }
    painted
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::pane_layout;
    use coredir_core::{synth, RowArena};

    const CLEAR_LABEL: &str = "Clear search history";

    fn pane_layouts(count: usize) -> Vec<PaneLayout> {
        if count == 1 {
            vec![pane_layout(0.0, 1600.0, 0.0, 1000.0)]
        } else {
            vec![pane_layout(0.0, 798.0, 0.0, 1000.0), pane_layout(802.0, 1600.0, 0.0, 1000.0)]
        }
    }

    fn small_arena() -> RowArena {
        let mut a = RowArena::new();
        a.push("beta.txt", 2048, 133_500_000_000_000_000, 0);
        a.push("docs", 0, 133_500_000_000_000_000, coredir_core::FLAG_DIR);
        a.sort(SortSpec::default());
        a
    }

    fn default_cols() -> &'static ColumnLayout {
        static COLS: std::sync::OnceLock<ColumnLayout> = std::sync::OnceLock::new();
        COLS.get_or_init(ColumnLayout::new)
    }

    fn plain_pane<'a>(layout: PaneLayout, content: Content<'a>, sort: SortSpec, status_left: &'a str) -> PaneView<'a> {
        PaneView {
            layout,
            focused: true,
            tabs: &[],
            plus: Rect::new(0.0, 0.0, 0.0, 0.0),
            address: AddressView::Empty,
            search: SearchView {
                rect: Rect::default(),
                text: "",
                caret_x: 0.0,
                focused: false,
                selected_all: false,
                suggestions: &[],
                suggestion_sel: None,
            },
            sort,
            content,
            status_left,
            status_right: "Direct2D - 125% DPI",
            marquee: None,
            rename: None,
            row_rename: None,
            view: ViewMode::Details,
            columns: default_cols(),
            row_icons: &[],
            miller: None,
        }
    }

    fn build_one(scene: &mut Scene, pane: PaneView, notice: Option<&str>) -> usize {
        let panes = [pane];
        let input = SceneInput { width: 1600.0, height: 1000.0, notice, sidebar: None, panes: &panes, preview: None, overlay: None, hover: None };
        scene.build(&input)
    }

    #[test]
    fn paints_only_visible_rows_for_100k() {
        let mut a = RowArena::new();
        synth::fill_synthetic(&mut a, 100_000);
        a.sort(SortSpec::default());
        let sel = [a.row_at(0)];
        let mut scene = Scene::new();
        let l = pane_layouts(1)[0];
        let n = build_one(
            &mut scene,
            plain_pane(l, Content::List(ListView { arena: &a, top: 0, selected: &sel }), SortSpec::default(), "100,000 items"),
            None,
        );
        assert_eq!(n, 37);
        assert_eq!(scene.painted_rows, 37);
        assert!(scene.items.len() < 260, "items = {}", scene.items.len());

        // Scrolled to the last page: still 37 painted rows.
        let mut scene2 = Scene::new();
        let top = 100_000 - 37;
        let n = build_one(
            &mut scene2,
            plain_pane(l, Content::List(ListView { arena: &a, top, selected: &[] }), SortSpec::default(), "100,000 items"),
            None,
        );
        assert_eq!(n, 37);
    }

    #[test]
    fn small_folder_rows_cells_and_selection() {
        let a = small_arena();
        let sel = [a.row_at(1)];
        let mut scene = Scene::new();
        let sort = SortSpec { key: SortKey::Size, descending: true, folders_first: true };
        let l = pane_layouts(1)[0];
        let n = build_one(
            &mut scene,
            plain_pane(l, Content::List(ListView { arena: &a, top: 0, selected: &sel }), sort, "5 items"),
            None,
        );
        assert_eq!(n, 2);
        let all: String = String::from_utf16_lossy(&scene.text);
        assert!(all.contains("Name"), "{all}");
        assert!(all.contains("Size \u{25BC}"), "sort arrow on Size: {all}");
        assert!(all.contains("Type"));
        assert!(all.contains("Modified"));
        assert!(all.contains("File folder"));
        assert!(all.contains("TXT File"));
        assert!(all.contains("2.0 KB"));
        assert!(all.contains("5 items"));
        let selected_fills = scene.items.iter().filter(|i| i.fill && i.role == Role::Selected).count();
        assert_eq!(selected_fills, 1);
    }

    #[test]
    fn empty_folder_message_and_notice() {
        let empty = RowArena::new();
        let mut scene = Scene::new();
        let l = pane_layouts(1)[0];
        let n = build_one(&mut scene, plain_pane(l, Content::List(ListView { arena: &empty, top: 0, selected: &[] }), SortSpec::default(), ""), None);
        assert_eq!(n, 0);
        let all = String::from_utf16_lossy(&scene.text);
        assert!(all.contains("This folder is empty"), "{all}");

        // Notice banner takes space at the top: the pane moves down 30 DIP.
        let mut a = RowArena::new();
        synth::fill_synthetic(&mut a, 1000);
        a.sort(SortSpec::default());
        let l = pane_layout(0.0, 1600.0, NOTICE_H, 1000.0 - NOTICE_H);
        let mut scene = Scene::new();
        let n = build_one(
            &mut scene,
            plain_pane(l, Content::List(ListView { arena: &a, top: 0, selected: &[] }), SortSpec::default(), "1,000 items"),
            Some("CoreDir did not close cleanly last time."),
        );
        assert_eq!(n, 36);
        let all = String::from_utf16_lossy(&scene.text);
        assert!(all.contains("did not close cleanly"));
    }

    #[test]
    fn message_and_no_folder_content() {
        let mut scene = Scene::new();
        let l = pane_layouts(1)[0];
        build_one(&mut scene, plain_pane(l, Content::NoFolder, SortSpec::default(), "No folder open"), None);
        let all = String::from_utf16_lossy(&scene.text);
        assert!(all.contains("No folder open"));
        assert_eq!(scene.painted_rows, 0);

        build_one(
            &mut scene,
            plain_pane(l, Content::Message { line1: "D:\\work", line2: "Reading folder..." }, SortSpec::default(), ""),
            None,
        );
        let all = String::from_utf16_lossy(&scene.text);
        assert!(all.contains("D:\\work") && all.contains("Reading folder..."));
    }

    #[test]
    fn marquee_adds_four_outline_fills() {
        let a = small_arena();
        let mut scene = Scene::new();
        let l = pane_layouts(1)[0];
        build_one(&mut scene, plain_pane(l, Content::List(ListView { arena: &a, top: 0, selected: &[] }), SortSpec::default(), ""), None);
        let before = scene.items.len();
        let mut p = plain_pane(l, Content::List(ListView { arena: &a, top: 0, selected: &[] }), SortSpec::default(), "");
        p.marquee = Some(Rect::new(100.0, 100.0, 300.0, 200.0));
        build_one(&mut scene, p, None);
        assert_eq!(scene.items.len(), before + 4);
    }

    #[test]
    fn tabs_address_and_active_tab_accent() {
        let a = small_arena();
        let mut scene = Scene::new();
        let l = pane_layouts(1)[0];
        let tabs = [
            TabView {
                rect: Rect::new(0.0, 0.0, 90.0, 28.0),
                title_rect: Rect::new(8.0, 0.0, 70.0, 28.0),
                close_rect: Rect::new(72.0, 0.0, 90.0, 28.0),
                title: "docs",
                active: true,
            },
            TabView {
                rect: Rect::new(90.0, 0.0, 180.0, 28.0),
                title_rect: Rect::new(98.0, 0.0, 160.0, 28.0),
                close_rect: Rect::new(162.0, 0.0, 180.0, 28.0),
                title: "work",
                active: false,
            },
        ];
        let crumbs = [
            CrumbView { rect: Rect::new(13.0, 31.0, 40.0, 53.0), label: "D:" },
            CrumbView { rect: Rect::new(52.0, 31.0, 90.0, 53.0), label: "Work" },
        ];
        let mut p = plain_pane(l, Content::List(ListView { arena: &a, top: 0, selected: &[] }), SortSpec::default(), "2 items");
        p.tabs = &tabs;
        p.plus = Rect::new(182.0, 0.0, 208.0, 28.0);
        p.address = AddressView::Breadcrumb { crumbs: &crumbs, ellipsis: false };
        build_one(&mut scene, p, None);
        let all = String::from_utf16_lossy(&scene.text);
        assert!(all.contains("docs") && all.contains("work") && all.contains("+") && all.contains("\u{00D7}"));
        assert!(all.contains("D:") && all.contains("Work") && all.contains("\u{203A}"));
        // Accent: one 2 DIP bar on the active tab + ... none elsewhere here.
        let accent = scene.items.iter().filter(|i| i.fill && i.role == Role::Accent).count();
        assert_eq!(accent, 1);
    }

    #[test]
    fn search_box_draws_placeholder_text_and_focus_caret() {
        let l = pane_layouts(1)[0];
        let mut scene = Scene::new();
        let mut p = plain_pane(l, Content::NoFolder, SortSpec::default(), "");
        p.search = SearchView {
            rect: search_box(&l),
            text: "",
            caret_x: 0.0,
            focused: false,
            selected_all: false,
            suggestions: &[],
            suggestion_sel: None,
        };
        build_one(&mut scene, p, None);
        let all = String::from_utf16_lossy(&scene.text);
        assert!(all.contains("Search"), "placeholder: {all}");

        let mut p = plain_pane(l, Content::NoFolder, SortSpec::default(), "");
        let sb = search_box(&l);
        let sugg = vec!["\u{2605} report ext:pdf".to_string(), CLEAR_LABEL.to_string()];
        p.search = SearchView {
            rect: sb,
            text: "report ext:pdf",
            caret_x: sb.l + 30.0,
            focused: true,
            selected_all: false,
            suggestions: &sugg,
            suggestion_sel: Some(0),
        };
        build_one(&mut scene, p, None);
        let all = String::from_utf16_lossy(&scene.text);
        assert!(all.contains("report ext:pdf"), "{all}");
        assert!(!all.contains("\nSearch\n"));
        // Focused box: one rounded accent outline and a caret fill.
        let outline = scene
            .items
            .iter()
            .find(|i| i.fill && i.outline && i.role == Role::Accent)
            .expect("focused search outline");
        assert_eq!(outline.rect, sb);
        assert!(outline.radius > 0.0);
        assert!(scene.items.iter().any(|i| i.fill && !i.outline && i.role == Role::Text && (i.rect.l - (sb.l + 30.0)).abs() < 0.01 && (i.rect.r - i.rect.l - 1.0).abs() < 0.01), "caret fill");
        // The search box stays inside the address bar band.
        assert_eq!(sb.t, l.address_top + 3.0);
        assert_eq!(sb.b, l.address_bottom - 4.0);
        // Suggestion rows are drawn below the box; the selected row has a
        // Selected fill.
        let all = String::from_utf16_lossy(&scene.text);
        assert!(all.contains(CLEAR_LABEL), "{all}");
        let row_y = sb.b;
        assert!(scene.items.iter().any(|i| i.fill
            && i.role == Role::Selected
            && (i.rect.t - row_y).abs() < 0.01
            && (i.rect.l - sb.l).abs() < 0.01));
    }

    #[test]
    fn address_edit_shows_text_caret_and_suggestions() {
        let mut scene = Scene::new();
        let l = pane_layouts(1)[0];
        let box_rect = address_box(&l);
        let sugg = vec!["D:\\Work\\Reports".to_string(), "D:\\Work".to_string()];
        let mut p = plain_pane(l, Content::NoFolder, SortSpec::default(), "");
        p.address = AddressView::Edit(AddressEditView {
            rect: box_rect,
            text: "D:\\Wo",
            caret_x: box_rect.l + 50.0,
            selected_all: false,
            suggestions: &sugg,
            suggestion_sel: Some(1),
        });
        build_one(&mut scene, p, None);
        let all = String::from_utf16_lossy(&scene.text);
        assert!(all.contains("D:\\Wo") && all.contains("D:\\Work\\Reports") && all.contains("D:\\Work"));
        // Selected suggestion row has a Selected fill at the second row.
        let row_y = box_rect.b + SUGGESTION_ROW_H;
        assert!(scene.items.iter().any(|i| i.fill
            && i.role == Role::Selected
            && (i.rect.t - row_y).abs() < 0.01
            && (i.rect.l - (box_rect.l + 1.0)).abs() < 0.01));
    }

    #[test]
    fn dual_pane_paints_both_lists_and_sidebar() {
        let a = small_arena();
        let mut scene = Scene::new();
        let ls = pane_layouts(2);
        let p0 = plain_pane(ls[0], Content::List(ListView { arena: &a, top: 0, selected: &[] }), SortSpec::default(), "2 items");
        let p1 = plain_pane(ls[1], Content::List(ListView { arena: &a, top: 0, selected: &[] }), SortSpec::default(), "2 items");
        let panes = [p0, p1];
        let srows = [SidebarRowView {
            rect: Rect::new(0.0, 6.0, 209.0, 30.0),
            indent: 10.0,
            header: true,
            label: "Quick Access",
            detail: "",
        }];
        let sb = SidebarView { rect: Rect::new(0.0, 0.0, 210.0, 1000.0), rows: &srows };
        let input = SceneInput { width: 1600.0, height: 1000.0, notice: None, sidebar: Some(sb), panes: &panes, preview: None, overlay: None, hover: None };
        let n = scene.build(&input);
        assert_eq!(n, 4); // 2 rows in each pane
        assert_eq!(scene.painted_rows, 4);
        let all = String::from_utf16_lossy(&scene.text);
        assert!(all.contains("Quick Access"));
    }

    #[test]
    fn details_icons_grid_and_miller() {
        let a = small_arena();
        let img = Arc::new(IconImage::synthetic(16, 16, [0x20, 0x80, 0xC0, 0xFF]));
        let icons: Vec<Option<Arc<IconImage>>> = vec![Some(Arc::clone(&img)), Some(Arc::clone(&img))];
        let l = pane_layouts(1)[0];
        let mut scene = Scene::new();
        // Details view: one 16 DIP icon per visible row, name shifted right.
        let mut p = plain_pane(l, Content::List(ListView { arena: &a, top: 0, selected: &[] }), SortSpec::default(), "2 items");
        p.row_icons = &icons;
        build_one(&mut scene, p, None);
        assert_eq!(scene.icons.len(), 1);
        let icon_items: Vec<&Item> = scene.items.iter().filter(|i| i.icon != NO_ICON).collect();
        assert_eq!(icon_items.len(), 2);
        assert_eq!(icon_items[0].rect.l, 8.0);
        assert!((icon_items[0].rect.r - icon_items[0].rect.l - 16.0).abs() < 0.01);
        let all = String::from_utf16_lossy(&scene.text);
        assert!(all.contains("beta.txt") && all.contains("docs"));

        // Grid view: 112 DIP cells, 48 DIP icons, names under the icons.
        let mut p = plain_pane(l, Content::List(ListView { arena: &a, top: 0, selected: &[] }), SortSpec::default(), "2 items");
        p.view = ViewMode::Grid;
        let big = Arc::new(IconImage::synthetic(48, 48, [0x40, 0x40, 0x40, 0xFF]));
        let gicons: Vec<Option<Arc<IconImage>>> = vec![Some(Arc::clone(&big)), Some(Arc::clone(&big))];
        p.row_icons = &gicons;
        let mut scene = Scene::new();
        let n = build_one(&mut scene, p, None);
        assert_eq!(n, 2);
        let icon_items: Vec<&Item> = scene.items.iter().filter(|i| i.icon != NO_ICON).collect();
        assert_eq!(icon_items.len(), 2);
        assert!((icon_items[0].rect.r - icon_items[0].rect.l - 48.0).abs() < 0.01);
        assert!(icon_items[1].rect.l > icon_items[0].rect.l + 100.0);
        let all = String::from_utf16_lossy(&scene.text);
        assert!(all.contains("beta.txt") && all.contains("docs"));
        // No column headers in grid view.
        assert!(!all.contains("Modified"));

        // Miller columns: two columns side by side, selected row highlighted.
        let a2 = small_arena();
        let cols = [
            MillerColView { rect: Rect::default(), arena: Some(&a), message: None, top: 0, sel_row: Some(a.row_at(1)), icons: &icons, key_prefix: 1 },
            MillerColView { rect: Rect::default(), arena: Some(&a2), message: None, top: 0, sel_row: None, icons: &[], key_prefix: 2 },
        ];
        let mv = MillerView { cols: &cols, active: 1 };
        let mut p = plain_pane(l, Content::List(ListView { arena: &a, top: 0, selected: &[] }), SortSpec::default(), "2 items");
        p.view = ViewMode::Columns;
        p.miller = Some(mv);
        let mut scene = Scene::new();
        let n = build_one(&mut scene, p, None);
        assert_eq!(n, 4);
        let all = String::from_utf16_lossy(&scene.text);
        assert_eq!(all.matches("beta.txt").count(), 2);
        assert!(all.contains("docs"));
        assert!(!all.contains("Modified"));
        let sel = scene.items.iter().filter(|i| i.fill && i.role == Role::Selected).count();
        assert_eq!(sel, 1);
        let acc = scene.items.iter().filter(|i| i.fill && i.role == Role::Accent).count();
        assert_eq!(acc, 1);
    }

    #[test]
    fn custom_columns_reorder_header_and_cells() {
        let a = small_arena();
        let c = ColumnLayout::parse("size:120,name:200,type:100,date:132").unwrap();
        let l = pane_layouts(1)[0];
        let mut p = plain_pane(l, Content::List(ListView { arena: &a, top: 0, selected: &[] }), SortSpec::default(), "2 items");
        p.columns = &c;
        let mut scene = Scene::new();
        build_one(&mut scene, p, None);
        // Header labels are emitted in the custom order; cells sit in the
        // same column rectangles (compare screen x, not text order).
        let x_of = |pred: &dyn Fn(&str) -> bool| -> f32 {
            scene
                .items
                .iter()
                .filter(|i| !i.fill && i.icon == NO_ICON && i.text_len > 0)
                .find_map(|i| {
                    let s = String::from_utf16_lossy(&scene.text[i.text_start as usize..(i.text_start + i.text_len) as usize]);
                    if pred(&s) {
                        Some(i.rect.l)
                    } else {
                        None
                    }
                })
                .unwrap_or(f32::NAN)
        };
        let size_h = x_of(&|s| s == "Size");
        let name_h = x_of(&|s| s.starts_with("Name"));
        let type_h = x_of(&|s| s == "Type");
        assert!(size_h < name_h && name_h < type_h, "header order: {size_h} {name_h} {type_h}");
        let size_v = x_of(&|s| s == "2.0 KB");
        let name_v = x_of(&|s| s == "beta.txt");
        let type_v = x_of(&|s| s == "TXT File");
        assert!(size_v < name_v && name_v < type_v, "cell order: {size_v} {name_v} {type_v}");
    }

    #[test]
    fn hover_fills_rows_tabs_and_sidebar() {
        let a = small_arena();
        let mut scene = Scene::new();
        // A row under the pointer gets one rounded Hover fill.
        let l = pane_layouts(1)[0];
        let p = plain_pane(l, Content::List(ListView { arena: &a, top: 0, selected: &[] }), SortSpec::default(), "2 items");
        let panes = [p];
        let row_y = l.body_top + ROW_H * 1.5;
        let input = SceneInput { width: 1600.0, height: 1000.0, notice: None, sidebar: None, panes: &panes, preview: None, overlay: None, hover: Some((100.0, row_y)) };
        scene.build(&input);
        let hovers: Vec<&Item> = scene.items.iter().filter(|i| i.fill && i.role == Role::Hover).collect();
        assert_eq!(hovers.len(), 1, "row hover");
        assert!(hovers[0].radius > 0.0);
        assert!(hovers[0].rect.t > l.body_top + ROW_H - 1.5 && hovers[0].rect.b < l.body_top + 2.0 * ROW_H + 1.5);
        // Sidebar row hover: an inset pill inside the sidebar.
        let l2 = pane_layout(210.0, 1600.0, 0.0, 1000.0);
        let p2 = plain_pane(l2, Content::NoFolder, SortSpec::default(), "");
        let panes2 = [p2];
        let srows = [SidebarRowView { rect: Rect::new(0.0, 6.0, 209.0, 30.0), indent: 10.0, header: false, label: "Desktop", detail: "" }];
        let sb = SidebarView { rect: Rect::new(0.0, 0.0, 210.0, 1000.0), rows: &srows };
        let input = SceneInput { width: 1600.0, height: 1000.0, notice: None, sidebar: Some(sb), panes: &panes2, preview: None, overlay: None, hover: Some((100.0, 12.0)) };
        scene.build(&input);
        let sidebar_hover: Vec<&Item> = scene.items.iter().filter(|i| i.fill && i.role == Role::Hover && (i.rect.l - 4.0).abs() < 0.01).collect();
        assert_eq!(sidebar_hover.len(), 1, "sidebar hover");
        // Tab hover: a rounded pill for the inactive tab; the active tab
        // keeps its accent underline.
        let l3 = pane_layouts(1)[0];
        let tabs = [
            TabView { rect: Rect::new(0.0, 0.0, 90.0, 28.0), title_rect: Rect::new(8.0, 0.0, 70.0, 28.0), close_rect: Rect::new(72.0, 0.0, 90.0, 28.0), title: "docs", active: true },
            TabView { rect: Rect::new(90.0, 0.0, 180.0, 28.0), title_rect: Rect::new(98.0, 0.0, 160.0, 28.0), close_rect: Rect::new(162.0, 0.0, 180.0, 28.0), title: "work", active: false },
        ];
        let mut p3 = plain_pane(l3, Content::NoFolder, SortSpec::default(), "");
        p3.tabs = &tabs;
        p3.plus = Rect::new(182.0, 0.0, 208.0, 28.0);
        let panes3 = [p3];
        let input = SceneInput { width: 1600.0, height: 1000.0, notice: None, sidebar: None, panes: &panes3, preview: None, overlay: None, hover: Some((100.0, 12.0)) };
        scene.build(&input);
        let tab_hover: Vec<&Item> = scene.items.iter().filter(|i| i.fill && i.role == Role::Hover && i.rect.l >= 90.0 && i.rect.r <= 180.0).collect();
        assert_eq!(tab_hover.len(), 1, "inactive tab hover");
        let accent = scene.items.iter().filter(|i| i.fill && !i.outline && i.role == Role::Accent).count();
        assert_eq!(accent, 1, "active tab accent underline");
        // Hover over the "+" button.
        let input = SceneInput { hover: Some((195.0, 12.0)), ..input };
        scene.build(&input);
        assert!(scene.items.iter().any(|i| i.fill && i.role == Role::Hover && (i.rect.l - 184.0).abs() < 0.01), "plus hover");
    }
}
