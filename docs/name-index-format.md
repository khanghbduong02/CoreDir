# CoreDir name index format `.cdix` — version 1

Date: 27 December 2026 (Phase 2A, D-083, D-084, D-085); Phase 2B search filters and app search added 28 December 2026 (D-086). Status: format v1 written and implemented in `crates/coredir-index`: full-scan build without admin, admin MFT fast build, memory-mapped dictionary, trigram posting index, block directory, exact/prefix/substring and filtered queries (`search_query`, section 10), and live updates (delta file, `ReadDirectoryChangesW` watcher, unprivileged USN journal catch-up); the app search box (`apps/coredir`) uses it.

## 1. Files and goals

- One index snapshot per volume: `%LOCALAPPDATA%\CoreDir\index\<volume>.cdix`, where `<volume>` is the uppercase drive letter (for example `D.cdix`). The header stores the volume serial number, so a file left from another disk in the same drive letter is detected and rebuilt.
- Goal: find a file by name in a blink. 5,000,000 names searched in ≤ 20 ms; a typed name shows results ≤ 50 ms after the key (30 ms debounce + query); an index build of 1,000,000 files ≤ 5 s with admin (NTFS MFT) and ≤ 60 s without admin (full scan); index RAM pages ≤ 6 MB; a new file is found ≤ 1 s after it is saved.
- Search must be our own, not Windows Search.
- The snapshot is read through a read-only memory map (`memmap2`). The bulk of the file stays on disk; query pages become resident only when touched. The only in-memory part is the block directory (0.30 MB for 5,000,000 names).
- The file is immutable. Live changes go to a separate append-only `<volume>.delta` file (section 8); a rebuild writes a new `.cdix` to a temp file and renames it in one step.

## 2. Numbers and byte order

All integers are little-endian. The block size is **4096 bytes**; every section starts on a 4 KB boundary. A file name is stored as UTF-8 (lossy only for unpaired UTF-16 surrogates, which Windows names cannot contain). Version byte: **1** (byte offset 4). A reader rejects any other version or a bad magic and the app rebuilds the file.

Limits of version 1: at most 2^32 - 1 entries, unique names and folders; the name blob must be under 4 GiB (offsets are `u32`); postings must be under 4 GiB (list offsets are `u32`); a name is at most 65,535 UTF-8 bytes (Windows limits a file name to 255 UTF-16 units).

## 3. Block 0: header

| Offset | Size | Field | Notes |
|---:|---:|---|---|
| 0 | 4 | magic | `CDIX` |
| 4 | 1 | version | `1` |
| 5 | 1 | flags | bit 0 = trigram section present (`FLAG_TRIGRAMS`); `0` when no name has 3 bytes |
| 6 | 2 | block size | `4096` |
| 8 | 2 | entry size | `32` |
| 10 | 2 | name record size | `16` |
| 12 | 2 | reserved | `0` |
| 14 | 2 | reserved | `0` |
| 16 | 8 | volume serial | from the volume; `0` = not set |
| 24 | 8 | generation | increases on every rebuild |
| 32 | 8 | built time | Unix seconds (UTC) |
| 40 | 8 | entry count | files and folders as list items |
| 48 | 8 | name count | unique names in the dictionary |
| 56 | 8 | folder count | includes folder 0 (root) |
| 64 | 8 | names offset | always `4096` |
| 72 | 8 | name blob offset | block-aligned |
| 80 | 8 | folders offset | block-aligned |
| 88 | 8 | entries offset | block-aligned |
| 96 | 8 | trigram table offset | block-aligned |
| 104 | 8 | postings offset | block-aligned |
| 112 | 8 | postings bytes | exact length of the postings bytes |
| 120 | 8 | trigram count | records in the trigram table |
| 128 | 4 | name record blocks | `ceil(name count * 16 / 4096)` |
| 132 | 4 | reserved | `0` |
| 136 | 2 | root path length | bytes, at most 3904 |
| 138 | 6 | reserved | `0` |
| 144 | 8 | block directory offset | block-aligned, follows the postings |
| 152 | 8 | block directory bytes | `name record blocks * 16` |
| 160 | 32 | reserved | `0` |
| 192 | 3904 | root path | UTF-8, for example `D:\` |

## 4. Sections (in file order)

Every section offset is computed from the previous one and rounded up to 4 KB; the reader checks each formula, the block counts and the file length. The file ends on a 4 KB boundary after the directory.

### 4.1 Name dictionary records (`names offset`)

`name count` records of **16 bytes**, sorted by name:

| Offset | Size | Field | Notes |
|---:|---:|---|---|
| 0 | 4 | name offset | into the name blob |
| 4 | 2 | flags | `0` in version 1 |
| 6 | 2 | name length | UTF-8 bytes |
| 8 | 4 | entry start | first entry of this name |
| 12 | 4 | entry count | number of entries with this name |

Sort order: ASCII-lowercased bytes first (`A–Z` to `a–z`), then the raw bytes as a tie-break. Each distinct name is stored once, so `Report.pdf` and `report.pdf` are two dictionary names (different bytes, same folded key) and both are found by a case-insensitive query. Because a 16-byte record divides 4096, each 4 KB block holds exactly 256 name records; name record block `b` holds names `b*256 .. b*256+255`.

### 4.2 Name blob (`name blob offset`)

The UTF-8 bytes of every dictionary name, concatenated in dictionary order, padded with zeros to the next 4 KB boundary.

### 4.3 Folders (`folders offset`)

`folder count` records of **8 bytes**: `parent folder id` (`u32`), `name id` (`u32`). Folder 0 is the volume root: parent 0, name id of the empty name. A folder path is built on demand by walking the parent chain and joining the names with the root path from the header. A folder appears once, so a parent path is an id shared by all its children.

### 4.4 Entries (`entries offset`)

`entry count` records of **32 bytes**:

| Offset | Size | Field | Notes |
|---:|---:|---|---|
| 0 | 4 | name id | index into the name dictionary |
| 4 | 4 | parent folder id | index into the folders section |
| 8 | 8 | size | bytes (`u64`) |
| 16 | 8 | last write time | Windows FILETIME (100 ns units since 1601) |
| 24 | 4 | attributes | Windows file attribute bits |
| 28 | 4 | reserved | `0` |

Entries are sorted by `(name id, parent folder id, size, last write time, attributes)`. All entries with the same name are therefore contiguous, which matches `entry start` and `entry count` in the name record.

### 4.5 Trigram table (`trigram table offset`)

`trigram count` records of **16 bytes**, sorted by key (ascending `u32`) for binary search:

| Offset | Size | Field | Notes |
|---:|---:|---|---|
| 0 | 4 | key | `(b0 << 16) | (b1 << 8) | b2` for the 3 folded name bytes |
| 4 | 4 | postings offset | byte offset from `postings offset` |
| 8 | 4 | count | number of name ids in the list |
| 12 | 4 | reserved | `0` |

For every dictionary name of 3+ folded bytes, each distinct 3-byte window of its folded (ASCII-lowercased) UTF-8 bytes adds the name id to that trigram's list, once. Names shorter than 3 bytes have no trigrams. The synthetic 5,000,000-entry index has 1,371 distinct trigrams.

### 4.6 Postings (`postings offset`, `postings bytes`)

All posting lists, concatenated in trigram key order. Each list is `count` unsigned LEB128 varints holding the delta between consecutive **name ids** in ascending order (the first delta is the first name id, from 0). Deltas are small because a list is sparse: for 5,000,000 names the 5M index has 80.08 MB of postings (83,967,715 bytes).

### 4.7 Block directory (`block directory offset`, `block directory bytes`)

`name record blocks` records of **16 bytes**: the first 16 folded name bytes of the block's first name (`name id = block * 256`), zero-padded when the name is shorter. This section is loaded into private memory at open (`name record blocks * 16` bytes; 19,536 blocks = 312,576 bytes for 5,000,000 names; counted in the index RAM metric).

It gives a lower bound a narrow starting window: the reader finds the first block with key ≥ the query key and the first block with key > the query key (both with a binary search over the in-memory keys). The directory section's mapped pages stay resident after the load and are counted in the mapped part of the RAM metric; the heap copy is counted as well (both are real memory):

- **No equal key** (`b0 == b1`): every name in blocks before `b0` is below the query and every name in block `b0+1` and later is above it, so the window is blocks `[b0-1, b0+1)` (clamped to the block count). The answer is a block `b0-1` or `b0`.
- **Equal-key run** (`b0 < b1`, block keys equal the query key): the answer is in the run, or in block `b0-1` whose later names can reach the key; the window is blocks `[b0-1, b1)`.

A binary search over full folded names then runs inside that window of name ids, so only the records and name bytes of those blocks (usually one or two 4 KB pages) become resident. All names in the window are checked with the full folded compare; the directory key is only a coarse locator and never decides equality.

## 5. Query

1. Fold the query: ASCII `A–Z` to `a–z`; other bytes stay as they are. Empty text or limit 0 returns nothing.
2. **Name match first (exact and prefix):** find the first dictionary name ≥ the folded query with the directory window + binary search described in 4.7, and the first name ≥ the upper bound (the folded query with its last non-`0xFF` byte increased by one and the tail cut, or the name count). Records in that range are prefix matches; any record with the same folded name is an exact (case-insensitive) match and comes first. Return the entries of each matching name in order.
3. **Substring:** only when the prefix pass returned fewer hits than the limit.
   - **Needle of 3+ bytes:** take the needle's distinct trigram keys. If any key is missing from the table, there are no substring hits. Decode the **3 shortest posting lists** (the table gives each count) and intersect the sorted name-id lists. Then, while another list exists with `count <= 100,000` and the current candidate count is larger than that list's decode cost in pages (`count * 3 / 16384 + 2`), decode and intersect that list too. Long lists stay untouched; the remaining candidates are checked against the full needle bytes (`contains_folded`). Every name that contains the needle is in the intersection of its trigram lists, so the candidates are complete; the full compare removes false candidates. Names in the prefix range `[lo, hi)` are skipped, so a name is never returned twice.
   - **Needle of 1–2 bytes:** scan names in order, check the full name, skip the prefix range, stop at the limit.
4. Results carry name, parent folder id, size, last write time and attributes. The full path is built only for the hits shown (`folder path` + name).
5. The caller caps the result list (the bench uses 50 hits). The search UI uses a small delay (30 ms) before it queries.

Only pages touched by these reads enter the mapped working set. The bench measures the resident mapped pages with `QueryWorkingSetEx` over the mapped range and adds the in-memory block directory; the result is `index_ram_mb` (3.923 MB on the 5,000,000-name bench index, of which 0.30 MB is the directory heap and 3.63 MB resident mapped pages, including the directory's mapped pages).

## 6. Build

- Collect entries and folders in memory. Assign unique names, sort the dictionary by (folded name, raw name), sort the entries by (name id, parent, size, time, attributes), compute `entry start`/`entry count` and the name blob.
- Trigram index: for each dictionary name in ascending name-id order, collect its distinct folded trigram keys (sorted, deduped) and append its name id to each key's list. Sort keys, delta-encode each list as unsigned LEB128, write the trigram table in key order.
- Block directory: for each name-record block, write the first 16 folded bytes of its first name, zero-padded.
- Write the header, records, blob, folders, entries, trigram table, postings and directory into a temp file with zero padding to 4 KB boundaries, then rename it into place. The index is a cache: it can always be rebuilt; no fsync is needed.
- **Full scan without admin** (`scan_into` in `coredir-index`): walk the tree with a stack; each folder is read with one `FindFirstFileExW(FindExInfoBasic, FIND_FIRST_EX_LARGE_FETCH)` / `FindNextFileW` pass (`dirread.rs`). Name, attributes, size and last-write time come from `WIN32_FIND_DATAW`, so there is no per-entry open or stat call. Skip reparse points (no loops; a reparse folder is stored as an entry, not followed). Skip folders by default (case-insensitive): `Windows`, `AppData`, `System Volume Information`, `$Recycle.Bin`; the list is configurable per scan (`ScanOptions`). Report progress through a callback (the bench prints every 100,000 files on the 1M tree). Errors on one folder are counted and skipped, not fatal.
- **Admin MFT fast build** (`scan_mft_into` in `coredir-index/src/mft.rs`): needs an elevated token and an NTFS volume. Opens `\\.\X:` with `GENERIC_READ`, reads `FSCTL_GET_NTFS_VOLUME_DATA` (cluster size, MFT record size, MFT start LCN, MFT valid data length), reads MFT record 0 and decodes the `$MFT` `$DATA` data runs. Streams the MFT in 8 MiB cluster chunks; per record it applies the update-sequence fixup and reads `$STANDARD_INFORMATION` (file attributes, last-write time at +0x08), the first non-DOS `$FILE_NAME` (parent file reference, name) and the unnamed `$DATA` real size. Folders are rebuilt from the parent references (a folder is told by the MFT record flag 0x0002, the reparse flag by the SI attributes); the subtree under the root folder is added (folder 0 = root; root file id from `GetFileInformationByHandle`, 64-bit file references), with the same skip list and reparse rule as the scan (`add_scanned_child`). Free records, extension records (base reference set) and zeroed records are skipped; a corrupt fixup counts as an error; an `$ATTRIBUTE_LIST` in record 0 and a non-resident `$DATA` attribute shorter than its 0x40-byte header are rejected with a clear error; short data runs (fewer records than the MFT valid length) and a folder loop fail the build. One name per record is indexed (extra hard links are not); attributes stored only in extension records are not followed.
- **USN catch-up without admin**: implemented as live updates; see section 8.
- `volume serial` comes from the caller (`GetVolumeInformationW` in the app); the bench scan passes `0`.
- Measured on 27 December 2026 (Defender on): the real flat 100,000-file folder `data/100k` builds in 78.7 ms = scan 25.7 ms + write 50.8 ms (9.05 MB index); the real `data/1m` tree (1,000 folders × 1,000 files) builds in 968.2 ms median = scan 373.8 ms + write 596.9 ms without admin (954.4–986.4 ms; 90.13 MB index) and in 2487.9 ms median with the admin MFT build (2418.2–4588.5 ms; MFT read + add 1810.9 ms + write 655.1 ms; the `D:` MFT is 2,076.5 MB with 2,126,336 records, 2,121,642 in use; 90.13 MB index; run 2 took 4.59 s). Both 1M builds check 4 sample files in 4 folders against the files on disk. The 5,000,000-entry synthetic index (394.27 MB) builds in 6.7 s once and is cached under `target/bench-index/`.

## 7. Versioning and health

- The version byte changes when the layout changes; a reader refuses an unknown version, bad magic, wrong section offsets or block counts, and a truncated file.
- `generation` increases on every rebuild; the app rebuilds when the version, the volume serial or the generation of the delta file does not match.
- Disk use = file size; rebuild is always allowed (delete the `.cdix`). The UI must never block while a build runs: build on a worker, queries see the old snapshot until the new one is renamed in.

## 8. Live updates (built, D-085)

- **Delta file** (`live.rs`): `<volume>.delta` next to the snapshot (`base.with_extension("delta")`), append-only. Header, 64 bytes: magic `CDXD` (0), version 1 (4), base generation (8), USN journal id (16), saved USN cursor (24), reserved to 64. Each record: 32-byte header + UTF-8 relative path. Header fields: kind (0: 1 = upsert, 2 = delete), reserved, path length `u16` (2), attributes (4), size (8), mtime (16), USN (24). Records are appended in order and replayed at open into the in-memory overlay (last record for a path wins). A torn tail (crash during write) is dropped and the file is truncated back to the last complete record; a complete record with a bad kind, path or UTF-8 counts as a delta error and sets `needs_rebuild` (records before it are kept). A delta whose base generation does not match the snapshot is ignored and reset; the USN cursor is kept in the header (`set_usn_cursor`). 50,000 records or 4 MB (whichever comes first) sets `needs_rebuild` (checked on append and again after replay); the delta is not compacted separately — a rebuild writes a new snapshot and clears the delta.
- **Overlay and queries**: `LiveIndex` keeps an in-memory map of upserts (relative path folded for lookup, original-case relative path, attributes, size, mtime) and delete tombstones. `query` merges base hits with delta hits: exact/prefix matches first (base then delta, deduped by path, limit capped), then substring matches; tombstones hide a file and every entry under a tombstoned folder path; a delta upsert of a path that is in the base replaces its fields; a path with an upsert is never hidden itself, and its tombstone stays, so the old snapshot subtree under a folder that it replaces stays hidden (a file that takes the name of a folder hides the folder's snapshot entries); when a folder takes the name of a file entry, the file row is tombstoned and `needs_rebuild` is set (the folder's files are indexed by the rebuild). `stats()` reports delta records, upserts, deletes, load errors and `needs_rebuild`.
- **Watcher** (`watch.rs`): `DirWatcher::start(folder, Arc<Mutex<LiveIndex>>)` opens the folder with `FILE_LIST_DIRECTORY`, share read/write/delete, `FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OVERLAPPED` and posts an overlapped `ReadDirectoryChangesW` (subtree on, 64 KiB buffer, file name / dir name / attributes / size / last write / creation filters) on a thread. Notifications: add, modify and rename-new stat the file and upsert it (files only); remove and rename-old add a delete tombstone. Folders are not entries: a folder renamed-new, an added folder that is not empty (moved in with its files) or a folder that takes the name of a file row or a deleted path sets `needs_rebuild` (a file row on that path is tombstoned first); a new empty folder does nothing. A zero-byte completion (buffer overflow), a watch error (failed overlapped result or failed re-post) or a buffer that does not end on a record with zero `NextEntryOffset` (truncated) sets `needs_rebuild`; the records before the cut are still applied, so a dead or partial watch never looks current. The thread polls its event and stops on `stop()` or drop.
- **USN catch-up** (`usn.rs`): `usn_journal_info(folder)` opens the volume root (`X:\`, `FILE_READ_ATTRIBUTES` with backup semantics) and queries `FSCTL_QUERY_USN_JOURNAL`; `catch_up_usn(&mut LiveIndex, folder)` reads `FSCTL_READ_UNPRIVILEGED_USN_JOURNAL` from the saved cursor in 1 MiB chunks to the current journal end, so no administrator rights are needed. The unprivileged records carry file and parent FRNs, USN, reason and attributes but **no names**. For every record, the parent FRN is resolved with `OpenFileById` (FRN, `FILE_READ_ATTRIBUTES`, backup semantics) + `GetFinalPathNameByHandleW`; parents inside the index root are collected and each one is re-read from disk with `refresh_folder`, which diffs the folder against base + delta: new files and changed metadata become upserts, files missing from disk get tombstones, and base child folders missing from disk are tombstoned (hiding their subtree). File renames inside a folder are therefore applied by the folder diff. A directory delete or rename record whose parent resolves inside the root sets `rebuild_needed` (children of a renamed folder have no journal records of their own, so the snapshot subtree under the old path can be stale); a folder refreshed back into a previously tombstoned path sets `needs_rebuild`, and a folder that takes the name of a file row or snapshot file tombstones the file and sets `needs_rebuild`. Records outside the index root are ignored; parent FRNs that cannot be resolved (deleted or inaccessible, often unrelated volume activity) are counted in `usn_unresolved` and skipped. A folder refresh that fails for a folder known to be inside the root sets `rebuild_needed` (and marks the index). If there is no journal id or cursor yet, the cursor is set to the current journal end; a different journal id or a saved cursor before `FirstUsn` returns an error asking for a rebuild. A read buffer that does not end on a complete record (truncated) sets `rebuild_needed`, so the cursor is not advanced. The cursor is saved to the delta header only when the window was applied with no rebuild request; otherwise the next catch-up re-reads the window or the caller rebuilds. Folder lookups in the snapshot (`folder_id`, `folder_entries`, `child_folders`) are linear scans, so catch-up cost grows with snapshot size; it was measured on the 200-file `data/live` base only.
- **Measured** (27 December 2026, 5 runs, normal shell, `D:`, Defender on, `index-live` in `bench-results/phase2a-runs.csv`): `find_ms` 0.098 ms median (0.073–0.226) for a new file saved while the watcher runs, target ≤ 1 s; `find_median_ms` 0.057 ms; `catchup_ms` 1.233 ms (0.616–2.134; 10–11 USN records, 2 parent folders re-read, 0 unresolved; one run 1 unrelated unresolved parent skipped); `caught_up` 1 and `reload_ok` 1 in 5/5 runs; delta 19–21 records (the 200-file snapshot base is 1.0 ms). The `index-live` scenario skips in an elevated shell (no rows).

## 9. Gate 2A numbers

Recorded on 27 December 2026, median of 5 runs (`bench-results/phase2a-runs.csv`; gate output `bench-results/phase2a-gate.txt`; details `bench-results/phase2a-report.md`).

| Check | Target | Measured / status |
|---|---|---|
| Search 5,000,000 names | ≤ 20 ms median | **0.143 ms** median, max 0.490 ms (25 queries, 50-hit limit, `query_ok` 1) — PASS |
| Typed name shows results after the key | ≤ 50 ms (30 ms delay + query) | **30.083 ms** worst of 8 keys (`type_ms`) — PASS |
| Index RAM pages | ≤ 6 MB | **3.923 MB** (mapped resident pages + block directory; index file 394.27 MB) — PASS |
| Index build, 100,000 real files, without admin | (evidence for the 1M row; no time target; entries and `build_ok` gates pass) | **78.7 ms** (scan 25.7 + write 50.8; 100,000 entries, `build_ok` 1, index 9.05 MB) |
| Index build, 1,000,000 files, without admin (`index-build-1m`) | ≤ 60 s | **968.2 ms** median, 954.4–986.4 ms (scan 373.8 + write 596.9; 1,000,000 entries, 1,000 folders, `build_ok` 1, `elevated` 0, index 90.13 MB) — **PASS** |
| Index build, 1,000,000 files, with admin (`index-build-1m-admin`, MFT fast build) | ≤ 5 s | **2487.9 ms** median, 2418.2–4588.5 ms (MFT read + add 1810.9 + write 655.1; 1,000,000 entries, 1,000 folders, `build_ok` 1, `elevated` 1, index 90.13 MB; run 2 was 4.59 s, 0.41 s worst-run headroom) — **PASS** |
| New file found after save (`index-live`, `ReadDirectoryChangesW` watch; USN journal catch-up) | ≤ 1 s | **0.098 ms** median, 0.073–0.226 ms (worst of 5 saved files per run; `find_median_ms` 0.057 ms; `live_ok` 1; `catchup_ms` 1.233 ms with 10 USN records and 2 folders refreshed; `caught_up` 1, `reload_ok` 1, `elevated` 0; all checks 1 in 5/5 runs) — **PASS** |

Gate result: **PASS** (all six checks measured and in range; 280 rows, 56 metrics). The gate requires `live_ok`, `caught_up` and `reload_ok` to be 1 in every run (not the median) and `elevated` 0 in every run; `index-live` skips in an elevated shell with no rows. Both 1M build checks also require `build_ok` 1 and the matching `elevated` value (0 for the no-admin build, 1 for the admin MFT build) in every run. File Explorer and rustyfiles are shown as `not measured` for these scenarios in every bench output, report and doc. The no-admin 1M scenario runs in a normal shell (`elevated` 0) and the admin MFT scenario in an elevated shell (`elevated` 1); each skips with a message in the other shell, so the record shows which shell measured it. `index-live` runs in a normal shell (`elevated` 0) and needs an active USN journal on the volume for the catch-up step.

## 10. Search query filters and the app search (Phase 2B, D-086)

- **Query text** (`coredir-index/src/search.rs`): tokens separated by spaces. A plain word must occur in the file name (ASCII case-insensitive, `contains_folded`). Filters:
  - `ext:pdf` or `ext:pdf,docx` — extension is one of the list (leading dot accepted, characters letters/digits/`_`/`-`).
  - `kind:image|video|document|archive` — extension is in the group; aliases `photo(s)`, `doc(s)`, `images`, `videos`, `documents`, `archives`; comma lists allowed (any listed kind matches). Groups: image jpg/jpeg/png/gif/bmp/webp/avif/tif/tiff/heic/heif/svg/ico; video mp4/mkv/avi/mov/wmv/flv/webm/m4v/mpg/mpeg/3gp; document pdf/doc/docx/xls/xlsx/ppt/pptx/txt/md/rtf/odt/ods/odp/csv; archive zip/7z/rar/tar/gz/bz2/xz/iso/cab.
  - `size:>10mb` — operators `>`, `>=`, `<`, `<=`, `=` (bare value = `=`); units `b`, `k`/`kb`/`kib`, `m`/`mb`/`mib`, `g`/`gb`/`gib`, `t`/`tb`/`tib`, 1024-based; overflow and unknown units are errors.
  - `before:YYYY-MM-DD` — last-write time strictly before 00:00 UTC of that day (exclusive); `after:YYYY-MM-DD` — at or after (inclusive). Strict 4-2-2 ASCII digits, real dates 1601–9999.
  - `from:name` — the parent folder path must contain the fragment (ASCII case-insensitive); every `from:` token must occur.
  - Unknown `key:value` tokens stay plain words (`drive:report` is a word). A bad value of a known key is an error (`ext:`, `kind:`, `size:`, `before:`, `after:`, `from:`); the app shows `Search error: ...` and keeps the previous list. An empty or blank query is empty (`is_empty`). The last `size:`, `before:` or `after:` token wins; `ext:`, `kind:` and `from:` tokens accumulate (any listed extension or kind matches; every `from:` fragment must occur).
- **Filtered query** (`NameIndex::search` / `search_query`, `LiveIndex::search` / `search_query`): name-level checks (words, extension group) run first, then per entry the size and date filters, then the `from:` folder filter; `entry_ok` (the live overlay wrapper) then applies hidden-path, delta field and tombstone rules. A delta size/time replaces the snapshot fields for `size:`/`before:`/`after:`; delta-only upserts are checked against the same query and test `from:` against their full parent path (root + relative folder), the same text snapshot entries use; results are name-ordered within each pass (prefix pass, then substring pass, then delta-only entries in the live index).
- **Candidate selection** (`collect_filtered`): with words, pass 1 scans the prefix range of the most selective word (fewest prefix matches); pass 2 takes names that contain another word anywhere, using as candidate source the word with the rarest trigram posting count (3+ bytes, trigram postings; 1–2 byte words scan the dictionary in name order), and skips the pass-1 range so no name is returned twice. Every candidate is checked against all words and filters. `from:` folder checks are cached per parent folder id. A filter-only query (no words) scans the dictionary in name order and stops at the limit: cost grows with dictionary size, so it is kept out of the gated query set.
- **App search** (`apps/coredir/src/search.rs`, `app.rs`): the search box sits at the right end of the address row; Ctrl+F, F3 or the global Quick Find hotkey (`quick_find_hotkey`, default `Ctrl+Shift+F`, `""` = off) focus it; a 30 ms debounce timer sends the text to a worker thread. The worker opens `COREDIR_INDEX_FILE` when set (bench helper: one fixed index, no watcher), else opens every `<local>/index/*.cdix` live (USN catch-up from the saved cursor; rebuild from the snapshot root when the snapshot or its delta sets `needs_rebuild` or the catch-up fails; `DirWatcher`; a snapshot that cannot be opened or rebuilt is skipped), else builds a snapshot for the drive of the focused folder (`C:\` when none) with `scan_into` + `IndexBuilder::write_to_path`, sets the USN cursor, runs `catch_up_usn` and keeps it live with `DirWatcher`. Results apply only when their generation matches the pane; limit 10,000 hits; the hits go into the pane's `RowArena` and the same virtual list, views and status bar (`N results for "text" (X ms)`, `Search error: ...`). Enter opens a file with its default app (folder hit: opens the folder), Shift+Enter opens with the shell, Ctrl+Enter opens the containing folder with the hit selected; Ctrl+Shift+C copies the path, Ctrl+Shift+E reveals in File Explorer (these hit keys also work on the result list when the box is not focused, after a click); Up/Down/Tab pick a suggestion, Ctrl+P pins/unpins the box text, Esc closes and reloads the folder. History (`search-history.txt`, max 20) and pins (`search-pins.txt`, max 20) are local files in the local profile folder; a query is recorded only when accepted (opening a hit, a suggestion pick, or helper `SEARCH`/`TYPE`), not on every typed key; `Clear search history` or `SEARCHCLEARHISTORY` empties the history.
- **Helper** (`coredir.exe --stdio`): `SEARCH <text>` (query now), `TYPE <text>` (box text, 30 ms debounce, results), `SEARCHPIN`, `SEARCHUNPIN`, `SEARCHCLEARHISTORY`; `STATUS` adds the search fields (`search_focused`, `search_active`, `search_text`, `search_error`, `search_query_ms`, `search_hits`, `search_pinned`, `quick_find_hotkey`, `quick_find_registered`, `search_history`, `search_pins`). `STATUS` and the `ready` line report `renderer` and `renderer_theme` (the installed Direct2D renderer's token table, `light`/`dark`; `none` if tokens were not set; D-088). The Direct2D worker creates no theme resources (`D2dJob` carries only `hwnd`/`dpi`, `theme::tokens_for` removed); `apply_backend` installs the app's current tokens before the renderer becomes active, so the renderer cannot start with another theme (D-089). `apps/coredir/tests/startup_theme.rs` starts the real helper with a temporary `theme = "light"` profile (then `theme = "dark"`) and requires `renderer_theme` to match the saved theme (it fails with `none` on the light profile when the install call is removed).
- **Gate 2B numbers** (30 December 2026, 5 runs, re-recorded on the final rebuilt binary with the UI polish and logo at 05:40 UTC, D-094; earlier records: D-086, D-088/D-089, D-091, D-093; `bench-results/phase2b-runs.csv`, gate output `bench-results/phase2b-gate.txt`, details `bench-results/phase2b-report.md`):

| Check | Target | Measured / status |
|---|---|---|
| Filtered query on 5,000,000 names (`index-filter-5m/filter_ms`, 12 queries with words + filters, limit 50 hits) | ≤ 40 ms median | **0.023 ms** median (0.019–0.068 ms; every run 0.0188–0.0683 ms), `filter_max_ms` median 8.719 ms (every run 8.511–8.824 ms), `filter_ok` 1 in 5/5 runs (every hit checked independently and hit count = min(50, expected)), `entries` 5,000,000 — **PASS** |
| Typing shows results after the last key (`search-ui/type_ms`; 30 ms debounce + index query + row fill + paint; worst of 5 typed queries per run) | ≤ 100 ms (the measurable form of "no UI hitch while typing", D-086) | **49.75 ms** median of per-run worst (46.81–54.54 ms; index query 14.27 ms median) — **PASS** |
| Search list with 10,000 hits (`search-ui/private_ws_mb`, `rows`, `search_ok`) | ≤ 35 MB RAM | **16.41 MB** private working set (16.184–16.973), `rows` 10,000, `hits` 10,000, `search_ok` 1 in 5/5 runs; SEARCH to painted list 10.48 ms (index query 6.07 ms) — **PASS** |

Gate result: **PASS** (65 rows, 13 metrics; `gate --phase 2b` exit 0; D-094 record, first run 2026-12-30T05:40:43Z). The gate requires `filter_ok` and `search_ok` to be 1 in every run (not the median), `entries` 5,000,000, `rows` 10,000, and the three limits above on the median of at least 5 runs; it stays STOP while any required row is missing. Every run is within the limits in this record: `type_ms` 46.81–54.54 ms, `type_query_ms` 14.17–14.78 ms, `filter_ms` 0.019–0.068 ms, `filter_max_ms` 8.511–8.824 ms. The gate checks the limits on the median (49.75 ms ≤ 100 ms, 0.023 ms ≤ 40 ms, 16.41 MB ≤ 35 MB) and `filter_ok`/`search_ok` in every run. File Explorer and rustyfiles are shown as `not measured` for these scenarios in every bench output. The search box, suggestions, results and `Search error: ...` line were checked on screen in the real interactive window on 28 December 2026 (focus outline, `Search` placeholder, pin/history/`Clear search history` overlay, 10,000-hit results, bad-filter error, Ctrl+Shift+F, mouse click on a history suggestion; `bench-results/phase2b-report.md`); the first launch found the startup-theme race (profile `theme = "light"`, dark window), fixed in D-087 (`apply_backend` applies the current tokens to the newly installed Direct2D renderer), and a second launch with `theme = "light"` on the same dark Windows system drew the light theme, overlay rows and a 10,000-hit result list; the installed Direct2D renderer's theme is reported as `renderer_theme` in the helper `STATUS` and `ready` line, and an integration test starts the helper with temporary `theme = "light"` and `theme = "dark"` profiles and requires it to match the saved theme (D-088/D-089; the light profile reports `none` on this dark Windows system when the `apply_backend` install call is removed; the worker theme path is removed, so the Direct2D renderer receives the app's tokens before it becomes active); `search-ui` and the on-screen check use the cached synthetic 5,000,000-name index via `COREDIR_INDEX_FILE`; the interactive open-or-build path (existing snapshots live with USN catch-up/rebuild/watcher, or the focused drive built on first query) is built but not measured, the result-list hit actions and Clear-row click were not driven by real input, and multi-volume merge and address-bar autocomplete are not built.

## 11. Health, folder completion and rebuild (D-097)

- **Health (`health.rs`)**: `index_health(path)` opens the snapshot read-only and returns `IndexHealth` (version, entries, folders, names, built time, base bytes, delta bytes, delta records, `needs_rebuild`, `ok`, `error`). It opens every file read-only: no snapshot or delta file is created, truncated or rewritten (tested byte-for-byte on valid, torn-tail and corrupt deltas). It reports a bad version, a bad magic, a truncated header/section, a missing root folder and a corrupt delta record without writing any file; a delta record with a bad kind or non-UTF-8 path sets `needs_rebuild`. The live slot status uses the slot's own delta counters, never a second open. `index_dir_report(dir)` lists every `*.cdix` in the folder with `ok`, `error`, `disk_bytes` and `disk_mb`; `root_of_snapshot(path)` returns the indexed root; `rebuild_snapshot`/`rebuild_from_root` build a full snapshot without admin at generation + 1 (max of snapshot and delta generation + 1), replace the file atomically and remove the old delta only after the write succeeded; a failed write leaves snapshot and delta in place, and a leftover old delta can never replay onto the new generation.
- **Folder completion**: `NameIndex::complete_folders(text, limit) -> FolderMatches { prefix, substring }`. With a backslash the typed parent is resolved (folder path ids, not a linear entry scan) and its child folders are matched by leaf prefix. Without a backslash, folder names starting with the text come first, then folder names that contain it; `D:` completes to `D:\`. `LiveIndex::complete_folders` removes deleted and hidden folders from both lists. `built_unix` exposes the snapshot build time.
- **App**: the search worker starts with the app, opens every `<local>/index/*.cdix`, runs the USN catch-up and `DirWatcher` on its thread, and reports start-up time and per-volume state (`STATUS` → `index`). With `COREDIR_INDEX_FILE` it opens that fixed snapshot with no catch-up and no watch. With no snapshot it builds lazily on the first search query. `INDEXSTATUS`/`INDEX` returns health and disk use; `INDEXREBUILD [<vol>]` rebuilds one volume or all snapshots (including bad files), replaces the slot with the USN cursor saved before the scan and applied by a catch-up after the rebuilt slot opens (changes during the scan are not lost), plus a watcher, and returns `rebuild_ms`, `rebuilt_count`, `version` and `index`. Hits and folder completions are merged round-robin across volumes (`merge_hits`, `merge_completions`), so a volume with many matches cannot hide another; within each volume name-prefix matches come before substring matches. `ADDRTYPE <text>` completes through a 30 ms debounce and merges history and index folder matches (history first, dedupe, limit 8, stale text refused).
- **Gate 2A leftovers (30 December 2026, 5 runs, normal shell, `bench-results/phase2a-runs.csv` rows 281–400)**: `index-autocomplete` `ac_ms` **36.45 ms** median of per-run worst (33.85–39.26; ≤ 50 ms; completion 0.16 ms; 8 suggestions; `ac_ok` 1); `index-startup` `startup_ms` **8.35 ms** (7.16–10.52; ≤ 1000 ms) and `found_ms` **156.28 ms** (155.23–158.48; ≤ 1000 ms; `entries` 201; `caught_up` 1; `startup_ok` 1); `index-health` `rebuild_ms` **104.66 ms** (78.00–106.72; 100,000 files), `ui_ping_ms` **1.12 ms** (0.94–1.39; ≤ 200 ms; 162 pings), `health_ok`/`bad_reported`/`rebuilt_ok` 1 (includes the bad version-9 `E.cdix` repaired by `INDEXREBUILD E`), disk 18.10 MB, version 1; `startup_ok` also requires a file saved after launch to be found by the app watch. `gate --phase 2a` exit 0 PASS (400 rows, 80 metrics). Final record: audit-fix binary, 30 December 2026, 08:58 UTC. Phase 2B re-recorded on the same binary: `filter_ms` 0.02 ms, `type_ms` 50.49 ms, `private_ws_mb` 16.68 MB, PASS.
- **Gaps**: folder completion lists snapshot folders only (a new or renamed folder needs the rebuild that `needs_rebuild` requests); rebuild uses the full-scan path and the default skip list (no admin MFT rebuild); no settings-window control for rebuild or skip folders; multi-volume results are interleaved round-robin (fair, not a global relevance sort across volumes); autocomplete was measured through `ADDRTYPE`, not by real key presses; competitors not measured.
