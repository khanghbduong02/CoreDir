# CoreDir Phase 2D report (archives)

Date: 30 December 2026. Decisions: D-095 (built), D-096 (audit fixes and final
record).

Verdict: **Gate 2D PASS** — final record of 30 December 2026 on the rebuilt
binary with the Phase 2D archive code and the audit fixes (`coredir.exe`
3,645,440 B; `coredir-bench.exe` 2,495,488 B; `coredir-preview.exe` 490,496 B):

- `archive-open`: ZIP with 10,000 entries opens in **7.71 ms** median
  (7.09–9.46 ms; target ≤ 300 ms; 101 rows; folder `dir-42` inside the ZIP
  9.13 ms; manager private working set **14.563 MB**, 14.484–14.699 MB,
  target ≤ 35 MB; `open_ok` 1 in 5/5 runs: root 101 rows with `dir-00` and
  `dir-99` + `unicode`, `dir-42` 100 rows `file-04200.txt`..`file-04299.txt`,
  `unicode` 3 rows with `café-日本語.txt`, `nested`, `readme.txt`, and
  `unicode/nested/deep/leaf.txt`).
- `archive-extract`: 1 GiB ZIP extracts in **400.06 ms** median
  (397.90–416.96 ms; 2559.6 MB/s median, 2455.9–2573.5; target ≤ 5000 ms
  warm); `extract_files` 4, `extract_bytes` 1,073,741,824 in 5/5 runs;
  `extract_ok` 1 in 5/5 runs (reply ok, every part 268,435,456 bytes, first
  and last 4 KiB block match the fixture pattern, no `.coredir-part` left).
- `archive-corrupt`: corrupt ZIP (64 KiB garbage with a PK header) answers
  with an error in **4.85 ms** median (4.27–5.37 ms; target ≤ 100 ms);
  `corrupt_ok` 1 in 5/5 runs (state error with a message, `tenk.zip` then
  opens with 101 rows in the same window).
- `archive-checks`: `checks_ok` 1 in 5/5 runs — zip-slip archive lists only
  `good.txt`; `EXTRACT` fails with `Unsafe path in archive` and nothing is
  written outside the destination; `EXTRACT SEL` without selection fails;
  during a 1 GiB extract a second `EXTRACT SEL` is rejected with `An
  extraction is already running.` (nothing written, running job untouched) and
  `EXTRACTCANCEL` gives `canceled: true`, no `.coredir-part`, less than 1 GiB
  on disk; `OPENENTRY` on `unicode/café-日本語.txt` extracts to
  `<local>\open-<pid>\<seq>\`, the content matches, `archive_open_temp`
  matches, and the `open-<pid>` folder is gone after the window exits;
  `ARCHIVEPASS` sets `archive_password_set` and the password text is in no
  file of the profile.
- `coredir-bench gate --phase 2d` → exit 0, `PHASE 2D GATE: PASS`.
- File Explorer ZIP handler (`Shell.Application` COM, not UI automation):
  extract 1 GiB 5586.8 ms median (5522.1–5816.5 ms) → CoreDir **13.96×
  faster**; listing 2.8 ms median warm/cached (2.4–2.8 ms; first use
  885.15 ms) vs CoreDir 7.71 ms in a fresh process → CoreDir **2.80× slower**
  than the cached handler count. rustyfiles not measured (not installed).

Source: `bench-results/phase2d-runs.csv` (65 rows, 13 metrics; first run
2026-12-30T07:28:27Z), `bench-results/phase2d-core.md`,
`bench-results/phase2d-gate.txt`, baseline
`bench-results/phase2d-baseline-explorer.csv`.

## What was built

- **`crates/coredir-archive`** (new crate, no UI code): `format_of`,
  `split_archive_path`, `normalize_inner`, `list_folder`, `extract_all`,
  `extract_wanted`, `extract_single`, `safe_rel_path`, `ExtractProgress`,
  `ExtractReport`, `Listing`, `ArchiveEntry`, `ArchiveRef`; constants
  `MAX_OPEN_BYTES` (20 GiB), `MAX_LISTED_ENTRIES` (1,000,000),
  `PART_SUFFIX` (`.coredir-part`).
  - ZIP, 7z, RAR through `rarchive` 0.1.2 (MIT, rustyfiles author, credit);
    tar / tar.gz / tgz through `tar` 0.4 + `flate2` 1. `zip` 0.6 is a
    dev-dependency for tests and fixtures.
  - Virtual paths: `D:\x\a.zip` = root, `D:\x\a.zip\folder` = inside; the
    archive component must be an existing regular file.
  - Limits: archives over 20 GiB and archives with more than 1,000,000
    entries list read-only with a warning string.
  - Extraction: `<name>.coredir-part` then rename; zip-slip rejection for
    absolute names (leading `/`), drive/colon parts, NUL and `..` components
    (`Unsafe path in archive: ...`, fail-closed for the whole archive, unsafe
    entries are also hidden from listings); tar entries checked the same way;
    a canceled tar read returns a canceled report; cancel flag; progress
    callback; temp cleanup on cancel/error.
  - 9 crate tests: path split, nested and Unicode ZIP browse, subtree extract
    with atomic rename, zip-slip rejection, absolute/unsafe entry names,
    tar.gz browse/extract/cancel, corrupt ZIP/7z/RAR errors, single-entry
    extract and cancel-before-start, 10,000-entry ZIP listing.
- **`crates/coredir-fs/src/listing.rs`**: archive branch in `Job::start`
  (`coredir_archive::split_archive_path` + `list_folder`),
  `ListRequest.password: Option<String>`, `ListDone.warning: Option<String>`,
  rows pushed into the same `RowArena` and sorted on the list worker.
- **`apps/coredir/src/app.rs`**: `Command::{Extract, ExtractCancel,
  ArchivePass, OpenEntry}` and parser arms; `WM_APP_ARCHIVE`; worker thread
  `extract` with `ExtractShared` atomics; `ExtractDone`/`ExtractUi`;
  `archive_ref`, `block_in_archive`, `start_extract`, `on_archive_msg`,
  `extract_json`, `extract_busy_json`, `open_file_row`; archive files open as
  folders on Enter/double-click; files inside extract to
  `<local>\open-<pid>\<seq>` and go to the shell; rename/new/copy/cut/paste/
  delete/properties/context menu inside an archive show the notice and do
  nothing; `STATUS` adds `archive_warning`, `archive_password_set`,
  `archive_open_temp`, `extract`; the status bar shows `Extracting...`,
  `Extract error: ...` and archive warnings only in panes that show an
  archive, and a navigation clears the extraction error; only one extraction
  runs at a time (a second `EXTRACT`/`OPENENTRY` gets an `An extraction is
  already running.` reply without touching the running job or its pending
  reply); the `open-<pid>` folder is removed at window exit in every mode.
  App tests 13 → 14 (`parse_command_2d_archive_verbs`).
- **`apps/coredir/src/main.rs`**: `--help` lists `EXTRACT [all|sel] <dest>`,
  `EXTRACTCANCEL`, `ARCHIVEPASS <pw>`, `OPENENTRY <name>`.
- **`tools/bench`**: new `phase2d.rs` (fixtures + 4 scenarios + 2 tests),
  `gate.rs` (`Gate2dResult`, `evaluate_phase2d`, `report_phase2d`,
  `cmd_gate_phase2d`, `phase2d_thresholds` test, `gate --phase 2d`),
  `main.rs` (`--phase 2d`, default `bench-results/phase2d-runs.csv`, `list`),
  `report.rs` (Phase 2D table), `compare.rs` (Phase 2D gate metrics are
  compared when a baseline row exists), `proto.rs` (`HelperSession::recv`),
  `Cargo.toml` (`zip = "0.6"`). Bench tests 28 → 29.
- **Docs**: `docs/archives.md` (new), D-095 and D-096 in `docs/decisions.md`,
  `docs/status.md`, `coredir-build-plan.md`, `README.md`; this report and the
  generated `phase2d-core.md`, `phase2d-gate.txt`; final re-records of
  `phase2b-*` and `phase2c-*` on the final binary.

## Audit pass (D-096)

A review of D-095 found and fixed:

- Two overlapping `EXTRACT`/`OPENENTRY` commands lost one reply (the second
  command overwrote the pending reply and extraction state). Now only one
  extraction runs at a time; a second command is rejected with `An extraction
  is already running.` and leaves the running job and its pending reply
  intact. The bench `archive-checks` scenario checks this (second `EXTRACT
  SEL` during the 1 GiB cancel run).
- The status bar showed `Extract error: ...` and archive warnings in every
  folder and both panes until the next extraction. These lines now appear
  only in panes that show a folder inside an archive, and a navigation clears
  the extraction error.
- `normalize_entry` stripped a leading `/` before the zip-slip check, so an
  absolute entry name became a relative path instead of being rejected.
  Leading `/` entries are now hidden from listings and rejected by extraction
  (new crate test `absolute_and_unsafe_entry_names_are_flagged`); the zip-slip
  test now expects only `good.txt` in the list.
- A canceled tar read returned the internal error string `__canceled__` to
  the caller instead of a canceled report; `tar_read_error` now returns
  `canceled: true` with the counts so far.
- The wrong-password message in the docs did not match the code
  (`Wrong password for this archive.`); docs corrected. The listing attribute
  line was simplified (`attrs &= !(FLAG_HIDDEN | FLAG_SYSTEM)`).

Not changed: extraction state still lives in `app.rs` (no module split); the
interactive UI still has no extraction entry point (see Gaps).

## Recorded numbers (30 December 2026, 5 runs, final D-096 binary)

| Scenario / metric | Median | Min–max | Target | Gate |
|---|---:|---:|---:|---|
| `archive-open/open_ms` (ZIP, 10,000 entries, root 101 rows) | **7.71 ms** | 7.09–9.46 | ≤ 300 ms | **PASS** |
| `archive-open/open_warm_ms` (folder `dir-42` inside the ZIP) | 9.13 ms | 8.91–11.31 | — | — |
| `archive-open/rows` | 101 | 101 | 101 (in `open_ok`) | PASS |
| `archive-open/private_ws_mb` (private working set, archive open at root) | **14.563 MB** | 14.484–14.699 | ≤ 35 MB | **PASS** |
| `archive-open/open_ok` | 1 | 1 in 5/5 | 1 every run | PASS |
| `archive-extract/extract_ms` (1 GiB, 4 × 256 MiB stored, warm source) | **400.06 ms** | 397.90–416.96 | ≤ 5000 ms | **PASS** |
| `archive-extract/extract_mb_s` | 2559.6 MB/s | 2455.9–2573.5 | — | — |
| `archive-extract/extract_files` / `extract_bytes` | 4 / 1,073,741,824 | constant | bytes = 1,073,741,824 | PASS |
| `archive-extract/extract_ok` | 1 | 1 in 5/5 | 1 every run | PASS |
| `archive-corrupt/corrupt_ms` (64 KiB garbage ZIP) | **4.85 ms** | 4.27–5.37 | ≤ 100 ms | **PASS** |
| `archive-corrupt/corrupt_ok` | 1 | 1 in 5/5 | 1 every run | PASS |
| `archive-checks/checks_ok` | 1 | 1 in 5/5 | 1 every run | PASS |

## Comparison with File Explorer and rustyfiles

`bench-results/phase2d-baseline-explorer.csv` (10 rows): the Explorer ZIP
folder handler through `Shell.Application` COM, not UI automation. No RAM,
corrupt-archive or zip-slip row.

| Scenario / metric | CoreDir | File Explorer | rustyfiles |
|---|---:|---:|---:|
| `archive-open/open_ms` | **7.71 ms** (n=5, fresh process each run) | 2.8 ms median (n=5; runs 2.4–2.8 ms warm/cached handler, run 1 885.15 ms cold) | not measured |
| `archive-extract/extract_ms` | **400.1 ms** (n=5) | 5586.8 ms (n=5, 5522.1–5816.5) — CoreDir 13.96× faster | not measured |
| `archive-open/private_ws_mb` | **14.563 MB** (n=5) | not measured | not measured |
| `archive-corrupt/corrupt_ms` | **4.85 ms** (n=5) | not measured | not measured |

Note on the Explorer open row: `Shell.Application.NameSpace(zip).Items().Count`
on the first call loads the ZIP handler and parses the archive (885.15 ms);
calls 2–5 reuse the loaded, cached shell folder object (2.4–2.8 ms) and do no
list build or paint. `gate --phase 2d` prints the median (2.8 ms, "CoreDir
2.80× slower"); the report and this file show both numbers. rustyfiles.exe is
not installed on this PC (`where rustyfiles.exe` is empty); its archive engine
is the same `rarchive` crate (0.1.2) that `coredir-archive` uses with credit.

## Deviations and gaps

- `rarchive` replaces `zip`/`sevenz-rust2` for ZIP and 7z/RAR; `zip` is only a
  test/fixture dependency (D-095). `rarchive` is MIT and credited in the crate
  docs, `docs/archives.md`, `README.md` and here.
- Interactive extraction is not wired: no menu entry or key, no destination
  folder picker, no progress bar with percentage and no cancel button. In the
  interactive app only opening a file inside an archive extracts (one file);
  `EXTRACT`, `EXTRACTCANCEL` and `ARCHIVEPASS` are helper commands. The plan
  bullet is met at the engine and helper/bench surface, not in the UI.
- No interactive password dialog; no encrypted archive fixture exists in the
  tests or the bench, so `ARCHIVEPASS` against a real encrypted archive is not
  measured.
- No on-screen check in the interactive window of archive browsing, the
  in-archive read-only notices or opening a file from an archive with the
  shell; the bench helper (`--stdio`) and the crate/app unit tests are the
  evidence.
- `open-<pid>` temp folders are removed at normal window exit only.
- The 20 GiB and 1,000,000-entry warning paths and encrypted listing/extract
  errors are not measured in the bench (crate code and tests only); bench
  fixtures use ZIP only.
- 2C and 2B were re-recorded on the final D-096 binary (see
  `bench-results/phase2c-report.md`, `phase2b-report.md`): all limits pass on
  the medians. In 2C one `video_first_ms` run of five was 371.16 ms (median
  85.88 ms, target ≤ 200 ms; the gate checks the median of 5 runs).

## Later record on the D-097 binary (audit-fix record, 30 December 2026, 08:58 UTC)

Re-recorded on the final Phase 2A leftovers binary (start-up index worker; `coredir.exe` 3,742,720 B, `coredir-bench.exe` 2,552,832 B; 65 rows, 13 metrics, first run 2026-12-30T08:40 UTC): `archive-open/open_ms` **7.43 ms** median (7.25–8.09; ≤ 300 ms), `open_warm_ms` 8.36 ms, `rows` 101, `private_ws_mb` **14.59 MB** (14.586–14.633; ≤ 35 MB), `extract_ms` **382.12 ms** median (377.52–387.09; ≤ 5000 ms; 2679.8 MB/s median, 2645.4–2712.4), `corrupt_ms` **3.50 ms** median (3.39–4.48; ≤ 100 ms), `checks_ok` 1, `open_ok`/`extract_ok`/`corrupt_ok` 1 in 5/5; `gate --phase 2d` exit 0 PASS. Saved Explorer baseline (not re-run): extract 14.62× faster (Explorer 5586.8 ms), cached open 2.70× slower (Explorer 2.8 ms); rustyfiles not measured (not installed). Details: `bench-results/phase2d-gate.txt`, `phase2d-core.md`, `docs/decisions.md` D-097. Gate exit 0 PASS (first run 2026-12-30T08:59:27Z); saved Explorer baseline: extract 14.62× faster, cached open 2.70× slower.

## Final record on the D-106 binaries (31 December 2026)

Re-recorded on the rebuilt binaries after the D-106 audit fixes (`coredir.exe` 5,408,768 B, `coredir-bench.exe` 2,655,744 B; first run 2026-12-31T02:41:15Z for 2A and the same session for the others): ZIP open 7.14 ms (Explorer 2.8 ms, 2.60x slower), RAM 14.56 MB, extract 1 GiB 373.73 ms (2740 MB/s, 14.95x faster than Explorer), corrupt 3.29 ms. `gate --phase 2d` exit 0 PASS, report regenerated (`bench-results/phase2d-core.md`, `phase2d-gate.txt`, `phase2d-runs.csv`). File Explorer and rustyfiles: not measured (saved Explorer baseline only).

## Final record on the D-107 binaries (31 December 2026)

Re-recorded on the rebuilt binaries after the D-107 audit fixes (`coredir.exe` 5,423,616 B, `coredir-bench.exe` 2,655,744 B; 65 rows, first run 2026-12-31T07:15:33Z): ZIP open 7.57 ms (warm 8.5 ms, 101 rows; Explorer cached handler 2.8 ms, 2.75x slower), RAM 14.69 MB, extract 1 GiB 376.46 ms (2,720.1 MB/s; Explorer 5586.8 ms, 14.84x faster), corrupt 4.11 ms, safety checks `checks_ok` 1 in 5/5. The extraction worker was factored into `spawn_extract_job` and `start_extract_archive_file`/`EXTRACTALL`/`EXTRACTSEL` were added in D-107 (the bench uses `EXTRACT`/`EXTRACTCANCEL`/`OPENENTRY`). `gate --phase 2d --csv bench-results/phase2d-runs.csv` exit 0 PASS; report regenerated (`bench-results/phase2d-runs.csv`, `phase2d-core.md`, `phase2d-gate.txt`).

## Final record on the D-108 binaries (31 December 2026)

Re-recorded on the rebuilt binaries after the D-108 changes (`coredir.exe` 5,564,928 B, `coredir-bench.exe` 2,655,744 B; 65 rows, first run 2026-12-31T09:58:45Z): `open_ms` 7.57 ms, manager `private_ws_mb` 14.672 MB, `extract_ms` 356.52 ms for 1 GiB (2,872.2 MB/s; 15.67× faster than the Explorer ZIP handler baseline 5,586.8 ms), `corrupt_ms` 3.47 ms, `checks_ok` 1 in 5/5. `gate --phase 2d --csv bench-results/phase2d-runs.csv` exit 0 PASS; report regenerated (`bench-results/phase2d-runs.csv`, `phase2d-core.md`, `phase2d-gate.txt`).
