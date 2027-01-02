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
    /// Cloud sync folders found on this PC (OneDrive, Proton Drive, ...).
    pub cloud: Vec<SidebarPin>,
    /// Network shares found by Windows (mapped, remembered and discovered).
    pub network: Vec<SidebarPin>,
    /// Known folders under "Libraries" (Documents, Music, Pictures, Videos).
    pub libraries: Vec<SidebarPin>,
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
    /// Pins the user added (stored in `pins.txt`); the defaults above stay.
    pub user_pins: Vec<SidebarPin>,
    pub drives: Vec<SidebarDrive>,
    pub cloud: Vec<SidebarPin>,
    pub network: Vec<SidebarPin>,
    pub libraries: Vec<SidebarPin>,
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
        Self {
            visible: true,
            pins: Vec::new(),
            user_pins: Vec::new(),
            drives: Vec::new(),
            cloud: Vec::new(),
            network: Vec::new(),
            libraries: Vec::new(),
            drives_open: true,
            vault_on: false,
            vault_entries: Vec::new(),
            update_new: false,
        }
    }

    pub fn apply(&mut self, data: SidebarData) {
        self.pins = data.pins;
        self.drives = data.drives;
        self.cloud = data.cloud;
        self.network = data.network;
        self.libraries = data.libraries;
    }

    /// Default pins followed by the user's pins (no path twice).
    pub fn all_pins(&self) -> Vec<SidebarPin> {
        let mut out = self.pins.clone();
        for p in &self.user_pins {
            if !p.path.is_empty() && !out.iter().any(|x| x.path.eq_ignore_ascii_case(&p.path)) {
                out.push(p.clone());
            }
        }
        out
    }

    /// True when `path` is one of the user's own pins.
    pub fn is_user_pinned(&self, path: &str) -> bool {
        self.user_pins.iter().any(|p| p.path.eq_ignore_ascii_case(path))
    }
}

/// A sidebar row for the scene and for hit-testing.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SidebarRowKind {
    /// "Home": opens the Home panel (Quick Access pins and recent folders).
    Home,
    /// "Shelf": opens the Shelf panel (staged files).
    Shelf,
    /// "Tags": opens the Tags panel.
    Tags,
    /// "Workspaces": opens the Workspaces panel.
    Workspaces,
    /// "Convert file...": opens the built-in converter panel.
    Convert,
    /// "Group by...": opens the Group by summary panel.
    GroupBy,
    /// "Edit ZIP...": opens the ZIP archive editor panel.
    ZipEdit,
    /// "Network tree...": opens the Network tree panel.
    NetworkTree,
    /// "Shell folders...": opens the shell namespace launcher.
    ShellFolders,
    HeaderQuickAccess,
    Pin(usize),
    /// "Libraries" header shown when known folders exist.
    HeaderLibraries,
    /// Library folder `i` in `Sidebar::libraries`.
    Library(usize),
    ThisPc,
    Drive(usize),
    /// "Cloud" header shown when cloud folders exist.
    HeaderCloud,
    /// Cloud folder `i` in `Sidebar::cloud`.
    Cloud(usize),
    /// "Network": opens the Windows network places shell folder.
    Network,
    /// Network share `i` in `Sidebar::network`.
    NetworkShare(usize),
    /// "Map network drive...": opens the Windows Map Network Drive dialog.
    MapNetwork,
    RecycleBin,
    /// "Control Panel": opens the in-app Control Panel launcher panel.
    ControlPanel,
    /// "Updates" / "Updates (new)"; a click opens the Updates panel.
    Updates,
    /// "Settings": opens the Settings panel (Folder Options).
    Settings,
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
