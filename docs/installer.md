# Installer, uninstaller and updater (Phase 4B, partial)

## Per-user installer

`apps/coredir-setup` builds `coredir-setup.exe`, a small program that carries no files by itself. `pack` appends a compressed payload to a copy of it:

```text
[stub exe][raw DEFLATE archive][u64 compressed_len]["CDPAY101"]
```

The archive is `[u16 name_len][name][u64 size][bytes]` per file, ended by a zero name length. File names allow only ASCII letters, digits, `.`, `_` and `-`; path separators and `..` are rejected, and the unpacked archive is capped at 160 MiB.

Build the x64 package on this PC:

```powershell
cargo build --release --workspace
.\target\release\coredir-setup.exe pack --stub target\release\coredir-setup.exe --out dist\CoreDirSetup-x64.exe `
  --file coredir.exe=target\release\coredir.exe `
  --file coredir-contentd.exe=target\release\coredir-contentd.exe `
  --file coredir-preview.exe=target\release\coredir-preview.exe `
  --file coredir-shell-host.exe=target\release\coredir-shell-host.exe `
  --file coredir-shell.exe=target\release\coredir-shell.exe `
  --file coredir-setup.exe=target\release\coredir-setup.exe `
  --file coredir-update.exe=target\release\coredir-update.exe
```

The recorded package is `dist/CoreDirSetup-x64.exe`: **7,487,226 B** (target ≤ 8 MB), 7 files, raw 15,773,184 B, compressed 6,888,682 B, SHA-256 `5dedbe140984267b0fb10ad5262b55986673bcd3888df91ffbe2af7027cae3c4` (D-111 rebuild for 0.4.0; the app asks `zip` for the `deflate` feature only, and update-mode usage errors exit with a message on stderr without a modal box).

Start the installer with no arguments (double-click) for the wizard:

- Message box 1: install CoreDir for this user (Yes / No).
- Message box 2: also add "Open folder with CoreDir" to the folder context menu (Yes / No).
- It installs into the default folder with the HKCU uninstall key and a Start Menu shortcut `CoreDir.lnk`, then shows a result box (success with the folder path, or the error). No shell-startup question. The wizard path is compile-checked only; it was not clicked through by a person or a test.

Install from the command line (no admin rights):

```powershell
.\dist\CoreDirSetup-x64.exe install
```

- Default folder: `%LOCALAPPDATA%\Programs\CoreDir`; `--dir <folder>` changes it.
- Files are written to `<name>.coredir-part` and renamed.
- Registry (HKCU only, skipped with `--no-registry`):
  - `HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\CoreDir`: `DisplayName`, `DisplayVersion` (0.4.0), `Publisher`, `InstallLocation`, `DisplayIcon`, `UninstallString`.
  - `--shell-startup`: `HKCU\Software\Microsoft\Windows\CurrentVersion\Run\CoreDirShell` = `"<dir>\coredir-shell.exe" --start`.
  - `--context-menu`: `HKCU\Software\Classes\Directory\shell\CoreDir` (`Open folder with CoreDir`).
- Start Menu shortcut: `install` creates `CoreDir.lnk` in `%APPDATA%\Microsoft\Windows\Start Menu\Programs` (through `IShellLinkW` + `IPersistFile`, target `<dir>\coredir.exe`). `--shortcut-dir <folder>` puts the shortcut in another folder; `--no-registry` without `--shortcut-dir` makes no shortcut. No desktop shortcut.
- No default settings file is written; the app creates its defaults on first start.
- In-app update flags: `--wait-pid <pid>` waits up to 30 s for that process to exit before the files are replaced; `--launch` starts `<dir>\coredir.exe` after the install. If an install with either flag fails, the setup shows a message box (`CoreDir could not be updated: ...`) as well as the console error.
- `info <setup.exe>` lists the payload files; `--help` prints the usage.

## Uninstall

```powershell
& "$env:LOCALAPPDATA\Programs\CoreDir\coredir-setup.exe" uninstall
```

- Stops shell mode first (`coredir-shell --stop`).
- Removes the HKCU uninstall key, the `CoreDirShell` Run value and the folder context-menu key.
- Removes the Start Menu shortcut `CoreDir.lnk` (default Start Menu folder, or `--shortcut-dir <folder>`; `--no-registry` without `--shortcut-dir` skips registry and shortcut).
- Removes the install folder. When the uninstaller runs from inside the install folder, it copies itself to `%TEMP%`, starts `uninstall --finish --wait-pid …`, removes the folder after the first process exits, and deletes the temp copy after a 2 s `cmd` delay.
- User data: `%LOCALAPPDATA%\CoreDir` (index, versions, vault, content, jobs, journal) and `%APPDATA%\CoreDir` (settings) are **kept** by default. The uninstaller asks "Keep your CoreDir user data?" (default Yes); only a No followed by Yes to "Delete all CoreDir user data too?" deletes them. Flags for scripts: `--yes` (keep unless `--delete-data` is also given), `--delete-data`, `--data-dir <folder>` (test override), `--no-registry` (no registry access at all).

Verified in temporary folders with `--no-registry` (no registry key was touched):

1. D-107, real `dist/CoreDirSetup-x64.exe`: `install --dir <tmp>\inst --no-registry --shortcut-dir <tmp>\sc` → 7 files installed, `CoreDir.lnk` written (2,244 B, starts with the shell-link header `4C 00 00 00`).
2. `<tmp>\inst\coredir-setup.exe uninstall --dir <tmp>\inst --no-registry --yes --shortcut-dir <tmp>\sc` → install folder removed, shortcut removed, no temp uninstaller left.
3. Automated test `apps/coredir-setup/tests/install.rs` does the same with a small packed payload (passes).
4. Earlier D-104/D-106 checks with a 6-file payload: install, uninstall from inside the install folder, user data kept by default, `--delete-data --data-dir <tmp>\data` removed the data folder.
5. D-111, real `dist/CoreDirSetup-x64.exe` (0.4.0): `install --dir <tmp>\inst --no-registry --shortcut-dir <tmp>\sc` wrote 7 files and `CoreDir.lnk`; the installed `coredir.exe --stdio` reported `"current":"0.4.0"`; `uninstall --dir <tmp>\inst --no-registry --yes --shortcut-dir <tmp>\sc` removed the install folder and the shortcut and kept the separate data folder (expected without `--delete-data`).
5. D-108, real `dist/CoreDirSetup-x64.exe`: installed into a temp folder with `--no-registry --shortcut-dir`; the installed `coredir.exe --stdio` ran `SET update_manifest <temp latest.json>` (version 0.2.0 pointing at the real installer with its SHA-256), `PANEL updates`, `PANELCLICK 0` (check: available 0.2.0), `PANELCLICK 1` (download: 7,047,631 B, SHA-256 verified), `PANELCLICK 1` (install: `installing`): the helper exited with code 0, the setup replaced the 7 files in the install folder, and a new `coredir.exe` process started from that folder. A second run with a manifest that has a syntax error showed the error in the panel and in the helper reply. Temporary folders, profile and processes were removed afterwards.

Not verified / not built:

- The wizard message-box flow was not clicked through (compile-checked only).
- The shortcut was not opened from the Start Menu (only the `.lnk` bytes and its removal were checked).
- The registry paths were not run against the live `HKCU`; only `--no-registry` was exercised.
- ARM64 build (the plan asks for x64 and ARM64; this PC has the x64 toolchain only).
- Clean-VM install / update / uninstall with a snapshot diff, install and first-start timing, and signing (see `docs/signing.md`).
- Shell-mode startup entry (`--shell-startup`) and folder context menu (`--context-menu`) were not exercised.

## Updater engine

`crates/coredir-update` (library + `coredir-update.exe` helper):

Manifest JSON:

```json
{
  "version": "1.0.0",
  "url": "https://example.com/CoreDirSetup-x64.exe",
  "sha256": "<64 hex digits>",
  "notes": "What changed in this version",
  "published": "2026-12-31"
}
```

- Version compare: dotted numbers compared as numbers (`1.10.0` > `1.9.3`); a `-suffix` or `+suffix` is ignored.
- State file (JSON): `last_check_unix`, `skipped_version`, `downloaded_version`, `downloaded_path`, `notes`.
- Automatic check is due at most once a day (`CHECK_INTERVAL_SECS` = 86,400) unless forced.
- A newer version is offered unless it equals `skipped_version`; the same or an older version is `up-to-date`.
- Download: `http://` / `https://` through WinHTTP, or a local path (also relative to the manifest file). Limited to 64 MiB. The SHA-256 is verified (built-in SHA-256) when the manifest has one. The file is written as `CoreDirSetup-<version>.exe.part` and renamed.

Commands:

```powershell
coredir-update check --manifest <file|url> --current 0.4.0 --state update-state.json [--force] [--now <unix>]
coredir-update skip --version 1.0.0 --state update-state.json
coredir-update download --manifest <file|url> --dest downloads --state update-state.json
```

`check` exits 0 when a newer version is offered and 1 for up-to-date, skipped or not-due; 2 for errors.

- State file: `last_check_unix`, `skipped_version`, `downloaded_version`, `downloaded_path`, `downloaded_sha256`, `notes` (D-108 adds `downloaded_sha256`).

Tests and checks: 4 unit tests pass (version compare, manifest/state/skip/daily flow, SHA-256 vectors, local download with hash check and rename); the CLI was run with a local manifest, fake installer and state file. `coredir-update.exe` is part of the installer payload (D-107).

## Updater in the app (D-108)

`apps/coredir/src/update.rs` wires the engine into the window. Settings: `update_manifest` (default `https://github.com/khanghbduong02/CoreDir/releases/latest/download/latest.json`; empty = checks off) and `update_auto` (default true).

- Updates panel (F12, the sidebar row “Updates”/“Updates (new)”, or basic menu item 15): rows Current version, Status, Latest version, Published, Error, Installer, Release notes; buttons Check now, primary button, Skip version, Close. The primary button reads Download and install (update available), Restart and update (downloaded), Downloading.../Checking... while busy, or Check for updates.
- Automatic check: once per app run when `update_auto = true` and a manifest is set. Not due = no request (the state file keeps the last check time). A quiet failure keeps the previous status, version and path; it is shown only when the panel is open. Check now (`force`) shows a skipped version again.
- Download (`UPDATE download` / primary button): refuses the same or an older version and a manifest without SHA-256; downloads to `<local>\updates\CoreDirSetup-<version>.exe` through the engine (SHA-256 verified, `.part` then rename); removes installers of other versions; saves state.
- Ready check: a saved download is offered again only when it is newer than the running build and its SHA-256 still matches the state file; a stale download of the running or an older version is ignored (it stays on disk).
- “Restart and update”: starts the downloaded setup with `install --dir <app folder> --wait-pid <pid> --launch` (plus `--no-registry` when `COREDIR_LOCAL_DIR` is set; std handles null and detached), clears the downloaded-update fields in the state file, sets `closing_for_update` (no warm helper on close) and closes the window. The setup waits for the app to exit (30 s), replaces the files (10 s rename retry), shows an error box if it fails and then starts `<dir>\coredir.exe`.
- Helper verbs: `UPDATE check|download|skip`, `PANEL updates`, `PANELCLICK 0..3` (0 Check now, 1 primary, 2 Skip version, 3 Close). Replies: JSON lines `{"kind":"update","mode":"check|download|skip|install","ok":bool,"status":...}`.
- Tests: 4 unit tests in `apps/coredir/src/update.rs` (install args, refused downloads, check/skip/daily state, ready-installer version and hash gate), `apps/coredir/tests/updates.rs` (2), UI reply test in `ui3.rs`, setup test `install_waits_for_pid_and_launches_the_new_exe`. Checked end to end with the real installer in a temporary folder (see above).

Not done: the PowerShell/cmd terminal and Duplicate/Copy path keys were not clicked in the interactive window; the automatic once-per-run check was not observed in a real window session; the installer is not code-signed (SmartScreen can warn); a failed update needs the user to start CoreDir again or run the installer by hand; the plan's Velopack/MSIX choice is not adopted (`docs/signing.md` covers signing).
