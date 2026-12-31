//! User settings: a small flat TOML file with defaults.
//!
//! Phase 1A added `theme`; Phase 1B adds `folders_first` (folders sort before
//! files in the list); Phase 1D adds `theme = "system"` (follow Windows),
//! `verify_copy`, `helper`, `hotkey`, `view` and `details_columns`. The parser
//! is a deliberately small TOML subset (`key = value`, comments, strings,
//! booleans, integers) so the app needs no extra dependency. Unknown keys are
//! ignored and a bad value falls back to the default for that key.

use std::fs;
use std::io::Write as _;
use std::path::Path;

pub const SETTINGS_VERSION: u32 = 1;

/// Default update manifest: the `latest.json` asset of the newest GitHub
/// release. `settings.toml` key `update_manifest` can point elsewhere.
pub const DEFAULT_UPDATE_MANIFEST: &str =
    "https://github.com/khanghbduong02/CoreDir/releases/latest/download/latest.json";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThemeSetting {
    /// Follow the Windows app theme (light or dark).
    System,
    Light,
    Dark,
}

impl ThemeSetting {
    pub fn as_str(self) -> &'static str {
        match self {
            ThemeSetting::System => "system",
            ThemeSetting::Light => "light",
            ThemeSetting::Dark => "dark",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ViewSetting {
    #[default]
    Details,
    List,
    Tiles,
    Grid,
    Columns,
}

impl ViewSetting {
    pub fn as_str(self) -> &'static str {
        match self {
            ViewSetting::Details => "details",
            ViewSetting::List => "list",
            ViewSetting::Tiles => "tiles",
            ViewSetting::Grid => "grid",
            ViewSetting::Columns => "columns",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    pub version: u32,
    pub theme: ThemeSetting,
    /// Folders sort before files (also when descending).
    pub folders_first: bool,
    /// Read every copy back and compare it with the source before it gets its final name.
    pub verify_copy: bool,
    /// Keep a small warm helper process after the window closes.
    pub helper: bool,
    /// Global hotkey to open CoreDir, e.g. "Ctrl+Alt+E"; empty = off.
    pub hotkey: String,
    /// Global Quick Find hotkey (focus the search box), e.g. "Ctrl+Shift+F"; empty = off.
    pub quick_find_hotkey: String,
    /// Last view mode (details, grid or columns).
    pub view: ViewSetting,
    /// Custom details column order and widths, e.g. "name,type,size,date:520,92,88,132"; empty = defaults.
    pub details_columns: String,
    /// Skip the default name-index folders (Windows, AppData, caches, ...).
    pub index_skip_defaults: bool,
    /// Extra folder names skipped by the name index (comma separated).
    pub index_skips: String,
    /// Default skip names the user turned off (comma separated, e.g. "build,dist").
    pub index_skip_off: String,
    /// Content search (`content:<words>` in the search box) is on.
    pub content_search: bool,
    /// Update manifest URL or local file path (empty = no update checks).
    pub update_manifest: String,
    /// Check for updates in the background once a day when the window opens.
    pub update_auto: bool,
    /// Show hidden and system items (Ctrl+H toggles it; hidden by default).
    pub show_hidden: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            version: SETTINGS_VERSION,
            theme: ThemeSetting::System,
            folders_first: true,
            verify_copy: false,
            helper: true,
            hotkey: String::new(),
            quick_find_hotkey: "Ctrl+Shift+F".to_string(),
            view: ViewSetting::Details,
            details_columns: String::new(),
            index_skip_defaults: true,
            index_skips: String::new(),
            index_skip_off: String::new(),
            content_search: true,
            update_manifest: DEFAULT_UPDATE_MANIFEST.to_string(),
            update_auto: true,
            show_hidden: false,
        }
    }
}

impl Settings {
    /// Serialize with the default layout (header comment + keys).
    pub fn to_toml(&self) -> String {
        format!(
            "# CoreDir settings\nversion = {}\ntheme = \"{}\"\nfolders_first = {}\nverify_copy = {}\nhelper = {}\nhotkey = \"{}\"\nquick_find_hotkey = \"{}\"\nview = \"{}\"\ndetails_columns = \"{}\"\nindex_skip_defaults = {}\nindex_skips = \"{}\"\nindex_skip_off = \"{}\"\ncontent_search = {}\nupdate_manifest = \"{}\"\nupdate_auto = {}\nshow_hidden = {}\n",
            self.version,
            self.theme.as_str(),
            self.folders_first,
            self.verify_copy,
            self.helper,
            self.hotkey,
            self.quick_find_hotkey,
            self.view.as_str(),
            self.details_columns,
            self.index_skip_defaults,
            self.index_skips,
            self.index_skip_off,
            self.content_search,
            self.update_manifest,
            self.update_auto,
            self.show_hidden
        )
    }
}

/// A global hotkey string: ASCII letters, digits, '+' and spaces, up to 40
/// characters. Empty means "off" and is valid.
fn valid_hotkey(s: &str) -> bool {
    s.len() <= 40 && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '+' || c == ' ')
}

/// Custom column layout: `order:widths` over [a-z0-9,:._], up to 200 chars.
fn valid_columns(s: &str) -> bool {
    s.len() <= 200 && s.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, ',' | ':' | '.' | '_'))
}

/// Update manifest source: empty (off), or up to 500 characters without
/// control characters or double quotes (so it fits the TOML writer).
pub fn valid_update_manifest(s: &str) -> bool {
    s.len() <= 500 && s.chars().all(|c| !c.is_control() && c != '"')
}

/// Comma-separated folder names for the name-index skip list: up to 300
/// characters, no quotes, slashes, '=', '#' or control characters.
fn valid_skip_names(s: &str) -> bool {
    s.len() <= 300 && s.chars().all(|c| !c.is_control() && !matches!(c, '"' | '\\' | '/' | '=' | '#'))
}

/// Parse the flat TOML subset. Missing or invalid keys keep their default.
pub fn parse(text: &str) -> Settings {
    let mut s = Settings::default();
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with('[') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        let value = value.trim();
        let word = value.split_whitespace().next().unwrap_or("");
        match key {
            "version" => {
                if let Ok(v) = word.parse::<u32>() {
                    if v == SETTINGS_VERSION {
                        s.version = v;
                    }
                }
            }
            "theme" => match parse_string(value).as_deref() {
                Some("system") => s.theme = ThemeSetting::System,
                Some("light") => s.theme = ThemeSetting::Light,
                Some("dark") => s.theme = ThemeSetting::Dark,
                _ => {}
            },
            "folders_first" => match word {
                "true" => s.folders_first = true,
                "false" => s.folders_first = false,
                _ => {}
            },
            "verify_copy" => match word {
                "true" => s.verify_copy = true,
                "false" => s.verify_copy = false,
                _ => {}
            },
            "helper" => match word {
                "true" => s.helper = true,
                "false" => s.helper = false,
                _ => {}
            },
            "hotkey" => {
                if let Some(v) = parse_string(value) {
                    if valid_hotkey(&v) {
                        s.hotkey = v;
                    }
                }
            }
            "quick_find_hotkey" => {
                if let Some(v) = parse_string(value) {
                    if valid_hotkey(&v) {
                        s.quick_find_hotkey = v;
                    }
                }
            }
            "view" => match parse_string(value).as_deref() {
                Some("details") => s.view = ViewSetting::Details,
                Some("list") => s.view = ViewSetting::List,
                Some("tiles") => s.view = ViewSetting::Tiles,
                Some("grid") => s.view = ViewSetting::Grid,
                Some("columns") => s.view = ViewSetting::Columns,
                _ => {}
            },
            "details_columns" => {
                if let Some(v) = parse_string(value) {
                    if valid_columns(&v) {
                        s.details_columns = v;
                    }
                }
            }
            "index_skip_defaults" => match word {
                "true" => s.index_skip_defaults = true,
                "false" => s.index_skip_defaults = false,
                _ => {}
            },
            "index_skips" => {
                if let Some(v) = parse_string(value) {
                    if valid_skip_names(&v) {
                        s.index_skips = v;
                    }
                }
            }
            "index_skip_off" => {
                if let Some(v) = parse_string(value) {
                    if valid_skip_names(&v) {
                        s.index_skip_off = v;
                    }
                }
            }
            "content_search" => match word {
                "true" => s.content_search = true,
                "false" => s.content_search = false,
                _ => {}
            },
            "update_manifest" => {
                if let Some(v) = parse_string(value) {
                    if valid_update_manifest(&v) {
                        s.update_manifest = v;
                    }
                }
            }
            "update_auto" => match word {
                "true" => s.update_auto = true,
                "false" => s.update_auto = false,
                _ => {}
            },
            "show_hidden" => match word {
                "true" => s.show_hidden = true,
                "false" => s.show_hidden = false,
                _ => {}
            },
            _ => {}
        }
    }
    s
}

/// First TOML basic-string value on a line (ignores a trailing `# comment`).
fn parse_string(value: &str) -> Option<String> {
    let rest = value.strip_prefix('"')?;
    let end = rest.find('"')?;
    Some(rest[..end].to_string())
}

/// Load settings from `path`. If the file does not exist, write defaults
/// (atomically: temp file then rename). Read or write errors give defaults.
/// Returns the settings and whether the file was created.
pub fn load_or_create(path: &Path) -> (Settings, bool) {
    match fs::read_to_string(path) {
        Ok(text) => (parse(&text), false),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let defaults = Settings::default();
            let created = write_defaults(path, &defaults);
            (defaults, created)
        }
        Err(_) => (Settings::default(), false),
    }
}

fn write_defaults(path: &Path, settings: &Settings) -> bool {
    let Some(parent) = path.parent() else { return false };
    if fs::create_dir_all(parent).is_err() {
        return false;
    }
    let tmp = path.with_extension("toml.tmp");
    let ok = fs::File::create(&tmp)
        .and_then(|mut f| f.write_all(settings.to_toml().as_bytes()))
        .is_ok();
    if !ok {
        let _ = fs::remove_file(&tmp);
        return false;
    }
    if fs::rename(&tmp, path).is_err() {
        let _ = fs::remove_file(&tmp);
        return false;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> std::path::PathBuf {
        let p = std::env::temp_dir().join(format!(
            "coredir-settings-test-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&p).unwrap();
        p
    }

    #[test]
    fn defaults_round_trip() {
        let s = Settings::default();
        assert_eq!(s.theme, ThemeSetting::System);
        assert_eq!(s.view, ViewSetting::Details);
        assert!(s.folders_first && s.helper);
        assert!(!s.verify_copy);
        assert_eq!(s.hotkey, "");
        assert_eq!(s.quick_find_hotkey, "Ctrl+Shift+F");
        assert_eq!(s.details_columns, "");
        let text = s.to_toml();
        assert_eq!(parse(&text), s);
        // Quick Find hotkey: a custom value round-trips, empty turns it off.
        let custom = parse("quick_find_hotkey = \"Ctrl+Alt+G\"\n");
        assert_eq!(custom.quick_find_hotkey, "Ctrl+Alt+G");
        let off = parse("quick_find_hotkey = \"\"\n");
        assert_eq!(off.quick_find_hotkey, "");
        // A bad value keeps the default.
        let bad = parse("quick_find_hotkey = \"Ctrl+<F>\"\n");
        assert_eq!(bad.quick_find_hotkey, "Ctrl+Shift+F");
    }

    #[test]
    fn parse_values_comments_and_bad_input() {
        let s = parse(
            "# comment\n\
             version = 1\ntheme = \"dark\" # inline comment\n",
        );
        assert_eq!(s.theme, ThemeSetting::Dark);
        assert_eq!(s.version, 1);

        // Bad or unknown values keep defaults; unknown keys are ignored.
        let s = parse("theme = \"blue\"\nversion = 99\nfuture_key = true\nbroken line\n");
        assert_eq!(s, Settings::default());
        let s = parse("theme = 'dark'\nfolders_first = maybe\n");
        assert_eq!(s.theme, ThemeSetting::System);
        assert!(s.folders_first);

        let s = parse("folders_first = false # files first\n");
        assert!(!s.folders_first);
    }

    #[test]
    fn new_keys_round_trip() {
        let s = Settings {
            theme: ThemeSetting::System,
            folders_first: false,
            verify_copy: true,
            helper: false,
            hotkey: "Ctrl+Alt+E".into(),
            view: ViewSetting::Grid,
            details_columns: "name,size,type,date:520,88,92,132".into(),
            ..Settings::default()
        };
        assert_eq!(parse(&s.to_toml()), s);

        let s = parse("theme = \"light\"\nview = \"columns\"\nverify_copy = true\nhelper = false\nhotkey = \"Ctrl+Shift+C\"\ndetails_columns = \"size,name:200,300\"\n");
        assert_eq!(s.theme, ThemeSetting::Light);
        assert_eq!(s.view, ViewSetting::Columns);
        assert!(s.verify_copy);
        assert!(!s.helper);
        assert_eq!(s.hotkey, "Ctrl+Shift+C");
        assert_eq!(s.details_columns, "size,name:200,300");
    }

    #[test]
    fn bad_new_values_keep_defaults() {
        let d = Settings::default();
        let s = parse("view = \"bogus\"\nverify_copy = yes\nhelper = 1\nhotkey = \"Ctrl+<E>\"\ndetails_columns = \"name;DROP\"\nshow_hidden = maybe\n");
        assert_eq!(s, d);
        let s = parse("view = \"tiles\"\nshow_hidden = true\n");
        assert_eq!(s.view, ViewSetting::Tiles);
        assert!(s.show_hidden);
        assert_eq!(parse(&s.to_toml()), s);
        let s = parse("view = \"list\"\n");
        assert_eq!(s.view, ViewSetting::List);
        assert_eq!(parse(&Settings { view: ViewSetting::List, ..Settings::default() }.to_toml()).view, ViewSetting::List);
        let long = "a".repeat(41);
        let s = parse(&format!("hotkey = \"{long}\"\n"));
        assert_eq!(s.hotkey, "");
    }

    #[test]
    fn index_skip_settings_round_trip() {
        let d = Settings::default();
        assert!(d.index_skip_defaults);
        assert_eq!(d.index_skips, "");
        assert_eq!(d.index_skip_off, "");
        let s = Settings {
            index_skip_defaults: false,
            index_skips: "Temp, my cache".into(),
            index_skip_off: "build,dist".into(),
            ..Settings::default()
        };
        assert_eq!(parse(&s.to_toml()), s);
        let bad = parse("index_skip_defaults = perhaps\nindex_skips = \"a/b\"\nindex_skip_off = \"c\\\\d\"\n");
        assert_eq!(bad, Settings::default());
    }

    #[test]
    fn update_settings_round_trip() {
        let d = Settings::default();
        assert_eq!(d.update_manifest, DEFAULT_UPDATE_MANIFEST);
        assert!(d.update_auto);
        let s = Settings {
            update_manifest: "D:\\updates\\latest.json".into(),
            update_auto: false,
            ..Settings::default()
        };
        assert_eq!(parse(&s.to_toml()), s);
        assert_eq!(parse(&s.to_toml()).update_manifest, "D:\\updates\\latest.json");
        // Empty turns checks off.
        let off = parse("update_manifest = \"\"\nupdate_auto = false\n");
        assert_eq!(off.update_manifest, "");
        assert!(!off.update_auto);
        // A value that is too long keeps the default.
        let long = "a".repeat(501);
        let bad = parse(&format!("update_manifest = \"{long}\"\n"));
        assert_eq!(bad.update_manifest, DEFAULT_UPDATE_MANIFEST);
    }

    #[test]
    fn load_creates_defaults_once_then_reads() {
        let dir = temp_dir("create");
        let path = dir.join("CoreDir").join("settings.toml");
        let (s, created) = load_or_create(&path);
        assert!(created);
        assert_eq!(s, Settings::default());
        assert_eq!(fs::read_to_string(&path).unwrap(), Settings::default().to_toml());

        // Edit the file: the next load reads it and does not overwrite it.
        fs::write(&path, "version = 1\ntheme = \"dark\"\n").unwrap();
        let (s2, created2) = load_or_create(&path);
        assert!(!created2);
        assert_eq!(s2.theme, ThemeSetting::Dark);
        assert_eq!(fs::read_to_string(&path).unwrap(), "version = 1\ntheme = \"dark\"\n");
        let _ = fs::remove_dir_all(&dir);
    }
}
