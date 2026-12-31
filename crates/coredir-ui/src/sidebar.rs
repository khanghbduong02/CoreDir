//! Sidebar model: Quick Access pins, drives under "This PC", Network and
//! Recycle Bin. The Windows queries live in `sys` and run on the settings
//! worker; layout and hit-testing are in `layout`.

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SidebarPin {
    pub label: String,
    pub path: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SidebarDrive {
    /// e.g. "OS (C:)" or "Local Disk (D:)".
    pub label: String,
    /// e.g. "414 GB free".
    pub free_text: String,
    /// Root folder, e.g. "C:\\".
    pub path: String,
}

/// What the sidebar worker collected.
#[derive(Clone, Debug, Default)]
pub struct SidebarData {
    pub pins: Vec<SidebarPin>,
    pub drives: Vec<SidebarDrive>,
}

/// One Delete Vault entry shown in the sidebar (Phase 3C UI).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SidebarVaultEntry {
    pub id: String,
    pub label: String,
    pub detail: String,
}

/// Sidebar state. `visible` is the collapsed flag; `drives_open` expands the
/// "This PC" node.
#[derive(Clone, Debug)]
pub struct Sidebar {
    pub visible: bool,
    pub pins: Vec<SidebarPin>,
    pub drives: Vec<SidebarDrive>,
    pub drives_open: bool,
    /// Delete Vault is on (`VAULT on`).
    pub vault_on: bool,
    /// Latest Delete Vault entries (from `VAULTSTATUS`).
    pub vault_entries: Vec<SidebarVaultEntry>,
    /// An update is available or downloaded and waits for a restart.
    pub update_new: bool,
}

impl Default for Sidebar {
    fn default() -> Self {
        Self::new()
    }
}

impl Sidebar {
    pub fn new() -> Self {
        Self { visible: true, pins: Vec::new(), drives: Vec::new(), drives_open: true, vault_on: false, vault_entries: Vec::new(), update_new: false }
    }

    pub fn apply(&mut self, data: SidebarData) {
        self.pins = data.pins;
        self.drives = data.drives;
    }
}

/// A sidebar row for the scene and for hit-testing.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SidebarRowKind {
    HeaderQuickAccess,
    Pin(usize),
    ThisPc,
    Drive(usize),
    Network,
    RecycleBin,
    /// "Updates" / "Updates (new)"; a click opens the Updates panel.
    Updates,
    /// "Delete Vault (N)" / "Delete Vault (off)"; a click opens the vault panel.
    VaultHeader,
    /// Vault entry `i`; a click opens the vault panel on that entry.
    VaultEntry(usize),
}

#[derive(Clone, Debug)]
pub struct SidebarRow {
    /// Full-width row rectangle in DIPs.
    pub rect: crate::scene::Rect,
    /// Left text indent in DIPs.
    pub indent: f32,
    pub kind: SidebarRowKind,
    pub label: String,
    pub detail: String,
}
