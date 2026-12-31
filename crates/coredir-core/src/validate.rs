//! File-name validation and rename helpers for in-place rename and the
//! "New folder" / "New text file" commands. Windows rules only; no file
//! system calls (the caller checks whether the name already exists).

/// Why a name is not valid on Windows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NameError {
    Empty,
    InvalidChar,
    Reserved,
    TrailingDotOrSpace,
    TooLong,
}

impl NameError {
    pub fn message(self) -> &'static str {
        match self {
            NameError::Empty => "A file name can't be empty.",
            NameError::InvalidChar => "A file name can't contain any of these characters: \\ / : * ? \" < > |",
            NameError::Reserved => "This name is reserved by Windows.",
            NameError::TrailingDotOrSpace => "A file name can't end with a dot or a space.",
            NameError::TooLong => "This file name is too long.",
        }
    }
}

const RESERVED: [&str; 22] = [
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

/// Check a single path component (not a full path) for use as a file or
/// folder name on Windows.
pub fn validate_name(name: &str) -> Result<(), NameError> {
    if name.is_empty() || name.chars().all(|c| c == ' ') {
        return Err(NameError::Empty);
    }
    if name.chars().any(|c| (c as u32) < 32 || matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|')) {
        return Err(NameError::InvalidChar);
    }
    if name.ends_with('.') || name.ends_with(' ') {
        return Err(NameError::TrailingDotOrSpace);
    }
    let stem = name.split('.').next().unwrap_or(name);
    if RESERVED.iter().any(|r| r.eq_ignore_ascii_case(stem)) {
        return Err(NameError::Reserved);
    }
    if name.encode_utf16().count() > 255 {
        return Err(NameError::TooLong);
    }
    Ok(())
}

/// Split a name into the stem (everything before the final dot) and the
/// extension including its leading dot. A leading dot does not start an
/// extension: ".gitignore" is all stem, "a.tar.gz" splits as ("a.tar", ".gz"),
/// "x." as ("x", ".").
pub fn split_stem_ext(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(i) if i > 0 => (&name[..i], &name[i..]),
        _ => (name, ""),
    }
}

/// Character range selected when an in-place rename starts. Files select the
/// stem without the final extension (so typing replaces the name and keeps
/// the extension); folders and names without a real extension select the
/// whole name. The returned range is `(start, end)` in characters.
pub fn rename_selection(name: &str, is_dir: bool) -> (usize, usize) {
    let chars = name.chars().count();
    if is_dir {
        return (0, chars);
    }
    let (stem, ext) = split_stem_ext(name);
    if ext.is_empty() || ext == "." {
        return (0, chars);
    }
    (0, stem.chars().count())
}

/// First unused name for a new item: "New folder", "New folder (2)", ... or
/// "New Text Document.txt", "New Text Document (2).txt", ... `ext` has no
/// leading dot. `exists` receives the candidate file name (without a path).
pub fn unique_name(base: &str, ext: &str, exists: &dyn Fn(&str) -> bool) -> String {
    let with_ext = |stem: &str| -> String {
        if ext.is_empty() {
            stem.to_string()
        } else {
            format!("{stem}.{ext}")
        }
    };
    let first = with_ext(base);
    if !exists(&first) {
        return first;
    }
    let mut n = 2u32;
    loop {
        let candidate = with_ext(&format!("{base} ({n})"));
        if !exists(&candidate) {
            return candidate;
        }
        n += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valid_names() {
        for n in ["report.pdf", "New folder", "a", "日本語.txt", "file with spaces.txt", "com10.txt", "x.md"] {
            assert_eq!(validate_name(n), Ok(()), "{n:?}");
        }
    }

    #[test]
    fn empty_and_spaces() {
        assert_eq!(validate_name(""), Err(NameError::Empty));
        assert_eq!(validate_name("   "), Err(NameError::Empty));
    }

    #[test]
    fn invalid_characters() {
        for n in ["a\\b", "a/b", "a:b", "a*b", "a?b", "a\"b", "a<b", "a>b", "a|b", "a\tb", "a\nb"] {
            assert_eq!(validate_name(n), Err(NameError::InvalidChar), "{n:?}");
        }
    }

    #[test]
    fn trailing_dot_or_space() {
        assert_eq!(validate_name("name."), Err(NameError::TrailingDotOrSpace));
        assert_eq!(validate_name("name "), Err(NameError::TrailingDotOrSpace));
    }

    #[test]
    fn reserved_names() {
        for n in ["CON", "con", "PRN.txt", "aux", "NUL", "nul.log", "COM1", "com9.txt", "LPT1", "lpt9.tar.gz"] {
            assert_eq!(validate_name(n), Err(NameError::Reserved), "{n:?}");
        }
        assert_eq!(validate_name("COM10"), Ok(()));
        assert_eq!(validate_name("console.txt"), Ok(()));
    }

    #[test]
    fn too_long() {
        let ok = "a".repeat(255);
        assert_eq!(validate_name(&ok), Ok(()));
        let bad = "a".repeat(256);
        assert_eq!(validate_name(&bad), Err(NameError::TooLong));
    }

    #[test]
    fn stem_ext_split() {
        assert_eq!(split_stem_ext("a.txt"), ("a", ".txt"));
        assert_eq!(split_stem_ext(".gitignore"), (".gitignore", ""));
        assert_eq!(split_stem_ext("a.tar.gz"), ("a.tar", ".gz"));
        assert_eq!(split_stem_ext("noext"), ("noext", ""));
        assert_eq!(split_stem_ext("x."), ("x", "."));
    }

    #[test]
    fn rename_selection_keeps_extension() {
        // "report" selected, ".pdf" unselected.
        assert_eq!(rename_selection("report.pdf", false), (0, 6));
        assert_eq!(rename_selection("a.tar.gz", false), (0, 5));
        // Whole name for folders, dotfiles and names without an extension.
        assert_eq!(rename_selection("report.pdf", true), (0, 10));
        assert_eq!(rename_selection(".gitignore", false), (0, 10));
        assert_eq!(rename_selection("README", false), (0, 6));
        assert_eq!(rename_selection("x.", false), (0, 2));
        // Character indices, not bytes.
        assert_eq!(rename_selection("résumé.pdf", false), (0, 6));
    }

    #[test]
    fn unique_names() {
        let none = |_: &str| false;
        assert_eq!(unique_name("New folder", "", &none), "New folder");
        assert_eq!(unique_name("New Text Document", "txt", &none), "New Text Document.txt");
        let existing = ["New folder", "New folder (2)"];
        let ex = |n: &str| existing.contains(&n);
        assert_eq!(unique_name("New folder", "", &ex), "New folder (3)");
        let existing = ["New Text Document.txt", "New Text Document (2).txt"];
        let ex = |n: &str| existing.contains(&n);
        assert_eq!(unique_name("New Text Document", "txt", &ex), "New Text Document (3).txt");
    }
}
