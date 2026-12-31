# CoreDir archives (Phase 2D)

Date: 30 December 2026. Decisions: D-095 (built), D-096 (audit fixes and
final record).

CoreDir browses ZIP, 7z, RAR, tar and tar.gz archives as folders, extracts
files with a temp-name-then-rename step, and opens a file from an archive.
The archive engine is the new `coredir-archive` crate; the app shows archive
folders in the same list and paints them with the same Direct2D/GDI list.

Bench record: `bench-results/phase2d-runs.csv` (65 rows, 13 metrics),
`bench-results/phase2d-core.md`, `bench-results/phase2d-gate.txt`,
`bench-results/phase2d-report.md`. Explorer ZIP-handler baseline:
`bench-results/phase2d-baseline-explorer.csv`.

## Formats and engine

- ZIP, 7z, RAR: `rarchive` 0.1.2 (MIT, by the rustyfiles author, with credit).
  One engine for all three formats; entries come from
  `Archive::open_with_password`, `entries()`, and extraction goes through
  `Archive::extract(&mut Sink)`.
- tar, tar.gz / tgz: `tar` 0.4 + `flate2` 1.
- `zip` 0.6 is a dev-dependency only (crate tests and the bench fixtures).
- `format_of(path)` recognises `.zip`, `.7z`, `.rar`, `.tar`, `.tar.gz`,
  `.tgz` (ASCII case-insensitive).
- The plan lists `rarchive` with `zip`, `sevenz-rust2`, `tar`; CoreDir uses
  `rarchive` for ZIP/7z/RAR so one engine handles the three container formats
  (D-095).

## Browsing

An archive is addressed by a virtual path: `D:\x\a.zip` is the archive root,
`D:\x\a.zip\folder\sub` is a folder inside it (`/` accepted as separator
inside the archive). `split_archive_path(path)` splits the path at the archive
component, and only when that component is a regular file on disk, so a real
folder whose name ends in `.zip` stays a normal folder.

- The list worker (`coredir-fs::listing`, `Job::start`) detects an archive
  path and calls `coredir_archive::list_folder(archive, inner, password)` on
  the pool thread. Rows go into the same `RowArena` (natural sort, folders
  first, size, date, read-only attribute, modification time from the central
  directory; hidden/system archive bits are not shown as Hidden/System).
- Listing returns a `Listing { entries, total_entries, warning }`. The warning
  is copied into `STATUS` (`archive_warning`) and shown in the status bar of a
  pane that shows an archive.
- In the interactive window, Enter or double-click on an archive file opens
  it as a folder; folders inside open the same way. The address bar and
  history accept the virtual path. Search results never list archive
  contents.
- Inside an archive the list is read-only. Rename, new folder, new text file,
  properties, copy/cut/paste, delete and the context menu call
  `block_in_archive(pi, action)`, which shows the notice
  `<Action> is not available inside an archive. Extract the items first.`
  and leaves the archive untouched.

## Limits and warnings

- Archive file larger than 20 GiB (`MAX_OPEN_BYTES`): lists with the warning
  `This archive is N.N GB (over 20 GB). It opens read-only and can be slow.`
- More than 1,000,000 entries (`MAX_LISTED_ENTRIES`): the first 1,000,000
  entries are listed and the warning is
  `This archive has more than 1000000 entries. Only the first 1000000 are listed.`
- All archive browsing is read-only; there is no add/delete/rename inside an
  archive.

## Extraction

`coredir_archive::extract_wanted(archive, dest, wanted_filter, password, cancel, progress)`
extracts everything (filter `None`), the rows of one archive folder with
subfolders (filter on the row names), or one named entry
(`extract_single`). `extract_all` is the all-files wrapper.

- Each file is written to `<name>.coredir-part` and renamed to the final name
  in one step. A cancel or an error removes the temp files, so a half file
  never has a final name.
- Zip-slip check: an entry whose name is absolute (leading `/`), has a drive
  or colon part, a NUL, or a `..` component is rejected for the whole archive
  with `Unsafe path in archive: <name>`, even when only other items were
  selected (fail closed). Unsafe entries are also never listed. tar entries
  are checked the same way; a canceled tar read returns a normal canceled
  report with the counts so far.
- Cancel: `AtomicBool` checked before the start, between files, inside the
  256 KiB copy loop of tar entries and through the `rarchive` sink (`begin`
  returns `Ok(false)`); the report is `canceled: true`, temp files are removed.
- Progress: `ExtractProgress { files_total, bytes_total, files_done, bytes_done, current }`
  goes to a callback (the app stores it in atomics; `STATUS.extract` shows
  done/total files and bytes, the status bar of archive panes shows
  `Extracting...`).
- Errors are plain messages (`Damaged archive: ...`, `This archive is
  encrypted. A password is needed.`, `Wrong password for this archive.`,
  `Cannot create the destination folder: ...`).
- App side: extraction runs on a worker thread named `extract`; the list is
  not blocked. Only one extraction runs at a time: a second `EXTRACT` or
  `OPENENTRY` while one is running is rejected with `An extraction is already
  running.` and does not touch the running job, its state or its reply
  (D-096). On failure `show_error` shows a notice and the status bar of an
  archive pane shows `Extract error: ...` until the next extraction or a
  navigation (a navigation clears the error). Extraction state and archive
  warnings are shown only in panes that show a folder inside an archive.
- Helper commands: `EXTRACT [all|sel] <dest>` (all rows of the current archive
  folder or only the selected rows; `SEL` with no selection is an error
  `Select the items to extract first.`), `EXTRACTCANCEL` (sets the cancel flag
  and answers `STATUS`; the pending `EXTRACT` answers with the extract metric,
  `canceled: true`). The extract reply is
  `{"event":"metric","kind":"extract","ok":...,"canceled":...,"ms":...,"files":...,"bytes":...,"dest":...,"error":...,"path":...,"running":...}`.
- Interactive extraction (D-107): right-click inside an archive folder opens
  a small menu with `Extract all`, `Extract selected` (only when rows are
  selected) and `Cancel extraction` (only while one runs). Right-click on an
  archive file in a normal folder has `Extract all...` in the shell context
  menu and extracts the whole archive without opening it. Extraction goes to
  the folder next to the archive file (`D:\x\a.zip` -> `D:\x\a`, `a.tar.gz` ->
  `a`); when that folder already exists, `a (2)`, `a (3)` ... is used, so an
  existing folder is never overwritten or merged. When the extraction ends
  the notice shows `Extracted N file(s) to <dest>.` Helper verbs `EXTRACTALL`
  and `EXTRACTSEL` (no argument) run the same extraction on the open archive.
  A second extraction request while one runs (including right-click `Extract
  all...`) shows a notice and leaves the running job, its cancel handle and
  its reply untouched.
- Not built: a destination folder picker, a progress bar with percentage and
  a cancel button in the window (cancel is in the archive right-click menu;
  progress shows in the status bar and in `STATUS.extract`), and a keyboard
  shortcut for extraction (`EXTRACT`, `EXTRACTCANCEL` and `ARCHIVEPASS` stay
  as helper commands). The interactive archive menu itself was checked only
  through its helper paths and unit tests, not clicked on screen.

## Open a file inside an archive

- Enter or double-click on a file row inside an archive extracts that one
  entry to the private folder `<local>\open-<pid>\<seq>\<inner path>` and
  sends the file to the shell (`ShellExecuteW`) when the extraction is done.
  If another extraction is already running, a notice is shown and nothing
  starts.
- Helper command `OPENENTRY <name>` does the same extraction without the
  shell open; the reply carries `path`.
- The whole `open-<pid>` folder is removed when the window exits in every mode
  (interactive, helper). `STATUS.archive_open_temp` shows the last extracted
  path.

## Encrypted archives

- `list_folder` and extraction take `Option<&str>` password. Without one an
  encrypted archive fails with `This archive is encrypted. A password is
  needed.` (`rarchive::Error::NeedPassword`); a wrong password is verified
  with `verify_password()` and fails with `Wrong password for this archive.`
- Helper command `ARCHIVEPASS <pw>` stores the password in the app's memory
  for the rest of the session; it is passed to every archive listing and
  extraction. `STATUS.archive_password_set` is a boolean only. The password is
  never written to `settings.toml`, history files, logs or `STATUS` (the
  `archive-checks` bench scenario scans the profile folder for the password
  text after the window closes).
- Not built: an interactive password dialog. The plan bullet "encrypted
  archive asks for the password" is met only through the helper command. No
  encrypted archive fixture exists in the tests or the bench, so the
  `ARCHIVEPASS` path against a real encrypted archive is not measured.

## STATUS fields (Phase 2D)

- `archive_warning`: text of the current archive warning, or null.
- `archive_password_set`: true when a session password is held.
- `archive_open_temp`: path of the last file extracted for opening.
- `extract`: `{running, ok, canceled, files, files_done, files_total, bytes,
  bytes_done, bytes_total, ms, dest, path, error}`.

## Bench and gate 2D

Fixtures are made once under `target/bench-archive/`:
`tenk.zip` (10,000 entries: 100 folders `dir-00`..`dir-99` with 100 files
each, plus `unicode/café-日本語.txt`, `unicode/readme.txt`,
`unicode/nested/naïve.txt`, `unicode/nested/deep/leaf.txt`),
`onegb.zip` (4 stored parts × 256 MiB = 1 GiB, deterministic 4 KiB-block
pattern), `corrupt.zip` (64 KiB garbage with a `PK\x03\x04` header),
`slip.zip` (`..\escape.txt` + `good.txt`).

| Scenario | What it does | Gate |
|---|---|---|
| `archive-open` | `OPEN tenk.zip` in `coredir.exe --stdio` (fresh process): root rows (101), top and bottom names via `SCROLL`, folder `dir-42` (100 rows), `unicode` folder (3 rows, Unicode name), deep folder `leaf.txt`, manager private working set with the archive open at its root | `open_ms` ≤ 300, `private_ws_mb` ≤ 35 MB, `open_ok` = 1 every run |
| `archive-extract` | `OPEN onegb.zip`, source read through the OS cache, `EXTRACT <dest>`; reply files/bytes; every extracted part size and first/last 4 KiB block match; no `.coredir-part` left | `extract_ms` ≤ 5000, `extract_bytes` = 1,073,741,824, `extract_ok` = 1 every run |
| `archive-corrupt` | `OPEN corrupt.zip` → error reply; then `OPEN tenk.zip` in the same window → 101 rows | `corrupt_ms` ≤ 100, `corrupt_ok` = 1 every run |
| `archive-checks` | zip-slip archive: unsafe entry hidden, `EXTRACT` fails with `Unsafe path`, nothing written outside the destination; `EXTRACT SEL` with no selection fails; `EXTRACT` + `EXTRACTCANCEL` during a 1 GiB extract with a second `EXTRACT SEL` in between (busy reply `An extraction is already running.`, nothing written) → `canceled: true`, no temp files, partial < 1 GiB; `OPENENTRY` on the Unicode file → content matches, `STATUS.archive_open_temp` matches, `open-<pid>` folder gone after exit; `ARCHIVEPASS` → no password text in the profile folder | `checks_ok` = 1 every run |

Recorded 30 December 2026, 5 runs, final binary `coredir.exe` 3,645,440 bytes
(D-096; first run 2026-12-30T07:28:27Z):

| Metric | Median | Min–max | Target | Result |
|---|---:|---:|---:|---|
| `archive-open/open_ms` | **7.71 ms** | 7.09–9.46 | ≤ 300 ms | PASS |
| `archive-open/open_warm_ms` (folder inside the ZIP) | 9.13 ms | 8.91–11.31 | — | — |
| `archive-open/private_ws_mb` | **14.563 MB** | 14.484–14.699 | ≤ 35 MB | PASS |
| `archive-open/rows` | 101 | 101 | 101 (checked by `open_ok`) | PASS |
| `archive-extract/extract_ms` | **400.06 ms** | 397.90–416.96 | ≤ 5000 ms | PASS |
| `archive-extract/extract_mb_s` | 2559.6 MB/s | 2455.9–2573.5 | — | — |
| `archive-corrupt/corrupt_ms` | **4.85 ms** | 4.27–5.37 | ≤ 100 ms | PASS |
| boolean/constant checks (`open_ok`, `extract_ok`, `extract_bytes`, `corrupt_ok`, `checks_ok`, `rows`) | 1 in 5/5 runs | — | every run | PASS |

`coredir-bench gate --phase 2d` → exit 0, `PHASE 2D GATE: PASS`.

### Comparison with File Explorer and rustyfiles

`bench-results/phase2d-baseline-explorer.csv` (10 rows, 30 December 2026)
measures the Explorer ZIP folder handler through `Shell.Application` COM (not
UI automation, no RAM sample, no corrupt/zip-slip check):

| Check | CoreDir | File Explorer ZIP handler (COM) |
|---|---:|---:|
| ZIP with 10,000 entries, listing (`open_ms`) | **7.71 ms** median, every run in a fresh process (7.09–9.46) | 2.8 ms median of runs 2–5 (2.4–2.8 ms, cached folder handler in the shell process); first use **885.2 ms** |
| Extract 1 GiB (`extract_ms`) | **400.06 ms** median (397.90–416.96; 2559.6 MB/s) | 5586.8 ms median (5522.1–5816.5); 13.96× slower |
| Manager RAM with an archive open (`private_ws_mb`) | 14.563 MB | not measured |
| Corrupt archive error (`corrupt_ms`) | 4.85 ms | not measured |

The Explorer open median is the warm, cached handler count (`Items().Count` on
a loaded shell folder object, no list, no paint); the first COM use that loads
the ZIP handler was 885.15 ms. CoreDir starts a fresh process for every run
and parses the central directory each time (7.71 ms including building and
painting the list). rustyfiles was not measured for the archive scenarios
(rustyfiles.exe is not installed on this PC; its archive engine is the same
`rarchive` crate, credited in `coredir-archive`).

## Not built or not checked (Phase 2D gaps)

- Interactive extraction (D-107) is wired through the archive right-click
  menu (`Extract all`, `Extract selected`, `Cancel extraction`), the
  `Extract all...` item on archive files in the shell context menu, and the
  helper verbs `EXTRACTALL`/`EXTRACTSEL`; still not built: destination folder
  picker, progress bar with a percentage and a cancel button in the window.
  The menu clicks and the `Extracted N file(s) to <dest>.` notice were not
  driven on screen; `EXTRACTALL`/`EXTRACTSEL` are covered by the app test
  `archive_extract_actions_use_the_folder_next_to_the_archive`.
- No interactive password prompt: encrypted archives open or extract only
  after the helper command `ARCHIVEPASS <pw>` (kept in memory only), and no
  encrypted archive fixture exists in the tests or the bench.
- No on-screen check of archive browsing, the in-archive read-only notices or
  opening a file from an archive in the interactive window; the evidence is
  the crate tests (9), the `--stdio` bench (which exercises the helper
  command surface) and the app unit test for the command parser.
- If the process is killed or crashes, the private `open-<pid>` folder is not
  removed (it is removed on normal window exit only).
- The 20 GiB and 1,000,000-entry warning paths, encrypted listing/extraction
  and wrong-password errors have crate-level code but no bench scenario; the
  bench fixtures are ZIP only (7z, RAR, tar and tar.gz are covered by crate
  tests: tar.gz browse/extract/cancel, corrupt 7z/RAR/ZIP errors, absolute and
  `..` entry names rejected).

## Later record on the D-097 binary (Phase 2A leftovers, audit-fix record, 30 December 2026, 08:58 UTC)

Re-recorded on the final D-097 binary (`coredir.exe` 3,739,648 B, `coredir-bench.exe` 2,549,248 B; 65 rows, 13 metrics, first run 2026-12-30T08:40 UTC; `bench-results/phase2d-runs.csv`, `phase2d-gate.txt`): `archive-open/open_ms` **7.62 ms** median (7.28–14.90; ≤ 300 ms), `open_warm_ms` 8.40 ms, `private_ws_mb` **14.52 MB** (14.42–14.86; ≤ 35 MB), `archive-extract/extract_ms` **386.43 ms** (381.52–388.38; ≤ 5000 ms; 2649.9 MB/s), `archive-corrupt/corrupt_ms` **4.23 ms** (3.74–10.25; ≤ 100 ms), all boolean metrics 1 in 5/5. Compared with the saved Explorer baseline: extract 14.46× faster (Explorer 5586.8 ms), cached open 2.77× slower (Explorer 2.8 ms); rustyfiles not measured (not installed). The tables above are the D-096 record; the numbers in this paragraph are the final record.

## Final record on the D-107 binaries (31 December 2026)

Re-recorded on the rebuilt binaries after the D-107 audit fixes (`coredir.exe` 5,423,616 B, `coredir-bench.exe` 2,655,744 B; 65 rows, 13 metrics, first run 2026-12-31T07:15:33Z; `bench-results/phase2d-runs.csv`, `phase2d-gate.txt`): `archive-open/open_ms` **7.57 ms** median (warm 8.5 ms, 101 rows; ≤ 300 ms), `private_ws_mb` **14.69 MB** (≤ 35 MB), `archive-extract/extract_ms` **376.46 ms** (2,720.1 MB/s; ≤ 5000 ms), `archive-corrupt/corrupt_ms` **4.11 ms** (≤ 100 ms), all boolean checks 1 in 5/5. Explorer baseline (saved, not re-run): extract 14.84x faster (5586.8 ms), cached open 2.75x slower (2.8 ms); rustyfiles not measured (not installed). D-107 adds interactive extraction (archive right-click menu, shell "Extract all...", `EXTRACTALL`/`EXTRACTSEL`); the tables above are the D-096 record and the D-097 and D-106 paragraphs are earlier records.
