# Changelog

All notable changes to CoreDir. The project is at version 0.4.0. A 1.0.0
release is not cut yet: there is no signed package and no clean-VM or 30-minute
use test (see `docs/status.md`).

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
