# Changelog

All notable changes to CoreDir. The project is at version 0.4.0. A 1.0.0
release is not cut yet: there is no signed package and no clean-VM or 30-minute
use test (see `docs/status.md`).

## Unreleased — ZIP speed pass and missing-feature pass (2 January 2027, D-114)

Version stays 0.4.0. Request: check Tables 1 and 2 against the competitors, make anything still worse better, implement missing features, then report the tables.

- **ZIP compression speed:** `flate2` now uses the zlib-rs backend in `apps/coredir` and `crates/coredir-archive`; the fast ZIP writer uses Deflate level 5. Fresh 5-run median on the 200-file / 18,440,560 B data set: **64.08 ms / 12,545,689 B** (runs 64.56–72.21 ms; D-113 133.38 ms / 12,478,043 B). This is faster than 7-Zip `-mx1` (73.3 ms) and smaller than its archive (12,585,881 B), but 7-Zip `-mx5` is still smaller (12,349,838 B at 98.5 ms) and the archive is 0.5% larger than Arke's 12,478,043 B. `7z t` exit 0; all 200 extracted files match the source; no `.coredir-part` left.
- **ZIP extraction speed:** new raw central-directory ZIP extractor in `coredir-archive` (`extract_zip_fast_raw`): parses the central directory once, 16 workers seek each local header, Stored copy or `flate2` inflation, own CRC check, temp `.coredir-part` then rename; falls back to the old path for ZIP64, multi-disk, encrypted, other methods, non-UTF-8 names, duplicate or case-colliding names and parse errors. 200-file extract median **116.78 ms** (runs 110.93–118.07; D-113 134.56 ms; 4% slower than 7-Zip 112.0 ms, faster than Arke 139.1 ms). 1 GiB extract re-record **129.71 ms / 7,894.5 MB/s** (runs 120.5–141.44; D-113 median was 118.71 ms, so this session was slower; still far faster than Arke 415 ms and Explorer 5,587 ms). ZIP open re-record **6.77 ms** (D-113 6.59 ms; Explorer cached 2.67 ms still faster).
- **Phase 2D:** `coredir-bench gate --phase 2d --csv bench-results/d114-phase2d-runs.csv` PASS (65 rows): open 6.77 ms, RAM 14.50 MB, extract 129.71 ms, corrupt 4.47 ms, safety checks 1 in 5/5. Old gate CSVs and gate targets are untouched.
- **Copy 10,000 files:** not improved. An 8-worker tree-copy trial gave 1,881.3 ms median (worse than the 5-worker D-113 1,764.07 ms), so `TREE_WORKERS` stays 5. The copy-10k row stays at D-113 1,764 ms; Arke (1,747 ms) is still 1% faster.
- **Tags:** helper `TAG add|remove|clear|list`, Tags panel (`PANEL tags`), sidebar Tags row; stored in `<local>/tags.json`; Properties panel adds a Tags row when tags are set.
- **Workspaces:** helper `WORKSPACE save|open|delete|list`, Workspaces panel (`PANEL workspaces`), sidebar row; `<local>/workspaces.json` stores each pane's tabs (folder, custom title), active tab, view, sort key and direction and the focused pane; Open restores tabs, panes, view and sort and loads the active folders.
- **Shelf:** helper `SHELF add|copy|move|remove N|clear`, Shelf panel (`PANEL shelf`), sidebar row; `<local>/shelf.json` stores absolute paths; Add selected stages the selection (duplicates skipped); Copy here / Move here use the existing transfer engine with the conflict dialog.
- **Group by:** Group by summary panel (`PANEL groupby`, `GROUPBY [type|date|size|name]`, sidebar row); counts and total bytes per group by type, date bucket, size bucket or first letter for the focused folder. This is a summary panel only, not collapsible groups in the file list.
- **Built-in converter:** Convert file panel (`PANEL convert`, `CONVERT src|dest|fmt`) and sidebar row; images png, jpg/jpeg, gif, bmp, tiff, ico, webp, qoi, tga, pnm via the `image` crate; text txt, md, html (Markdown to HTML, HTML to text); single file, existing output refused, no overwrite; no batch queue, no FFmpeg/LibreOffice, not 300+ formats.
- **ZIP editing:** Edit ZIP panel (`PANEL zipedit`, `ZIPEDIT add <archive>|<local>|<entry>`, `ZIPEDIT del <archive>|<entry>...`, sidebar row); add a file or folder, delete entries with a two-click confirm in the panel; .zip only; rewrites the archive through a temp folder and the fast compressor; keeps the modification times of entries; does not keep archive comments, extra fields or symlink entries; the rewrite runs synchronously in the window (large archives block until done); other archive formats stay read-only.
- **Network tree, UNC credentials, shell folders:** Network tree panel (`PANEL networktree`, `NETTREE`, sidebar row) lists openable WNet share paths only (GLOBALNET containers scanned to depth 3, provider containers skipped, cap 40 rows, waits up to 1.5 s); the list was empty on this PC (no SMB share) and the panel showed “No rows.”; Open is helper-tested only; UNC credentials panel (`PANEL unc`, `UNC`, sidebar button in the Network panel) uses `WNetAddConnection2W`, masks the password in `STATUS` and in the drawn panel, clears it after Connect, does not store it; Shell folders panel (`PANEL shellfolders`, sidebar row) opens This PC, Network, Printers, Fonts and Control Panel in Windows Explorer and User profile, Windows and Temp in CoreDir. No SMB share was available on this PC, so connect was checked for input validation only.
- **Sidebar:** eight new rows (Shelf, Tags, Workspaces, Convert file..., Group by..., Edit ZIP..., Network tree..., Shell folders...); layout test updated.
- **Tests:** `cargo test --workspace` exit 0: 321 pass, 0 failed, 1 ignored (`perf_probe`). New integration test `apps/coredir/tests/tools.rs::d114_tags_shelf_workspaces_convert_group_zip_network` covers the new sidebar rows, tags (add/list/Properties/remove/clear), Shelf add/copy/clear, workspace save/open with view and sort restore, Group by panel and group counts, Markdown to HTML and PNM to BMP conversion, Convert panel button, ZIP add/delete by command and panel, ZIP timestamp preservation, Shell folders (including opening User profile and the Explorer message for shell targets), Network tree (rows and no placeholder), and UNC input validation with password masking and clearing. `crates/coredir-archive` adds `prepended_data_zip_falls_back_and_extracts` (SFX ZIP); `ui3::tests::password_fields_are_masked_in_the_panel_view` checks the drawn panel. Existing tests were not removed or weakened.
- **Audit fixes on the final build:** typing, paste and Tab focus work in the new panels (`panel_has_inputs`); `MapNetwork`/`Unc` password fields draw masked in the panel view; network tree uses safe recursion over GLOBALNET containers and returns only UNC share paths; ZIP edit preserves entry modification times (comments, extra fields and symlink entries are not kept); raw ZIP extraction falls back to the zip-crate reader when data is prepended (SFX); Group by year buckets use real calendar dates; workspace save clamps the active tab and open resets Miller state. Re-check on the final build: 200-file compress 64.08 ms / 12,545,689 B; 200-file extract 116.78 ms (`bench-results/d114-zip200-coredir.json` updated). The phase 2d CSV stays the first D-114 record (normal ZIP paths are unchanged by the audit fixes).
- **Not built / still missing:** Photos view, inline Group by in the file list, SFTP/WebDAV/FTP, a 300+ format converter with batch queue and FFmpeg/LibreOffice, Quick Look formats, automatic UNC prompt on address-bar navigation, full in-app shell namespace browsing (shell targets open in Windows Explorer), partition management, layout editor, share status in Properties, ARM64 and code signing.
- **Not verified in the window:** none of the new panels or sidebar rows was clicked in an interactive window; all checks are helper-mode and unit tests. No SMB connect end to end.
- **Raw data:** `bench-results/d114-phase2d-runs.csv` (first D-114 build), `bench-results/d114-zip200-coredir.json` (re-measured on the final build).

## Unreleased — speed pass and in-app Properties panel (1 January 2027, D-113)

Version stays 0.4.0. Request: improve the app in every measured speed category first, then add missing features.

- **ZIP compression:** `COMPRESS` uses a parallel in-memory writer (Deflate level 6, one file per worker, up to 16 threads, stored when Deflate does not help) for sets up to 60,000 entries, 256 MB total and 16 MiB per file; larger sets keep the streaming Deflate level 1 writer. Entries keep the same names, order, folders and Unix attributes; CRC-32 per file; Pause/Cancel are checked before each file, after its compression and before the central directory is written (a single large file can delay Cancel until its compression ends). Entry names over 65,535 bytes or more than 60,000 entries fall back to the streaming writer. Helper test on the D-112 200-file data set: 133.38 ms median (was 151.61 ms), 12,478,043 B (was 14,055,176 B; same size as Arke 0.15.2).
- **ZIP extraction:** unencrypted Stored/Deflated ZIPs use a parallel per-entry extractor (up to 8 workers, one archive handle each, 1 MiB buffers, CRC checked by the zip reader, temp `.coredir-part` then rename, cancel and cleanup; encrypted ZIPs, other compression methods, unreadable archives, duplicate or case-colliding file names and ZIPs it cannot classify fall back to `rarchive`; ZIP64 is read by the `zip` crate). 1 GiB extracted in 118.71 ms median (was 449.05 ms; 8,626 MB/s); 200-file ZIP 134.56 ms (was 176.63 ms); `7z t` accepted the new archives; all extracted files compared byte for byte; new test `duplicate_and_case_colliding_zip_entries_fall_back_and_extract_last_wins`.
- **ZIP listing:** plain single-disk ZIPs read the central directory directly on one handle and follow the `rarchive` entry rules; ZIP64, multi-disk, CP437 names and errors fall back to `rarchive`. 10,000-entry ZIP open 6.59 ms (was 8.44 ms), 101 rows, RAM 14.65 MB.
- **Copy 10,000 small files:** `CopyFileExW` uses `COPY_FILE_FAIL_IF_EXISTS` inside the fresh temp folder that is renamed at the end; 1,764.07 ms (was 1,829.07 ms; runs 1,733–1,797). The ≤ 800 ms gate target is unchanged and still missed.
- **In-app Properties panel:** Alt+Enter, the basic menu Properties item and helper `PANEL properties` open a panel with name, path, type, size, folder item count and total bytes (50,000-entry budget), attributes, modified/created time, SHA-256 (files up to 64 MB), download mark and **Unblock** (removes the `Zone.Identifier` stream), **Copy path**, **Windows Properties** (interactive window only) and **Close**; `STATUS.panel` adds `details` (row values). Helper `PROPERTIES` opens the same panel. Test `properties_panel_details_hash_copy_and_unblock`.
- **Tests:** `cargo test --workspace` exit 0, 0 failed, 1 ignored (`perf_probe`); archive crate 10 tests (incl. duplicate-entry fallback); new Properties test; `compress_progress_pause_resume_cancel` still passes after the parallel writer change.
- **Limits of the speed results:** the copy-10k change (1,764.07 ms vs D-112 1,829.07 ms) is small and lies inside the D-112 run range (1,617–1,933 ms), so it is not proven as a real win; other unmeasured rows (copy-large, delete/undo, search, index, preview, version save, mirror) were not changed. ZIP open (6.59 ms) is still slower than the cached Explorer handler (2.67 ms). Run-to-run spread is large (ZIP compress median moved from 117.9 ms to 133.38 ms between sessions). Audit fixes after the first commit: duplicate or case-colliding ZIP entry extraction falls back to `rarchive` (new test `duplicate_and_case_colliding_zip_entries_fall_back_and_extract_last_wins`), entry names over 65,535 bytes and entry-count limits fall back in the writer, the Properties panel blocks archive-internal paths, dead code removed; `bench-results/d113-*` re-recorded on the fixed build.
- **Not built:** Group by, full network tree, SMB credential prompt for UNC paths in the address bar, partition management, tags/workspaces/Shelf/Photos view, ZIP editing in place, SFTP/WebDAV/FTP, built-in converter (5F), ARM64 and code signing remain missing. The Properties panel was not viewed in an interactive window (helper-tested only).
- **Raw data:** `bench-results/d113-zip200-coredir.json`, `d113-phase2d-runs.csv`, `d113-copy10k-runs.csv`; the official gate CSVs are untouched.

## Unreleased — same-PC comparison pass (1 January 2027, D-112)

No app code changed; the version stays 0.4.0.

- **Arke 0.15.2 tested on this PC** (x64 portable, SHA-256 `76e37c4e9deba407470cc51fe8dad23609e622340f9c1f2379cfb150fdb2aa03`, throwaway profile, not installed) with synthetic-key UI automation, timed from the key press to Arke's `op_center` "done in" log line. Scenarios: copy 10,000 files, copy 4.3 GiB, delete/undo 20,000 files (Recycle Bin), folder recycle, extract 10,000-file ZIP, extract 1 GiB ZIP, compress/extract 200-file ZIP, plus `arke.exe --bench list|startup|scroll|index` on 100,000 files.
- **CoreDir 0.4.0 full bench suite re-run** on this PC (phases 1a–1f, 2a–2d, 3a–3d, all exit 0): copy-10k 1,829 ms, copy-large 1,053 ms, delete-20k 9,175 ms, undo 5,574 ms, ZIP open 8.44 ms, extract 1 GiB 449.05 ms (2,280 MB/s), 5M-name query 0.14 ms, 1M index build 1,060 ms, 100k docs indexed 18,512 ms (phrase 14.76 ms), version save 2.64 ms, unchanged mirror re-run 1.71 ms. Optional admin 1M index run was not repeated (earlier record 2,488 ms). Official gate CSVs are unchanged.
- **7-Zip 26.02 re-run** on a fresh 200-file / 18,440,560 B dataset: `-mx1` 73.3 ms / 12,585,881 B, `-mx5` 98.5 ms / 12,349,838 B, extract 112.0 ms; CoreDir compress 151.61 ms / 14,055,176 B, extract 176.63 ms; Arke compress 920.2 ms / 12,478,043 B, extract 139.1 ms.
- **Published:** `docs/competitors.md` now holds the two same-PC tables (Table 1 measured speed: CoreDir 0.4.0, File Explorer, 7-Zip 26.02, Arke 0.15.2, rustyfiles 1.3.4, Files, Filee; Table 2 features and limits) and the honest gaps; the website benchmark section, README, `docs/status.md` and `docs/decisions.md` (D-112) are updated. Raw data: `bench-results/d112-pc-comparison.json`, `d112-arke-runs.jsonl`, `d112-arke-zip200-runs.jsonl`, `d112-zip200-7zip-coredir.json`, `d112-arke-headless.txt`, `d112-coredir-0.4.0-summary.txt`.
- **Result:** CoreDir is faster than Arke on the 4.3 GiB copy (3.6×), 20,000-file Recycle Bin delete/undo (Arke 17,950 / 94,012 ms) and the 200-file ZIP compression; Arke is faster on the 10,000-file copy (1,747 vs 1,829 ms), 1 GiB ZIP extraction (415 vs 449 ms), 200-file ZIP extraction (139.1 vs 176.6 ms) and has a fast-recycle path (about 3.6 ms per folder in its log; measured fresh-process folder recycle 4,559 ms including the 4.5 s bin count; CoreDir helper 27.89 ms) and 10,000-file seven-Zip ZIP extract in 4,579.1 ms; 7-Zip wins small-ZIP size and speed; File Explorer opens a cached 10,000-entry ZIP faster (2.67 vs 8.44 ms). Not measured: Arke permanent delete (Shift+Delete was treated as recycle by Arke), Arke preview timing, Arke search query time, Arke MFT service, SMB/network share tasks (no SMB share on this PC), Files and Filee (not installed).

## 0.4.0 — 1 January 2027 (D-111)

### File Explorer gaps closed on the test PC

- Recycle Bin panel (`PANEL recyclebin`, sidebar Recycle Bin row): lists `$I`/`$R` pairs from the current user's Recycle Bin on every local drive (newest first) and reads the real Windows Explorer `$I` v2 record layout (4-byte character count at offset 24, UTF-16 path at offset 28) as well as legacy CoreDir 0.3.0 records without the count; `write_info` now writes the Explorer layout too. Restore requires an absolute original path and moves `$R` back with `MoveFileW` (never replaces an existing item; missing parents created; name clash becomes `<stem> (2)<ext>`); Delete forever and Empty Recycle Bin ask a second time; Refresh rereads the bin. `entries_in` collects `$R` names and types in one directory pass. Helper command `PANELROW <n>` selects a panel row; `coredir-fs::recycle` adds `BinEntry`, `list_bin`, `restore_entry`, `purge_entry` with unit tests for the Explorer layout, the legacy layout and a refused relative original path.
- Home panel (`PANEL home`, sidebar Home row): Quick Access pins first, then recent folders; Open, Refresh and Close. Recent folders persist to `<local>/recent.txt` and load at start (still also kept in memory for address suggestions).
- Libraries: sidebar section with Documents, Music, Pictures and Videos known folders when present (`Library(i)` row kind, `library` in `sidebar_items`).
- Map network drive panel (`PANEL mapnetwork`, sidebar row): drive letter, share path, optional user name and password; Connect uses `WNetAddConnection2W` with profile update, Disconnect uses `WNetCancelConnection2W`; errors map to readable text; the password is kept in memory only and shown as `********` in `STATUS` (`fields`); the mapped share is added to the sidebar network rows. Helper `PANELFIELD` accepts the panel's four fields.
- Control Panel launcher (`PANEL controlpanel`, sidebar row): ten pages (Control Panel home, System, Programs and Features, Device Manager, Network connections, Sound, Power options, Display, Date and time, Windows Update); opens through the shell in the interactive window only; helper mode shows a notice.
- Drive right-click menu in the sidebar (interactive window only): Open, Format... (Windows `SHFormatDrive` dialog; the user still confirms the format), Disk Management (`diskmgmt.msc`).
- Drag out now offers copy and move (`SHDoDragDrop` with `DROPEFFECT_COPY | DROPEFFECT_MOVE`); the drop target performs the action.
- Tests: 316 pass, 0 failed, 1 ignored (`perf_probe`); new `apps/coredir/tests/tools.rs::gap_panels_home_network_control_recycle` on this PC (Home panel row and open, `recent.txt`, Map network drive field checks and password masking, Control Panel rows and helper-mode notice, Recycle Bin restore and two-click delete forever on a controlled bin fixture with a Windows Explorer-format `$I` record; the user's Recycle Bin is not read or changed by the test, sidebar rows). The new panels were checked through helper commands and unit/integration tests, not clicked in a visible window. The SMB connect path was not run end to end (no SMB share on this PC); the Format and Disk Management dialogs were not opened in tests. Disconnect uses `CONNECT_UPDATE_PROFILE` so a remembered mapping is removed; that path was not run against a share either.
- Test PC recorded on the website: ABS Gaming PC, Intel Core i9-14900KF (24 cores / 32 threads, 3.2 GHz), 32 GB RAM (2 × 16 GB Team Group DDR5-6400), NVIDIA GeForce RTX 5070 Ti, Patriot P400L 2000 GB NVMe SSD + 2 × Micron 5400 480 GB SATA SSD, Windows 11 Home 26H2 build 26300.10251 x64, 125% display scaling, Defender real-time protection on.
- Release: version 0.4.0; installer `dist/CoreDirSetup-x64.exe` 7,487,226 B, SHA-256 `5dedbe140984267b0fb10ad5262b55986673bcd3888df91ffbe2af7027cae3c4`; `website/latest.json` updated. Benchmarks and gates were not re-recorded for 0.4.0; the record remains the D-109 (0.2.0) record.
- Still not a full File Explorer replacement: Group by, full shell namespace browsing beyond the Recycle Bin and the Control Panel list, full network tree, SMB credentials for UNC paths in the address bar, partition creation/management beyond the Windows dialogs, 5F file converter, ARM64 and code signing are not built.

## 0.3.0 — 31 December 2026 (D-110)

### Explorer replacement pass

- Progress panel: copies, moves, Recycle Bin deletes, undo/redo and ZIP compression report progress (`OpProgress`, 60 ms timer). ZIP compression checks Pause/Cancel between 256 KiB chunks. The panel shows the operation, current item, a percentage bar, Pause/Resume and Cancel; Escape cancels; the panel closes when the operation ends. Helper `STATUS` adds `"progress"`; `PANELCLICK` or `OPPAUSE`/`OPRESUME`/`OPCANCEL` drive it. Archive extraction keeps its own worker, progress counters and `EXTRACTCANCEL`; mirror and backup jobs report through the Jobs panel; neither uses the Progress panel.
- Conflict dialog: a name clash on paste or drop opens a panel with Replace, Skip, Keep both (`name (2).ext`) and Cancel (Enter defaults to Skip); helper `DROP` returns the conflict status and `CONFLICT replace|skip|rename|cancel` resolves it; Cancel shows `The file action was canceled.`. Cut/paste in the same folder is a no-op. The Conflict and Progress dialogs are modal: other panel keys and `PANEL`/`PANEL settings` cannot replace or close them.
- Settings panel: Ctrl+, or the sidebar Settings row; rows for theme, default view, folders first, hidden items, verify copies, warm helper, content search and the settings file; buttons write `<profile>/settings.toml`; helper `PANEL settings|options`.
- Alt+Enter opens the Windows Properties dialog for the selected item.
- Network: clicking Network in the sidebar scans network shares on a background worker only on click (`RESOURCE_CONTEXT`, at most six rows; no start-up scan) and adds them to the sidebar. The new “Map network drive...” sidebar row opens the Windows Map Network Drive dialog and refreshes.
- Drag and drop rules: Shift moves, Ctrl copies, otherwise a drop moves on the same volume and copies across volumes; drops and pasted moves use the conflict dialog.
- Fixes: `status_json` selected-name output is bounds-filtered after a sort empties the arena; `list::status_left` and `selected_bytes` guard the Sorting state, fixing a real paint-time panic found by the new test.
- Tests: 314 pass, 0 failed, 1 ignored (`perf_probe`); new `apps/coredir/tests/tools.rs::replacement_conflict_settings_and_sidebar` (conflict choices, modal panel checks, cut/paste move, Settings panel, sidebar rows), `compress_progress_pause_resume_cancel` (Progress panel, pause, resume, cancel, no archive or partial file left) and `ui3::settings_conflict_and_progress_views`. The new panels were checked through helper commands and unit/integration tests, not clicked in a visible window.
- Release: version 0.3.0; installer `dist/CoreDirSetup-x64.exe` 7,451,783 B, SHA-256 `a3d7bb168e9f2d897ec52c62e1b7affe2a30cc3ccd6669e00299d36f8de462b1`; `website/latest.json` updated. Benchmarks and gates were not re-recorded for 0.3.0; the record remains the D-109 (0.2.0) record.
- Still not a full File Explorer replacement: Recycle Bin, Control Panel and other shell namespaces open in Windows Explorer; drag-out copies only; no Home/Recent view, Group by, Libraries or drive right-click format/partition; SMB credentials only through the Windows Map network drive dialog.

## 0.2.0 — 31 December 2026 (D-109)

### File Explorer gaps closed

- Views: **List** and **Tiles** join Details, Grid and Miller columns; F6 cycles Details → List → Tiles → Grid → Columns → Details; saved in `settings.toml`. Tiles use a 200×72 cell with a 48 px icon.
- Hidden items: Ctrl+H, helper `HIDDEN`, `SET show_hidden`. Hidden and system entries are skipped by the listing job unless the toggle is on.
- New submenu with file types: folder, TXT, RTF, Markdown, bitmap and ZIP (`NEW <kind>`), duplicate names numbered.
- Batch rename: `BATCHRENAME` and the Rename panel with a live old → new preview; tokens `{name}`, `{ext}`, `{n}`, `{n:03}`, `{date}`; two-phase rename with rollback and collision guard.
- Compress to ZIP: `COMPRESS [sel|all]`, Deflate level 1, `.coredir-part` temp file renamed at the end, folders recursive, symlinks skipped, unique archive name. The app asks `zip` for the `deflate` feature only; the installer is below 8 MB.
- Drag and drop: drag files out as a shell data object (OLE `IDropSource`/`SHCreateDataObject`/`SHDoDragDrop`, `CF_HDROP`); drop files in with `WM_DROPFILES` (copy, conflict rename, skip same folder). Helper `DROP`, `DRAGDATA`.
- Share and Open with: WinRT Share sheet for files (`SHARE`), shell `openas` (`OPENWITH`).
- Pins, cloud and network: Pin/Unpin the current folder (`PIN`/`UNPIN`, `<local>/pins.txt`); sidebar rows for OneDrive, Proton Drive, Google Drive and Dropbox folders, and for connected or remembered WNet shares.
- Setup: update-mode `install` usage errors print to stderr and exit 1 without a modal message box (fixes a test hang on `--wait-pid abc`).
- Tests: 311 pass, 0 failed, 1 ignored (`perf_probe`); new `apps/coredir/tests/tools.rs::file_explorer_gap_features` plus unit tests. UI items above were checked through helper commands and tests, not clicked in a visible window.

### Release, comparison and plan

- Version 0.2.0; installer `dist/CoreDirSetup-x64.exe` 7,430,485 B, SHA-256 `801adf74e6d841dddb7f81dcc7c1c5500819a2359a406de3d6f82b00f3c05f67`; `website/latest.json` updated; gates re-recorded (1D, 2A–2D, 3A–3D PASS).
- `docs/competitors.md` and `bench-results/d109-7zip-comparison.json`: same-PC results against File Explorer, rustyfiles 1.3.4 and 7-Zip 26.02, plus Arke's public numbers with the different-PC caveat. CoreDir does not beat every competitor in every measurable aspect: 7-Zip makes smaller ZIPs and extracts small ZIPs faster, and Arke publishes a faster folder-to-Recycle-Bin path.
- `coredir-build-plan.md` Phase 5 adds **5F — Built-in file converter, similar to Filee** (planned only, not built).

## 0.1.0 — 31 December 2026 (D-107, D-108)

### Publish pass and in-app updater (D-108)

- Updates panel (F12 or the sidebar row "Updates"): current version, status, latest version, release notes, Check now, a primary button (Download and install → Restart and update → Check for updates), Skip version and Close.
- Automatic update check once per app run (`update_auto = true`; `update_manifest` default `https://github.com/khanghbduong02/CoreDir/releases/latest/download/latest.json`, empty = off). A check makes no network request when it is not due; a quiet failure keeps the previous state.
- Installer download requires a matching SHA-256 in the manifest; the downloaded file is checked again before install; a stale download of the running or an older version is ignored; old installers of other versions are removed.
- "Restart and update" starts the downloaded setup with `install --dir <app folder> --wait-pid <pid> --launch` (plus `--no-registry` with an isolated profile), closes the window without the warm helper; the setup waits for the app to exit, replaces the files, shows an error box if it fails and starts the new `coredir.exe`.
- Helper verbs `UPDATE [check|download|skip]`; settings `update_manifest`, `update_auto`; `STATUS` adds `notice` and `update`; sidebar row kind `updates`.
- New file tools: Open in Terminal (Ctrl+Alt+T, helper `TERMINAL`), Copy path (Ctrl+Shift+C, helper `COPYPATH`), Duplicate (Ctrl+Shift+D, helper `DUPLICATE`; `<name> - Copy`, `<name> - Copy (2)`, folders recursively, partial copies removed on error), basic menu items 11–15 (Open in Terminal, Copy path, Duplicate, New text file, Check for updates...).
- Setup: `install --wait-pid <pid>` and `--launch`, 10 s rename retry, error message box for a failed in-app update.
- Website `website/` (static, no build, no external requests, light/dark, responsive, `latest.json`, icon PNGs) and root `vercel.json` for Vercel; release `v0.1.0` on public GitHub repository `khanghbduong02/CoreDir` with `CoreDirSetup-x64.exe` and `latest.json`.
- Tests: `apps/coredir/tests/updates.rs` (2), `apps/coredir/src/update.rs` (4 unit), `ui3` update test extended, settings round-trip (1), app parse/duplicate tests (2), `install_waits_for_pid_and_launches_the_new_exe` (1). `cargo test --workspace`: 302 pass, 1 ignored.

### Daily-use pass

- Real context menu: separator plus "Versions..." for every item and "Extract all..." for archive files.
- Archives: right-click inside an archive folder opens Extract all / Extract selected / Cancel extraction; extraction goes to the folder next to the archive (`demo.zip` -> `demo`, or `demo (2)` when that folder exists). Helper verbs `EXTRACTALL` and `EXTRACTSEL`; notice `Extracted N file(s) to <dest>.`
- Versions panel: "Watch folder" button; `VERSIONSCAN` scans watched folders; scanned every 20 s while the window is open.
- Delete Vault: one-time purge at startup and Recycle Bin capture every 30 s while the vault is on (window open only).
- Background replies update only their own panel; F9/F10/F11 switch panels while one is open.
- Installer: no-argument wizard, Start Menu shortcut `CoreDir.lnk` (`--shortcut-dir`), uninstall removes the shortcut; payload now includes `coredir-update.exe` (7 files).
- Tests: `apps/coredir/tests/daily_use.rs` (2), `apps/coredir-setup/tests/install.rs` (1).

### Phase 3 interactive UI

- Versions panel (F9) for the selected file: list, Restore (saves the current file first), Compare, Save version now.
- Delete Vault sidebar rows and panel: Turn on/off, Restore, Keep 30 days, Delete forever (two clicks), Purge, Capture bin.
- Shift+Delete moves selected files into the Delete Vault when the vault is on; with the vault off nothing is deleted and a notice is shown.
- Jobs panel (F10): Add job, Kind, Run now (mass-delete guard arms on the first click), Dry run, Delete, Schedule cycle (off / daily / weekly / on file change) with a 1 s scheduler and a recursive folder-change watch with 5 s debounce.
- Content settings panel (F11): Turn on/off (saved in `settings.toml`), Index current folder, Refresh, Clear index (two clicks); `content:` queries show a notice when content search is off.
- Basic context menu item "Versions...".
- Helper verbs `PANEL`, `PANELCLICK`, `PANELFIELD`, `SHIFTDELETE`, `SELECT`; `VERSIONSAVE` now always saves a changed file (same-day saves included).
- End-to-end UI test `apps/coredir/tests/phase3_ui.rs` drives the real exe with temporary folders.
- Gates 2A–2D and 3A–3D re-recorded on the final binaries: all PASS. Phase 2A keeps the 65 admin rows from the earlier elevated run.

### Phase 4 (partial)

- New `coredir-shell-host.exe` + `coredir-shell.exe`: taskbar, Start menu with name-index search, Run box, tray icon, Win+E / Win+R / Win+D, hide/show Explorer taskbar, watchdog, `--start` / `--stop` / `--status`. Not started on the build PC; many shell parts are not built (see `docs/shell-mode.md`).
- New `coredir-setup.exe`: per-user installer without admin, HKCU-only uninstall entry, optional HKCU shell startup and folder context menu, uninstaller that keeps data by default. Packed x64 installer: `dist/CoreDirSetup-x64.exe`, 6,721,092 B.
- New `coredir-update` engine and CLI: manifest, version check, skip version, daily interval, download with SHA-256 check, state file. Wired into the app window in D-108 (F12 Updates panel).
- Release files: `LICENSE`, `THIRD-PARTY-NOTICES.md`, `docs/signing.md`, `docs/shell-mode.md`, `docs/installer.md`, this changelog.

### Fixes

- UI follow-up list refresh no longer overwrites a specific panel message (for example "Restored to ...").
- Vault panel no longer sends a duplicate status request after turning the vault on.
- Explains the `content_search` setting in `settings.toml` (`content_search = true|false`).

## 0.1.0 — earlier phases (December 2026)

- Phase 0 prototype, Phase 1 app shell / file list / navigation / look and feel / file actions / warm helper, Phase 2 name index, search box and filters, preview helper and pane, archives, Phase 3 content search, versions, delete vault and sync/backup jobs as engines with bench gates. See `docs/status.md` and `bench-results/` for numbers and open items.
