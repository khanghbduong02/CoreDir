//! CoreDir name index (`.cdix`, format version 1).
//!
//! One file per volume at `%LOCALAPPDATA%\CoreDir\index\<volume>.cdix`.
//! The file is read through a read-only memory map: queries binary-search the
//! mapped name dictionary and touch only the 4 KB pages they need. Names are
//! stored once in a dictionary; entries are sorted by name. The on-disk layout
//! is specified in `docs/name-index-format.md` (D-083, D-084).
//!
//! Build paths: a full folder scan without admin (`scan_into`) and an optional
//! admin fast build that reads the NTFS MFT directly (`scan_mft_into`).
//! Live updates: a `.delta` overlay next to the snapshot (`LiveIndex`), a
//! `ReadDirectoryChangesW` watch (`DirWatcher`) and USN journal catch-up
//! (`catch_up_usn`).

mod builder;
mod dirread;
mod format;
mod health;
mod index;
mod live;
mod mft;
mod search;
mod usn;
mod watch;

pub use builder::{
    scan_into, BuildStats, IndexBuilder, ScanOptions, ScanStats, DEFAULT_SKIP_DIRS,
};
pub use format::{
    Header, BLOCK_SIZE, DIR_KEY_LEN, ENTRY_SIZE, FLAG_TRIGRAMS, FOLDER_SIZE, FORMAT_VERSION, MAGIC,
    NAME_REC_SIZE, NAMES_PER_BLOCK, TRIGRAM_REC_SIZE,
};
pub use health::{
    index_dir_report, index_health, rebuild_from_root, rebuild_from_root_with, rebuild_snapshot,
    rebuild_snapshot_with, root_of_snapshot, IndexHealth,
};
pub use index::{FolderMatches, Hit, IndexStats, NameIndex};
pub use live::{LiveHit, LiveIndex, LiveStats, DELTA_MAX_BYTES, DELTA_MAX_RECORDS};
pub use mft::{is_elevated, scan_mft_into, MftStats};
pub use search::{date_ticks, Kind, SearchQuery, SizeOp, FILETIME_TICKS_PER_DAY};
pub use usn::{catch_up_usn, usn_journal_info, UsnInfo, UsnStats};
pub use watch::DirWatcher;

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(tag: &str) -> PathBuf {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let p = std::env::temp_dir().join(format!(
            "coredir-index-test-{}-{tag}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&p).unwrap();
        p
    }

    fn sample_builder() -> IndexBuilder {
        let mut b = IndexBuilder::new("D:\\", 12345);
        let docs = b.add_folder(0, "docs");
        let sub = b.add_folder(docs, "sub");
        b.add_entry("report.pdf", docs, 100, 1000, 0x20);
        b.add_entry("Report.pdf", sub, 200, 2000, 0x20);
        b.add_entry("notes.txt", 0, 300, 3000, 0x20);
        b.add_entry("summary-notes.txt", sub, 400, 4000, 0x20);
        b.add_entry("résumé.txt", docs, 500, 5000, 0x20);
        b.add_entry("report.pdf", 0, 600, 6000, 0x1);
        b
    }

    #[test]
    fn roundtrip_build_and_query() {
        let dir = temp_dir("roundtrip");
        let path = dir.join("D.cdix");
        let stats = sample_builder().write_to_path(&path).unwrap();
        assert_eq!(stats.entry_count, 6);
        // 5 entry names + folder names "docs", "sub" + the empty root name.
        assert_eq!(stats.name_count, 8);
        assert_eq!(stats.folder_count, 3);
        assert_eq!(stats.bytes, fs::metadata(&path).unwrap().len());
        let index = NameIndex::open(&path).unwrap();
        assert_eq!(index.stats().entry_count, 6);
        assert_eq!(index.stats().volume_serial, 12345);
        assert_eq!(index.root(), "D:\\");

        // Exact name in two folders: three entries in all, fields intact,
        // dictionary ordered by folded name then raw bytes ("Report.pdf"
        // before "report.pdf"; within a name by parent folder).
        let hits = index.query("report.pdf", 10);
        assert_eq!(hits.len(), 3);
        assert_eq!(hits[0].name, "Report.pdf");
        assert_eq!(hits[0].parent_id, 2);
        assert_eq!(hits[1].name, "report.pdf");
        assert_eq!(hits[1].parent_id, 0);
        assert_eq!(hits[1].attrs, 0x1);
        assert_eq!(hits[1].size, 600);
        assert_eq!(hits[1].mtime, 6000);
        assert_eq!(hits[2].name, "report.pdf");
        assert_eq!(hits[2].parent_id, 1);
        assert_eq!(hits[2].attrs, 0x20);
        assert_eq!(hits[2].size, 100);
        let docs_hit = index.query("report", 10).into_iter().find(|h| h.parent_id == 1).unwrap();
        assert_eq!(docs_hit.name, "report.pdf");
        assert_eq!(docs_hit.size, 100);
        assert_eq!(docs_hit.attrs, 0x20);

        // Prefix match is case-insensitive.
        let upper = index.query("REPORT", 10);
        assert_eq!(upper.len(), 3);
        assert_eq!(upper[0].name, "Report.pdf");
        assert_eq!(upper[0].parent_id, 2);
        assert_eq!(upper[1].name, "report.pdf");
        assert_eq!(upper[1].parent_id, 0);
        assert_eq!(upper[2].name, "report.pdf");
        assert_eq!(upper[2].parent_id, 1);

        // Parent paths walk the folder chain.
        assert_eq!(index.folder_path(0).unwrap(), "D:\\");
        assert_eq!(index.folder_path(1).unwrap(), "D:\\docs");
        assert_eq!(index.folder_path(2).unwrap(), "D:\\docs\\sub");

        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn substring_matches_and_no_duplicates() {
        let dir = temp_dir("substring");
        let path = dir.join("D.cdix");
        let mut b = IndexBuilder::new("D:\\", 0);
        let f = b.add_folder(0, "a");
        b.add_entry("alpha.txt", f, 1, 1, 0x20);
        b.add_entry("beta-alpha.txt", 0, 2, 2, 0x20);
        b.add_entry("gamma.txt", 0, 3, 3, 0x20);
        b.add_entry("xylophone.bin", 0, 4, 4, 0x20);
        b.write_to_path(&path).unwrap();
        let index = NameIndex::open(&path).unwrap();

        // "alpha" is a prefix of two names and a substring of the third:
        // prefix matches first, then the substring match, no repeats.
        let hits = index.query("alpha", 10);
        let names: Vec<&str> = hits.iter().map(|h| h.name).collect();
        assert_eq!(names, ["alpha.txt", "beta-alpha.txt"]);
        let sub = index.query("lpha", 10);
        assert_eq!(sub.len(), 2);
        assert!(sub.iter().all(|h| h.name.contains("alpha")));
        let sub_only = index.query("ylop", 10);
        assert_eq!(sub_only.len(), 1);
        assert_eq!(sub_only[0].name, "xylophone.bin");
        // A shorter-than-trigram needle works too.
        let short = index.query("mm", 10);
        assert_eq!(short.len(), 1);
        assert_eq!(short[0].name, "gamma.txt");
        // The limit caps the result list.
        assert_eq!(index.query("a", 2).len(), 2);
        assert!(index.query("", 10).is_empty());

        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn unicode_and_case_variants() {
        let dir = temp_dir("unicode");
        let path = dir.join("D.cdix");
        let mut b = IndexBuilder::new("D:\\", 0);
        b.add_entry("résumé.txt", 0, 1, 1, 0x20);
        b.add_entry("日本語.txt", 0, 2, 2, 0x20);
        b.add_entry("CAT.txt", 0, 3, 3, 0x20);
        b.add_entry("cat.txt", 0, 4, 4, 0x20);
        b.write_to_path(&path).unwrap();
        let index = NameIndex::open(&path).unwrap();
        let r = index.query("résumé", 10);
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].name, "résumé.txt");
        assert_eq!(index.query("日本", 10).len(), 1);
        let cats = index.query("cat", 10);
        assert_eq!(cats.len(), 2);
        let names: Vec<&str> = cats.iter().map(|h| h.name).collect();
        assert_eq!(names, ["CAT.txt", "cat.txt"]);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn many_names_cross_block_boundaries() {
        let dir = temp_dir("many");
        let path = dir.join("D.cdix");
        let mut b = IndexBuilder::new("D:\\", 0);
        for i in 0..600 {
            b.add_entry(&format!("name-{i:04}.txt"), 0, i as u64, i as u64, 0x20);
        }
        let stats = b.write_to_path(&path).unwrap();
        assert_eq!(stats.entry_count, 600);
        // 600 entry names + the empty root name; 601 * 16 bytes need 3 blocks.
        assert_eq!(stats.name_count, 601);
        let index = NameIndex::open(&path).unwrap();
        assert_eq!(index.stats().name_record_blocks, (601 * 16usize).div_ceil(4096) as u32);
        // Prefix range spans block boundaries.
        assert_eq!(index.query_prefix("name-05", 1000).len(), 100);
        // A name in a later block is found by substring.
        let hit = index.query("name-0597", 5);
        assert_eq!(hit.len(), 1);
        assert_eq!(hit[0].name, "name-0597.txt");
        // Trigrams that exist only in one later name still find it.
        let hit2 = index.query("e-0421", 5);
        assert_eq!(hit2.len(), 1);
        assert_eq!(hit2[0].name, "name-0421.txt");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn shared_prefix_longer_than_directory_key() {
        let dir = temp_dir("longprefix");
        let path = dir.join("D.cdix");
        let mut b = IndexBuilder::new("D:\\", 0);
        for i in 0..300 {
            // Every name shares the same first 16 folded bytes.
            b.add_entry(&format!("prefix-shared-{i:04}.txt"), 0, i as u64, i as u64, 0x20);
        }
        b.write_to_path(&path).unwrap();
        let index = NameIndex::open(&path).unwrap();
        let hits = index.query_prefix("prefix-shared-02", 1000);
        assert_eq!(hits.len(), 100);
        assert!(hits.iter().all(|h| h.name.starts_with("prefix-shared-02")));
        assert_eq!(hits[0].name, "prefix-shared-0200.txt");
        assert_eq!(hits[99].name, "prefix-shared-0299.txt");
        let tail = index.query_prefix("prefix-shared-029", 1000);
        assert_eq!(tail.len(), 10);
        assert_eq!(tail[0].name, "prefix-shared-0290.txt");
        // Exact query still finds a late name, and a prefix match is not
        // repeated by the substring pass.
        let exact = index.query("prefix-shared-0250.txt", 10);
        assert_eq!(exact.len(), 1);
        assert_eq!(exact[0].name, "prefix-shared-0250.txt");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn rebuild_replaces_existing_index_atomically() {
        let dir = temp_dir("rebuild");
        let path = dir.join("D.cdix");
        let mut b1 = IndexBuilder::new("D:\\", 1);
        for i in 0..300 {
            b1.add_entry(&format!("old-{i:04}.txt"), 0, i, i, 0x20);
        }
        b1.write_to_path(&path).unwrap();
        let old = NameIndex::open(&path).unwrap();
        assert_eq!(old.query_prefix("old-", 1000).len(), 300);

        // Rebuild over the existing path while the old mapping is still open.
        let mut b2 = IndexBuilder::new("D:\\", 2);
        for i in 0..50 {
            b2.add_entry(&format!("new-{i:04}.txt"), 0, i, i, 0x20);
        }
        b2.write_to_path(&path).unwrap();
        assert!(path.exists());
        // The old mapping keeps the old snapshot.
        assert_eq!(old.query_prefix("old-", 1000).len(), 300);
        assert!(old.query_prefix("new-", 1000).is_empty());
        // New opens see the new snapshot.
        let new = NameIndex::open(&path).unwrap();
        assert_eq!(new.query_prefix("new-", 1000).len(), 50);
        assert!(new.query_prefix("old-", 1000).is_empty());
        // No temp file is left next to the index.
        let left: Vec<String> = fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n != "D.cdix")
            .collect();
        assert!(left.is_empty(), "{left:?}");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn random_queries_match_linear_scan() {
        let dir = temp_dir("oracle");
        let path = dir.join("D.cdix");
        let words = [
            "alpha", "beta", "report", "reports", "Reporter", "xylophone",
            "commonprefixverylongword", "commonprefixverylongword2", "invoice", "final", "data", "a",
        ];
        let exts = ["txt", "pdf", "rs", ""];
        let mut state = 0x1234_5678u32;
        let mut next = || {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            state
        };
        let mut b = IndexBuilder::new("D:\\", 0);
        let mut rows: Vec<(String, u64)> = Vec::new();
        for i in 0..600u64 {
            let w = words[(next() % words.len() as u32) as usize];
            let n = next() % 100_000;
            let ext = exts[(next() % exts.len() as u32) as usize];
            let name = if ext.is_empty() {
                format!("{w}-{n:05}")
            } else {
                format!("{w}-{n:05}.{ext}")
            };
            b.add_entry(&name, 0, i, i, 0x20);
            rows.push((name, i));
        }
        b.write_to_path(&path).unwrap();
        let index = NameIndex::open(&path).unwrap();

        fn fold(s: &str) -> Vec<u8> {
            s.bytes()
                .map(|c| if c.is_ascii_uppercase() { c + 32 } else { c })
                .collect()
        }
        let mut names: Vec<String> = rows.iter().map(|(n, _)| n.clone()).collect();
        names.sort_by(|a, b| {
            fold(a)
                .cmp(&fold(b))
                .then_with(|| a.as_bytes().cmp(b.as_bytes()))
        });
        names.dedup();
        let mut entries: Vec<Vec<u64>> = vec![Vec::new(); names.len()];
        for (n, size) in &rows {
            let id = names.iter().position(|x| x == n).unwrap();
            entries[id].push(*size);
        }
        for e in &mut entries {
            e.sort_unstable();
        }
        let lower_bound = |key: &[u8]| {
            names
                .iter()
                .position(|n| fold(n).as_slice() >= key)
                .unwrap_or(names.len())
        };
        let next_prefix = |p: &[u8]| {
            let mut v = p.to_vec();
            for i in (0..v.len()).rev() {
                if v[i] < 0xFF {
                    v[i] += 1;
                    v.truncate(i + 1);
                    return Some(v);
                }
            }
            None
        };
        let push_name = |out: &mut Vec<String>, id: usize, limit: usize| {
            for _ in &entries[id] {
                if out.len() >= limit {
                    return;
                }
                out.push(names[id].clone());
            }
        };
        let expected_prefix = |needle: &[u8], limit: usize| {
            let lo = lower_bound(needle);
            let mut out = Vec::new();
            for id in lo..names.len() {
                if !fold(&names[id]).starts_with(needle) {
                    break;
                }
                push_name(&mut out, id, limit);
                if out.len() >= limit {
                    break;
                }
            }
            out
        };
        let expected_sub = |needle: &[u8], skip_prefix: bool, limit: usize| {
            let lo = lower_bound(needle);
            let hi = match next_prefix(needle) {
                Some(up) => lower_bound(&up),
                None => names.len(),
            };
            let mut out = Vec::new();
            for id in 0..names.len() {
                if out.len() >= limit {
                    break;
                }
                if skip_prefix && id >= lo && id < hi {
                    continue;
                }
                let f = fold(&names[id]);
                if f.windows(needle.len()).any(|w| w == needle) {
                    push_name(&mut out, id, limit);
                }
            }
            out
        };
        let expected_query = |needle: &[u8], limit: usize| {
            let lo = lower_bound(needle);
            let hi = match next_prefix(needle) {
                Some(up) => lower_bound(&up),
                None => names.len(),
            };
            let mut out = Vec::new();
            for id in lo..hi {
                if out.len() >= limit {
                    break;
                }
                push_name(&mut out, id, limit);
            }
            if out.len() < limit {
                for id in 0..names.len() {
                    if out.len() >= limit {
                        break;
                    }
                    if id >= lo && id < hi {
                        continue;
                    }
                    let f = fold(&names[id]);
                    if f.windows(needle.len()).any(|w| w == needle) {
                        push_name(&mut out, id, limit);
                    }
                }
            }
            out
        };

        let mut queries: Vec<String> = vec![
            "report-00".into(), "REPORT".into(), "port".into(), "00".into(), "a".into(),
            "commonprefixverylongword".into(), "PREFIXVERYLONGWORD".into(), "zz".into(),
            "e".into(), "s-0".into(), "-01".into(), ".txt".into(), "".into(),
        ];
        for k in 0..10usize {
            queries.push(names[(k * 53 + 7) % names.len()].to_ascii_uppercase());
            let f = fold(&names[(k * 37 + 3) % names.len()]);
            if f.len() > 6 {
                queries.push(String::from_utf8(f[2..6].to_vec()).unwrap());
            }
        }
        for q in &queries {
            let needle = fold(q);
            for limit in [1usize, 3, 50, 1000] {
                let got: Vec<String> = index.query(q, limit).into_iter().map(|h| h.name.to_string()).collect();
                let want = if q.is_empty() { Vec::new() } else { expected_query(&needle, limit) };
                assert_eq!(got, want, "query {q:?} limit {limit}");
                let got: Vec<String> = index.query_prefix(q, limit).into_iter().map(|h| h.name.to_string()).collect();
                let want = if q.is_empty() { Vec::new() } else { expected_prefix(&needle, limit) };
                assert_eq!(got, want, "query_prefix {q:?} limit {limit}");
                let got: Vec<String> = index.query_substring(q, limit).into_iter().map(|h| h.name.to_string()).collect();
                let want = if q.is_empty() { Vec::new() } else { expected_sub(&needle, false, limit) };
                assert_eq!(got, want, "query_substring {q:?} limit {limit}");
            }
        }
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn empty_index_and_bad_files_are_rejected() {
        let dir = temp_dir("bad");
        let empty = dir.join("empty.cdix");
        let stats = IndexBuilder::new("D:\\", 0).write_to_path(&empty).unwrap();
        assert_eq!(stats.entry_count, 0);
        assert_eq!(stats.name_count, 1); // the empty name of the root folder
        let index = NameIndex::open(&empty).unwrap();
        assert!(index.query("x", 10).is_empty());
        assert_eq!(index.folder_path(0).unwrap(), "D:\\");

        // Wrong version byte.
        let mut bytes = fs::read(&empty).unwrap();
        bytes[4] = 2;
        let bad_ver = dir.join("bad-version.cdix");
        fs::write(&bad_ver, &bytes).unwrap();
        let err = match NameIndex::open(&bad_ver) {
            Err(e) => e,
            Ok(_) => panic!("wrong version must be rejected"),
        };
        assert!(err.contains("version"), "{err}");

        // Bad magic.
        let mut bytes = fs::read(&empty).unwrap();
        bytes[0] = b'X';
        let bad_magic = dir.join("bad-magic.cdix");
        fs::write(&bad_magic, &bytes).unwrap();
        assert!(NameIndex::open(&bad_magic).is_err());

        // Truncated file.
        let bytes = fs::read(&empty).unwrap();
        let trunc = dir.join("truncated.cdix");
        fs::write(&trunc, &bytes[..BLOCK_SIZE]).unwrap();
        assert!(NameIndex::open(&trunc).is_err());

        // Too small to hold a header.
        let tiny = dir.join("tiny.cdix");
        fs::write(&tiny, b"CDIX").unwrap();
        assert!(NameIndex::open(&tiny).is_err());

        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn search_filters_on_snapshot() {
        let dir = temp_dir("search");
        let path = dir.join("D.cdix");
        let mut b = IndexBuilder::new("D:\\", 0);
        let docs = b.add_folder(0, "docs");
        let sub = b.add_folder(docs, "sub");
        let pics = b.add_folder(0, "pictures");
        let day = FILETIME_TICKS_PER_DAY;
        let base = date_ticks(2020, 1, 1).unwrap();
        b.add_entry("report.pdf", docs, 2_000, base + 10 * day, 0x20);
        b.add_entry("Report-final.pdf", sub, 20_000_000, base + 400 * day, 0x20);
        b.add_entry("report-notes.txt", docs, 50, base + 5 * day, 0x20);
        b.add_entry("photo.jpg", pics, 20_000_000, base + 20 * day, 0x20);
        b.add_entry("movie.mp4", pics, 5_000_000, base + 20 * day, 0x20);
        b.add_entry("backup.zip", docs, 2_000_000_000, base + 30 * day, 0x20);
        b.add_entry("annual-report.txt", 0, 3_000, base + 3 * day, 0x20);
        b.write_to_path(&path).unwrap();
        let index = NameIndex::open(&path).unwrap();
        let names = |hits: Vec<Hit<'_>>| -> Vec<String> {
            hits.into_iter().map(|h| h.name.to_string()).collect()
        };

        // Words + ext: prefix matches first, then substring matches.
        assert_eq!(
            names(index.search("report ext:pdf", 10).unwrap()),
            ["Report-final.pdf", "report.pdf"]
        );
        assert_eq!(names(index.search("report ext:pdf size:>10mb", 10).unwrap()), ["Report-final.pdf"]);
        // kind: groups.
        assert_eq!(names(index.search("kind:image", 10).unwrap()), ["photo.jpg"]);
        assert_eq!(names(index.search("kind:video", 10).unwrap()), ["movie.mp4"]);
        assert_eq!(names(index.search("kind:archive size:>1gb", 10).unwrap()), ["backup.zip"]);
        assert_eq!(names(index.search("kind:document ext:txt size:<1kb", 10).unwrap()), ["report-notes.txt"]);
        // before: is exclusive, after: is inclusive.
        assert_eq!(names(index.search("report before:2020-01-06", 10).unwrap()), ["annual-report.txt"]);
        assert_eq!(names(index.search("report after:2020-01-31", 10).unwrap()), ["Report-final.pdf"]);
        // from: matches the parent folder path.
        assert_eq!(names(index.search("from:sub", 10).unwrap()), ["Report-final.pdf"]);
        assert_eq!(
            names(index.search("report from:docs", 10).unwrap()),
            ["Report-final.pdf", "report-notes.txt", "report.pdf"]
        );
        assert_eq!(
            names(index.search("report from:docs ext:pdf", 10).unwrap()),
            ["Report-final.pdf", "report.pdf"]
        );
        // Filter-only query scans the dictionary in name order.
        assert_eq!(names(index.search("ext:mp4", 10).unwrap()), ["movie.mp4"]);
        // Bad filter values are errors; unknown keys are plain words.
        assert!(index.search("size:huge", 10).is_err());
        assert!(index.search("kind:music", 10).is_err());
        assert!(index.search("drive:report", 10).unwrap().is_empty());
        // The limit caps the result list.
        assert_eq!(index.search("report", 1).unwrap().len(), 1);
        assert!(index.search("report", 0).unwrap().is_empty());
        assert!(index.search("   ", 10).unwrap().is_empty());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn search_filters_with_live_delta() {
        let dir = temp_dir("livesearch");
        let path = dir.join("D.cdix");
        let mut b = IndexBuilder::new("D:\\root\\", 0);
        let docs = b.add_folder(0, "docs");
        let old = b.add_folder(docs, "old");
        b.add_entry("report-1.pdf", docs, 100, 1000, 0x20);
        b.add_entry("report-2.pdf", docs, 100, 1000, 0x20);
        b.add_entry("report-old.pdf", old, 100, 1000, 0x20);
        b.add_entry("notes.txt", docs, 100, 1000, 0x20);
        b.write_to_path(&path).unwrap();
        let mut live = LiveIndex::open(&path).unwrap();
        // Size change on a snapshot entry: the filters use the delta size.
        assert!(live.upsert("docs\\report-1.pdf", 20_000_000, 1000, 0x20, 0));
        // New file only in the delta.
        assert!(live.upsert("docs\\report-new.pdf", 20_000_000, 1000, 0x20, 0));
        // Tombstoned folder hides its subtree; the deleted file is hidden.
        live.delete("docs\\old", 0);
        live.delete("docs\\notes.txt", 0);

        let all = live.search("report", 10).unwrap();
        let all_names: Vec<&str> = all.iter().map(|h| h.name.as_str()).collect();
        assert_eq!(all_names, ["report-1.pdf", "report-2.pdf", "report-new.pdf"]);
        assert!(all[0].live);
        assert_eq!(all[0].size, 20_000_000);
        assert_eq!(all[0].path, "D:\\root\\docs\\report-1.pdf");
        assert!(!all[1].live);
        assert!(all[2].live);

        let names = |hits: Vec<LiveHit>| -> Vec<String> {
            hits.into_iter().map(|h| h.name).collect()
        };
        assert_eq!(names(live.search("report size:>10mb", 10).unwrap()), ["report-1.pdf", "report-new.pdf"]);
        assert_eq!(names(live.search("report size:<10mb", 10).unwrap()), ["report-2.pdf"]);
        // from: applies to delta-only entries through their full parent path,
        // the same text snapshot entries use (root D:\root\).
        assert_eq!(names(live.search("report-new from:docs", 10).unwrap()), ["report-new.pdf"]);
        assert!(live.search("report-new from:elsewhere", 10).unwrap().is_empty());
        assert_eq!(names(live.search("report-new from:root", 10).unwrap()), ["report-new.pdf"]);
        assert_eq!(
            names(live.search("report from:root", 10).unwrap()),
            ["report-1.pdf", "report-2.pdf", "report-new.pdf"]
        );
        assert!(live.search("report from:root\\other", 10).unwrap().is_empty());
        // Deleted file and tombstoned folder produce no hits.
        assert!(live.search("notes", 10).unwrap().is_empty());
        assert!(live.search("report-old", 10).unwrap().is_empty());
        // A bad filter value is an error.
        assert!(live.search("before:bad", 10).is_err());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn complete_folders_ranks_prefix_then_substring_and_paths() {
        let dir = temp_dir("complete");
        let path = dir.join("D.cdix");
        let mut b = IndexBuilder::new("D:\\", 0);
        b.add_folder(0, "reports");
        b.add_folder(0, "my-reports");
        b.add_folder(0, "pictures");
        let docs = b.add_folder(0, "docs");
        b.add_folder(docs, "report-2024");
        b.add_folder(docs, "Report-2025");
        b.add_folder(docs, "sub");
        b.write_to_path(&path).unwrap();
        let index = NameIndex::open(&path).unwrap();

        // Name search: prefix matches first, then substring matches; full paths.
        let m = index.complete_folders("repo", 8);
        assert_eq!(
            m.prefix,
            vec!["D:\\docs\\report-2024", "D:\\docs\\Report-2025", "D:\\reports"]
        );
        assert_eq!(m.substring, vec!["D:\\my-reports"]);
        // Case-insensitive; the limit caps each group.
        let upper = index.complete_folders("REPO", 1);
        assert_eq!(upper.prefix, vec!["D:\\docs\\report-2024"]);
        assert_eq!(upper.substring, vec!["D:\\my-reports"]);
        assert!(index.complete_folders("zzz", 8).prefix.is_empty());
        assert!(index.complete_folders("", 8).prefix.is_empty());

        // Path mode: children of the typed parent whose name starts with the leaf.
        let p = index.complete_folders("D:\\docs\\rep", 8);
        assert_eq!(p.prefix, vec!["D:\\docs\\report-2024", "D:\\docs\\Report-2025"]);
        assert!(p.substring.is_empty());
        let all = index.complete_folders("D:\\docs\\", 8);
        assert_eq!(all.prefix, vec!["D:\\docs\\report-2024", "D:\\docs\\Report-2025", "D:\\docs\\sub"]);
        // Drive text and a missing parent.
        let drive = index.complete_folders("D:", 8);
        assert_eq!(drive.prefix, vec!["D:\\"]);
        assert!(index.complete_folders("E:\\docs", 8).prefix.is_empty());
        assert!(index.complete_folders("D:\\nope\\x", 8).prefix.is_empty());
        // The old linear folder lookup still finds the same ids.
        assert_eq!(index.folder_id("d:\\docs\\SUB"), Some(docs + 3));
        assert_eq!(index.folder_id("D:\\"), Some(0));

        // Live delta: a deleted folder hides its subtree; a file replacing a
        // folder path hides that folder.
        let mut live = LiveIndex::open(&path).unwrap();
        live.delete("docs\\sub", 0);
        let m2 = live.complete_folders("D:\\docs\\", 8);
        assert_eq!(m2.prefix, vec!["D:\\docs\\report-2024", "D:\\docs\\Report-2025"]);
        live.delete("reports", 0);
        let m3 = live.complete_folders("repo", 8);
        assert!(m3.prefix.iter().all(|p| p != "D:\\reports"), "{:?}", m3.prefix);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn scan_into_tree_with_default_skips() {
        let dir = temp_dir("scan");
        let root = dir.join("root");
        fs::create_dir_all(root.join("docs")).unwrap();
        fs::create_dir_all(root.join("Windows")).unwrap();
        fs::create_dir_all(root.join("node_modules").join("pkg")).unwrap();
        fs::write(root.join("top.txt"), b"hello").unwrap();
        fs::write(root.join("docs").join("inner.txt"), b"xy").unwrap();
        fs::write(root.join("Windows").join("skip.txt"), b"no").unwrap();
        fs::write(root.join("node_modules").join("pkg").join("cache.js"), b"no").unwrap();

        let mut b = IndexBuilder::new(&format!("{}\\", root.display()), 0);
        let mut seen = 0u64;
        let mut progress = |n: u64, _p: &std::path::Path| seen = n;
        let stats = scan_into(&mut b, &root, &ScanOptions::default(), &mut progress).unwrap();
        assert_eq!(stats.files, 2);
        assert_eq!(stats.folders, 1);
        assert_eq!(stats.skipped_folders, 2, "Windows and node_modules are skipped by default");
        assert_eq!(stats.errors, 0);
        assert_eq!(seen, 2);
        let path = dir.join("scan.cdix");
        b.write_to_path(&path).unwrap();
        let index = NameIndex::open(&path).unwrap();
        assert_eq!(index.stats().entry_count, 2);
        let hits = index.query("inner.txt", 10);
        assert_eq!(hits.len(), 1);
        let folder = index.folder_path(hits[0].parent_id).unwrap();
        assert!(folder.ends_with("\\docs"), "{folder}");
        assert_eq!(hits[0].size, 2);
        assert!(index.query("skip.txt", 10).is_empty());
        assert!(index.query("cache.js", 10).is_empty());

        // A user skip list without Windows indexes Windows and still skips
        // the cache folder when the user keeps it.
        let custom = ScanOptions { skip_dirs: vec!["node_modules".into()] };
        let mut b3 = IndexBuilder::new(&format!("{}\\", root.display()), 0);
        let stats3 = scan_into(&mut b3, &root, &custom, &mut |_, _| {}).unwrap();
        assert_eq!(stats3.files, 3, "Windows is indexed when the user removes it");
        assert_eq!(stats3.skipped_folders, 1);

        // Without the skip list, every folder is included.
        let mut b2 = IndexBuilder::new(&format!("{}\\", root.display()), 0);
        let stats2 = scan_into(&mut b2, &root, &ScanOptions::none(), &mut |_, _| {}).unwrap();
        assert_eq!(stats2.files, 4);
        assert_eq!(stats2.skipped_folders, 0);
        fs::remove_dir_all(&dir).unwrap();
    }
}
