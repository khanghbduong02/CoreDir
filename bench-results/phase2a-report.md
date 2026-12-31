# CoreDir Phase 2A report (name index)

Date: 27 December 2026
Verdict: **Gate 2A PASS** — all six checks pass: query 0.14 ms ≤ 20 ms, typing 30.08 ms ≤ 50 ms, index RAM 3.92 MB ≤ 6 MB, 1,000,000-file build without admin 0.97 s ≤ 60 s, admin MFT fast build 2.49 s ≤ 5 s, and new file found after save 0.10 ms ≤ 1 s (ReadDirectoryChangesW watch; USN journal catch-up and delta reload checks pass in 5/5 runs). Targets unchanged.

## What was built

- `crates/coredir-index` (workspace member, `memmap2` 0.9): `.cdix` name index format v1 (D-083, `docs/name-index-format.md`): memory-mapped name dictionary (16-byte records, 256 per 4 KB block), name blob, folders (8 bytes), entries (32 bytes), trigram table (16 bytes) + postings of name ids (LEB128 deltas), and a 16-byte-per-block directory loaded into memory at open.
- Queries: exact and prefix (directory narrow window + binary search of full folded names), substring (3 shortest trigram lists intersected; more lists only while candidates exceed decode cost; full-name check; prefix range skipped), 1–2 byte needles scanned; case-insensitive ASCII folding.
- Full build without admin (`scan_into`): one `FindFirstFileExW(FindExInfoBasic, FIND_FIRST_EX_LARGE_FETCH)` / `FindNextFileW` pass per folder (`dirread.rs`); name, attributes, size and last-write time come from the same buffer, so there is no per-entry open. Skip list, reparse points stored as entries and not followed, progress callback, atomic snapshot write (temp file + rename).
- Admin fast build (`scan_mft_into`, `mft.rs`, D-084): opens `\\\\.\\X:` (elevated token, NTFS), reads `FSCTL_GET_NTFS_VOLUME_DATA`, reads MFT record 0 for the `$MFT` `$DATA` runs, streams the MFT (8 MiB cluster chunks), applies each record's fixup, reads `$STANDARD_INFORMATION` (attributes, last-write time), the first non-DOS `$FILE_NAME` (parent reference, name) and the unnamed `$DATA` size; folders are rebuilt from parent references (a folder is told by the MFT record flag 0x0002; the SI attributes carry no directory bit) and the subtree under the root folder is added (root file id from `GetFileInformationByHandle`). Free records, extension records and DOS names are skipped; an `$ATTRIBUTE_LIST` in record 0 is rejected. The reader rejects a non-resident `$DATA` attribute shorter than its 0x40-byte header, fails when the data runs cover fewer records than the MFT valid length or the folder graph loops, and shares the scan policy (`add_scanned_child`) with the full scan.
- Live updates (`live.rs`, `watch.rs`, `usn.rs`, D-085):
  - `LiveIndex` = base `.cdix` memory map + in-memory delta overlay + append-only `<base>.delta` file next to the snapshot. Delta header 64 bytes: magic `CDXD`, version 1, base generation, USN journal id, saved USN cursor. Records: 32-byte header (kind 1 = upsert, 2 = delete; attributes, size, mtime, USN) + UTF-8 relative path. A torn tail is truncated at open; a complete record with a bad kind, path or UTF-8 counts as a delta error and asks for a rebuild; a delta for another base generation is ignored; 50,000 records or 4 MB sets `needs_rebuild` (checked again after replay).
  - Queries merge base hits and delta hits: exact/prefix matches first, then substring; tombstones hide deleted files and their whole subtree; modified base entries show the delta fields; a file added with the same name as a deleted snapshot entry wins, and when a file replaces a folder the old snapshot subtree stays hidden; when a folder replaces a file the file row is dropped and the index asks for a rebuild.
  - `DirWatcher` (`ReadDirectoryChangesW`): overlapped read on a directory handle with backup semantics, 64 KiB buffer, one thread applies notifications: add/modify/rename-new stats the file and upserts it (files only), remove/rename-old adds a delete tombstone; a folder renamed-new, an added folder that is not empty or a folder that takes a file row's name sets `needs_rebuild` (the file row is tombstoned first), while a new empty folder does nothing; a buffer overflow, a watch error or a truncated buffer (does not end on a complete record) sets `needs_rebuild` after the records before the cut are applied.
  - USN catch-up without admin (`FSCTL_READ_UNPRIVILEGED_USN_JOURNAL` on `X:\`): the records carry file and parent FRNs only (no names). Parent folders are resolved with `OpenFileById` + `GetFinalPathNameByHandleW`; each parent inside the index root is re-read from disk and diffed against base + delta (adds, deletes, modifications, file renames); missing base child folders are tombstoned. A directory rename/delete record whose parent is inside the root sets `rebuild_needed` (the snapshot subtree under the old path can be stale); a restored tombstoned folder path sets `needs_rebuild`; a folder that takes the name of a file row or snapshot file tombstones the file and sets `needs_rebuild`; a folder refresh that fails for a folder inside the root sets `rebuild_needed`; unresolved parent FRNs (deleted or inaccessible, often unrelated volume activity) are counted and skipped. A truncated journal read buffer (does not end on a complete record) sets `rebuild_needed`. The USN cursor lives in the delta header and advances only when the window was applied with no rebuild request; a changed journal id or a cursor before `FirstUsn` returns an error ("rebuild the index").
- `tools/bench` Phase 2A: `index-query-5m`, `index-build-100k`, `index-build-1m` (normal shell only), `index-build-1m-admin` (elevated shell only), `index-live` (normal shell only; an elevated shell skips it with a message and writes no rows), `gate --phase 2a`, report and comparison wiring. File Explorer and rustyfiles are shown as `not measured` for these scenarios in every output.
- Data sets: `data/1m`: 1,000,000 empty files in 1,000 folders (`folder-0000`..`folder-0999`, 1,000 files each; `coredir-bench gen` creates it in 78.6 s on this PC); `data/live`: 200 files in 4 folders (`folder-0000`..`folder-0003`, 50 files each). `data/100k` stays one flat folder.

## Recorded numbers (5 runs, 27 December 2026)

Source: `bench-results/phase2a-runs.csv` (280 rows, 56 metrics; the 70 `index-live` rows were appended to the existing 210-row record in a normal shell), report `bench-results/phase2a-core.md`, gate output `bench-results/phase2a-gate.txt`. The no-admin scenarios were recorded in a normal shell; `index-build-1m-admin` was recorded in an elevated shell and appended to the CSV.

| Scenario / metric | Median | Min–max | Target | Gate |
|---|---:|---:|---:|---|
| `index-query-5m/query_ms` | **0.143 ms** | 0.143–0.187 | ≤ 20 ms | PASS |
| `index-query-5m/query_max_ms` | **0.490 ms** | 0.419–0.524 | — | — |
| `index-query-5m/type_ms` (worst key, 30 ms debounce + query) | **30.083 ms** | 30.078–30.099 | ≤ 50 ms | PASS |
| `index-query-5m/index_ram_mb` (mapped resident pages + block directory) | **3.923 MB** | 3.923–3.923 | ≤ 6 MB | PASS |
| `index-query-5m/index_mb` (`.cdix` on disk) | 394.266 MB | — | — | — |
| `index-query-5m/query_ok` | 1 | — | 1 | PASS |
| `index-query-5m/entries` / `names` / `folders` | 5,000,000 / 5,001,001 / 1,001 | — | entries 5,000,000 | PASS |
| `index-build-100k/build_ms` | **78.7 ms** | 74.0–79.1 | (no 100k target) | — |
| `index-build-100k/scan_ms` | 25.7 ms | 23.2–28.5 | — | — |
| `index-build-100k/write_ms` | 50.8 ms | 50.5–53.0 | — | — |
| `index-build-100k/entries` / `files_scanned` / `folders` / `scan_errors` | 100,000 / 100,000 / 0 / 0 | — | entries 100,000 | PASS |
| `index-build-100k/build_ok` | 1 | — | 1 | PASS |
| `index-build-1m/build_ms` (full scan, no admin) | **968.2 ms** | 954.4–986.4 | ≤ 60 s | **PASS** |
| `index-build-1m/scan_ms` | 373.8 ms | 371.3–377.4 | — | — |
| `index-build-1m/write_ms` | 596.9 ms | 580.6–615.0 | — | — |
| `index-build-1m/entries` / `files_scanned` / `folders` / `scan_errors` | 1,000,000 / 1,000,000 / 1,000 / 0 | — | entries 1,000,000 | PASS |
| `index-build-1m/elevated` / `build_ok` | 0 / 1 | — | 0 / 1 | PASS |
| `index-build-1m/index_mb` | 90.133 MB | — | — | — |
| `index-build-1m-admin/build_ms` (MFT fast build, admin) | **2487.9 ms** | 2418.2–4588.5 | ≤ 5 s | **PASS** |
| `index-build-1m-admin/mft_ms` (read MFT + add subtree) | 1810.9 ms | 1748.2–3937.4 | — | — |
| `index-build-1m-admin/write_ms` | 655.1 ms | 618.6–722.3 | — | — |
| `index-build-1m-admin/mft_records` / `mft_in_use` / `mft_mb` | 2,126,336 / 2,121,642 / 2,076.5 MB | — | — | — |
| `index-build-1m-admin/entries` / `files_scanned` / `folders` / `scan_errors` | 1,000,000 / 1,000,000 / 1,000 / 0 | — | entries 1,000,000 | PASS |
| `index-build-1m-admin/elevated` / `build_ok` | 1 / 1 | — | 1 / 1 | PASS |
| `index-build-1m-admin/index_mb` | 90.133 MB | — | — | — |
| `index-live/find_ms` (worst save-to-hit time of 5 new files, `ReadDirectoryChangesW` watch) | **0.098 ms** | 0.073–0.226 | ≤ 1 s | **PASS** |
| `index-live/find_median_ms` (median of the 5 save-to-hit times) | 0.057 ms | 0.024–0.101 | — | — |
| `index-live/live_ok` | 1 | — | 1 | PASS |
| `index-live/catchup_ms` (USN journal catch-up, watch off) | **1.233 ms** | 0.616–2.134 | — | — |
| `index-live/usn_records` / `usn_dirs` / `usn_dirs_refreshed` / `usn_unresolved` | 10 / 2 / 2 / 0 | (records 10–11; unresolved 0–1) | — | — |
| `index-live/caught_up` / `reload_ok` | 1 / 1 | — | 1 / 1 | PASS |
| `index-live/delta_records` | 21 | 19–21 | — | — |
| `index-live/entries` / `base_ms` / `elevated` | 200 / 0.979 ms / 0 | — | 200 / — / 0 | — |

Gate output: `coredir-bench gate --phase 2a --csv bench-results/phase2a-runs.csv` → exit 0, `PHASE 2A GATE: PASS`.

Notes on the numbers:

- The two 1M scenarios run only in the matching shell: `index-build-1m` in a normal (not elevated) shell, `index-build-1m-admin` in an elevated shell. In the wrong shell the scenario prints a message and writes no rows, so a row with `elevated` 0 or 1 always means the build ran in that shell. The gate requires `build_ok` 1 and the matching `elevated` value in every one of the 5 runs. `index-live` runs only in a normal shell (`elevated` 0; an elevated shell skips it with a message and writes no rows, and the gate requires `elevated` 0 in every run).
- The 1M tree is `data/1m` (1,000 folders × 1,000 files). Both builds index the same subtree and `build_ok` checks 1,000,000 entries, 1,001 folders (with root), 0 errors, and that 4 sample files in 4 folders (`folder-0000`, `folder-0250`, `folder-0500`, `folder-0999`) are found by name with the right path, size, mtime and attributes compared with the files on disk. The 100k check compares 4 sample files spread through the flat folder. Index file: 90.13 MB.
- Admin build: the MFT of the whole `D:` volume is 2,076.5 MB with 2,126,336 records (2,121,642 in use; the volume has about 1.12M other files besides the 1M data set). Each run reads the full MFT, keeps the subtree under `data/1m` and writes the index. Median build is 2487.9 ms; run 2 took 4,588.5 ms (MFT read 3937.4 ms), still under 5 s. That leaves 2.51 s (2.01×) of median margin under the target, but only 0.41 s of worst-run headroom; the cause of the slow read (MFT read time, not the write, which stayed 619–722 ms) was not identified.
- No-admin build: 968.2 ms total = 373.8 ms scan + 596.9 ms sort/trigram/write. The earlier per-entry `fs::symlink_metadata` scan took 6,187 ms for only 100,000 files; the single `FindFirstFileExW` pass now reads 100,000 files in 25.7 ms and 1,000,000 files in 373.8 ms. Defender real-time protection was ON.
- The synthetic 5M index (5,000,000 entries, 1,000 folders + root, 5,001,001 names, 394.27 MB) builds once in 6.7 s and is cached at `target/bench-index/index-5m.cdix`; only query runs are timed. The query set covers 8 exact names, 8 prefixes (`word-NNN`), 8 unique 7-digit substrings and the broad substring `"000"`, each capped at 50 hits; `query_ok` checks the hit fields (parent, size, mtime, attrs) of exact hits and that prefix/substring hits match the query.
- `index_ram_mb` is the resident pages of the mapped `.cdix` view after all 25 queries and 8 typing keys (`QueryWorkingSetEx` valid pages) plus the in-memory block directory (312,576 bytes); it was 3.923 MB in all 5 runs.
- `index-live` method: base snapshot of `data/live` (200 files, 4 folders; `base_ms` 1.0 ms, separate base file); `DirWatcher` started; 5 files `live-new-<pid>-<run>-<i>.txt` saved one at a time and each polled with `LiveIndex::query` in a yield loop until the hit matches the file on disk by name, relative path, size, mtime and attributes (2 s cap per file; `find_ms` = worst of the 5, `find_median_ms` = median). A watched `live-gone-*.txt` is then created and seen; the watcher stops; the USN cursor is set to the journal head; the watched file is deleted and 3 `live-caught-*.txt` files are created in `folder-0002` with nothing watching; `catch_up_usn` runs (`catchup_ms`). `caught_up` 1 requires the 3 files found by name and relative path (`folder-0002\...`) with the right metadata, the deleted file hidden, 0 delta errors and no rebuild request; `reload_ok` 1 requires a fresh `LiveIndex::open` (base + delta on disk) to see the same state. The created files, snapshot and delta are removed at the end. The gate requires `live_ok`, `caught_up` and `reload_ok` to be 1 and `elevated` 0 in every one of the 5 runs (not the median), so one failed or elevated run fails the check.
- USN catch-up in the recorded window: 10 journal records read without admin (one run 11), 2 parent folders inside `data/live` (`data/live` and `data/live\folder-0002`) resolved with `OpenFileById` and re-read from disk, 0 unresolved in 4 runs and 1 unresolved parent in one run (unrelated volume activity; counted and skipped, no rebuild), delta 19–21 records. The catch-up needs an active USN journal on the volume (`D:` and `C:` both have one on this PC).

## Tuning history (first slice, kept from the first report)

The first recorded run used a 64-bit bloom word per 4 KB name-record block for substring queries. It failed the RAM gate: `index_ram_mb` 161.53 MB, `query_ms` median 18.86 ms, `query_max_ms` median 61.65 ms, because the bloom filter saturated and substring queries scanned huge parts of the index. Changes, measured in order:

1. **Trigram posting index** (per-trigram lists of name ids, LEB128 deltas): query median 0.111 ms, RAM 54.38 MB — still over 6 MB because block-level postings were too coarse.
2. **Name-id postings + intersect the 3 shortest lists, verify full needle**: query median 0.160 ms, max 0.427 ms, RAM 7.59 MB — close, but binary searches touched about 23 record pages per lower bound.
3. **Block directory** (16-byte first-name keys per name-record block, loaded at open): RAM 8.95 MB with an 8-byte key, because long shared-prefix runs made equal-key runs misplace the window and prefix queries fell through to the substring path. A test `shared_prefix_longer_than_directory_key` now covers this.
4. **16-byte key + correct equal-key-run window + adaptive extra trigram lists**: final numbers in the table above.

## Not built / not done

- App/UI wiring: search box, result list in the arena, global Quick Find hotkey, address-bar autocomplete from the index, multi-volume result merge, index health/rebuild UI; no app start-up path yet opens a `LiveIndex`, starts the watcher or runs the USN catch-up. The live path is in `coredir-index` and the bench. 2A crate only.
- Live-update limits: a rebuild rewrites the snapshot and clears the delta (no separate delta compaction below the 50,000-record / 4 MB limit); a folder rename, a folder moved in with files, a folder restore or a folder that replaces a file inside the indexed root sets `needs_rebuild` (it does not index a new folder subtree incrementally), a folder delete hides the old subtree, and a watcher buffer overflow, watch error or truncated watch buffer sets `needs_rebuild`; USN catch-up reads the changed parent folders from disk because the unprivileged journal gives no names; a parent FRN it cannot resolve is counted as unresolved and skipped; a truncated journal buffer, or a folder inside the root that cannot be re-read, sets `rebuild_needed` and the cursor is not advanced; the USN test and `index-live` use volumes with an active journal. Folder lookups against the snapshot (`folder_id`, `folder_entries`, `child_folders`) are linear scans, so catch-up time grows with snapshot size; it was measured only on the 200-file `data/live` base.
- File Explorer and rustyfiles have no index-search baseline on this PC; every output shows `not measured`.
- 2B–2D, 3, 4, 5 are not started.

## Checks

- `cargo test -p coredir-index --release`: 30 tests pass (roundtrip, substring/no duplicates, unicode/case, block boundaries, shared prefix longer than the directory key, atomic rebuild over an existing index while the old mapping is open, random queries compared with a linear scan, empty/bad files, scan with skips, MFT record parsing, bad fixup/deleted records, data runs with negative deltas, record 0 data runs and short-attribute rejection, MFT subtree walk with skip list, reparse folder and foreign subtree; live: delta merge and reopen, folder delete subtree and restored folder rebuild request, a file replacing a folder hides the old subtree, folder rename rebuild request, added folder rebuild request only with children, folder replacing a file drops the row and asks for a rebuild, added notification on a tombstoned folder path, refresh of a restored subfolder, refresh of a folder under a tombstoned ancestor, delta round trip with torn tail trimmed, corrupt complete record counted as error and rebuild request, query merge order and limit; watcher notification parser (complete buffer, truncated, trailing padding) and a real watcher add/rename/delete on Windows; USN record parser (complete and truncated buffer) and a real USN catch-up of a file created while the watch was off).
- Workspace tests: `cargo test --release --workspace` — 172 pass, 1 ignored (app 4, bench 21, core 35, fs 28, index 30, ui 54; ignored `perf_probe`).
- `gate --phase 2a` → exit 0, `PHASE 2A GATE: PASS`; `gate --phase 1` and `gate --phase 1e` are unchanged (exit 1; Phase 1E STOP accepted, D-081).
- The live scenario ran in this PC's normal shell on the `D:` volume (NVMe, Defender ON); the MFT build needs an elevated shell and NTFS.

## Reproduce

```bash
export PATH="$HOME/.cargo/bin:$PATH"
cargo build --release --workspace
cargo test -p coredir-index --release
./target/release/coredir-bench.exe gen      # adds data/1m (1,000,000 files, 78.6 s) and data/live (200 files)
# Normal (not elevated) shell: query, 100k, 1M full scan, live updates; the admin scenario skips.
./target/release/coredir-bench.exe run --target coredir --phase 2a --out bench-results/phase2a-runs.csv --runs 5
# Elevated shell: the MFT fast build, appended to the same CSV.
./target/release/coredir-bench.exe run --target coredir --phase 2a --scenarios index-build-1m-admin --out bench-results/phase2a-runs.csv --append --runs 5
# Live-update rows only, appended to the existing record (how the 70 index-live rows were added):
./target/release/coredir-bench.exe run --target coredir --phase 2a --scenarios index-live --out bench-results/phase2a-runs.csv --append --runs 5
./target/release/coredir-bench.exe gate --phase 2a --csv bench-results/phase2a-runs.csv
./target/release/coredir-bench.exe report --csv bench-results/phase2a-runs.csv --out bench-results/phase2a-core.md --title "CoreDir Phase 2A benchmark results"
```

`run --phase 2a` (all scenarios) takes about 15 s for 5 runs after the 5M index cache exists in `target/bench-index/`; the elevated MFT scenario takes about 15–20 s for 5 runs; `index-live` takes about 0.05 s per run. The gate exits 0 (PASS).

## Later record: D-097 Phase 2A leftovers (30 December 2026)

Request: continue the leftover plan tasks starting with Phase 2A leftovers (address-bar autocomplete, app start-up index watch/catch-up, index health/rebuild), test and bench each, compare against competitors. Built and recorded on the final binary (`coredir.exe` 3,742,720 B, `coredir-preview.exe` 490,496 B, `coredir-bench.exe` 2,552,832 B, normal shell, `elevated` 0; 5 runs each; first new run 2026-12-30T08:31:36Z). The 120 new rows were appended to `bench-results/phase2a-runs.csv` (now 400 rows, 80 metrics; the earlier 280 rows including the 25 elevated `index-build-1m-admin` rows from D-085 stay unchanged and were not re-run). Commands:

```bash
./target/release/coredir-bench.exe run --target coredir --phase 2a --scenarios index-autocomplete,index-startup,index-health --runs 5 --append --out bench-results/phase2a-runs.csv
./target/release/coredir-bench.exe gate --phase 2a --csv bench-results/phase2a-runs.csv
./target/release/coredir-bench.exe report --csv bench-results/phase2a-runs.csv --out bench-results/phase2a-core.md --title "CoreDir Phase 2A benchmark results"
```

Gate result: `PHASE 2A GATE: PASS` (exit 0). Full output: `bench-results/phase2a-gate.txt`.

| Scenario / metric | Median | Min–max | Target | Gate |
|---|---:|---:|---:|---|
| `index-autocomplete/ac_ms` (worst of 6 prefixes per run; 30 ms debounce + completion + paint) | **35.72 ms** | 34.32–40.01 | ≤ 50 ms | PASS |
| `index-autocomplete/query_ms` (completion call) | 0.69 ms | 0.67–1.01 | — | — |
| `index-autocomplete/suggestions` | 8 | 8–8 | — | — |
| `index-autocomplete/entries` | 5,000,000 | — | — | — |
| `index-autocomplete/ac_ok`, `elevated` | 1, 0 | — | 1, 0 every run | PASS |
| `index-startup/startup_ms` | **7.28 ms** | 7.05–7.81 | ≤ 1000 ms | PASS |
| `index-startup/found_ms` (3 new files shown after launch) | **155.37 ms** | 154.95–156.87 | ≤ 1000 ms | PASS |
| `index-startup/ping_ms` (UI `STATUS` during catch-up) | 4.99 ms | 4.56–5.39 | — | — |
| `index-startup/entries`, `polls` | 201, 1 | — | — | — |
| `index-startup/caught_up`, `startup_ok`, `elevated` | 1, 1, 0 | — | 1, 1, 0 every run | PASS |
| `index-health/rebuild_ms` (100,000-file snapshot) | **105.58 ms** | 103.24–112.35 | — | — |
| `index-health/ui_ping_ms` (`STATUS` pings during rebuild) | **1.11 ms** | 0.95–1.45 | ≤ 200 ms | PASS |
| `index-health/pings` | 162 | 149–165 | — | — |
| `index-health/disk_mb`, `version` | 18.10, 1 | — | — | — |
| `index-health/health_ok`, `bad_reported`, `rebuilt_ok`, `elevated` | 1, 1, 1, 0 | — | 1, 1, 1, 0 every run | PASS |

What each scenario does:

- `index-autocomplete`: creates a cached 5,000,000-name snapshot (`target/bench-index/index-5m.cdix` (the cached 5,000,000-name index)), starts `coredir.exe --stdio` with `COREDIR_INDEX_FILE` pointing to it and an isolated local profile, and sends 6 `ADDRTYPE <prefix>` commands (folder-name prefixes). Each reply must report suggestions with folder paths; `ac_ms` is the slowest reply time of the run (`ADDRTYPE` arms a 30 ms debounce timer, then the search worker completes, then the UI replies after paint). File Explorer and rustyfiles: not measured.
- `index-startup`: prepares a local index folder (`<profile>/index/D.cdix` + delta) from the 200-file `data/live` snapshot with the USN cursor at the journal head, then creates 3 files `live-new-start-*` and deletes 1 file `live-gone-start-*` while the app is not running. It launches a fresh `coredir.exe --stdio` with that local folder; at start-up the worker opens the snapshot, runs the USN catch-up and starts `DirWatcher`, then reports `startup_ms`. The bench polls `STATUS` (UI ping), runs one `SEARCH live-` query repeatedly until the 3 new files are in the result list and the deleted file is absent (`found_ms`), and checks `entries` 201, `caught_up` 1 and `startup_ok` 1; then it creates one more file `live-watch-start-*` after launch and requires `SEARCH` to find it within 2 s (the app's watcher is live and updates the shared index). File Explorer and rustyfiles: not measured.
- `index-health`: prepares a local index folder with the 100,000-file snapshot as `D.cdix` and a copy with version byte 9 as `E.cdix`. It launches a fresh app, sends `INDEXSTATUS` and checks `health_ok` 1 and `bad_reported` 1 (the bad file is listed with `ok=false` and an error, startup does not fail), then sends `INDEXREBUILD D` and polls `STATUS` while the rebuild runs (`ui_ping_ms`, ≤ 200 ms per reply). After the reply it checks `rebuilt_ok` 1 (`rebuild_ms` 105.58 ms, 100,000 entries, version 1, disk 18.10 MB) and a follow-up `SEARCH` works; it then sends `INDEXREBUILD E`, requires `ok` with `rebuilt_count` 1, and requires the next `INDEXSTATUS` to list E as `ok=true`, version 1, 100,000 entries, no error (the corrupt version-9 file is repaired). File Explorer and rustyfiles: not measured.

Competitor comparison: **not measured** for `index-autocomplete`, `index-startup` and `index-health`. Everything and rustyfiles are not installed on the test PC; File Explorer address-bar autocomplete is not automatable in the bench. The 2D Explorer baseline stays as recorded earlier.

Audit pass (one independent auditor, 30 December 2026): fixes are listed in `docs/decisions.md` D-097 — read-only health (no delta reopen), saved-before-scan USN cursor with catch-up after rebuild, snapshot generation + 1 and delta removed only after a good write, stale completion replies rejected and trimmed-text suggestions accepted, live completion over-fetch, round-robin multi-volume hit/completion merge, one-block root read, health/rebuild timing includes report collection, 4 more tests. The 08:31 UTC D-097 rows were replaced by a fresh 5-run record on the audit-fix binary (30 December 2026, 08:58 UTC; `coredir.exe` 3,742,720 B, `coredir-bench.exe` 2,552,832 B, `coredir-preview.exe` 490,496 B; first new run 2026-12-30T08:58:39Z; 400 rows, 80 metrics; gate exit 0 PASS). Numbers in the table above are the final record. Re-recorded after this change (same final binary, 30 December 2026, 08:58 UTC): Phase 2B (65 rows, PASS): `filter_ms` 0.019 ms, `type_ms` 51.39 ms, `private_ws_mb` 16.28 MB; Phase 2C (160 rows, PASS): `image_ms` 23.35 ms, `text_ms` 8.45 ms, `video_first_ms` 71.55 ms median (all five runs under 200 ms), `pdf_ms` 211.09 ms, `helper_ws_mb` 4.402 MB, `private_ws_mb` 19.81 MB; Phase 2D (65 rows, PASS): `open_ms` 7.43 ms, `extract_ms` 382.12 ms, `private_ws_mb` 14.59 MB, `corrupt_ms` 3.50 ms. See `phase2b-*`, `phase2c-*`, `phase2d-*` files and `docs/decisions.md` D-097.

## Final record on the D-106 binaries (31 December 2026)

Re-recorded on the rebuilt binaries after the D-106 audit fixes (`coredir.exe` 5,408,768 B, `coredir-bench.exe` 2,655,744 B; first run 2026-12-31T02:41:15Z for 2A and the same session for the others): query 0.14 ms, typing 30.02 ms, RAM 3.92 MB, 100k build 78.2 ms, 1M no-admin 933.6 ms (admin rows kept: 2,487.9 ms), autocomplete 35.1 ms, start-up 7.9/145.6 ms, health ping 1.4 ms. `gate --phase 2a` exit 0 PASS, report regenerated (`bench-results/phase2a-core.md`, `phase2a-gate.txt`, `phase2a-runs.csv`). File Explorer and rustyfiles: not measured (saved Explorer baseline only).

## Final record on the D-107 binaries (31 December 2026)

Re-recorded on the rebuilt binaries after the D-107 audit fixes (`coredir.exe` 5,423,616 B, `coredir-bench.exe` 2,655,744 B; 400 rows = 65 admin rows kept from the earlier elevated run + 335 new rows, first new run 2026-12-31T07:14:36Z): query 0.14 ms, typing 30.06 ms, RAM 3.92 MB, 100k build 80.8 ms, 1M no-admin build 1,008.3 ms, 1M admin MFT build 2,487.9 ms (kept rows), live find 0.1 ms, address-bar autocomplete 34.0 ms, start-up 8.3 / 156.1 ms, health ping 1.4 ms. `gate --phase 2a --csv bench-results/phase2a-runs.csv` exit 0 PASS; report regenerated (`bench-results/phase2a-runs.csv`, `phase2a-core.md`, `phase2a-gate.txt`).

## Final record on the D-108 binaries (31 December 2026)

Re-recorded on the rebuilt binaries after the D-108 changes (`coredir.exe` 5,564,928 B, `coredir-bench.exe` 2,655,744 B; 400 rows = 65 admin rows kept from the earlier elevated run + 335 new rows, first new run 2026-12-31T09:57:46Z): query 0.14 ms, typing 30.03 ms, RAM 3.92 MB, 100k build 95.4 ms, 1M no-admin build 1,033.7 ms, 1M admin MFT build 2,487.9 ms (kept rows), live find 0.13 ms, address-bar autocomplete 33.4 ms, start-up 8.4 / 147.7 ms, health rebuild 117.5 ms with UI ping 1.00 ms. `gate --phase 2a --csv bench-results/phase2a-runs.csv` exit 0 PASS; report regenerated (`bench-results/phase2a-runs.csv`, `phase2a-core.md`, `phase2a-gate.txt`).
