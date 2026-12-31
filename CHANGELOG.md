# Changelog

All notable changes to CoreDir. The project is at version 0.1.0. A 1.0.0
release is not cut yet: there is no signed package and no clean-VM or 30-minute
use test (see `docs/status.md`).

## Unreleased (31 December 2026)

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
