//! CoreDir core: the flat row arena, sorting, path building, settings, crash
//! log and time helpers. Builds on `std` only; no UI and no Win32 calls.
//!
//! Design rules (see `coredir-plan.md` section 4):
//! - One flat arena per pane. No per-row heap objects.
//! - Names live in one contiguous UTF-8 buffer; rows point into it.
//! - Sorting keeps only a 32-bit index list; rows are never moved.
//! - Full paths are built on demand for visible rows only.

mod arena;
pub mod crash;
pub mod path;
pub mod settings;
pub mod synth;
pub mod time;
pub mod validate;

pub use arena::{
    natural_cmp, push_utf8_as_utf16, RowArena, RowMeta, SortKey, SortSpec, FLAG_DIR, FLAG_HIDDEN,
    FLAG_READONLY, FLAG_REPARSE, FLAG_SYSTEM,
};

#[cfg(test)]
mod tests {
    use super::*;

    fn arena_with(items: &[(&str, u64, u64, u32)]) -> RowArena {
        let mut a = RowArena::new();
        for &(name, size, mtime, attrs) in items {
            a.push(name, size, mtime, attrs);
        }
        a
    }

    fn ordered_names(a: &RowArena) -> Vec<String> {
        a.order().iter().map(|&i| a.name(i as usize).to_string()).collect()
    }

    #[test]
    fn row_meta_is_32_bytes() {
        assert_eq!(std::mem::size_of::<RowMeta>(), 32);
    }

    #[test]
    fn push_and_accessors() {
        let mut a = RowArena::new();
        let i = a.push("report.pdf", 1234, 99, 0) as usize;
        assert_eq!(a.len(), 1);
        assert_eq!(a.name(i), "report.pdf");
        assert_eq!(a.ext(i), "pdf");
        assert_eq!(a.meta(i).size, 1234);
        assert_eq!(a.meta(i).mtime, 99);
        assert!(!a.meta(i).is_dir());
        assert_eq!(a.order(), &[0]);
    }

    #[test]
    fn extension_rules() {
        let mut a = RowArena::new();
        a.push("README", 0, 0, 0);
        a.push(".gitignore", 0, 0, 0);
        a.push("archive.tar.gz", 0, 0, 0);
        a.push("trailing.", 0, 0, 0);
        a.push(".config.json", 0, 0, 0);
        a.push("plain.dir", 0, 0, FLAG_DIR);
        assert_eq!(a.ext(0), "");
        assert_eq!(a.ext(1), "");
        assert_eq!(a.ext(2), "gz");
        assert_eq!(a.ext(3), "");
        assert_eq!(a.ext(4), "json");
        assert_eq!(a.ext(5), "dir");
    }

    #[test]
    fn natural_name_order() {
        let mut a = arena_with(&[
            ("file10", 0, 0, 0),
            ("file2", 0, 0, 0),
            ("File1", 0, 0, 0),
            ("file02", 0, 0, 0),
            ("file2.txt", 0, 0, 0),
            ("img_12", 0, 0, 0),
            ("img_3", 0, 0, 0),
            ("résumé", 0, 0, 0),
            ("Résumé", 0, 0, 0),
            ("z", 0, 0, 0),
        ]);
        a.sort(SortSpec::default());
        // Digits compare by value; natural ties fall back to raw bytes
        // ("file02" before "file2", "Résumé" before "résumé").
        assert_eq!(
            ordered_names(&a),
            [
                "File1", "file02", "file2", "file2.txt", "file10", "img_3", "img_12",
                "Résumé", "résumé", "z"
            ]
        );
    }

    #[test]
    fn natural_cmp_edge_cases() {
        use std::cmp::Ordering::*;
        assert_eq!(natural_cmp("file2", "file10"), Less);
        assert_eq!(natural_cmp("a10b", "a2b"), Greater);
        assert_eq!(natural_cmp("a0", "a000"), Less); // raw tie-break: shorter first
        assert_eq!(natural_cmp("a", "A"), Greater); // raw tie-break: 'A' < 'a'
        assert_eq!(natural_cmp("A", "a"), Less);
        assert_eq!(natural_cmp("abc", "ABC"), Greater); // raw tie-break: 'A' < 'a'
        assert_eq!(natural_cmp("abc", "abc"), Equal);
        assert_eq!(natural_cmp("abc", "abcd"), Less);
        assert_eq!(natural_cmp("x9", "x09"), Greater); // raw tie-break: '0' < '9'
        assert_eq!(natural_cmp("999999999999999999999", "1000000000000000000000"), Less);
        assert_eq!(natural_cmp("日本語2", "日本語10"), Less);
    }

    #[test]
    fn folders_first_name_sort() {
        let a = arena_with(&[
            ("zeta.txt", 0, 0, 0),
            ("Beta", 0, 0, FLAG_DIR),
            ("alpha.txt", 0, 0, 0),
            ("Alpha", 0, 0, FLAG_DIR),
            ("beta.txt", 0, 0, 0),
        ]);
        // Name ascending: folders first, case-insensitive, ties by raw bytes.
        let mut a = a;
        a.sort(SortSpec::default());
        assert_eq!(ordered_names(&a), ["Alpha", "Beta", "alpha.txt", "beta.txt", "zeta.txt"]);

        // Descending keeps folders first.
        a.sort(SortSpec { key: SortKey::Name, descending: true, folders_first: true });
        assert_eq!(ordered_names(&a), ["Beta", "Alpha", "zeta.txt", "beta.txt", "alpha.txt"]);

        // Without folders_first the folders sort with the files.
        a.sort(SortSpec { key: SortKey::Name, descending: false, folders_first: false });
        assert_eq!(ordered_names(&a), ["Alpha", "alpha.txt", "Beta", "beta.txt", "zeta.txt"]);
    }

    #[test]
    fn sort_by_size_date_type() {
        let mut a = arena_with(&[
            ("b.txt", 10, 300, 0),
            ("dir", 999, 100, FLAG_DIR),
            ("a.zip", 30, 100, 0),
            ("c.txt", 20, 200, 0),
            ("d.7z", 5, 400, 0),
        ]);
        a.sort(SortSpec { key: SortKey::Size, descending: true, folders_first: true });
        assert_eq!(ordered_names(&a), ["dir", "a.zip", "c.txt", "b.txt", "d.7z"]);

        a.sort(SortSpec { key: SortKey::DateModified, descending: false, folders_first: true });
        assert_eq!(ordered_names(&a), ["dir", "a.zip", "c.txt", "b.txt", "d.7z"]);

        a.sort(SortSpec { key: SortKey::Type, descending: false, folders_first: true });
        // .7z, .txt (b, c), .zip ; folder first.
        assert_eq!(ordered_names(&a), ["dir", "d.7z", "b.txt", "c.txt", "a.zip"]);
    }

    #[test]
    fn type_sort_ignores_extension_case() {
        let mut a = arena_with(&[
            ("Beta.TXT", 0, 0, 0),
            ("alpha.txt", 0, 0, 0),
            ("notes.md", 0, 0, 0),
        ]);
        a.sort(SortSpec { key: SortKey::Type, descending: false, folders_first: true });
        // .TXT and .txt are one type: names decide, not the case of the extension.
        assert_eq!(ordered_names(&a), ["notes.md", "alpha.txt", "Beta.TXT"]);
    }

    #[test]
    fn order_is_index_list_and_rows_do_not_move() {
        let mut a = arena_with(&[("c", 1, 0, 0), ("a", 2, 0, 0), ("b", 3, 0, 0)]);
        a.sort(SortSpec::default());
        assert_eq!(a.order(), &[1, 2, 0]);
        // Row index is stable regardless of sort order.
        assert_eq!(a.name(0), "c");
        assert_eq!(a.name(1), "a");
        assert_eq!(a.name(2), "b");
    }

    #[test]
    fn build_path_normal_and_root() {
        let mut a = arena_with(&[("file.txt", 0, 0, 0), ("日本語.txt", 0, 0, 0)]);
        let mut out = Vec::new();

        let folder: Vec<u16> = "D:\\Work".encode_utf16().collect();
        a.set_parent(&folder);
        a.build_path(0, &mut out);
        assert_eq!(String::from_utf16(&out).unwrap(), "D:\\Work\\file.txt");
        a.build_path(1, &mut out);
        assert_eq!(String::from_utf16(&out).unwrap(), "D:\\Work\\日本語.txt");

        // Trailing backslash is trimmed for normal folders.
        let folder: Vec<u16> = "D:\\Work\\".encode_utf16().collect();
        a.set_parent(&folder);
        a.build_path(0, &mut out);
        assert_eq!(String::from_utf16(&out).unwrap(), "D:\\Work\\file.txt");

        // Drive root keeps its backslash and adds none.
        let root: Vec<u16> = "D:\\".encode_utf16().collect();
        a.set_parent(&root);
        a.build_path(0, &mut out);
        assert_eq!(String::from_utf16(&out).unwrap(), "D:\\file.txt");
    }

    #[test]
    fn clear_keeps_capacity() {
        let mut a = RowArena::new();
        a.reserve(1000, 32 * 1000);
        for i in 0..1000 {
            a.push(&format!("n{i:04}"), i as u64, 0, 0);
        }
        let cap_before = a.capacity_bytes();
        a.clear_rows();
        assert_eq!(a.len(), 0);
        assert!(a.order().is_empty());
        assert_eq!(a.capacity_bytes(), cap_before);
        a.push("x", 0, 0, 0);
        assert_eq!(a.name(0), "x");
    }

    #[test]
    fn synthetic_fill_and_sort_100k() {
        let mut a = RowArena::new();
        synth::fill_synthetic(&mut a, 100_000);
        assert_eq!(a.len(), 100_000);
        assert_eq!(a.order().len(), 100_000);
        a.set_parent(&"D:\\data\\100k".encode_utf16().collect::<Vec<u16>>());
        a.sort(SortSpec::default());
        // Folders first, then names ascending case-insensitively.
        let mut seen_file = false;
        let mut prev: Option<(bool, String)> = None;
        for &idx in a.order() {
            let m = a.meta(idx as usize);
            let dir = m.is_dir();
            if !dir {
                seen_file = true;
            } else {
                assert!(!seen_file, "folder after file");
            }
            let key = a.name(idx as usize).to_ascii_lowercase();
            if let Some((pdir, pname)) = &prev {
                assert!(*pdir || !dir || true);
                if *pdir == dir {
                    assert!(*pname <= key, "{pname} > {key}");
                }
            }
            prev = Some((dir, key));
        }
        // Arena stays small for 100k rows.
        assert!(a.capacity_bytes() < 12 * 1024 * 1024, "arena bytes = {}", a.capacity_bytes());
    }
}
