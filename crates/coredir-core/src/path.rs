//! Folder path helpers. Pure string logic with no OS calls; Win32 paths use
//! backslashes, and the app normalizes user input with `GetFullPathNameW`
//! before it reaches these helpers.

/// True for a drive root (`D:\`, `D:/`) or a UNC share root (`\\server\share`).
pub fn is_root(folder: &str) -> bool {
    let b = folder.as_bytes();
    if b.len() == 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/') {
        return true;
    }
    if let Some(rest) = folder.strip_prefix(r"\\") {
        let mut parts = rest.split(['\\', '/']).filter(|p| !p.is_empty());
        return parts.next().is_some() && parts.next().is_some() && parts.next().is_none();
    }
    false
}

/// Trim trailing separators, except on a root.
pub fn trim_folder(path: &str) -> String {
    let mut s = path.to_string();
    while s.len() > 1 && (s.ends_with('\\') || s.ends_with('/')) && !is_root(&s) {
        s.pop();
    }
    s
}

/// Parent folder of `folder`, or `None` at a root.
pub fn parent_folder(folder: &str) -> Option<String> {
    let f = trim_folder(folder);
    if is_root(&f) {
        return None;
    }
    let idx = f.rfind(['\\', '/'])?;
    if idx == 0 {
        return None;
    }
    // "D:\Work" -> "D:\" (keep the root backslash).
    if idx == 2 && f.as_bytes()[1] == b':' && f.len() > 3 {
        return Some(f[..3].to_string());
    }
    Some(trim_folder(&f[..idx]))
}

/// Breadcrumb segments of a folder path: `(label, target folder)` from the
/// root down to the folder itself. `D:\Work\Sub` -> `[("D:", "D:\\"),
/// ("Work", "D:\\Work"), ("Sub", "D:\\Work\\Sub")]`. UNC paths split into
/// server, share and the folders below; other input is one segment.
pub fn breadcrumbs(path: &str) -> Vec<(String, String)> {
    let f = trim_folder(path);
    let mut out = Vec::new();
    let b = f.as_bytes();
    if f.is_empty() {
        return out;
    }
    if b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':' {
        let drive = &f[..2];
        let mut acc = format!("{drive}\\");
        out.push((drive.to_string(), acc.clone()));
        let rest = f[2..].trim_start_matches(['\\', '/']);
        for part in rest.split(['\\', '/']).filter(|p| !p.is_empty()) {
            if !acc.ends_with('\\') {
                acc.push('\\');
            }
            acc.push_str(part);
            out.push((part.to_string(), acc.clone()));
        }
        return out;
    }
    if let Some(rest) = f.strip_prefix("\\\\") {
        let mut acc = String::from("\\\\");
        let mut parts = rest.split(['\\', '/']).filter(|p| !p.is_empty());
        if let Some(server) = parts.next() {
            acc.push_str(server);
            out.push((server.to_string(), acc.clone()));
            if let Some(share) = parts.next() {
                acc.push('\\');
                acc.push_str(share);
                out.push((share.to_string(), acc.clone()));
                for part in parts {
                    acc.push('\\');
                    acc.push_str(part);
                    out.push((part.to_string(), acc.clone()));
                }
            }
        }
        return out;
    }
    out.push((f.clone(), f));
    out
}

/// Last component of a folder path for a tab title: `D:\Work\Sub` -> `Sub`,
/// `C:\` -> `C:`, `\\server\share` -> `share`. `None` for an empty path.
pub fn last_component(path: &str) -> Option<String> {
    let f = trim_folder(path);
    if f.is_empty() {
        return None;
    }
    if is_root(&f) {
        let b = f.as_bytes();
        if b.len() == 3 && b[1] == b':' {
            return Some(f[..2].to_string());
        }
        return f.rsplit(['\\', '/']).next().map(|s| s.to_string());
    }
    f.rsplit(['\\', '/']).next().filter(|s| !s.is_empty()).map(|s| s.to_string())
}

/// Child path `folder\name` (no normalization; pass it through the OS helper
/// before opening).
pub fn join_child(folder: &str, name: &str) -> String {
    let mut s = String::with_capacity(folder.len() + name.len() + 1);
    s.push_str(folder);
    if !s.ends_with('\\') && !s.ends_with('/') {
        s.push('\\');
    }
    s.push_str(name);
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roots() {
        assert!(is_root("D:\\"));
        assert!(is_root("c:/"));
        assert!(is_root(r"\\server\share"));
        assert!(is_root(r"\\server\share\"));
        assert!(!is_root("D:\\Work"));
        assert!(!is_root(r"\\server\share\dir"));
        assert!(!is_root("D:"));
        assert!(!is_root(""));
    }

    #[test]
    fn trim_keeps_roots() {
        assert_eq!(trim_folder("D:\\Work\\"), "D:\\Work");
        assert_eq!(trim_folder("D:\\"), "D:\\");
        assert_eq!(trim_folder("D:\\Work\\\\"), "D:\\Work");
    }

    #[test]
    fn parent_steps_up_to_the_root() {
        assert_eq!(parent_folder("D:\\Work\\Sub"), Some("D:\\Work".into()));
        assert_eq!(parent_folder("D:\\Work"), Some("D:\\".into()));
        assert_eq!(parent_folder("D:\\Work\\"), Some("D:\\".into()));
        assert_eq!(parent_folder("D:\\"), None);
        assert_eq!(parent_folder(r"\\server\share\dir"), Some(r"\\server\share".into()));
        assert_eq!(parent_folder(r"\\server\share"), None);
    }

    #[test]
    fn join_adds_one_separator() {
        assert_eq!(join_child("D:\\Work", "a.txt"), "D:\\Work\\a.txt");
        assert_eq!(join_child("D:\\Work\\", "a.txt"), "D:\\Work\\a.txt");
        assert_eq!(join_child("D:\\", "a.txt"), "D:\\a.txt");
    }

    #[test]
    fn breadcrumbs_drive_root_and_folders() {
        let bc = breadcrumbs("D:\\");
        assert_eq!(bc, vec![("D:".to_string(), "D:\\".to_string())]);
        let bc = breadcrumbs("D:\\Work\\Sub\\");
        assert_eq!(
            bc,
            vec![
                ("D:".to_string(), "D:\\".to_string()),
                ("Work".to_string(), "D:\\Work".to_string()),
                ("Sub".to_string(), "D:\\Work\\Sub".to_string()),
            ]
        );
        let bc = breadcrumbs(r"\\server\share\dir\sub");
        assert_eq!(
            bc,
            vec![
                ("server".to_string(), r"\\server".to_string()),
                ("share".to_string(), r"\\server\share".to_string()),
                ("dir".to_string(), r"\\server\share\dir".to_string()),
                ("sub".to_string(), r"\\server\share\dir\sub".to_string()),
            ]
        );
        assert!(breadcrumbs("").is_empty());
    }

    #[test]
    fn tab_title_component() {
        assert_eq!(last_component("D:\\Work\\Sub").as_deref(), Some("Sub"));
        assert_eq!(last_component("D:\\").as_deref(), Some("D:"));
        assert_eq!(last_component(r"\\server\share").as_deref(), Some("share"));
        assert_eq!(last_component(""), None);
    }
}
