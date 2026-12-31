# CoreDir

CoreDir is a fast, light file manager for Windows 11, written in Rust with Win32 and Direct2D/DirectWrite. No WebView, no Electron. Every claim is measured on the same PC with the built-in benchmark tool.

**Status: Phase 3 is built as engines and as an interactive in-window UI (31 December 2026, D-098–D-103, daily-use pass D-107, publish pass D-108, File Explorer gaps pass D-109) — engine gates 3A, 3B, 3C and 3D PASS on the measured subsets, and Gates 1D, 2A–2D and 3A–3D were re-recorded on the final binaries (all PASS). The full plan Phase 3 gate is NOT met yet: 100 GB job scale and VSS not measured, ReFS not measured, 10-minute helper idle and combined manager+helper RAM not measured, and jobs running while the main window is closed are not built (the D-107 daily-use pass added a 20 s watched-folder version scan, a one-time startup vault purge and a 30 s Recycle Bin capture while the window is open). Phase 4 is partial (D-104/D-105/D-107/D-108/D-109): a first-stage shell host, a per-user x64 installer/uninstaller (`dist/CoreDirSetup-x64.exe`, 7,430,485 B, 7 files, no-argument wizard and Start Menu shortcut), and an in-app updater (F12 Updates panel: Check now, Download and install, Restart and update, Skip version; automatic check once a day) exist; the static website (`website/`, ready for Vercel) and the GitHub releases `v0.1.0` and `v0.2.0` are published; Gates 4A–4C are NOT passed.** Content search: 100,000 text documents (85.365 MB text) indexed in 18.1 s, index 6.185 MB = 7.24 % ≤ 8 % of text, phrase query 13.38 ms ≤ 300 ms, helper 0.77 MB ≤ 15 MB, update after save 607 ms ≤ 10 s. Versions: small-file version saved in 2.53 ms ≤ 50 ms, catch-up after 100 closed-time changes 9.46 ms ≤ 2 s, restore saves the current file first. Delete vault: restore after an app restart, Recycle Bin capture, 1 MiB cap purge and disable checks pass. Jobs: 192 MiB mirror with SHA-256 verify in 499 ms, zero-change second run 1.78 ms with 0 bytes copied, mass-delete guard, dry run and forced-stop resume pass — **100 GB scale and VSS are not measured** (not run / not built). All four features have interactive entry points in the window (D-103): Versions panel (F9 and basic menu item “Versions...”), Delete Vault sidebar rows and panel, Shift+Delete hook, Jobs panel (F10) with daily/weekly/change scheduling, Content settings panel (F11) with the content-search toggle and Clear index (two clicks); the `coredir.exe --stdio` commands remain. Not wired yet: jobs running while the main window is closed; the version scan, vault purge and Recycle Bin capture run only while the window is open (D-107). All four panels were viewed on screen at 120 % DPI with Direct2D (D-107). Final re-record on the D-107 binaries: Gates 1D, 2A–2D and 3A–3D PASS (1D real menu 17.38 ms, 5,000 photos 6.41 ms; 2A query 0.14 ms, typing 30.06 ms, 1M build 1,008.3 ms; 2B typing 51.40 ms, 10,000-hit list 16.34 MB; 2C image 25.74 ms, PDF 209.12 ms; 2D archive open 7.57 ms, extract 1 GiB 376.46 ms, 14.84× faster than the Explorer handler; 3A phrase 14.84 ms, index 20,666 ms median; 3B save 2.65 ms; 3C/3D ok metrics 1 in 5/5). Phase 1 Gate 1E stays STOP by owner decision (D-081). Source is in `D:\CoreDir`; evidence is in `bench-results/`. Version 0.2.0 (D-109) closes the listed File Explorer gaps (drag and drop in and out, New submenu with file types, hidden-items toggle, batch rename with preview, Compress to ZIP, Share, Open with, pin/unpin, List/Tiles views, cloud folder rows and network share rows); 311 tests pass; `docs/competitors.md` records that CoreDir does not beat every competitor on every measured task (7-Zip wins small-ZIP size and extraction speed; Arke publishes a faster folder recycle and has tags, workspaces, staging, a photo view and ARM64); the Filee-like converter is planned as Phase 5F, not built. File Explorer, Everything, rustyfiles and Files comparisons are shown only where measured; the Phase 3 scenarios are recorded as not measured.

## Download and update

- Release `v0.2.0`: https://github.com/khanghbduong02/CoreDir/releases/tag/v0.2.0 (assets `CoreDirSetup-x64.exe` and `latest.json`). Previous release: `v0.1.0` (https://github.com/khanghbduong02/CoreDir/releases/tag/v0.1.0).
- Website: `website/` is a static site with no build step and no external requests. Root `vercel.json` sets `outputDirectory` to `website`. Import the repository at Vercel and deploy; the download buttons read `latest.json` and fall back to the GitHub release URL. Steps: [`website/README.md`](website/README.md).
- App updates: the app reads `https://github.com/khanghbduong02/CoreDir/releases/latest/download/latest.json` once a day and on Check now (sidebar “Updates” or F12). To publish a new version: raise the version, build and pack `dist/CoreDirSetup-x64.exe`, update `website/latest.json` (version, sha256, size, notes, published), commit, then create a GitHub release for the new tag with `CoreDirSetup-x64.exe` and `latest.json` attached.

## Measured so far (test PC)

Test PC: Intel Core i9-14900KF, 32 GB RAM, NVMe SSD, Windows 11 26H2 build 26300, 125% display scaling, Defender real-time protection ON. Median of 5 runs. The Phase 2 tables below describe earlier records; the final Phase 2 numbers on the Phase 3 binaries (all gates PASS) are in the Phase 2 final re-record paragraph in the Phase 3 section.

### Phase 3 content search, versions, delete vault and jobs (engine gates 3A–3D PASS on measured subsets — full plan gate NOT met; 31 December 2026, D-098–D-102)

All four Phase 3 differentiator engines are built and measured: `coredir-content` + `coredir-contentd.exe` (content search), `coredir-versions` (file history), `coredir-vault` (delete vault), `coredir-jobs` (mirror/two-way/backup jobs) and the app command layer `apps/coredir/src/phase3.rs`. **Honest scope:** the features are engines plus `coredir.exe --stdio` commands, and content search also works by typing `content:<query>` in the app search box (results in the same virtual list, smoke-tested with 2 files: 1 hit, 1 row, no error). The gates pass on these measured subsets; the plan's full Phase 3 gate is NOT met (see `docs/status.md` "Gate scope"). The interactive entry points are wired since D-103 (see the Phase 3 interactive UI section below): Versions panel (F9 and basic menu item 10), vault sidebar rows and panel, Shift+Delete hook, Jobs panel (F10) with scheduler, Content settings panel (F11). Daily-use pass (D-107): the version scan (every 20 s), a one-time vault purge at start and Recycle Bin capture (every 30 s) run while the window is open and the vault is on; still NOT wired: jobs while the main window is closed. File Explorer, Everything, rustyfiles and Files: **not measured** for these scenarios (Everything, rustyfiles and Files are not installed; no automation exists) — every bench output shows `not measured`.

| Test | Measured | Target | Result |
|---|---:|---:|---|
| 3A: index 100,000 text documents (85.365 MB text; `content-search/index_ms`) | **18,147 ms** median (18,104–18,190) | ≤ 600,000 ms (10 min) | **PASS** |
| 3A: content index on disk (`index_mb` 6.185 MB / `text_mb` 85.365 MB; `index_ratio` 0.0724) | **7.24 %** | ≤ 8 % | **PASS** |
| 3A: phrase query `"quick brown fox"` (`phrase_ms`) | **13.38 ms** median (13.15–13.87) | ≤ 300 ms | **PASS** |
| 3A: helper private working set with the index open (`helper_ws_mb`) | **0.77 MB** median (0.731–0.777) | ≤ 15 MB | **PASS** |
| 3A: index update after save (`update_ms`; folder watcher + 500 ms debounce) | **607.3 ms** median (607.1–607.9) | ≤ 10,000 ms (10 s) | **PASS** |
| 3A: search and idle checks (`search_ok`, `idle_ok`; `idle_close_ms` 2,000 with `--idle-ms 2000`; default 10 min not waited for) | 1 in 5/5 | 1 every run | **PASS** |
| 3B: small-file version saved (`version-history/save_ms`; hash, blob copy, redb commit) | **2.53 ms** median (2.46–2.91) | ≤ 50 ms | **PASS** |
| 3B: catch-up after 100 changes made while closed (`catchup_ms`, next helper start `VERSIONWATCH`) | **9.46 ms** median (8.90–9.76) | ≤ 2,000 ms | **PASS** |
| 3B: `versions_ok`, `restore_ok`, `catchup_ok`, `disk_ok` (restore 8.83 ms; 3 versions; 103 B blob folder = status) | 1 in 5/5 | 1 every run | **PASS** |
| 3B: ReFS block cloning (`refs_measured`) | 0 | — | **not measured** (NTFS only) |
| 3C: `restore_ok` (file survives restart, restored same bytes; `restore_ms` 3.07 ms), `recycle_ok` (`$I`/`$R` capture, bin removed, restorable), `cap_ok` (1.6 MB added under 1 MiB cap → purge leaves 800,000 B), `disable_ok` (off keeps all entries, purge removes nothing) | 1 in 5/5 each | 1 every run | **PASS** |
| 3D: `mirror_ok` (192 MiB = 48 × 4 MiB copied + SHA-256 verified in 499 ms), `guard_ok` (13 extras in 61 target files asked first, `allow` deleted the 13), `dry_ok`, `resume_ok` (killed run resumed by a new helper, no `.coredir-part`, finished files kept; 35 files copied after the kill) | 1 in 5/5 each | 1 every run | **PASS** |
| 3D: second run with no changes (`second_ms`; 0 bytes copied, 48 skipped) | **1.78 ms** median (1.66–2.44) | ≤ 30,000 ms (30 s) | **PASS** (192 MiB; 100 GB not run) |
| 3D: 100 GB scale and VSS snapshots (`vss_measured`) | 0 | — | **not measured / not built** (open files skipped with a warning) |

Details: [`bench-results/phase3a-report.md`](bench-results/phase3a-report.md), [`phase3b-report.md`](bench-results/phase3b-report.md), [`phase3c-report.md`](bench-results/phase3c-report.md), [`phase3d-report.md`](bench-results/phase3d-report.md), [`phase3a-gate.txt`](bench-results/phase3a-gate.txt), [`phase3b-gate.txt`](bench-results/phase3b-gate.txt), [`phase3c-gate.txt`](bench-results/phase3c-gate.txt), [`phase3d-gate.txt`](bench-results/phase3d-gate.txt); `docs/decisions.md` D-098–D-101. Built in short: **3A** `coredir-content` extractors (TXT, Markdown, code, HTML, DOCX/XLSX/PPTX, PDF text layer; 50 MB limit; binary sniff; encrypted/image-only PDFs skipped) and a tantivy index with fast fields only (`dpath`, `fname`, `size`, `mtime`; no stored documents/positions/norms; phrase = word AND then word-order check on up to 2,000 candidates; `from:` folder-token substring regex; query words, phrase, `from:`, `before:`, `after:`, `size:`, `type:`/`kind:`, `ext:`; BM25 ranking), helper `coredir-contentd.exe` on named pipe `\\.\pipe\CoreDirContent.<pid>` (10 min idle, folder watcher, top 200 hits), commands `CONTENTINDEX`/`CONTENTSEARCH`/`CONTENTSTATUS`/`CONTENTCLEAR`; search box prefix `content:`. **3B** redb 5 store + content-addressed blobs, 2 s quiet period, first change of the day, 20 versions / 90 days, restore saves the current file first, temp file + SHA-256 + rename, ReFS block clone attempt with NTFS fallback; commands `VERSIONWATCH`/`VERSIONSTATUS`/`VERSIONS`/`VERSIONSAVE`/`VERSIONRESTORE`/`VERSIONCOMPARE`/`VERSIONPRUNE`/`VERSIONOPT`. **3C** opt-in vault (disabled by default), 30 days, per-file 60 days, cap `min(20 GiB, 5 % of system volume)`, oldest-first purge, disabled purge removes nothing, `$I`/`$R` capture, hash-checked restore with parent folder creation and `(restored)` conflict name; commands `VAULT on|off`/`VAULTCAP`/`VAULTDAYS`/`VAULTADD`/`VAULTCAPTURE`/`VAULTCAPTUREBIN`/`VAULTLIST`/`VAULTSTATUS`/`VAULTRESTORE`/`VAULTRESTORETO`/`VAULTDELETE`/`VAULTKEEP`/`VAULTPURGE`. **3D** Mirror/Twoway/Backup engine (Twoway and Backup unit-tested only), `jobs.json` + state + action log, `.coredir-part` + rename, mtime kept, verify, 20 % mass-delete guard, target-inside-source rejection, volume-ID check (unit-tested), dry run, forced-stop resume; commands `JOBS`/`JOBSAVE`/`JOBDEL`/`JOBRUN`/`JOBREPORT`.

**Earlier Phase 2 re-record on the Phase 3 binaries (D-102, 31 December 2026; superseded by the D-103 re-record in "Phase 3 interactive UI and final re-record" above, kept as the earlier record; all gates exit 0):** 2A query 0.139 ms, typing 30.03 ms, RAM 3.92 MB, 100k build 79.6 ms, 1M build 977.8 ms (no admin) / 2487.9 ms (admin, kept from D-085), live find 0.117 ms, address-bar autocomplete 34.6 ms, start-up 8.83 ms / files found 160.7 ms, health rebuild 105.9 ms with UI ping 1.17 ms (400 rows, 80 metrics; 65 admin rows kept). 2B filter 0.019 ms (slowest-query median 8.69 ms), typing 51.91 ms median of per-run worst (runs 47.71–55.46 ms), 10,000-hit list 16.17 MB, SEARCH-to-paint 11.18 ms (2B re-recorded after the D-102 audit fixes on the rebuilt app). 2C image 23.87 ms, text 8.74 ms, video 81.49 ms, PDF 214.66 ms, manager RAM 19.74 MB, helper 4.410 MB, idle 60,000 ms. 2D ZIP open 7.16 ms, manager RAM 14.46 MB, extract 1 GiB 356.8 ms (2869.8 MB/s, **15.66× faster** than the Explorer ZIP handler), corrupt 3.27 ms (open 2.60× slower than the cached Explorer handler). Files: `bench-results/phase2{a,b,c,d}-{runs.csv,core.md,gate.txt}`.

### Phase 3 interactive UI and final re-record (31 December 2026, D-103)

Built: in-window overlay panels (`apps/coredir/src/ui3.rs`, `coredir-ui` overlay drawing). F9 opens the Versions panel (list, Restore, Compare, Save version now), F10 the Jobs panel (Add job, Kind, Run now with a first-click mass-delete guard, Dry run, Delete, Schedule cycle, Close), F11 the Content panel (Turn on/off saved as `content_search` in `settings.toml`, Index current folder, Refresh, Clear index in two clicks, Close). The sidebar shows `Delete Vault (N)` or `Delete Vault (off)` and vault entry rows; clicking opens the vault panel (Turn on/off, Restore, Keep 30 days, Delete forever in two clicks, Purge, Capture bin, Close). Shift+Delete moves selected files into the vault when it is on; with the vault off nothing is deleted and a notice appears. Jobs schedules: `off`, `daily HH:MM`, `weekly D HH:MM` (UTC), `change` (recursive folder watch, 5 s debounce); a 1 s scheduler timer in the interactive window runs due jobs. The basic context menu has item 10 “Versions...”. Helper verbs: `PANEL`, `PANELCLICK`, `PANELFIELD`, `SHIFTDELETE`, `SELECT`; `VERSIONSAVE` always saves a changed file now (same-day saves included). End-to-end test `apps/coredir/tests/phase3_ui.rs` drives the real exe in temporary folders. **Not checked on screen**; checked with helper/status replies and the end-to-end test. The content Clear index path was also run with the release `coredir.exe --stdio` (2 documents indexed, then cleared to 0 documents and 0 index bytes).

Final binaries: `coredir.exe` 5,408,768 B, `coredir-contentd.exe` 6,725,632 B, `coredir-preview.exe` 490,496 B, `coredir-bench.exe` 2,655,744 B, `coredir-shell-host.exe` 482,304 B, `coredir-shell.exe` 380,928 B, `coredir-setup.exe` 579,072 B. Gates re-recorded on these binaries (D-106): `gate --phase 2a|2b|2c|2d|3a|3b|3c|3d` exit 0 with `PHASE 2x/3x GATE: PASS`; `gate --phase 1` and `gate --phase 1e` exit 1 (D-081). CSV rows: 2A 400 (65 admin rows kept from the earlier elevated run + 335 new, first new run 2026-12-31T02:41:15Z; D-106 final re-record), 2B 65, 2C 160, 2D 65, 3A 65, 3B 55, 3C 35, 3D 55. `bench-results/phase2{a,b,c,d}-{runs.csv,core.md,gate.txt}` and `phase3{a,b,c,d}-{runs.csv,core.md,gate.txt}` regenerated.

| Gate | Final record on the D-106 binaries (median of 5 runs) |
|---|---|
| 2A | 400 rows: query 0.14 ms (≤ 20), typing 30.02 ms (≤ 50), RAM 3.92 MB (≤ 6), 100k build 78.2 ms, 1M no-admin 933.6 ms (≤ 60 s), 1M admin 2,487.9 ms (≤ 5 s, 65 earlier admin rows kept), live find 0.18 ms, autocomplete 35.1 ms, start-up 7.9/145.6 ms, health ping 1.4 ms |
| 2B | 65 rows: filter 0.02 ms (max 0.03), typing 53.13 ms (≤ 100), 10,000-hit list 16.15 MB (≤ 35), search-to-paint 11.14 ms |
| 2C | 160 rows: image 23.65 ms, text 8.43 ms, video 72.66 ms, PDF 203.38 ms, 50 cycles 19.80 MB, helper idle OK |
| 2D | 65 rows: ZIP open 7.14 ms, RAM 14.56 MB, extract 1 GiB 373.73 ms (2,740 MB/s), corrupt 3.29 ms, checks 1 in 5/5 |
| 3A | 65 rows: index 17,678 ms, phrase 13.42 ms, helper 0.816 MB, index ratio 0.072, update 607.9 ms, ok 1 in 5/5 |
| 3B | 55 rows: save 2.51 ms, catch-up 8.74 ms, restore 7.80 ms, ok metrics 1 in 5/5 |
| 3C | 35 rows: restore 3.60 ms, restore/recycle/cap/disable ok 1 in 5/5 |
| 3D | 55 rows: mirror/second/guard/resume/dry ok 1 in 5/5, zero-change second run 1.78 ms |

### Daily-use pass (31 December 2026, D-107)

Built: the real shell context menu gets a separator plus “Versions...” for every item (opens or closes the Versions panel) and “Extract all...” for archive files; right-click inside an archive folder opens Extract all / Extract selected / Cancel extraction; extraction goes to the folder next to the archive (`demo.zip` → `demo`; `demo (2)` when `demo` exists, so nothing is overwritten); helper verbs `EXTRACTALL`/`EXTRACTSEL`; notice `Extracted N file(s) to <dest>.` Versions panel: “Watch folder” button (button 3) and `VERSIONSCAN` every 20 s while the window is open. Delete Vault: one-time purge on the first scheduler tick, then `VAULTCAPTUREBIN` every 30 s while the vault is on (window open only). Background replies change only their own panel; F9/F10/F11 switch panels while one is open and toggle it closed. Installer: no-argument wizard (message boxes; compile-checked only, not clicked through), Start Menu shortcut `CoreDir.lnk` (`--shortcut-dir`, `IShellLinkW`/`IPersistFile`), uninstall removes the shortcut, `coredir-update.exe` added to the payload (7 files). Audit fix: a second extraction request while one runs shows a notice and leaves the running job, its cancel handle and its reply untouched; error replies from background version/vault jobs clear their busy flag. On screen (real interactive window, Direct2D, 120 % DPI, temp folder): main window, selection and the Versions, Jobs, Content and Delete Vault panels; F9/F10/F11 switch panels and Esc closes them. Not checked: wizard clicks, real context-menu clicks, the 20 s/30 s timers in real time, live HKCU, shell mode. Still open: jobs while the window is closed, interactive password dialog, persistent “watched” flag, no quiet period on the watched-folder scan, one UI worker for panels and background scans, archive destination picker/progress bar/cancel button in the window.

Final binaries (D-107): `coredir.exe` 5,423,616 B, `coredir-contentd.exe` 6,725,632 B, `coredir-preview.exe` 490,496 B, `coredir-bench.exe` 2,655,744 B, `coredir-shell-host.exe` 482,304 B, `coredir-shell.exe` 380,928 B, `coredir-setup.exe` 593,920 B, `coredir-update.exe` 461,824 B; installer `dist/CoreDirSetup-x64.exe` 6,981,624 B (7 files, raw 14,558,916 B, compressed 6,387,688 B). `cargo test --workspace` 291 pass, 0 failed, 1 ignored (`perf_probe`).

Gates re-recorded on these binaries: `gate --phase 1d` and `gate --phase 2a|2b|2c|2d|3a|3b|3c|3d` exit 0 with `PHASE 1D/2x/3x GATE: PASS`; `gate --phase 1` and `gate --phase 1e` exit 1 (D-081 STOP). CSV rows: 1D 160, 2A 400 (65 admin rows kept from the earlier elevated run + 335 new, first new run 2026-12-31T07:14:36Z), 2B 65, 2C 160, 2D 65, 3A 65, 3B 55, 3C 35, 3D 55. `bench-results/phase{1d,2a,2b,2c,2d,3a,3b,3c,3d}-{runs.csv,core.md,gate.txt}` regenerated.

| Gate | Final record on the D-107 binaries (median of 5 runs) |
|---|---|
| 1D | 160 rows: icon cache 0.01/3.99 MB, 20-handler menu 0.07 ms, real menu 17.38 ms (built 1), hung handler caught 1,898.1 ms (fallback 1, ping max 0.91 ms), 5,000 photos warm 6.41 ms |
| 2A | 400 rows: query 0.14 ms (≤ 20), typing 30.06 ms (≤ 50), RAM 3.92 MB (≤ 6), 100k build 80.8 ms, 1M no-admin 1,008.3 ms (≤ 60 s), 1M admin 2,487.9 ms (≤ 5 s, 65 earlier admin rows kept), live find 0.1 ms, autocomplete 34.0 ms, start-up 8.3/156.1 ms, health ping 1.4 ms |
| 2B | 65 rows: filter 0.02 ms (slowest-query median 8.21 ms), typing 51.40 ms median of per-run worst (worst run 152.97 ms; ≤ 100), 10,000-hit list 16.34 MB (≤ 35) |
| 2C | 160 rows: image 25.74 ms (warm 6.4), text 9.35 ms, video 76.18 ms, PDF 209.12 ms, 50 cycles 19.90 MB, helper idle OK (60,000 ms) |
| 2D | 65 rows: ZIP open 7.57 ms (Explorer cached handler 2.8 ms, 2.75× slower), RAM 14.69 MB, extract 1 GiB 376.46 ms (2,720.1 MB/s, 14.84× faster than Explorer), corrupt 4.11 ms, `checks_ok` 1 in 5/5 |
| 3A | 65 rows: index 20,666 ms median (runs 2–5 20,396–22,713 ms; run 1 299,025 ms cold outlier), phrase 14.84 ms, helper 0.801 MB, index ratio 0.072, update 609.3 ms, search/idle ok 1 in 5/5 |
| 3B | 55 rows: save 2.65 ms, catch-up 10.29 ms, restore 9.71 ms, ok metrics 1 in 5/5 |
| 3C | 35 rows: restore 3.80 ms, restore/recycle/cap/disable ok 1 in 5/5 |
| 3D | 55 rows: mirror/second/guard/resume/dry ok 1 in 5/5, zero-change second run 1.82 ms |

### Publish pass: in-app updater, more file tools, website and GitHub release (31 December 2026, D-108)

Built: the updater is wired into the app. The sidebar row “Updates” or F12 opens the Updates panel (current version, status, latest version, published date, installer path, release notes; buttons Check now, a primary button that reads Download and install → Restart and update → Check for updates, Skip version, Close). The window checks once per run when `update_auto = true` and `update_manifest` is set (default `https://github.com/khanghbduong02/CoreDir/releases/latest/download/latest.json`; empty = off); a quiet check makes no request when it is not due, and a failure leaves the previous state alone; Check now ignores a skipped version. The installer is downloaded to `<local>\updates\CoreDirSetup-<version>.exe` only after its SHA-256 matches the manifest; the file's SHA-256 is checked again before install; a stale download of the running or an older version is ignored; installers of other versions are removed after a new download. “Restart and update” starts the setup with `install --dir <app folder> --wait-pid <pid> --launch` (plus `--no-registry` when `COREDIR_LOCAL_DIR` is set), skips the warm helper, closes the window; the setup waits for the app to exit, replaces the files (10 s retry loop), shows an error box if it fails, and starts the new `coredir.exe`; the download state is cleared when the handoff starts. Helper verbs `UPDATE [check|download|skip]`, `PANEL updates`, `PANELCLICK 0..3`. Settings `update_manifest`, `update_auto`. More file tools: Open in Terminal (Ctrl+Alt+T; folder row or current folder; `wt.exe -d`, fallback `cmd.exe /K cd /d`; helper `TERMINAL`), Copy path (Ctrl+Shift+C; helper `COPYPATH`), Duplicate (Ctrl+Shift+D; `<name> - Copy`, `<name> - Copy (2)`, folders recursively, partial copies removed on error; helper `DUPLICATE`), New text file and Check for updates in the basic menu (items 14, 15). Website: `website/` static site (HTML/CSS/JS, no build, no external requests, light/dark, responsive; download links read `latest.json`) and root `vercel.json`. Release `v0.1.0` on the public GitHub repository `khanghbduong02/CoreDir` with `CoreDirSetup-x64.exe` and `latest.json`.

Built after D-108 in 0.2.0 (D-109): drag and drop between apps, the “New” submenu with file types, hidden-item toggle, batch rename, Share, Open with, compress to ZIP, pin/unpin, List and Tiles views, cloud folder rows and connected or remembered network share rows. Still not built: tags, workspaces, staging, photo view, ARM64, an SMB credential prompt, a full network tree and the built-in file converter (planned as 5F). The new items are covered by unit tests and helper replies; they were not clicked in the interactive window.

Final binaries (D-108): `coredir.exe` 5,564,928 B, `coredir-contentd.exe` 6,725,632 B, `coredir-preview.exe` 490,496 B, `coredir-bench.exe` 2,655,744 B, `coredir-shell-host.exe` 482,304 B, `coredir-shell.exe` 380,928 B, `coredir-setup.exe` 596,992 B, `coredir-update.exe` 465,408 B; installer `dist/CoreDirSetup-x64.exe` 7,047,631 B (7 files, raw 14,706,884 B, compressed 6,450,623 B; SHA-256 `f3ae3f8a39c1f1f160566373b1afc68312acd3507555b8b6b46028faf0414ba3`). `cargo test --workspace` 302 pass, 0 failed, 1 ignored (`perf_probe`). The real update chain was checked end to end in a temporary folder with the real installer: Check now → Download and install (7,047,631 B) → Restart and update → helper exit code 0 → files replaced → new `coredir.exe` started.

Gates re-recorded on these binaries: `gate --phase 1d` and `gate --phase 2a|2b|2c|2d|3a|3b|3c|3d` exit 0 with `PHASE 1D/2x/3x GATE: PASS`; `gate --phase 1` and `gate --phase 1e` exit 1 (D-081 STOP). CSV rows: 1D 160, 2A 400 (65 admin rows kept from the earlier elevated run + 335 new, first new run 2026-12-31T09:57:46Z), 2B 65, 2C 160, 2D 65, 3A 65, 3B 55, 3C 35, 3D 55. `bench-results/phase{1d,2a,2b,2c,2d,3a,3b,3c,3d}-{runs.csv,core.md,gate.txt}` regenerated; `phase1-gate.txt` refreshed.

| Gate | Final record on the D-108 binaries (median of 5 runs) |
|---|---|
| 1D | 160 rows: icon cache 0.006/3.99 MB, 20-handler menu 0.08 ms, real menu 15.11 ms (built 1), hung handler caught 1,900.09 ms (fallback 1, ping max 0.86 ms), 5,000 photos warm 6.81 ms |
| 2A | 400 rows: query 0.14 ms (≤ 20), typing 30.03 ms (≤ 50), RAM 3.92 MB (≤ 6), 100k build 95.4 ms, 1M no-admin 1,033.7 ms (≤ 60 s), 1M admin 2,487.9 ms (≤ 5 s, 65 earlier admin rows kept), live find 0.13 ms, autocomplete 33.4 ms, start-up 8.4/147.7 ms, health rebuild 117.5 ms with UI ping 1.00 ms |
| 2B | 65 rows: filter 0.02 ms (slowest-query median 7.94 ms), typing 52.74 ms (≤ 100), 10,000-hit list 16.39 MB (≤ 35), search-to-paint 11.47 ms |
| 2C | 160 rows: image 24.15 ms (warm 6.36), text 8.68 ms, video 74.28 ms, PDF 208.17 ms, 50 cycles 19.96 MB, helper idle OK (60,000 ms) |
| 2D | 65 rows: ZIP open 7.57 ms (Explorer cached handler 2.8 ms), RAM 14.67 MB, extract 1 GiB 356.52 ms (2,872.2 MB/s, 15.67× faster than Explorer), corrupt 3.47 ms, `checks_ok` 1 in 5/5 |
| 3A | 65 rows: index 18,038.9 ms median (runs 2–5 17,938–18,084 ms; run 1 329,428 ms cold outlier), phrase 13.53 ms, helper 0.824 MB, index ratio 0.072, update 607.8 ms, search/idle ok 1 in 5/5 |
| 3B | 55 rows: save 2.67 ms, catch-up 9.95 ms, restore 8.86 ms, ok metrics 1 in 5/5 |
| 3C | 35 rows: restore 5.59 ms, restore/recycle/cap/disable ok 1 in 5/5 |
| 3D | 55 rows: mirror/second/guard/resume/dry ok 1 in 5/5, zero-change second run 1.80 ms |

### Version 0.2.0 pass: File Explorer gaps, competitor comparison and converter plan (31 December 2026, D-109)

Built: the listed File Explorer gaps are closed as helper commands and window wiring. **Views:** List (name + size) and Tiles (200×72 cell, 48 px icon) join Details, Grid and Miller columns; F6 cycles Details → List → Tiles → Grid → Columns → Details; the view is saved in `settings.toml`. **Hidden items:** Ctrl+H, helper `HIDDEN`, `SET show_hidden`; hidden and system entries are skipped by the listing job unless the toggle is on. **New submenu:** folder, TXT, RTF, Markdown, bitmap and ZIP (`NEW <kind>`), with duplicate-name numbering; helper `BATCHRENAME` and the Rename panel show a live old → new preview, tokens `{name}`, `{ext}`, `{n}`, `{n:03}`, `{date}`, two-phase rename with rollback. **Compress to ZIP:** `COMPRESS [sel|all]`, Deflate level 1, `.coredir-part` temp file renamed at the end, folders recursive, symlinks skipped, unique archive name. **Drag and drop:** drag files out with a shell data object (`IDropSource`/`SHCreateDataObject`/`SHDoDragDrop`, `CF_HDROP`), drop files in with `WM_DROPFILES` (copy, conflict rename, same-folder skip); helper `DROP`, `DRAGDATA`. **Share / Open with:** WinRT Share sheet for files (`SHARE`) and shell `openas` (`OPENWITH`). **Pins and sidebar:** Pin/Unpin the current folder (`PIN`/`UNPIN`, `<local>/pins.txt`), cloud rows for OneDrive, Proton Drive, Google Drive and Dropbox folders, and network rows for connected or remembered WNet shares (RESOURCE_CONTEXT discovery removed: it hung start-up over 30 s on this PC). **Setup fix:** an update-mode `install` usage error no longer opens a modal message box (it hung the install test); the test passes in 0.40 s.

**Tests:** `cargo test --workspace` **311 pass, 0 failed, 1 ignored** (`perf_probe`). New `apps/coredir/tests/tools.rs::file_explorer_gap_features` covers hidden toggle, List/Tiles, New all six kinds + duplicate naming, batch rename command and panel preview, ZIP sel/all with archive checks, `DRAGDATA`, `DROP` copy/conflict/same-folder/missing target, PIN/UNPIN, SHARE/OPENWITH notices, and cloud + network rows; `tools.rs` unit tests (6), listing hidden test, settings round-trip and views tests. Not clicked in the interactive window: drag/drop, New submenu display, Share sheet, Open with, List/Tiles painting, batch rename panel, hidden toggle, pin/unpin and sidebar cloud/network rows.

**Final binaries (D-109):** `coredir.exe` 6,492,160 B, `coredir-contentd.exe` 6,725,632 B, `coredir-preview.exe` 490,496 B, `coredir-bench.exe` 2,655,744 B, `coredir-shell-host.exe` 482,304 B, `coredir-shell.exe` 380,928 B, `coredir-setup.exe` 598,528 B, `coredir-update.exe` 465,408 B; installer `dist/CoreDirSetup-x64.exe` **7,430,485 B** (7 files, raw 15,635,456 B, compressed 6,831,941 B; SHA-256 `801adf74e6d841dddb7f81dcc7c1c5500819a2359a406de3d6f82b00f3c05f67`). The app asks `zip` for the `deflate` feature only; the installer is below the 8 MB target (an earlier build with all default `zip` features reached 8,394,591 B).

Gates re-recorded on these binaries: `gate --phase 1d` and `gate --phase 2a|2b|2c|2d|3a|3b|3c|3d` exit 0 with `PHASE 1D/2x/3x GATE: PASS`; `gate --phase 1` and `gate --phase 1e` exit 1 (D-081 STOP). CSV rows: 1D 160, 2A 400 (65 earlier admin rows kept + 335 new, first new run 2026-12-31T23:23:40Z), 2B 65, 2C 160, 2D 65, 3A 65, 3B 55, 3C 35, 3D 55.

| Gate | Final record on the D-109 binaries (median of 5 runs) |
|---|---|
| 1D | 160 rows: icon cache 0.01/3.99 MB, 20-handler menu 0.08 ms, real menu 17.28 ms (built 1), hung handler caught 1,915.8 ms (fallback 1, ping max 0.95 ms), 5,000 photos warm 6.61 ms |
| 2A | 400 rows: query 0.14 ms (≤ 20), 100k build 83.0 ms, 1M no-admin 1,013.1 ms (≤ 60 s), 1M admin 2,487.9 ms (≤ 5 s, 65 earlier admin rows kept), live find 0.2 ms, autocomplete 46.9 ms, start-up 7.4/155.3 ms, health ping 1.2 ms |
| 2B | 65 rows: filter 0.02 ms (slowest query 8.67 ms), typing 50.56 ms (≤ 100), 10,000-hit list 16.29 MB (≤ 35) |
| 2C | 160 rows: image 23.11 ms (warm 6.1), text 8.53 ms, video 70.91 ms, PDF 209.43 ms, 50 cycles 19.97 MB, helper idle OK (60,000 ms) |
| 2D | 65 rows: ZIP open 7.38 ms (Explorer cached handler 2.75 ms), RAM 14.84 MB, extract 1 GiB 378.59 ms (2,704.8 MB/s, 14.76× faster than Explorer), corrupt 3.85 ms, `checks_ok` 1 in 5/5 |
| 3A | 65 rows: index 21,661.0 ms median, phrase 16.09 ms, helper 0.781 MB, index ratio 0.072, update 610.4 ms, search/idle ok 1 in 5/5 |
| 3B | 55 rows: save 2.49 ms, catch-up 9.01 ms, ok metrics 1 in 5/5 |
| 3C | 35 rows: restore/recycle/cap/disable ok 1 in 5/5 |
| 3D | 55 rows: mirror/second/guard/resume/dry ok 1 in 5/5, zero-change second run 1.768 ms |

**Competitors (see [`docs/competitors.md`](docs/competitors.md)):** Arke is not installed here; its public numbers (Arke 0.14, i9-13900 / 64 GB / 990 PRO) are compared with the caveat that they are not from this PC: copy 20,034 files 7.1 s vs Explorer 41.6 s; folder to Recycle Bin 0.1 s vs 1.5 s; permanent delete 1.1 s vs 9.1 s; move 20,000 files 7.0 s vs 19.9 s; recycle 20,000 files one by one 26.7 s vs 43.6 s; extract 10,293 ZIP files 20.8 s vs 27.7 s. CoreDir does **not** beat every competitor in every measurable aspect: Arke's folder-recycle fast path, tags, workspaces, staging, photo view, ARM64 and whole-disk index are not matched; its public 100,000-file open number has no 0.2.0 CoreDir counterpart. Same-PC 7-Zip 26.02 run on 200 files / 18,440,550 B (`bench-results/d109-7zip-comparison.json`): CoreDir ZIP 883,327 B in 63.9 ms wall / 45.09 ms `op_ms`; 7-Zip `-mx1` 560,662 B in 52.6 ms; `-mx5` 516,282 B in 65.1 ms; extract the same ZIP CoreDir 204.2 ms vs 7-Zip 102.1 ms — 7-Zip wins archive size, `-mx1` speed and small-ZIP extraction. CoreDir beats the Explorer ZIP handler on 1 GiB extraction (14.76×) while Explorer opens a cached 10,000-entry ZIP faster (2.75 ms vs 7.38 ms). Files is not installed; PowerToys/PowerRename is not CLI-automatable here.

**File converter (Filee-like):** added to the plan as **5F — Built-in file converter, similar to Filee** in [`coredir-build-plan.md`](coredir-build-plan.md) (offline helper `coredir-convert.exe`, pure-Rust image/text/data converters, optional detected FFmpeg and LibreOffice engines, 300+ format catalog in about 18 categories, Convert to / Convert… / drop target, batch queue with cancel, output validation, gate). **Planned only — no converter code exists in 0.2.0.**

### Phase 2D archives (Gate 2D PASS; 30 December 2026, D-095/D-096; re-recorded on the D-097 binary)

| Test | Measured | Target | Result |
|---|---:|---:|---|
| ZIP with 10,000 entries (100 folders, nested, Unicode names) opens in the list (`open_ms`, fresh process each run; folder inside 8.36 ms; `open_ok` 1 in 5/5) | **7.43 ms** median (7.25–8.09 ms) | ≤ 300 ms | **PASS** |
| Manager RAM with an archive open (`private_ws_mb`, private working set, 10,000-entry ZIP at its root) | **14.59 MB** median (14.586–14.633 MB) | ≤ 35 MB | **PASS** |
| Extract 1 GiB from a ZIP, warm (`extract_ms`; 4 × 256 MiB stored; 2679.8 MB/s median; bytes and first/last 4 KiB blocks checked; `extract_ok` 1 in 5/5) | **382.12 ms** median (377.52–387.09 ms) | ≤ 5 s | **PASS** |
| Corrupt archive shows an error (`corrupt_ms`, 64 KiB garbage ZIP; `corrupt_ok` 1 in 5/5, next archive opens) | **3.50 ms** median (3.39–4.48 ms) | ≤ 100 ms | **PASS** |
| Archive safety checks (`checks_ok` 1 in 5/5: zip-slip and absolute names rejected, `EXTRACT SEL` needs a selection, a second `EXTRACT` while running is rejected as busy, cancel leaves no temp files, open-in-archive temp cleaned on exit, password memory only) | **PASS** | pass | **PASS** |

Details: [`bench-results/phase2d-report.md`](bench-results/phase2d-report.md), [`bench-results/phase2d-gate.txt`](bench-results/phase2d-gate.txt), [`docs/archives.md`](docs/archives.md). The new `coredir-archive` crate reads ZIP, 7z and RAR through `rarchive` 0.1.2 (MIT, the archive engine of rustyfiles, with credit) and tar / tar.gz through `tar` + `flate2`; an archive is a folder (`D:\x\a.zip`, `D:\x\a.zip\folder`). File lists use the same row arena and sort; inside an archive rename/new/copy/paste/delete/properties/context menu show a notice and do nothing. Extraction writes `<name>.coredir-part` then renames, rejects zip-slip entries for the whole archive (`Unsafe path in archive: ...`; unsafe entries are hidden), cancels without temp files left, and reports progress counters (`STATUS.extract`; status bar `Extracting...`). Enter/double-click on an archive file opens it as a folder; a file inside extracts to `<local>\open-<pid>\<seq>` and goes to the shell; the folder is removed at window exit. Helper commands: `EXTRACT [all|sel] <dest>`, `EXTRACTCANCEL`, `ARCHIVEPASS <pw>` (kept in memory only, never saved or printed), `OPENENTRY <name>`. Archives over 20 GiB or 1,000,000 entries list read-only with a warning. Not built: an interactive extraction entry point (menu/key, destination picker, progress bar, cancel button; `EXTRACT`/`EXTRACTCANCEL`/`ARCHIVEPASS` are helper commands), an interactive password dialog, and no on-screen archive check yet (bench `--stdio` + unit tests). Compared with the File Explorer ZIP handler (`Shell.Application` COM, not UI automation): extract 1 GiB 5586.8 ms median → CoreDir **13.96× faster**; listing 2.8 ms median warm/cached (first use 885.15 ms) vs CoreDir 7.71 ms per fresh process → CoreDir 2.80× slower than the cached handler count; rustyfiles not measured (not installed; same `rarchive` engine).

### Phase 2C preview helper and preview pane (Gate 2C PASS; re-recorded 30 December 2026 on the D-097 binary)

| Test | Measured | Target | Result |
|---|---:|---:|---|
| Preview picture (1920×1200 JPEG): first paint, cold with helper start (`image_ms`; warm switch 6.04 ms) | **23.35 ms** median (22.88–27.89 ms; `image_ok` 1 in 5/5) | ≤ 100 ms | **PASS** |
| Helper RAM with a preview open (`helper_ws_mb`, private working set) | **4.402 MB** median (4.398–4.410 MB) | ≤ 120 MB | **PASS** |
| Image formats PNG, JPEG, WebP, GIF, BMP, AVIF (`formats` 6, `format_ok` 1 in 5/5; slowest 38.54 ms) | **6 formats** | 6 formats | **PASS** |
| Preview text, helper already running (`text_ms`; 6.10 ms in the helper; 180 KB UTF-8 file, 51 lines drawn) | **8.45 ms** median (8.24–12.45 ms; `text_ok` 1 in 5/5) | ≤ 50 ms | **PASS** |
| Preview video: first frame + 3 s seek (`video_first_ms`, cold; seek 24.95 ms; red first frame, blue seek frame) | **71.55 ms** median (69.33–72.67 ms; all five runs under 200 ms; `video_ok` 1 in 5/5) | ≤ 200 ms | **PASS** |
| Preview PDF first page (`pdf_ms`, cold; page step 12.12 ms worst; 3 pages, steps and clamps checked) | **211.09 ms** median (209.81–225.23 ms; `pdf_ok` 1 in 5/5) | ≤ 300 ms | **PASS** |
| Manager RAM after 50 preview open/close cycles, photo open (`private_ws_mb`; 201 MB file skipped by the manager, helper killed → `Preview failed`, app alive, new helper) | **19.81 MB** private working set (19.74–19.89 MB; `cycles_ok` 1 in 5/5) | ≤ 35 MB | **PASS** |
| Helper idle close (`idle_ms` 60000; `--idle-ms 1200` closes in 1213.9 ms; `STATUS` at 1.5 s resets a 2500 ms timer → exits 2509.6 ms after it; `idle_closed`/`idle_reset_ok` 1 in 5/5) | **60000 ms** default | 60 s idle | **PASS** |

Details: [`bench-results/phase2c-report.md`](bench-results/phase2c-report.md), [`bench-results/phase2c-gate.txt`](bench-results/phase2c-gate.txt), [`docs/preview-helper.md`](docs/preview-helper.md). `coredir-preview.exe` is a separate helper the manager starts on the first preview; it closes after 60 s without a command and draws into a shared surface the manager created (`Local\CoreDirPreview.<pid>.<tag>`, 64-byte header + BGRA). It decodes WIC images (JPEG, PNG, WebP, GIF first frame, BMP, AVIF, …), text and code up to 16 MB with encoding detection (UTF-8, UTF-16 LE/BE, ANSI), Media Foundation video (first frame only; a seek frame below it) and PDF pages (WinRT `Windows.Data.Pdf`, page stepping); files over 200 MB are skipped. The preview pane sits at the right edge of the window: Space toggles it for the focused row (`PREVIEW on|off|toggle`), Esc closes the preview first, PageUp/PageDown or a click in the pane step PDF pages; the helper commands are `PREVIEW` and `PREVIEWPAGE`, and `STATUS` includes a `"preview"` object. A helper crash shows `Preview failed` and the manager stays alive. The pane was checked on screen in the real interactive window on 29 December 2026 (Direct2D and GDI fallback, window captures; the session's foreground window was the Windows lock screen, so keys and clicks were posted to the window and the resize used Maximize/Restore): Space opens and closes it, Esc closes it, PageUp/PageDown and a click in the pane step a 3-page PDF (PageDown stops at the last page, click wraps), Maximize/Restore re-opens the same page on the new surface, killing `coredir-preview.exe` shows `Preview failed` with the manager alive and the next preview starts a new helper (D-092). F7 switches between light and dark in the open window with a 200 ms cubic-bezier cross-fade (D-094) and saves the explicit `theme` to `settings.toml`; on 30 December 2026 the pane was checked on screen in the dark theme and across theme switches with a preview open (text redrawn in the new theme with the same helper, PDF page 2 kept, photo picture kept; mid-fade frames captured; Direct2D and GDI; D-093, D-094). A border drag was not possible in the locked session.

### Phase 2B search UI and filters (Gate 2B PASS; re-recorded 30 December 2026 on the D-097 binary)

| Test | Measured | Target | Result |
|---|---:|---:|---|
| Filtered query on 5,000,000 names (12 queries: words with `ext:`, `kind:`, `size:`, `before:`/`after:`, `from:`; 50-hit limit; `filter_ok` 1) | **0.02 ms** median (slowest-query median 9.10 ms, every run 8.81–9.41 ms) | ≤ 40 ms | **PASS** |
| Search box typing: last key to painted results (5 typed queries, 30 ms debounce + query + fill + paint; `type_ms`) | **51.39 ms** median of per-run worst (runs 49.55–53.07 ms) | ≤ 100 ms ("no UI hitch while typing", D-086) | **PASS** |
| Search result list with 10,000 hits (`report ext:png`; `rows` 10,000, `search_ok` 1) | **16.28 MB** private working set (16.07–16.70 MB; SEARCH to painted list 10.8 ms) | ≤ 35 MB | **PASS** |

Details: [`bench-results/phase2b-report.md`](bench-results/phase2b-report.md), [`bench-results/phase2b-gate.txt`](bench-results/phase2b-gate.txt), [`docs/name-index-format.md`](docs/name-index-format.md) section 10. The app search box sits at the right end of the address row; Ctrl+F, F3 or the global Quick Find hotkey (`quick_find_hotkey`, default `Ctrl+Shift+F`, `""` = off) focus it; a 30 ms debounce timer sends the text to a worker thread that opens `COREDIR_INDEX_FILE` when set (bench helper), or opens `<local>/index/*.cdix` live (USN catch-up from the saved cursor, rebuild from the snapshot root when the snapshot or its delta asks for one or the catch-up fails, then a watcher), or builds a snapshot for the drive of the focused folder and keeps it live with the watcher and USN catch-up. Results use the same virtual list and row arena as a folder (up to 10,000 hits); Enter opens a file (folder hit: opens the folder), Shift+Enter opens with the shell, Ctrl+Enter opens the containing folder with the hit selected, Ctrl+Shift+C copies the path, Ctrl+Shift+E reveals in File Explorer; these hit keys also work on the result list after a click moved focus out of the box. Query filters: `ext:pdf` (or `ext:pdf,docx`), `kind:image|video|document|archive`, `size:>10mb` (`> >= < <= =`; b/kb/mb/gb/tb), `before:YYYY-MM-DD` (exclusive), `after:YYYY-MM-DD` (inclusive) and `from:name` (parent folder path); unknown `key:value` stays a word and bad filter values show `Search error: ...`. History (`search-history.txt`, max 20) and pins (`search-pins.txt`, max 20) are local files; a query is recorded only when accepted (opening a hit, a suggestion pick, or the helper `SEARCH`/`TYPE`), not on every typed key; Ctrl+P pins and the `Clear search history` suggestion row clears the history. The search box was checked on screen in the real interactive window on 28 December 2026 (focus outline, `Search` placeholder, pin/history/`Clear search history` overlay, 10,000-hit results, bad-filter `Search error: ...` line, Ctrl+Shift+F and a mouse click on a history suggestion; details in `bench-results/phase2b-report.md`); the same check found the startup-theme race (a profile with `theme = "light"` drew dark on a dark Windows system), fixed in D-087 (`apply_backend` applies the current tokens to the newly installed Direct2D renderer; since D-089 the worker creates no theme resources, so the renderer cannot start with another theme) and checked on screen: a second launch with `theme = "light"` drew the light theme, the overlay rows and a 10,000-hit result list; the helper reports the installed Direct2D renderer's theme as `renderer_theme` in `STATUS` and the `ready` line, and an automated test (`apps/coredir/tests/startup_theme.rs`) starts the real helper with temporary `theme = "light"` and `theme = "dark"` profiles and requires `renderer_theme` to match the saved theme (D-088/D-089; it fails with `renderer_theme` `none` when the install call is removed); the result-list hit keys were not driven by real input; the helper run and the screen check use the cached synthetic 5,000,000-name index via `COREDIR_INDEX_FILE`, not a live drive scan; the interactive open-or-build index path is built and covered by the D-097 start-up scenario on a local snapshot, but a first full drive scan from the app is not measured; multi-volume merge (round-robin across volumes) and address-bar autocomplete were added in D-097 and measured under Phase 2A (`index-autocomplete`, `index-startup`, `index-health`); File Explorer and rustyfiles are shown as `not measured` for these scenarios.

### Phase 2A name index and leftovers (Gate 2A PASS; re-recorded 30 December 2026 on the D-097 binary)

| Test | Measured | Target | Result |
|---|---:|---:|---|
| Search 5,000,000 synthetic names (25 queries: 8 exact, 8 prefix, 9 substring; 50-hit limit) | **0.14 ms** median (max 0.49 ms; `query_ok` 1) | ≤ 20 ms | PASS |
| Typed name shows results (8 keys, 30 ms debounce) | **30.08 ms** worst | ≤ 50 ms | PASS |
| Index RAM pages (mapped resident pages + block directory; 394 MB index) | **3.92 MB** | ≤ 6 MB | PASS |
| Build index from 100,000 real files, no admin (flat folder) | **79 ms** (scan 26 ms + write 51 ms; 100,000 entries; index 9.05 MB) | — (evidence for the 1M build) | — |
| Build index from 1,000,000 real files, no admin (1,000 folders × 1,000 files) | **0.97 s** (scan 0.37 s + write 0.60 s; 1,000,000 entries; index 90.13 MB; `elevated` 0) | ≤ 60 s | **PASS** |
| Build index from 1,000,000 real files, admin MFT fast build | **2.49 s** median (runs 2.42–4.59 s; one run 4.59 s, 0.41 s worst-run headroom under the target, cause of the slow MFT read not found; MFT read + add 1.81 s + write 0.66 s; 1,000,000 entries; index 90.13 MB; `elevated` 1) | ≤ 5 s | **PASS** |
| New file found after save (`ReadDirectoryChangesW` watch; `index-live`) | **0.10 ms** worst of 5 saved files per run (0.07–0.23 ms; median of the 5 0.06 ms; 200-file `data/live` base 1.0 ms; `live_ok` 1; `elevated` 0; 5/5 runs) | ≤ 1 s | **PASS** |
| USN journal catch-up with the watch off (`index-live`) | **1.23 ms** (0.62–2.13 ms; 10 USN records, 2 parent folders refreshed, 0 unresolved in 4 runs and 1 unrelated unresolved parent in one run; 3 files created and 1 deleted in the window found/hidden; fresh `LiveIndex::open` of base + delta passes; `caught_up` 1, `reload_ok` 1 in 5/5 runs) | `caught_up` 1, `reload_ok` 1 | **PASS** |
| Address-bar autocomplete, 5,000,000 names (`index-autocomplete`; 6 typed prefixes, 30 ms debounce + folder completion + paint; `ac_ms`) | **35.72 ms** median of per-run worst (34.32–40.01 ms; completion 0.69 ms; 8 suggestions; `ac_ok` 1, `elevated` 0) | ≤ 50 ms | **PASS** |
| App start-up index catch-up + watch (`index-startup`; 200-file live snapshot, 3 files added and 1 deleted while closed, plus a file saved after launch; `startup_ms`, `found_ms`) | **7.28 ms** start-up (7.05–7.81 ms); new files found **155.37 ms** after launch (154.95–156.87 ms; UI ping 4.99 ms; 201 entries; `caught_up` 1, `startup_ok` 1 incl. the after-launch file found by the watch) | ≤ 1000 ms start-up, ≤ 1000 ms found | **PASS** |
| Index health and rebuild (`index-health`; 100,000-file snapshot + corrupt version-9 file; `INDEXSTATUS`, `INDEXREBUILD D` with `STATUS` pings, then `INDEXREBUILD E` on the bad file) | health 7.08 ms; bad file `ok=false` reported and repaired by `INDEXREBUILD E`; rebuild **105.58 ms** median (103.24–112.35 ms); UI ping **1.11 ms** median (0.95–1.45 ms; 159 pings); disk 18.10 MB; version 1; `health_ok`/`bad_reported`/`rebuilt_ok` 1 | ≤ 200 ms UI ping | **PASS** |

Details: [`bench-results/phase2a-report.md`](bench-results/phase2a-report.md), [`bench-results/phase2a-gate.txt`](bench-results/phase2a-gate.txt), [`docs/name-index-format.md`](docs/name-index-format.md). The `coredir-index` crate holds `.cdix` format v1 (memory-mapped name dictionary, trigram posting index, 16-byte block directory), the full-scan builder, the admin MFT fast build, exact/prefix/substring queries, search-as-you-type, and live updates (`LiveIndex` delta overlay + append-only `.delta` file, `DirWatcher` with overlapped `ReadDirectoryChangesW`, unprivileged USN journal catch-up with `OpenFileById` parent resolution and folder re-reads, D-085). The no-admin full scan reads each folder with one `FindFirstFileExW` pass; the admin fast build reads the NTFS MFT directly (D-084). The no-admin 1M and live scenarios run in a normal shell and the admin one in an elevated shell; each skips with a message in the other shell, and the `elevated` row shows which shell measured it. Both 1M builds check 4 sample files in 4 folders against the files on disk (path, size, mtime, attributes); `index-live` checks every hit the same way. File Explorer and rustyfiles are shown as `not measured` for these scenarios in every output. The first run with a block bloom filter failed the RAM gate (161.53 MB); the trigram index and block directory replaced it (D-083). The app start-up watch/catch-up, address-bar autocomplete and multi-volume merge were added in D-097: the search worker opens every local snapshot at launch, runs the USN catch-up and `DirWatcher` on its thread, completes snapshot folders for the address bar after a 30 ms debounce, and merges hits and completions round-robin across volumes (every volume stays visible; within a volume name-prefix before substring); 2B added the search worker that opens existing snapshots live or builds and watches the focused drive on its first query (D-086); a folder rename inside the indexed root, a folder moved in with files, a folder that replaces a file, a watcher buffer overflow, a watch error and a truncated watch buffer request a rebuild (a folder delete hides the old subtree); a truncated USN journal buffer does not advance the cursor; a file that replaces a folder keeps the old subtree hidden; the delta requests a rebuild at 50,000 records or 4 MB. The gate requires `live_ok`, `caught_up` and `reload_ok` to be 1 and `elevated` 0 in every run (not the median) for `index-live`, and `build_ok` 1 plus the matching `elevated` value in every run for both 1M builds; `index-live` skips in an elevated shell with no rows. Phase 1E trial history is in [`bench-results/phase1e-trials.md`](bench-results/phase1e-trials.md).

### Phase 1D / 1E / 1F shell look and feel, file actions, warm helper (`coredir.exe`)

| Test | Measured | Target | Result |
|---|---:|---:|---|
| Icon cache after an 800-icon flood | **3.99 MB** (353 evictions) | ≤ 4 MB | PASS |
| Menu with 20 handlers (synthetic in-process menu, same menu API) | **0.08 ms** | ≤ 60 ms | PASS |
| Real shell `IContextMenu`, warm build | **14.52 ms** (first cold build ~165 ms: handler DLL load) | ≤ 60 ms | PASS |
| Hung menu handler caught, window responsive | **1904 ms**, fallback menu, STATUS ping 0.86 ms | ≤ 2000 ms | PASS |
| 5,000-photo folder open, warm (icons load after the list) | **6.34 ms** | ≤ 120 ms | PASS |
| Copy 10,000 small files | **1905 ms** | ≤ 800 ms | **FAIL** |
| Copy one 4.3 GiB file | **1051 ms** (4 of 5 runs 1032–1090 ms, one run 1505 ms above the target; byte spot check 1, copied attributes/timestamps 1, gates) | ≤ 1300 ms | **PASS** |
| Delete 20,000 files to Recycle Bin | **10785 ms** | ≤ 500 ms | **FAIL** |
| Undo restores 20,000 files | **6748 ms** | ≤ 2000 ms | **FAIL** |
| 20 forced kills: no bad file, no broken undo entry, sources restored | **PASS** (0 / 0 / 0, 5/5 runs) | pass | PASS |
| Warm helper idle private memory | **0.95 MB**, exits by itself, no process left | ≤ 6 MB | PASS |

Details: [`bench-results/phase1d-report.md`](bench-results/phase1d-report.md), [`phase1e-report.md`](bench-results/phase1e-report.md), [`phase1f-report.md`](bench-results/phase1f-report.md), [`phase1-gate.md`](bench-results/phase1-gate.md). Every file operation was correct in 5/5 runs (`ok = 1`, `failed = 0`, all files and bytes on disk; the copy-large byte spot check `content_ok` was 1 in 5/5 runs and is a gate condition, D-075; the D-079 bench check confirms copied attributes and timestamps on both copy scenarios: `attrs_ok` 1, `times_ok` 1 in 5/5 runs, gate conditions). The fifth 1E engine round (D-076: folder tree copies now call `CopyFileExW` once per small file on 5 workers, `TREE_WORKERS`, instead of open + read + write + close on 2 workers; probes: `CopyFileEx` 5 workers 1450–1500 ms vs loop 2365 ms) cut copy-10k by 39 % in round 5 (2.88 → 1.76 s; raw floor: 10,000 creates alone 738 ms, read 10,000 files 294–510 ms); the D-077 re-run measured 1.98 s (4 of 5 runs 1954–2018 ms; 2.5× over the 800 ms target); the D-079 re-run measured 1.90 s (5 runs 1889–1919 ms; 2.4× over). Round-5 probes for delete-20k and undo-20k found no repeatable win (raw `$R` move ~170–190 µs + `$I` write ~190–215 µs per file; `$I` delete ~70 µs; relative NT calls, handle rename, more `$I` workers, tag order, concurrent undo and larger chunks all equal or slower); their recycle/undo logic did not change (D-077 adds two zero fields to each journal line); the D-077 re-run measured delete 10236 ms and undo 6249 ms and the D-079 re-run 10785 ms and 6748 ms (round 5: 9501 / 5593 ms; round 4: 10039 / 6225 ms; consistent with session variance, no control run). Round 4 (D-074: the 16 MiB two-buffer large-file pipeline writes its destination unbuffered in 4 KiB-aligned pieces, with a buffered tail write and the `CopyFileEx` fallback) cut copy-large by 21 % (1.33 → 1.05 s) and met its target (round 5 median 1037.6 ms, one slow run 3355.5 ms; D-077 re-run median 1042.9 ms; D-079 re-run median 1050.6 ms, 4 of 5 runs under 1300 ms, one run 1504.7 ms above the target, likely the fallback, not recorded in the CSV); probes rejected memory-mapped destination/source, multi-thread ranged writes, `CopyFileEx` unbuffered and preallocation. After the first round-4 set (kept as `phase1e-runs-round4a.csv`: copy-large median 1052 ms, one slow run 4993 ms), the audit fixes (D-075) made `content_ok` a gate condition, added a guard for a short unaligned non-final read, added two chunk-boundary tests, and the final 5-run set was recorded. D-079 added the bench check of copied attributes and timestamps (`attrs_ok`, `times_ok` for both copy scenarios, gate conditions) and recorded the current 5-run set (`bench-results/phase1e-runs.csv`, 240 rows; the D-077 set is kept as `phase1e-runs-d077.csv`). Round 3 (D-071: folder copy into one `.coredir-part` folder + one folder rename; two-buffer pipeline for large files) cut copy-10k by 42 % (4.81 → 2.78 s) and copy-large by 61 % (3.44 → 1.33 s). Round 2 (D-066) added handle rename for small copies and chunked `$R`/`$I` work for delete and undo. The round-4 final set is kept as `phase1e-runs-before-round5.csv` (copy-10k 2884 ms, copy-large 1050 ms, delete 10039 ms, undo 6225 ms). `SHFileOperationW` batch delete was much slower (36.2 s, incomplete). A 5-run re-measure with owner-approved temporary Defender exclusions for the bench folders (D-068, round-2 binary, exclusions removed after) left all four targets failing; round 5 beats its copy-10k result (1.76 s vs 2.57 s) with Defender on.

**Compared with File Explorer and rustyfiles (same PC, same data sets; medians from saved baseline CSVs, D-069):**

| Test | CoreDir | File Explorer | rustyfiles 1.3.4 | Target | CoreDir vs rustyfiles |
|---|---:|---:|---:|---:|---:|
| Copy 10,000 small files | **1905 ms** | 30925 ms (5 runs) | 5064 ms (5 runs) | ≤ 800 ms | 2.66× faster |
| Copy one 4.3 GiB file | **1051 ms** | 4603 ms (2 valid runs; partial) | 7428 ms (5 runs) | ≤ 1300 ms | 7.07× faster |
| Delete 20,000 files to Recycle Bin | **10785 ms** | 84652 ms (1 run; partial) | 54155 ms (5 runs) | ≤ 500 ms | 5.02× faster |
| Undo restores 20,000 files | **6748 ms** | not completed (automation failed) | 9967 ms (5 runs) | ≤ 2000 ms | 1.48× faster |

CoreDir is the fastest of the three in every row where the other app completed: rustyfiles is 1.48× to 7.07× slower, File Explorer 4.38× to 16.24× slower (the File Explorer 1E baseline is partial). The copy-large target is met (1051 ms; 4 of 5 runs under 1300 ms, one run 1505 ms above the target, byte spot check and copied attributes/timestamps gated); copy-10k is 2.4× over the 800 ms target and delete-20k / undo-20k are 21.6× / 3.4× over, at the measured raw-disk floor with Defender on; the owner accepted Gate 1E as STOP with the targets unchanged (D-081; [`bench-results/phase1-gate.md`](bench-results/phase1-gate.md)). Evidence: `bench-results/phase1e-baseline-rustyfiles.csv`, `bench-results/phase1e-baseline-explorer.csv`. `run`, `report` and `gate` always print this comparison.

### Phase 1C navigation (earlier gate, saved CSV re-gated: PASS)

| Test | Measured | Target | Result |
|---|---:|---:|---|
| Empty window private memory (sidebar on, one blank tab) | **12.52 MB** | ≤ 22 MB | PASS |
| One extra tab on a 100,000-row folder | **0.25 MB** | ≤ 2 MB | PASS |
| 9 extra tabs open on 100,000 rows (sum of 9 `TAB new` round trips) | **20.71 ms** | ≤ 200 ms | PASS |
| Memory growth after 50 open/close tab cycles (each loads 100,000 rows) | **0.43 MB** | ≤ 2 MB | PASS |

Details: [`bench-results/phase1c-report.md`](bench-results/phase1c-report.md). A tab keeps folder, sort, scroll position, title and history; the rows stay in the pane's one list, so an extra tab on the same folder adds 0.25 MB. 50 cycles = 150 helper commands in 1.11 s. The 1C UI was viewed in full-window (DPI-aware `PrintWindow`) captures of the interactive window on the GDI path and the Direct2D path, single and dual pane; 71/71 scripted e2e helper checks pass on the final binary.

### Phase 1B file list (previous gate, 1B binary)

| Test | Measured | Target | Result |
|---|---:|---:|---|
| Open 100,000 files, warm | **24.86 ms** | ≤ 70 ms | PASS |
| Open 100,000 files, cold start (to the frame with the rows) | **30.45 ms** | ≤ 160 ms | PASS |
| Private memory with 100,000 rows listed | **18.04 MB** | ≤ 35 MB | PASS |
| Painted rows per frame (scroll to row 50,000 and to the last page) | **39 rows** | 30..50 rows | PASS |
| Highest painted rows in a session | **39 rows** | ≤ 50 rows | PASS |

Details: [`bench-results/phase1b-report.md`](bench-results/phase1b-report.md). Warm open = folder read 19.96 ms on the IOCP worker + natural sort 2.23 ms + Direct2D frame 1.76 ms. The cold first list frame is painted by GDI (2.77 ms) while Direct2D initializes on a worker; Direct2D takes over at ~150 ms. The painted-rows counter is in the helper JSON lines (`painted_rows`; session high `max_painted_rows` in the `open` reply and `STATUS`) and in the `COREDIR_UI_TRACE=1` frame log. Re-run on the final 1C binary the 1B gate still passes: warm 18.63 ms, cold 22.71 ms, RAM 18.45 MB, 37 painted rows (the tab strip and address bar take ~48 DIP above the list).

### Phase 1A app shell (previous gate)

| Test | Measured | Target | Result |
|---|---:|---:|---|
| Empty window private memory | **12.25 MB** | ≤ 22 MB | PASS |
| Cold empty open (to first frame) | **6.66 ms** | ≤ 120 ms | PASS |
| Idle CPU, empty window (2 s) | **0.00%** | 0% | PASS |

Details: [`bench-results/phase1a-report.md`](bench-results/phase1a-report.md). Direct2D is ready in the background at ~134 ms in the final gate run (d2d_init_ms, 131–147 ms; 250–270 ms when the PC is busy); the first frame is painted with GDI at ~7 ms.

### Phase 0 prototype (list of 100,000 files)

| Test | File Explorer (measured here) | CoreDir Phase 0 prototype | Phase 0 gate | Result |
|---|---:|---:|---:|---|
| Open 100,000 files, warm | 534 ms | **32.71 ms** | ≤ 70 ms | PASS |
| Private memory with 100,000 files listed | 192 MB (whole explorer.exe) | **17.70 MB** | ≤ 35 MB (full pass) | FULL PASS |
| Open 100,000 files, cold start | 534 ms | 185.57 ms | Phase 1B: 30.45 ms | — |
| Open an empty folder, warm | 370 ms | 3.38 ms | — | — |
| Empty list window, private memory | 164 MB (whole explorer.exe) | 11.87 MB | — | — |
| Idle CPU with 100,000 rows loaded | — | 0.00% | 0% | PASS |

Details: [`bench-results/phase0-report.md`](bench-results/phase0-report.md).

Notes:

- "Private memory" is the private working set (Task Manager "Memory" column), sampled from outside the process.
- Explorer's numbers are for its single long-lived shell process, so its memory includes the taskbar, desktop and all windows, and its memory drifts up across runs.
- Comparison baselines: File Explorer open-folder numbers come from `bench-results/phase0-baseline.csv`; rustyfiles 1.3.4 1E numbers come from `bench-results/phase1e-baseline-rustyfiles.csv` (portable copy, UI automation, 5 runs each); File Explorer 1E numbers are partial (`bench-results/phase1e-baseline-explorer.csv`); the Explorer ZIP-handler numbers for Phase 2D come from `bench-results/phase2d-baseline-explorer.csv` (`Shell.Application` COM, not UI automation; listing runs 2–5 use the loaded, cached shell folder handler, first use 885.15 ms; extract 1 GiB 5586.8 ms median). `run`, `report` and `gate` always show both apps and show `not measured` where a baseline row is missing. `Files` is not installed and not measured.

## Layout

```
Cargo.toml                 workspace
crates/
  coredir-core/            flat row arena, natural sort, path building, settings, crash log, time (no UI, no Win32 calls)
  coredir-fs/              directory listing on an IOCP worker pool (no UI)
  coredir-archive/         archive reading: ZIP/7z/RAR via rarchive 0.1.2 (MIT, rustyfiles author, credited), tar/tar.gz via tar + flate2; virtual archive paths, listing, extraction (temp name then rename, cancel, progress, zip-slip check), 20 GiB / 1M-entry warnings (no UI)
  coredir-index/           .cdix name index: full-scan builder, admin MFT fast build, mapped dictionary, trigram posting index, block directory, queries, live updates (delta, watcher, USN catch-up) (no UI)
  coredir-content/         content extractors (TXT, Markdown, code, HTML, DOCX/XLSX/PPTX, PDF text), tantivy content index with fast fields only, phrase order check, from: substring, query syntax (no UI)
  coredir-versions/        file history: redb 5 store, content-addressed blobs, quiet period, first change of the day, 20 versions / 90 days, restore, ReFS block clone attempt (no UI)
  coredir-vault/           delete vault: entries/blobs/config, opt-in, 30 days, cap purge oldest-first, disabled purge keeps entries, $I/$R recycle capture, hash-checked restore (no UI)
  coredir-jobs/            sync/backup jobs: Mirror/Twoway/Backup, jobs.json, state and action log, .coredir-part copy, verify, 20% delete guard, dry run, resume (no UI)
  coredir-update/          updater engine: manifest, version compare, daily check state, skip version, SHA-256 download (no UI)
  coredir-ui/              shared draw scene, list state and selection, tabs/history/recent/address edit, sidebar, layout, GDI fallback, Direct2D/DirectWrite renderer, window helpers
apps/
  coredir-preview/         coredir-preview.exe: preview helper (shared surface, stdin/stdout protocol, WIC images, text/code, Media Foundation video, WinRT PDF)
  coredir-contentd/        coredir-contentd.exe: content index helper (named pipe or --stdio, tantivy index, folder watcher, 10 min idle close)
  coredir-setup/           coredir-setup.exe: per-user installer/uninstaller, packer (coredir-setup pack), --wait-pid/--launch for in-app updates
  coredir-shell-host/      coredir-shell-host.exe + coredir-shell.exe: first-stage shell mode (Phase 4A, partial)
  coredir/                 coredir.exe: main GUI app (file list window, tabs, dual pane, sidebar, address bar, history, refresh, input, helper/bench modes, settings worker, crash notice, single instance)
tools/
  bench/                   coredir-bench: data generator, scenarios, CSV, report, gate, baselines, comparison (compare.rs)
bench-results/             CSV runs, generated reports (phase0..phase3d core and report files), gate output, baselines
docs/                      status.md, decisions.md, ideas.md, preview-helper.md, archives.md, name-index-format.md
website/                   static download site (Vercel-ready): index.html, styles.css, main.js, latest.json, assets/, README.md
data/                      generated test data (gitignored; rebuild with coredir-bench gen)
```

The Phase 3 crates, `coredir-contentd`, `coredir-setup`, `coredir-update`, `coredir-shell-host`/`coredir-shell` and `coredir-bench` are in the workspace (above). Planned for Phases 4–5 (full shell mode such as desktop icons and Alt+Tab, plugin API, ...) are listed in `coredir-build-plan.md` and are not built yet.

## Build and test

Rust stable is required. On this PC Rust is installed for the user as `stable-x86_64-pc-windows-gnu` (see `docs/decisions.md` D-002):

```bash
export PATH="$HOME/.cargo/bin:$PATH"
cargo test --workspace
cargo build --release
```

Binaries land in `target/release/`: `coredir.exe`, `coredir-preview.exe`, `coredir-contentd.exe`, `coredir-bench.exe`, `coredir-setup.exe`, `coredir-update.exe`, `coredir-shell.exe` and `coredir-shell-host.exe`. The installer is built with `coredir-setup.exe pack` (command in [`docs/installer.md`](docs/installer.md)).

`windres` (GNU binutils; on this PC it is on the Git Bash PATH, from Strawberry Perl) must be on `PATH` to compile `apps/coredir/resources/coredir.rc` into `coredir.exe`, so the Explorer file icon, the taskbar and the title bar show the app logo. Without `windres` the build prints a cargo warning and `coredir.exe` has no embedded icon.

## Try the app (Phase 1D/1E/1F)

```bash
./target/release/coredir.exe                # empty window: sidebar, one blank tab
./target/release/coredir.exe data/100k      # list a folder
./target/release/coredir.exe --helper       # warm helper: no window, exits after 30 min idle
```

- **Views** (F6 cycles, saved as `view`): details, grid (112 DIP cells, 48 px icons), Miller columns (click a folder to open the next column). Icons come from the system image list on a worker thread and fill in after the list; the cache is a 4 MB LRU.
- **Context menu**: right-click selects the row and opens the real shell `IContextMenu` built on a worker thread; a handler that does not answer within 1.9 s is replaced by the built-in basic menu (Open, Open in new window, Copy, Cut, Rename, Delete, Properties, New folder, Refresh, Versions..., Open in Terminal, Copy path, Duplicate, New text file, Check for updates...) without freezing the window. The real menu also gets a separator plus “Versions...” for every item and “Extract all...” for archive files (D-107).
- **Rename and new items**: F2 renames the focused row in place (caret at the end of the stem, extension untouched; invalid names show a friendly banner); Enter commits, Esc cancels. Ctrl+Shift+N creates a folder, `NEWFILE` / Explorer-style new text file via the helper creates `New Text Document.txt`; Ctrl+N opens a new window on the current folder.
- **Columns**: click a header to sort; drag a header boundary to resize; drag a header to reorder; double-click a boundary to fit the column; widths and order are saved as `details_columns`.
- **File actions**: Ctrl+C/X/V, Delete (Recycle Bin), Ctrl+Z / Ctrl+Y undo/redo; moves are renames on the same volume and copy + delete across volumes; copies stream through `.coredir-part` and rename at the end; the undo journal lives in `%LOCALAPPDATA%\CoreDir\journal` and survives a crash.
- **Theme** follows Windows by default (`theme = "system" | "light" | "dark"`, `WM_SETTINGCHANGE`); F7 switches between light and dark in the open window with a 200 ms cross-fade eased by a cubic-bezier curve (`ease_out_settle`, D-094) and saves the explicit `theme` to `settings.toml`; the DWM title bar is dark in the dark theme (D-094); an open preview is redrawn in the new theme (D-093, D-094); the Direct2D worker creates no theme resources and `apply_backend` installs the app's current tokens on the newly received renderer before it becomes active (D-087, D-089), so a saved `theme = "light"` starts light on a dark Windows system (checked on screen 28 December 2026, D-087); `STATUS` and the `ready` line report the installed Direct2D renderer's theme as `renderer_theme`, and an automated test checks a temporary `theme = "light"` profile on this dark Windows system (D-088; the test fails with `renderer_theme` `none` when the install call is removed); **shell entry** `Open folder with CoreDir` under `HKCU\Software\Classes\Directory\shell\CoreDir`; optional global **hotkey** (`hotkey = "Ctrl+Alt+K"`, default off).
- **Logo and look**: `coredir.exe` embeds `coredir.ico` (16–256 px; blue rounded tile, white folder, two list lines) from `apps/coredir/resources/` through `build.rs` and `windres`; the title bar shows it through `WM_SETICON`, and the window class registers it for the taskbar and Alt+Tab; the logo tile was seen in the title bar on screen (D-094). Tabs, selected rows, hover pills and the search, address and rename boxes have rounded corners; hover fills (`Role::Hover` token) show on file rows, grid cards, sidebar rows, breadcrumbs, column headers, the inactive tab pill, the tab `+` and close `×` and the search box edge, only in the interactive window and not during a drag (D-094). The 9 libraries in the referenced X post (affectUI, NumberFlow, Magic UI, Liquid Glass React, dnd-kit, Bézier Easing, Motion, React Bits, Animate UI) are React/JavaScript browser code, so this native Rust/Win32 app does not use them; what fits was built natively: the cubic-bezier easing for the theme cross-fade and the hover and rounded micro-interactions (D-094).
- **Warm helper**: a clean exit spawns `coredir.exe --helper` (when `helper = true`, the default); it waits on `Local\CoreDir.HelperStop`, exits when a window opens or after 30 minutes idle.
- **Preview** (Space toggles the right pane for the focused row, Esc closes the preview first, PageUp/PageDown or a click in the pane steps PDF pages): `coredir-preview.exe` helper started on demand, 60 s idle close, shared surface; images (JPEG, PNG, WebP, GIF first frame, BMP, AVIF), text/code up to 16 MB (UTF-8/UTF-16/ANSI), video first frame + seek frame, PDF pages; files over 200 MB skipped; a helper crash shows `Preview failed`; helper commands `PREVIEW [on|off|toggle|<path>]` and `PREVIEWPAGE next|prev|<n>` (D-090; `docs/preview-helper.md`; dark-theme pane and F7 theme switch (now a 200 ms cross-fade) checked on screen 30 December 2026, D-093/D-094).
- **Archives** (Phase 2D): ZIP, 7z, RAR, tar and tar.gz open as folders on Enter or double-click (`D:\x\a.zip`, `D:\x\a.zip\folder`); inside an archive rename/new/copy/paste/delete/properties/context menu show a notice and do nothing; a file inside an archive opens with its default app after extraction to a private temp folder that is removed at window exit; archives over 20 GiB or 1,000,000 entries list read-only with a warning. Helper commands: `EXTRACT [all|sel] <dest>`, `EXTRACTALL` / `EXTRACTSEL` (destination next to the archive, D-107), `EXTRACTCANCEL`, `ARCHIVEPASS <pw>` (memory only, never saved), `OPENENTRY <name>`. Extraction in the window (D-107): right-click inside an archive folder gives Extract all, Extract selected and Cancel extraction; right-click on an archive file gives “Extract all...” in the shell context menu. Files go to the folder next to the archive (`demo.zip` → `demo`; `demo (2)` when `demo` already exists, so nothing is overwritten); the notice shows `Extracted N file(s) to <dest>.` Not built yet: an interactive password dialog, a destination folder picker, a progress bar with percentage and a cancel button in the window.
- **Phase 3 features (engines + helper commands, D-098–D-101)**: content search — type `content:<query>` in the search box (results in the same list) or use `CONTENTINDEX <folder>`, `CONTENTSEARCH <query>`, `CONTENTSTATUS`, `CONTENTCLEAR` in `coredir.exe --stdio` (the content helper `coredir-contentd.exe` starts on the first command, keeps `<local>\content-index`, closes after 10 minutes idle); versions — `VERSIONWATCH`, `VERSIONSAVE`, `VERSIONS`, `VERSIONRESTORE`, `VERSIONCOMPARE`, `VERSIONPRUNE`, `VERSIONOPT`, `VERSIONSTATUS` in `<local>\versions`; vault (opt-in, off by default) — `VAULT on|off`, `VAULTCAP`, `VAULTDAYS`, `VAULTADD`, `VAULTCAPTURE`, `VAULTCAPTUREBIN`, `VAULTLIST`, `VAULTSTATUS`, `VAULTRESTORE`, `VAULTRESTORETO`, `VAULTDELETE`, `VAULTKEEP`, `VAULTPURGE` in `<local>\vault`; jobs — `JOBS`, `JOBSAVE kind|source|target|name`, `JOBDEL`, `JOBRUN id|flags(dry,allow,verify)`, `JOBREPORT` in `<local>\jobs.json` and `<local>\jobs\`. Window entry points: see “Phase 3 interactive UI and final re-record” and “Daily-use pass” above (panels, sidebar, context menus, timers). The name-index skip folders can be set with `SET index_skip_defaults on|off`, `SET index_skips <names>`, `SET index_skip_off <names>`.
- **Not built yet**: OLE drag & drop, progress window, conflict dialog, settings window (edit `%APPDATA%\CoreDir\settings.toml`).

- Details view with `Name`, `Type`, `Size`, `Modified`; click a header to sort (same column toggles the direction, `▲`/`▼` marks it). Sorting is name, size, date or type; folders first by default.
- Selection: click, Ctrl+click, Shift+click, marquee drag, Ctrl+A. Keyboard: arrows, PageUp/PageDown, Home/End (Shift extends), type-to-select, Enter to open. Double-click opens. Status bar shows item count, selected count and total size.
- **Tabs**: the tab strip shows one tab per folder with an accent line on the active tab, `×` to close and `+` to open. Ctrl+T new tab (same folder and sort, top 0), Ctrl+W close, Ctrl+D duplicate (folder, sort, scroll, title and history), Ctrl+F2 or double-click a tab to rename, drag a tab to reorder, Ctrl+Tab / Ctrl+PgDn / Ctrl+PgUp next/prev tab, Ctrl+Shift+PgUp/PgDn move the tab, Ctrl+1..9 select a tab. Each tab keeps its folder, sort, scroll position, title and history; the rows stay in the pane's one list. Closing the last tab leaves a blank tab (in dual pane it removes that pane).
- **Dual pane**: F8 toggles two panes, each with its own tab strip, address bar, list and scrollbar; focus stays on the left pane, Tab or `PANE left|right` moves focus. The sidebar is shown once, on the left.
- **Sidebar** (F4 toggles): `Quick Access` with Desktop, Downloads, Documents, Pictures; `This PC` with the drives and their free space (click `This PC` to collapse or expand); Network and Recycle Bin open the shell folder.
- **Address bar**: breadcrumb path (click a crumb to go there); Ctrl+L or a click on the right end opens the path editor. Enter navigates, Esc cancels, Up/Down/Tab pick a suggestion from the session's recent folders (path prefix, leaf-name prefix, contains). Autocomplete from the name index is built (D-097: `ADDRTYPE <text>` completes snapshot folders after a 30 ms debounce; history and index matches merge, up to 8 rows; a new or renamed folder appears after the rebuild the live layer requests).
- **Search**: search box at the right end of the address row (Ctrl+F, F3 or the global Quick Find hotkey, default `Ctrl+Shift+F`, `""` = off). Type words and filters (`ext:pdf`, `ext:pdf,docx`, `kind:image|video|document|archive`, `size:>10mb`, `before:2026-01-01`, `after:2026-01-01`, `from:name`); results appear 30 ms after the last key in the same list (up to 10,000 hits). Enter opens a file (folder hit: opens the folder), Shift+Enter opens with the shell, Ctrl+Enter opens the containing folder with the hit selected, Ctrl+Shift+C copies the path, Ctrl+Shift+E reveals in File Explorer, Ctrl+P pins or unpins the query, Up/Down/Tab pick a suggestion, Esc closes the search. History and pinned searches are local files in `%LOCALAPPDATA%\CoreDir`; the `Clear search history` suggestion row clears the history. A bad filter value shows `Search error: ...` in the status bar. The search box, suggestions, results and the bad-filter error line were checked on screen in the real window (28 December 2026; `bench-results/phase2b-report.md`); the result-list hit keys were not driven by real input.
- **History and refresh**: Back / Forward / Up with a history per tab (Alt+Left, Alt+Right, Alt+Up; Backspace = Back, Left arrow = parent folder). F5 or Ctrl+R reads the folder again and keeps the scroll position and the selection on the rows whose names still exist.
- Esc closes an editor or clears the selection.
- The list is virtual: only the visible rows are drawn and formatted per frame (39 rows in the 1600 × 1000 DIP bench window), and scrolling a 100,000-row folder stays at that count.
- A second launch sends its folder path to the running window and exits.
- Settings: `%APPDATA%\CoreDir\settings.toml` (`version`, `theme = "system" | "light" | "dark"`, `folders_first`, `verify_copy`, `helper`, `hotkey`, `quick_find_hotkey`, `view`, `details_columns`). Defaults are created on first start and loaded on a worker thread; saved atomically.
- Crash log: `%LOCALAPPDATA%\CoreDir\crash.log`. A panic writes it; the next start shows a notice banner and keeps the file as `crash.last.log`.
- `COREDIR_UI_TRACE=1` prints startup, list and frame timings (with the painted-row count) to stderr; `COREDIR_UI_TRACE_FILE=<path>` writes them to a file instead (for normal GUI launches). `COREDIR_UI_GDI=1` skips Direct2D to exercise the GDI fallback.
- `coredir.exe` is a GUI-subsystem program (no console window). Its `--help`, `--bench` and `--stdio` output works when stdout is redirected or piped.
- Bench helper modes: `coredir.exe --stdio` (JSON lines; commands `OPEN <folder>`, `SCROLL <top>`, `SORT <name|size|date|type> [asc|desc]`, `FOLDERS <first|off>`, `RESIZE WxH`, `DISMISS`, `STATUS`, `QUIT`, and for 1C `TAB new|dup|close|next|prev|select N|move A B|rename [text]`, `PANE toggle|on|off|left|right`, `NAV back|forward|up`, `REFRESH`, `SIDEBAR [on|off|toggle]`, `ADDRESS`, and for 2B `SEARCH <text>`, `TYPE <text>`, `SEARCHPIN`, `SEARCHUNPIN`, `SEARCHCLEARHISTORY`; for 2C `PREVIEW [on|off|toggle|<path>]`, `PREVIEWPAGE next|prev|<n>`) and `coredir.exe --bench [--folder <folder>]` (one metric line after the frame). `STATUS` lists both panes, every tab, the sidebar items, the address editor state and the search state (`search_focused`, `search_active`, `search_text`, `search_error`, `search_query_ms`, `search_hits`, `search_pinned`, `quick_find_hotkey`, `quick_find_registered`, `search_history`, `search_pins`) and reports `renderer_theme` (the installed Direct2D renderer's theme, `light`/`dark`; `none` only if tokens are missing, which the install path prevents; D-088/D-089). Their windows open just outside the visible desktop so the user's pointer and clicks cannot disturb a measurement.

## Benchmark

Run everything from the repository root:

```bash
# 1. Test data: data/{empty,1k,10k,100k,2k-photos,1m,live} (1m = 1,000,000 files in
# 1,000 folders; live = 200 files in 4 folders for the live-update scenario)
./target/release/coredir-bench.exe gen

# Phase 2A name index scenarios (index-query-5m, index-build-100k, index-build-1m,
# index-build-1m-admin, index-live, index-autocomplete, index-startup, index-health), 5 runs each -> CSV. Run in a normal shell: the
# no-admin 1M build and index-live are recorded there; index-build-1m-admin skips
# (it needs an elevated shell).
./target/release/coredir-bench.exe run --target coredir --phase 2a --out bench-results/phase2a-runs.csv --runs 5
# In an elevated shell: the admin MFT fast build, appended to the same CSV.
./target/release/coredir-bench.exe run --target coredir --phase 2a --scenarios index-build-1m-admin --out bench-results/phase2a-runs.csv --append --runs 5
# Live-update rows only, appended to the existing record (how the 70 index-live rows were added):
./target/release/coredir-bench.exe run --target coredir --phase 2a --scenarios index-live --out bench-results/phase2a-runs.csv --append --runs 5
# D-097 leftovers rows only, appended to the same record (120 rows):
./target/release/coredir-bench.exe run --target coredir --phase 2a --scenarios index-autocomplete,index-startup,index-health --out bench-results/phase2a-runs.csv --append --runs 5
./target/release/coredir-bench.exe gate --phase 2a --csv bench-results/phase2a-runs.csv
./target/release/coredir-bench.exe report --csv bench-results/phase2a-runs.csv --out bench-results/phase2a-core.md --title "CoreDir Phase 2A benchmark results"

# Phase 2B search UI and filters (index-filter-5m, search-ui), 5 runs each -> CSV.
# search-ui uses the cached 5,000,000-name index through COREDIR_INDEX_FILE.
./target/release/coredir-bench.exe run --target coredir --phase 2b --out bench-results/phase2b-runs.csv --runs 5
./target/release/coredir-bench.exe gate --phase 2b --csv bench-results/phase2b-runs.csv
./target/release/coredir-bench.exe report --csv bench-results/phase2b-runs.csv --out bench-results/phase2b-core.md --title "CoreDir Phase 2B benchmark results"

# Phase 2C preview helper and preview pane (preview-image, preview-formats, preview-text,
# preview-video, preview-pdf, preview-cycles, preview-idle), 5 runs each -> CSV.
# Fixtures: tools/bench/samples/* (made with ffmpeg 6.1.1); text, PDF and the 201 MB file are
# written under target/bench-preview/. The bench starts off-screen helper windows only.
./target/release/coredir-bench.exe run --target coredir --phase 2c --out bench-results/phase2c-runs.csv --runs 5
./target/release/coredir-bench.exe gate --phase 2c --csv bench-results/phase2c-runs.csv
./target/release/coredir-bench.exe report --csv bench-results/phase2c-runs.csv --out bench-results/phase2c-core.md --title "CoreDir Phase 2C benchmark results"

# Phase 2D archives (archive-open, archive-extract, archive-corrupt, archive-checks), 5 runs each -> CSV.
# Fixtures (tenk.zip 10,000 entries, onegb.zip 1 GiB, corrupt.zip, slip.zip) are made once under
# target/bench-archive/. The Explorer ZIP-handler baseline is bench-results/phase2d-baseline-explorer.csv.
./target/release/coredir-bench.exe run --target coredir --phase 2d --out bench-results/phase2d-runs.csv --runs 5
./target/release/coredir-bench.exe gate --phase 2d --csv bench-results/phase2d-runs.csv
./target/release/coredir-bench.exe report --csv bench-results/phase2d-runs.csv --out bench-results/phase2d-core.md --title "CoreDir Phase 2D benchmark results"

# Phase 3A content search (content-search), 5 runs -> CSV. Fixture target/bench-content/docs (100 folders x
# 1,000 text files = 100,000 documents, 85.365 MB text) is made once; each run uses a fresh temporary local folder.
./target/release/coredir-bench.exe run --target coredir --phase 3a --out bench-results/phase3a-runs.csv --runs 5
./target/release/coredir-bench.exe gate --phase 3a --csv bench-results/phase3a-runs.csv
./target/release/coredir-bench.exe report --csv bench-results/phase3a-runs.csv --out bench-results/phase3a-core.md --title "CoreDir Phase 3A benchmark results"

# Phase 3B versions (version-history), 5 runs -> CSV, through coredir.exe --stdio (VERSION* commands).
./target/release/coredir-bench.exe run --target coredir --phase 3b --out bench-results/phase3b-runs.csv --runs 5
./target/release/coredir-bench.exe gate --phase 3b --csv bench-results/phase3b-runs.csv
./target/release/coredir-bench.exe report --csv bench-results/phase3b-runs.csv --out bench-results/phase3b-core.md --title "CoreDir Phase 3B benchmark results"

# Phase 3C delete vault (vault-trash), 5 runs -> CSV, through coredir.exe --stdio (VAULT* commands).
./target/release/coredir-bench.exe run --target coredir --phase 3c --out bench-results/phase3c-runs.csv --runs 5
./target/release/coredir-bench.exe gate --phase 3c --csv bench-results/phase3c-runs.csv
./target/release/coredir-bench.exe report --csv bench-results/phase3c-runs.csv --out bench-results/phase3c-core.md --title "CoreDir Phase 3C benchmark results"

# Phase 3D sync/backup jobs (jobs-sync; 192 MiB fixture = 48 x 4 MiB files), 5 runs -> CSV, through coredir.exe --stdio.
./target/release/coredir-bench.exe run --target coredir --phase 3d --out bench-results/phase3d-runs.csv --runs 5
./target/release/coredir-bench.exe gate --phase 3d --csv bench-results/phase3d-runs.csv
./target/release/coredir-bench.exe report --csv bench-results/phase3d-runs.csv --out bench-results/phase3d-core.md --title "CoreDir Phase 3D benchmark results"

# 2. Phase 1C scenarios (empty-window, tab-extra-ram, tabs-open-9, tab-cycles-50), 5 runs each -> CSV
./target/release/coredir-bench.exe run --target coredir --phase 1c --out bench-results/phase1c-runs.csv --runs 5

# 3. Phase 1C gate: 0 = PASS, 1 = STOP, 2 = error
./target/release/coredir-bench.exe gate --phase 1c --csv bench-results/phase1c-runs.csv

# 4. Markdown report from a CSV (includes File Explorer and rustyfiles comparison columns)
./target/release/coredir-bench.exe report --csv bench-results/phase1c-runs.csv --out bench-results/phase1c-core.md --title "CoreDir Phase 1C benchmark results"

# `run` and `gate` default to --phase 1f. Earlier phases still run and gate on their saved CSVs:
./target/release/coredir-bench.exe run --target coredir --phase 1b --out bench-results/phase1b-runs.csv --runs 5
./target/release/coredir-bench.exe gate --phase 1b --csv bench-results/phase1b-runs.csv
./target/release/coredir-bench.exe run --target coredir --phase 1a --out bench-results/phase1a-runs.csv --runs 5
./target/release/coredir-bench.exe gate --phase 1a --csv bench-results/phase1a-runs.csv
./target/release/coredir-bench.exe gate --phase 0 --csv bench-results/phase0-core-runs.csv   # saved Phase 0 rows
# run --phase 0 is retired (the proto-list prototype was removed in 1B) and exits 2

# Other helpers
./target/release/coredir-bench.exe list
./target/release/coredir-bench.exe gen --force
```

### Comparison in every output

`run`, `report` and `gate` always show File Explorer and rustyfiles medians from saved baseline CSVs in `bench-results/` (change the folder with `--baseline-dir <dir>`): columns in reports, a `Comparison with File Explorer and rustyfiles` section, and comparison lines in the gate and run output. A missing baseline shows `not measured`; the bench never re-runs another app's UI automation.

### Testing without taking over the desktop

- `run` (CoreDir) starts helper windows off the visible desktop with `SW_SHOWNOACTIVATE`: no focus change, no pointer or keyboard input. A 1E or kill-safety run still uses the disk and CPU (about 5 minutes for 5 runs).
- `report` and `gate` only read CSV files; the comparison needs no screen activity.
- `baseline` opens real File Explorer windows on the visible desktop (Shell.Application, no pointer input) and prints a notice first.
- The rustyfiles 1.3.4 baseline was measured once with UI automation (keyboard and clipboard; it takes the desktop) by temporary scripts that were removed afterwards; the result is saved as `bench-results/phase1e-baseline-rustyfiles.csv`. The File Explorer 1E baseline comes from the same kind of pass (`bench-results/phase1e-baseline-explorer.csv`, partial: copy-large and undo did not complete reliably).

## Install, shell mode, updates and release (Phase 4, partial)

**Gates 4A, 4B and 4C are NOT passed.** These parts exist and were checked only as described:

- **Installer / uninstaller (x64):** `dist/CoreDirSetup-x64.exe` (7,430,485 B ≤ 8 MB, 7 files including `coredir-update.exe`; D-109 rebuild) installs into `%LOCALAPPDATA%\Programs\CoreDir` without admin rights; `--dir` picks another folder; HKCU uninstall entry only. Start without arguments for the wizard (confirm, optional folder context menu, installs with a Start Menu shortcut `CoreDir.lnk`, result box; compile-checked only, not clicked through). `--shortcut-dir <folder>` puts the shortcut elsewhere; `--no-registry` without `--shortcut-dir` skips registry and shortcut. Uninstall stops shell mode, removes the HKCU keys, the Start Menu shortcut and the install folder, keeps user data by default (asks before deleting). Checked in temporary folders with `--no-registry` and `--shortcut-dir` (7 files, `.lnk` written and removed, uninstall from inside the install folder, no temp uninstaller left; test `apps/coredir-setup/tests/install.rs`). Registry paths, wizard clicks, opening the shortcut from the Start Menu, ARM64, clean-VM test, signing and install timing are not done. Details: [`docs/installer.md`](docs/installer.md), [`docs/signing.md`](docs/signing.md).
- **Shell mode:** `coredir-shell.exe --start | --stop | --status` with `coredir-shell-host.exe`: GDI taskbar (Start, running-app buttons, clock, tray area), Start menu with name-index search, Run box, tray icon, Win+E/Win+R/Win+D, hides the Explorer taskbar while it runs and shows it again on stop; watchdog restarts the host once and then restores Explorer. Not started on this PC. Not built: desktop icons/wallpaper, Alt+Tab light, tray overflow, control centre, auto-hide, multi-monitor/DPI, content search in Start. Details and rollback: [`docs/shell-mode.md`](docs/shell-mode.md).
- **Updater (D-108):** the engine (`coredir-update.exe check | skip | download`, `crates/coredir-update`: JSON manifest, version compare, daily check state, skip version, download with SHA-256 check over WinHTTP or a local path) is wired into the app: F12 Updates panel with Check now, Download and install, Restart and update, Skip version and Close; one automatic check per run when `update_auto = true`; `update_manifest` default `https://github.com/khanghbduong02/CoreDir/releases/latest/download/latest.json`; the downloaded installer is SHA-256-checked before the install handoff and the setup replaces the files with `--wait-pid`/`--launch`. Details: [`docs/installer.md`](docs/installer.md).
- **Website (D-108):** `website/` (static HTML/CSS/JS, no build, no external requests, `latest.json`, icon PNGs) with root `vercel.json` (`outputDirectory: website`). Download buttons point at the GitHub release asset `https://github.com/khanghbduong02/CoreDir/releases/latest/download/CoreDirSetup-x64.exe`. The site was checked locally (links, JSON, layout screenshots in Edge in dark mode at desktop and phone widths); it was not deployed to Vercel from this PC (no Vercel account or token). Steps: [`website/README.md`](website/README.md).
- **Release files:** [`CHANGELOG.md`](CHANGELOG.md), [`LICENSE`](LICENSE), [`THIRD-PARTY-NOTICES.md`](THIRD-PARTY-NOTICES.md). Version 0.2.0; tags and releases `v0.1.0` and `v0.2.0` exist on the public GitHub repository `khanghbduong02/CoreDir` (`CoreDirSetup-x64.exe` and `latest.json` assets). No 1.0.0 tag, no signed package, no clean-VM test and no 30-minute use test.

## Docs

- [`docs/status.md`](docs/status.md) — current phase, gate results, next steps, blockers
- [`docs/shell-mode.md`](docs/shell-mode.md) — Phase 4A shell host, Start menu, hotkeys, watchdog, rollback, gaps
- [`docs/installer.md`](docs/installer.md) — per-user installer/uninstaller, payload format, updater engine and commands
- [`docs/signing.md`](docs/signing.md) — code-signing rule and steps (no certificate on this PC)
- [`CHANGELOG.md`](CHANGELOG.md), [`LICENSE`](LICENSE), [`THIRD-PARTY-NOTICES.md`](THIRD-PARTY-NOTICES.md) — release notes, license, credits
- [`docs/decisions.md`](docs/decisions.md) — design choices with one-line reasons
- [`docs/name-index-format.md`](docs/name-index-format.md) — `.cdix` name index format v1 (layout, query, filters, build, live updates, gate 2A and 2B numbers)
- [`docs/preview-helper.md`](docs/preview-helper.md) — preview helper protocol, shared surface, decoders, limits, manager integration, bench and gate 2C numbers
- [`docs/archives.md`](docs/archives.md) — Phase 2D archives: formats and engine, virtual paths, limits, extraction and zip-slip check, open-in-archive, password handling, bench and gate 2D numbers, gaps
- [`bench-results/phase3a-report.md`](bench-results/phase3a-report.md) — Phase 3A content search: extractors, index design (D-100), helper and pipe transport, `content:` search route, numbers, gate PASS, gaps
- [`bench-results/phase3b-report.md`](bench-results/phase3b-report.md) — Phase 3B Versions: store, restore, catch-up, numbers, gate PASS, gaps
- [`bench-results/phase3c-report.md`](bench-results/phase3c-report.md) — Phase 3C delete vault: layout, recycle capture, cap purge, numbers, gate PASS, gaps
- [`bench-results/phase3d-report.md`](bench-results/phase3d-report.md) — Phase 3D jobs: job kinds, safety rules, resume, numbers, gate PASS on 192 MiB, 100 GB/VSS gaps
- [`bench-results/phase2d-report.md`](bench-results/phase2d-report.md) — Phase 2D: archive engine and app integration, recorded numbers, gate PASS, Explorer ZIP-handler comparison, deviations and gaps
- [`bench-results/phase2c-report.md`](bench-results/phase2c-report.md) — Phase 2C: preview helper and pane, recorded numbers, gate PASS, on-screen check, limits, remaining not verified items
- [`bench-results/phase2b-report.md`](bench-results/phase2b-report.md) — Phase 2B: search filters, app search box, Quick Find hotkey, history and pins, recorded numbers, gate PASS, limits
- [`bench-results/phase2a-report.md`](bench-results/phase2a-report.md) — Phase 2A: recorded numbers (5M query, 100k/1M builds, admin MFT build, live updates), gate PASS, remaining items
- [`bench-results/phase1e-trials.md`](bench-results/phase1e-trials.md) — all recorded Phase 1E trials with numbers and raw floors
- [`docs/ideas.md`](docs/ideas.md) — parked ideas, not scheduled
- [`bench-results/phase1-gate.md`](bench-results/phase1-gate.md) — Phase 1 aggregate gate: 1D/1F PASS, 1E STOP (owner-accepted, D-081), comparison with File Explorer and rustyfiles, owner decision
- [`bench-results/phase1d-report.md`](bench-results/phase1d-report.md), [`phase1e-report.md`](bench-results/phase1e-report.md), [`phase1f-report.md`](bench-results/phase1f-report.md) — Phase 1D/1E/1F verdicts, methods, checks, limitations
- [`bench-results/phase1c-report.md`](bench-results/phase1c-report.md) — Phase 1C verdict, methods, checks, limitations
- [`bench-results/phase1b-report.md`](bench-results/phase1b-report.md) — Phase 1B verdict, methods, checks, limitations
- [`bench-results/phase1a-report.md`](bench-results/phase1a-report.md) — Phase 1A verdict, methods, checks
- [`bench-results/phase0-report.md`](bench-results/phase0-report.md) — Phase 0 verdict, methods, findings
- `coredir-plan.md`, `coredir-build-plan.md` — the product plan and work order
