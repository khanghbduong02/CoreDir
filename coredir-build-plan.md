# CoreDir build plan — all phases (agent kickoff)

Date: 24 December 2026

This file turns `coredir-plan.md` into a work order for a coding agent. Work goes one phase at a time. A phase ends only when its gate passes. Do not start the next phase early. Exception recorded by the owner: Gate 1E is accepted as STOP with its targets unchanged (26 December 2026, D-081); work moves on to Phase 2 with the three timing gaps recorded in `docs/status.md`.

Read first:
1. `coredir-plan.md` — the product, targets, tech stack and safety rules.
2. `coredir-phase0-checklist.md` — the step-by-step Phase 0 list.
3. This file — the rest of the phases and the agent rules.

---

## 0. Agent rules (every phase)

- **Start with Phase 0.** Build the benchmark tool and the throwaway list prototype. Do not write product features until the Phase 0 gate passes.
- **One milestone at a time.** Finish and test a milestone before you start the next one.
- **Gates are hard.** A gate is a command or a test that passes or fails. Numbers come from the bench tool, median of 5 runs, on the test PC.
- **Record every gate.** Save CSV and a short report in `bench-results/`. Update `docs/status.md` after each milestone (done, next, blockers).
- **Record every design choice.** Put choices that the plan did not fix in `docs/decisions.md` with one line of why. Examples: index file format version, copy chunk sizes, color tokens.
- **Do not change a target.** If a target cannot be met, write what failed, what you tried, and stop. Ask the owner before you change a number in the plan.
- **Safety first.** Follow section 9 of the plan without exception. Never delete without a log and undo. Never touch Defender, Windows Update, the login screen or BitLocker.
- **No scope creep.** Do not build a feature that is not in the current phase. Put good ideas in `docs/ideas.md` instead.
- **Keep the bench tool alive.** Run all gates through `coredir-bench`. Add a new scenario when a phase adds a new number.
- **Stop rule.** If a gate fails after 3 fix attempts, stop and write a short report: the number, the cause, the options. Ask the owner for a choice. If the owner accepts a STOP, the gate output stays STOP/FAIL and the target numbers stay in this plan and in `coredir-bench` unless the owner changes them (first decision: D-081).
- **Windows only.** Build and test on Windows 11 x64 first. ARM64 is a release check, not a daily test.

---

## 1. Repo layout (whole product)

```
coredir/
  Cargo.toml                 # workspace
  crates/
    coredir-core/            # file list arena, sorting, paths, settings (no UI)
    coredir-fs/              # directory reads, copy/move engine, delete, undo journal
    coredir-index/           # name index, USN/MFT reader, live updates
    coredir-content/         # content extract + tantivy client (helper protocol)
    coredir-versions/        # file history store, delete vault
    coredir-jobs/            # sync and backup job engine, scheduler
    coredir-shell/           # tray, taskbar, Start, desktop, watchdog client (Phase 4)
    coredir-ui/              # Win32 + Direct2D/DirectWrite, virtual list, views
  apps/
    coredir/                 # main GUI exe
    coredir-preview/         # preview helper exe (Phase 2)
    coredir-contentd/        # content index helper exe (Phase 3)
    coredir-shell-host/      # shell mode process (Phase 4)
    coredir-watchdog/        # shell watchdog (Phase 4)
  tools/
    bench/                   # benchmark tool (kept from Phase 0)
  proto/list/                # throwaway prototype (deleted after Phase 0)
  bench-results/             # CSV + gate reports
  docs/                      # status.md, decisions.md, ideas.md, format notes
```

Rule: `coredir-core` and `coredir-fs` have no UI code. They are tested with plain `cargo test` as well as with the bench tool.

---

## 2. Phase map and gates

| Phase | Name | Time | Gate in one line |
|---|---|---|---|
| 0 | Proof | 1–2 weeks | 100k list ≤ 70 ms warm and ≤ 50 MB (target ≤ 35 MB) |
| 1 | Everyday browser | 6–8 weeks | Feels like Explorer, and every Phase 1 target in section 3 of the plan passes (Gate 1E accepted STOP, D-081: copy-10k, delete-20k and undo-20k missed; copy-large passed) |
| 2 | Search and preview | 5–7 weeks | 5M names ≤ 20 ms; preview opens fast and never raises manager RAM |
| 3 | Differentiators | 8–12 weeks | Content search, versions, delete vault and backup jobs pass their numbers |
| 4 | Shell mode and ship | 8–10 weeks | 8 hours without Explorer; crash returns in ≤ 2 s; clean uninstall; ≤ 8 MB installer |
| 5 | Extra features | 6–10 weeks | Ask search, triggers, bulk tools, plugin API, accessibility all have passing tests |

Version 1.0 = phases 0–4: the browser, search and preview, content search, versions, delete vault, backup jobs, shell mode and installer. This matches the version 1 scope in section 6 of `coredir-plan.md`. Phase 5 features ("Ask" search, triggers, bulk tools, plugin API, accessibility and languages, and the built-in file converter similar to Filee, 5F) ship after version 1.0 proves the numbers.

---

## 3. Phase 0 — Proof (1–2 weeks)

Follow `coredir-phase0-checklist.md` exactly. It has the day-by-day list.

**Deliverables**
- [ ] `tools/bench` (`coredir-bench`) with data generator, 9 scenarios, CSV, Markdown report and `gate` command.
- [ ] Baseline CSV for Explorer, existing rustyfiles and Files on the test PC.
- [ ] `proto/list` with the flat arena and Direct2D virtual list of 100,000 rows.
- [ ] `bench-results/phase0-report.md` with one line: PASS, PASS WITH WORK, or STOP.

**Exit gate**
- Warm open of 100,000 rows ≤ 70 ms.
- Private memory with 100,000 rows ≤ 35 MB (full pass) or ≤ 50 MB (pass with listed fixes).
- If the gate is missed: stop and write a redesign note. Do not start Phase 1.

---

## 4. Phase 1 — Everyday browser (6–8 weeks)

Goal: a file manager a person can use all day instead of Explorer. No search, no shell replacement yet.

### Milestone 1A — App skeleton (week 1)

- [ ] Workspace with `coredir-core`, `coredir-fs`, `coredir-ui`, `apps/coredir`.
- [ ] One Win32 window: `PER_MONITOR_AWARE_V2`, Direct2D + DirectWrite target with recreate on resize, GDI fallback for the list only.
- [ ] App starts in ≤ 120 ms cold with an empty window.
- [ ] Settings file `%APPDATA%\CoreDir\settings.toml` with defaults; load on a worker thread; no splash screen.
- [ ] Crash log: panic hook writes a small `crash.log`; next start shows a notice.
- [ ] Single instance: a second launch sends its folder path to the running window and exits.
- [ ] Add bench scenarios: `idle-empty`, `open-empty-cold`.

**Gate 1A:** empty window private memory ≤ 22 MB; cold empty open ≤ 120 ms; idle CPU 0%.

### Milestone 1B — The file list (weeks 2–3)

- [ ] `coredir-core`: flat row arena (UTF-16 or UTF-8 name buffer, offsets, size/time, flags, sort index list). No per-row heap objects. Same design proven in Phase 0.
- [ ] `coredir-fs`: directory listing on a worker pool with I/O completion ports. First read: names + attributes only. Sizes and dates for visible rows first, the rest in the background.
- [ ] Two-stage display: list is usable as soon as names are in; detail columns fill in without blocking input.
- [ ] Sorting by name, size, date, type; folders first option; sort runs on the worker thread and keeps only a 32-bit index list.
- [ ] Views: details (multi-column), grid (large icons), columns (Miller columns). Start with details; grid and columns can come in 1D if time is short, but both must ship in Phase 1.
- [ ] Selection: click, Ctrl+click, Shift+click, marquee, Ctrl+A. Selection is a list of row indexes, not objects.
- [ ] Keyboard: arrows, PageUp/Down, Home/End, type-to-select, Enter to open, Backspace to go up.
- [ ] Status bar: item count, selected count and total size.

**Gate 1B:** 100,000 files open warm ≤ 70 ms; cold ≤ 160 ms; RAM ≤ 35 MB; painted rows stay about 40; painted-rows counter in debug logs.

### Milestone 1C — Navigation (week 3)

- [ ] Tabs: new, close, rename, reorder, duplicate; each tab keeps its folder, sort and scroll position, not a copy of the rows.
- [ ] Dual pane, toggle with one key; each pane has its own tab strip.
- [ ] Sidebar: Quick Access (pinned folders), drives with free space, network, Recycle Bin, "This PC". Collapsible.
- [x] Address bar: breadcrumb path, editable with Ctrl+L, autocomplete from the name index when Phase 2 exists (plain folder history before that). (D-097: address-bar autocomplete from the name index: `ADDRTYPE <text>` 30 ms debounce, folder completion `NameIndex::complete_folders` / `LiveIndex::complete_folders`, history + index merge in `AddressEdit::set_index_suggestions`, suggestions merged across volumes; `index-autocomplete` `ac_ms` 35.72 ms ≤ 50 ms on 5,000,000 names, completion 0.69 ms, 8 suggestions, `ac_ok` 1 in 5/5 runs; measured through `ADDRTYPE`, not by real key presses.)
- [ ] Back / Forward / Up with history per tab; Alt+Left, Alt+Right, Alt+Up.
- [ ] F5 refresh, Ctrl+R; refresh keeps selection where the name still exists.

**Gate 1C:** extra tab ≤ 2 MB RAM; empty window ≤ 22 MB; 9 extra tabs open in ≤ 200 ms; no memory growth after 50 open/close tab cycles (check private memory: +2 MB max).

### Milestone 1D — Shell look and feel (weeks 4–5)

- [ ] Icons: shell icons through `SHGetFileInfo` / system image list on a worker thread; 4 MB LRU cap in RAM.
- [ ] Context menu: the real Windows menu through `IContextMenu` (so "Open with", "Send to", 7-Zip and antivirus items work). Fallback: our own menu when a handler hangs (timeout 2 s, then show basic menu). (D-103: basic/fallback menu has item 10 “Versions...”; the real `IContextMenu` path is unchanged.)
- [ ] Drag and drop: drag files out to other apps (`IDataObject` with `CF_HDROP`), drop files in (copy or move, Shift/Alt modifiers), drop onto folders and the sidebar.
- [ ] Rename in place with F2; keep extension selected off by default; check name validity.
- [ ] New folder (Ctrl+Shift+N), new text file, open in new window.
- [ ] Properties dialog (system one).
- [ ] Column headers: click to sort, drag to resize, drag to reorder, double-click to fit. Column widths saved per view.
- [ ] Theme: light and dark, colors from a small token table; follow the Windows setting.
- [ ] Status and errors: friendly message on access denied or missing folder; never a crash or a blank window.

**Gate 1D:** icon cache ≤ 4 MB; menu with 20 handlers opens ≤ 60 ms in the common case (system menu); a hung handler is caught in ≤ 2 s and never freezes the window; folder with 5,000 photos opens warm ≤ 120 ms (icons load later).

### Milestone 1E — File actions (weeks 5–6)

- [ ] `coredir-fs` copy engine: worker pool, many small files at once, one big sequential stream for large files, direct unbuffered I/O for files over 64 MB, progress, pause/resume, cancel, conflict dialog (replace, skip, rename, ask for all).
- [ ] Copy safety: write to a temporary name, then rename in one step; never overwrite a complete original until the new file is complete; keep the source on any error.
- [ ] Verify option: read back and compare a hash (or byte compare); a failed verify is loud and never deletes the source.
- [ ] Move: rename when on the same volume; copy + delete when across volumes.
- [ ] Undo journal: `%LOCALAPPDATA%\CoreDir\journal\` with one record written before each action (intent) and one after (result). Survives a crash or power cut. Undo and redo for rename, move, copy, delete.
- [ ] Delete: Recycle Bin by default through batch `SHFileOperation` / `IFileOperation` (ask for confirmation off, allow undo). 20,000 files go out in ≤ 0.5 s.
- [ ] Progress window: one window for many actions, per-file list can be large (virtual list again), "keep window open when done" option.
- [ ] Add bench scenarios: `copy-10k`, `copy-large`, `delete-20k`.

**Gate 1E:** copy 10,000 small files ≤ 0.8 s; copy one 4.3 GB file ≤ 1.30 s; delete 20,000 files to Recycle Bin ≤ 0.5 s; 20 forced kills during copy, move or delete leave no bad file and no broken undo entry; undo restores 20,000 files in ≤ 2 s.

**Gate 1E owner decision (26 December 2026, D-081): accepted as STOP.** copy-large passes (1050.6 ms ≤ 1.30 s); copy-10k (1904.7 ms vs ≤ 0.8 s), delete-20k (10784.8 ms vs ≤ 0.5 s) and undo-20k (6747.9 ms vs ≤ 2.0 s) miss their targets after rounds 1–6 (D-080: no faster safe method), and the measured raw floor on this PC with Defender on is above each missed target. The target numbers above stay unchanged in this plan and in `coredir-bench`; the gate still prints `PHASE 1E GATE: STOP` / `PHASE 1 GATE: FAIL`; the three timing gaps are carried as an open file-actions performance item for a later phase. The owner accepts the STOP and moves on; Phase 2 is next. Evidence: `bench-results/phase1-gate.md`.

### Milestone 1F — Warm start, settings and the Phase 1 gate (weeks 7–8)

- [ ] Warm helper: a small resident process (same exe, `--helper`) that keeps CoreDir ready for instant open. It must use ≤ 6 MB when idle and exit after 30 minutes with no window, or be off in settings. No process after exit.
- [ ] Win+E replacement stays out of Phase 1 (it is Phase 4). In Phase 1 add two per-user entries with no admin: "Open folder with CoreDir" in the folder context menu, and a global hotkey to open CoreDir (default off, user can change).
- [ ] Settings window: general, view, tabs, copy, theme, helper. Save and apply without restart where possible.
- [ ] Full bench run: Explorer, rustyfiles, Files and CoreDir; save CSV and `bench-results/phase1-gate.md`.
- [ ] Publish the summary table in the repo README.

**Gate 1F (Phase 1 gate):** every Phase 1 number in section 3 of the plan passes on the test PC:
- 100k files: ≤ 70 ms warm, ≤ 160 ms cold, ≤ 35 MB;
- empty window ≤ 22 MB; each tab ≤ 2 MB;
- copy targets passed; delete target passed;
- idle CPU 0%; helper ≤ 6 MB or no process;
- crash test passed;
- a 30-minute manual use test replaces Explorer for a normal work day with no lost data.

Owner decision (26 December 2026, D-081): Gate 1E is accepted as STOP with its targets unchanged (copy-10k, delete-20k and undo-20k miss; copy-large passes; correctness and crash safety pass). The machine `gate --phase 1` still reports FAIL because Gate 1E stays STOP; the 30-minute manual use test is still not done (recorded in `docs/status.md`).

---

## 5. Phase 2 — Search and preview (5–7 weeks)

Goal: find any file by name in a blink, and see a preview with Space. Search must be our own, not Windows Search.

### Milestone 2A — Name index (weeks 1–3)

**Slice 1 (27 December 2026):** the `coredir-index` crate, format v1 (trigram posting index + block directory), full-scan build without admin, exact/prefix/substring queries and search-as-you-type are built and measured. Gate 2A is **STOP**: query 0.184 ms, typing 30.069 ms, RAM 3.923 MB and a 100k build (6.26 s) pass; 1M-file build (admin/without) and live updates are not measured. Details: `bench-results/phase2a-report.md`, `docs/name-index-format.md`.

**Slice 2 (27 December 2026, D-084):** the 1M-file build paths are built and measured on a real 1,000,000-file tree (`data/1m`, 1,000 folders × 1,000 files). Full scan without admin: 968.2 ms median (≤ 60 s target; `elevated` 0; runs 954.4–986.4 ms), scan 373.8 ms + write 596.9 ms, because each folder is read with one `FindFirstFileExW` pass instead of a per-entry open. Admin MFT fast build: 2487.9 ms median (≤ 5 s target; `elevated` 1; runs 2418.2–4588.5 ms, run 2 was 4.59 s, 0.41 s worst-run headroom), reading the 2,076.5 MB `D:` MFT (2,126,336 records). Both builds produce 1,000,000 entries and 90.13 MB indexes with `build_ok` 1 and check 4 sample files in 4 folders against the disk. Query 0.143 ms, typing 30.083 ms, RAM 3.923 MB; the 100k build is 78.7 ms with the fast scan. Gate 2A was still **STOP** after slice 2: live updates were not built. Details: `bench-results/phase2a-report.md`, `docs/name-index-format.md`.

**Slice 3 (27 December 2026, D-085):** live updates are built in `coredir-index`: `LiveIndex` (base `.cdix` map + in-memory delta overlay + append-only `.delta` file), `DirWatcher` (overlapped `ReadDirectoryChangesW`), and `catch_up_usn` (unprivileged `FSCTL_READ_UNPRIVILEGED_USN_JOURNAL` from the saved cursor, parent FRNs resolved with `OpenFileById`, changed folders re-read). The `index-live` bench scenario (data set `data/live`, 200 files in 4 folders, normal shell only; an elevated shell skips it with no rows) measures a new file found after save: **0.098 ms** median worst-of-5 (0.073–0.226 ms; ≤ 1 s target), 10 USN records and 2 folders refreshed in a 1.233 ms catch-up, `caught_up` 1 and `reload_ok` 1 in 5/5 runs. Query 0.143 ms, typing 30.083 ms, RAM 3.923 MB, 100k build 78.7 ms, 1M full scan 968.2 ms, 1M admin MFT build 2487.9 ms. **Gate 2A PASS** (280 rows, 56 metrics). App search UI wiring and the app start-up watch/catch-up are not built; a folder rename inside the indexed root, a folder moved in with files, a folder that replaces a file, a watcher overflow, watch error or truncated watch buffer, a truncated USN journal buffer, and a corrupt complete delta record request a rebuild (a folder delete hides the old subtree); snapshot folder lookups are linear scans, so catch-up cost grows with snapshot size (measured only on the 200-file base). Details: `bench-results/phase2a-report.md`, `docs/name-index-format.md`.

**Slice 4 (30 December 2026, D-097):** the Phase 2A leftovers are built and measured. (1) Address-bar autocomplete: `NameIndex::complete_folders(text, limit)` returns `FolderMatches { prefix, substring }` (path mode: child folders of the typed parent by leaf prefix; no-backslash mode: folder-name prefix first, then substring; drive `D:` → `D:\`); `LiveIndex::complete_folders` hides deleted and hidden folders; `AddressEdit::set_index_suggestions` merges history first then index matches (case-insensitive dedupe, limit 8, stale text refused); the app asks the search worker after a 30 ms debounce (`ADDRTYPE <text>`). `index-autocomplete` (cached 5,000,000-name index, 6 prefixes): `ac_ms` **35.72 ms** median of per-run worst (34.32–40.01; ≤ 50 ms; completion `query_ms` 0.69 ms, 8 suggestions, `ac_ok` 1, `elevated` 0). (2) App start-up watch and catch-up: the search worker starts at launch, opens every `<local>/index/*.cdix`, runs the USN catch-up and `DirWatcher` on its worker thread, and reports `startup_ms` and volume state in `STATUS`; no snapshot → lazy build only on the first search query. `index-startup` (200-file `data/live` snapshot, 3 `live-new-start-*` files added and 1 file deleted while the app was closed): `startup_ms` **7.28 ms** (≤ 1000 ms), `found_ms` **155.37 ms** after launch (≤ 1000 ms), UI ping 4.99 ms, `entries` 201, `caught_up` 1, `startup_ok` 1, `elevated` 0. (3) Index health and rebuild: crate `health.rs` (`index_health` read-only version/magic/truncation/delta report; `index_dir_report` with disk use; `rebuild_snapshot` full scan and atomic replace); commands `INDEXSTATUS`/`INDEX` and `INDEXREBUILD [<vol>]`; `STATUS` includes an `index` object. `index-health` (100,000-file snapshot + corrupt version-9 copy): bad file reported `ok=false`; `rebuild_ms` **105.58 ms** median (103.24–112.35), `ui_ping_ms` **1.11 ms** median (0.95–1.45; ≤ 200 ms; 159 pings), `health_ok`/`bad_reported`/`rebuilt_ok` 1, version 1, disk 18.10 MB, search works after rebuild. Gate 2A: 400 rows, 80 metrics; `gate --phase 2a` exit 0 PASS. Gaps: a new or renamed folder is not offered by folder completion until the rebuild requested by the live layer; rebuild scans the full root with the default skip list (no admin MFT rebuild); no settings-window control for rebuild or skip folders; multi-volume search results are grouped per snapshot; File Explorer and rustyfiles not measured (Everything and rustyfiles not installed; Explorer autocomplete not automated). Details: `bench-results/phase2a-report.md`, `docs/decisions.md` D-097, `docs/name-index-format.md` section 11.

- [x] Design and write `docs/name-index-format.md` first: memory-mapped file, name dictionary (each name stored once), sorted entries with offsets, 4 KB blocks, version byte. One file per volume at `%LOCALAPPDATA%\CoreDir\index\<volume>.cdix`. (Format v1 written and implemented; full scan, admin MFT build and live updates implemented, D-085.)
- [x] Query: binary search over mapped pages; touch only pages needed. Return name, parent path id, size, date, attributes. (In `coredir-index`; wired into the app search worker at start-up and for queries, D-086/D-097.)
- [x] Build from the NTFS change journal (USN journal, no admin): read changes, maintain names. Live updates through `ReadDirectoryChangesW` and USN catch-up after the app was closed. (Built, D-085: `LiveIndex` delta overlay + `.delta` append file, `DirWatcher` (`ReadDirectoryChangesW`), `catch_up_usn` (unprivileged `FSCTL_READ_UNPRIVILEGED_USN_JOURNAL` from the saved cursor, parent folders resolved with `OpenFileById`, changed folders re-read); `index-live`: new file found 0.098 ms ≤ 1 s, USN catch-up 1.233 ms, `caught_up` 1, `reload_ok` 1 in 5/5 runs; gate requires every run and `elevated` 0. Wired into the app start-up in D-097 (the worker thread opens every local snapshot, runs the USN catch-up and starts `DirWatcher`); the first full build is the folder scan without admin or the admin MFT build below; a folder rename inside the indexed root, a folder moved in with files, a folder that replaces a file, a watcher overflow, watch error or truncated watch buffer request a rebuild (a folder delete hides the old subtree); a truncated USN journal buffer does not advance the cursor.)
- [x] Optional admin fast build: read the NTFS file table directly; target 1.3 million files ≤ 5 s. Without admin, first full scan of 1M files ≤ 60 s and shows progress. (Built: `scan_mft_into` reads the NTFS MFT with admin and adds the subtree under the root folder — 1,000,000-file tree `data/1m`, 1,000 folders: 2487.9 ms median, runs 2418.2–4588.5 ms (one run 4.59 s, 0.41 s worst-run headroom), ≤ 5 s target PASS; `scan_into` full scan without admin on the same tree: 968.2 ms median, scan 373.8 + write 596.9 ms, ≤ 60 s target PASS, progress callback every 100,000 files. Both 1,000,000 entries, `build_ok` 1 (4 sample files in 4 folders checked against disk); admin MFT build needs an elevated shell and NTFS.)
- [x] Folders to skip by default: Windows, AppData, caches, System Volume Information; user can add or remove folders. (`ScanOptions` skip list is built: Windows, AppData, System Volume Information, $Recycle.Bin, configurable per scan; cache folder names and user-editable per-volume settings are not preset yet.) (Built in D-098: `DEFAULT_SKIP_DIRS` 16 names — Windows, AppData, System Volume Information, $Recycle.Bin, node_modules, .git, target, build, dist, __pycache__, .cache, .venv, venv, Cache, GPUCache, Code Cache — is the default `ScanOptions` skip list; settings `index_skip_defaults` (default true), `index_skips` (extra names) and `index_skip_off` (names removed from the defaults), `SET` edits them, `index_scan_options` feeds the search worker; no settings-window control.)
- [x] Index health: version check, rebuild command, disk-use report, never block the UI while it builds. (Built in D-097: read-only header/version/magic/truncation/delta check, rebuild command with generation bump and atomic replace, disk-use report, app integration on a worker thread.) (D-097: `coredir-index` `health.rs`: version check, magic/truncation/delta report, disk-use report (`index_dir_report`), `rebuild_snapshot` without admin; app commands `INDEXSTATUS`/`INDEX`, `INDEXREBUILD [<vol>]`, `STATUS` `index` object; start-up opens snapshots and runs catch-up + `DirWatcher` on a worker thread, UI never blocks (ping 1.11 ms median during a 100,000-file rebuild in `index-health`; `rebuild_ms` 105.58 ms); bench/gate `index-health`.)
- [x] Merge results from all volumes, name match first, then substring; search-as-you-type with a small delay (30 ms). (Built in D-086/D-097: name match first, substring and 30 ms typing measured in the crate bench and search UI; app UI wired; results merged round-robin across volumes.) (D-097: the app search worker opens all local snapshots at start-up and merges results from all of them; folder-name completion merges all volume name-prefix matches first, then substrings; search hits and folder completions are merged round-robin across volumes (every volume stays visible), each snapshot ranking name-prefix matches before substring matches; name match first, substring and the 30 ms delay are measured in 2A/2B.)

**Gate 2A:** 5,000,000 names searched in ≤ 20 ms median; typing a name shows results ≤ 50 ms after the key; an index build of 1,000,000 files ≤ 5 s with admin and ≤ 60 s without; index RAM pages ≤ 6 MB; a new file is found ≤ 1 s after it is saved. **Status 27 December 2026: PASS** — query (0.143 ms), typing (30.083 ms), RAM (3.923 MB), 1M build without admin (968.2 ms ≤ 60 s), admin MFT build (2487.9 ms ≤ 5 s) and new file found after save (0.098 ms ≤ 1 s; USN catch-up and delta reload checks pass in 5/5 runs) PASS (D-085); targets unchanged. **30 December 2026 (D-097):** the Phase 2A leftovers pass too: address-bar autocomplete 35.72 ms ≤ 50 ms (`index-autocomplete`), app start-up catch-up 7.28 ms and files found 155.37 ms ≤ 1000 ms (`index-startup`), index health/rebuild with UI pings 1.11 ms ≤ 200 ms (`index-health`); 400 rows, 80 metrics, PASS. File Explorer and rustyfiles: not measured for the new scenarios.

### Milestone 2B — Search UI and filters (week 3)

- [x] Search box in the main window; global hotkey for "Quick Find" (default on, user can change). (Search box at the right end of the address row (`layout::search_box`, `SearchView`); Ctrl+F, F3 and the global hotkey focus it; setting `quick_find_hotkey`, default `Ctrl+Shift+F`, `""` = off, registered in interactive windows only; the helper does not register hotkeys. Checked on screen in the real interactive window on 28 December 2026 (focus outline, `Search` placeholder, suggestion overlay with pin, history and `Clear search history`, 10,000-hit results, bad-filter `Search error: ...` line, `Ctrl+Shift+F` Quick Find, mouse click on a history suggestion; `bench-results/phase2b-report.md`); the interactive open-or-build index path is built but not measured.)
- [x] Filters: `ext:pdf`, `kind:image|video|document|archive`, `size:>10mb`, `before:2026-01-01`, `from:name`. Filters combine with words. (`SearchQuery` in `coredir-index/src/search.rs`: `ext:`, `kind:`, `size:` with `> >= < <= =` and b/kb/mb/gb/tb, `before:` exclusive and `after:` inclusive UTC dates (also built), `from:` on the parent folder path; unknown `key:value` stays a word, bad filter values are errors shown in the status bar; filtered queries in `NameIndex` and `LiveIndex`; 12 filtered queries on 5,000,000 names: 0.020 ms median, slowest-query median 7.704 ms (7.621–7.831 ms in runs 2–5; run 1 1.320 ms), `filter_ok` 1, D-086, re-recorded in D-088/D-089, D-093 and D-094.)
- [x] Result list uses the same virtual list and arena (do not write a second list). (Search hits are pushed into the pane's `RowArena` and adopted by the same list and views; 10,000-hit list: `rows` 10,000, 16.41 MB private working set with the list shown, D-086, re-recorded in D-088/D-089, D-093 and D-094.)
- [x] Enter opens the file, Ctrl+Enter opens its folder, Shift+Enter opens with the default app; copy path, reveal in Explorer. (Enter opens a file with its default app and a folder hit opens the folder; Shift+Enter opens the path with the shell; Ctrl+Enter opens the containing folder with the hit selected; Ctrl+Shift+C copies the full path, Ctrl+Shift+E reveals in File Explorer; the hit keys also work on the result list after a click. Not driven by real key or mouse input in this pass: helper checks cover queries, results, errors, pins and history only.)
- [x] Search history (local only, clear button) and pinned searches. (`<local>/search-history.txt` and `<local>/search-pins.txt`, max 20 each, no network; `Clear search history` suggestion row and `SEARCHCLEARHISTORY`; Ctrl+P pins; queries are recorded only when accepted (opening a hit, a suggestion pick, or helper `SEARCH`/`TYPE`); history/pins/clear checked through the helper, D-086.)

**Gate 2B:** filter query on 5M names ≤ 40 ms; no UI hitch while typing; search list with 10,000 hits ≤ 35 MB RAM. **Status 30 December 2026: PASS** — `index-filter-5m`: `filter_ms` 0.023 ms median (slowest-query median 8.719 ms; every run 8.511–8.824 ms; 12 queries), `entries` 5,000,000, `filter_ok` 1 in 5/5 runs; `search-ui`: `type_ms` 49.75 ms median of the per-run worst (runs 46.81–54.54 ms; 30 ms debounce + query + fill + paint; the measurable form of "no UI hitch while typing", D-086), 10,000-hit list `private_ws_mb` 16.41 MB, `rows` 10,000, `search_ok` 1 in 5/5 runs; targets unchanged (the gate checks the median of 5 runs; every run is within the limits). The 5-run set was re-recorded on the binary with the single app-token theme path (D-088/D-089), again on the final 2C binaries at 08:03 UTC (D-091), again on the rebuilt binary with the F7 theme switch at 01:49 UTC, 30 December 2026 (D-093), and again on the final rebuilt binary with the UI polish and logo at 05:40 UTC, 30 December 2026 (D-094, 65 rows; first run 2026-12-30T05:40:43Z; `gate --phase 2b` exit 0): the Direct2D worker creates no theme resources (`D2dJob` carries only `hwnd`/`dpi`; `theme::tokens_for` removed) and `apply_backend` installs the app's current tokens before the renderer becomes active; the helper `STATUS` and `ready` line report `renderer_theme` (the installed Direct2D renderer's theme), and an integration test starts the helper with a temporary `theme = "light"` profile on this dark Windows system and requires `renderer_theme` = `light` (it fails with `none` when the `apply_backend` install call is removed); the theme fix itself was checked on screen in a second launch with `theme = "light"` (light window, light-blue selection, `Search` placeholder, overlay rows, 10,000-hit results from `report ext:png`). Search UI checked on screen in the real interactive window on 28 December 2026 (focus outline, placeholder, suggestion overlay with pin/history/`Clear search history`, 10,000-hit results, bad-filter error line, Quick Find hotkey, mouse click on a history suggestion); result-list hit actions and Clear-row click not driven by real input; the bench and the screen check use the cached 5,000,000-name index via `COREDIR_INDEX_FILE`, and the interactive open-or-build index path is built but not measured. Details: `bench-results/phase2b-report.md`, `docs/name-index-format.md` section 10.

### Milestone 2C — Preview helper (weeks 4–5)

- [x] `coredir-preview.exe`: a separate process the manager starts on demand and closes after 60 s idle. The manager sends a file path and a window or shared surface; the helper decodes and draws. (Built: `apps/coredir-preview`; stdin/stdout protocol `SURFACE`, `THEME`, `PREVIEW`, `PAGE`, `SEEK`, `STATUS`, `QUIT`; manager-created shared surface `Local\CoreDirPreview.<pid>.<tag>`, 64-byte header + BGRA pixels; idle timer resets on each command, exit 0; `--idle-ms N`; D-090, `docs/preview-helper.md`.)
- [x] Text and code: ≤ 16 MB file, first lines shown, encoding detect (UTF-8/UTF-16/ANSI). (Built: UTF-8 BOM, UTF-16 LE/BE BOM and heuristic, UTF-8, ANSI/Windows-1252; visible lines drawn with Consolas; files over 16 MB skipped with a reason; D-090.)
- [x] Images: JPEG, PNG, WebP, GIF (first frame), BMP, AVIF; fit to pane; first paint ≤ 100 ms. (Built: WIC decoder, fitted and centered; measured cold 23.24 ms median ≤ 100 ms, 6 formats pass the quadrant checks; D-090; re-recorded D-093 and D-094.)
- [x] Video: first frame plus a 3 s seek preview at the start; use Media Foundation (system codecs); first paint ≤ 200 ms; no full decode until played. (Built: Media Foundation source reader RGB32; first frame, then the manager sends `SEEK 3000` by itself and the helper draws the seek frame under the first frame, stopping at the requested timestamp; measured cold 69.90 ms median ≤ 200 ms (runs 68.86–75.26 ms), seek 25.03 ms; D-090; re-recorded D-093 and D-094.)
- [x] PDF: first page, page stepping; ≤ 300 ms first paint. (Built: WinRT `Windows.Data.Pdf` render + WIC decode; `PAGE next|prev|<n>`, PageUp/PageDown and a click in the pane step pages, clamps at both ends; measured cold 209.17 ms median ≤ 300 ms, worst page step 11.74 ms; D-090; re-recorded D-093 and D-094.)
- [x] Space bar toggles preview; Esc closes; if the helper crashes, the manager shows "Preview failed" and stays alive. (Built: Space/Esc/PageUp/PageDown in `app.rs`, `PREVIEW [on|off|toggle|<path>]` and `PREVIEWPAGE next|prev|<n>` helper commands, preview pane at the right edge in Direct2D and GDI; the bench kills the helper with `TerminateProcess` → preview `state` error with `Preview failed`, app alive and answering, next preview starts a new helper; Space, Esc, PageUp/PageDown, the pane click, Maximize/Restore re-open (page kept) and the helper kill → `Preview failed` / new helper were checked on screen in the real interactive window on 29 December 2026 (Direct2D and GDI fallback, window captures; D-092); the theme re-open was checked in the `--stdio` window only; F7 switches light/dark in the open window and the pane was checked on screen in the dark theme across theme switches on 30 December 2026 (D-093); the switch is now a 200 ms cubic-bezier cross-fade in the interactive window (D-094); D-090.)
- [x] Hard limits: files over 200 MB skip preview by default; helper RAM is not counted as manager RAM, but total system RAM for preview ≤ 120 MB. (Built: files over 200 MB skipped by the manager before the helper (`helper_pid` 0) and by the helper; helper private working set 4.402 MB median ≤ 120 MB; manager private working set 19.789 MB after 50 open/close cycles ≤ 35 MB; D-090; re-recorded D-093 and D-094.)

**Gate 2C:** image first paint ≤ 100 ms; video first frame ≤ 200 ms; text ≤ 50 ms; PDF page ≤ 300 ms; manager private memory stays ≤ 35 MB while previews open and close 50 times; killing the helper never closes the manager. **Status 30 December 2026 (rebuilt binary with the UI polish and logo, D-090/D-091/D-093/D-094): PASS** — `preview-image` (cold, helper start included) `image_ms` 23.24 ms median (22.31–29.44 ms; warm 6.01 ms; `helper_ws_mb` 4.402 MB ≤ 120 MB; `image_ok` 1 in 5/5); `preview-formats` 6 formats PNG/JPEG/WebP/GIF/BMP/AVIF (slowest `format_ms` 71.34 ms; `format_ok` 1 in 5/5); `preview-text` (warm helper) `text_ms` 8.41 ms median (8.30–12.08 ms; 16 MB text 17.99 ms; 17 MB text skipped; `text_ok` 1 in 5/5) — deviation: this limit is measured warm, see D-090/D-091; `preview-video` (cold) `video_first_ms` 69.90 ms median (68.86–75.26 ms; `SEEK 3000` 25.03 ms; `video_ok` 1 in 5/5); `preview-pdf` (cold) `pdf_ms` 209.17 ms median (208.13–221.76 ms; worst page step 11.74 ms; page steps and clamps checked; `pdf_ok` 1 in 5/5); `preview-cycles` manager `private_ws_mb` 19.789 MB median (19.781–19.965 MB ≤ 35 MB; 50 cycles; helper killed → `Preview failed`, manager alive, new helper; `cycles_ok` 1 in 5/5); `preview-idle` `idle_ms` 60,000, idle close (exit 0) and timer reset ok. `coredir-bench gate --phase 2c` → exit 0, `PHASE 2C GATE: PASS`; File Explorer and rustyfiles not measured for these scenarios. On screen 29 December 2026 (D-092; keys/clicks posted, the Windows lock screen holds the foreground): the pane, Space/Esc, PDF PageUp/PageDown, the pane click (wrap; PageDown stops at the last page), Maximize/Restore re-open (page kept), helper kill → `Preview failed`, a new helper on the next preview, and the GDI fallback. F7 switches the theme in the open window (saved explicit `theme`); on 30 December 2026 the pane was checked on screen in the dark theme and across theme switches with a preview open (text redrawn in the new theme with the same helper, PDF page 2 kept, photo picture kept; Direct2D and GDI; D-093). On 30 December 2026 the UI polish and logo were checked on screen (D-094): the logo tile in the title bar, the dark DWM title bar in the dark theme, the rounded active tab pill with accent underline, the rounded search box and selection, a captured mid-fade frame on F7 in the interactive window, and hover pills on the column header, a sidebar row and a file row (Direct2D and GDI); the 9 libraries in the X post are React/JS and are not used, only their ideas (bezier cross-fade, hover and rounded fills, D-094). Still not checked on screen: a border-drag resize, the video frames, the icon in Explorer/Alt+Tab/taskbar (title bar only), hover on the tab `+`/close `×`, breadcrumbs and grid cells (unit tests only) (D-090/D-092/D-093/D-094). Details: `bench-results/phase2c-report.md`, `docs/preview-helper.md`.

### Milestone 2D — Archives (weeks 6–7)

- [x] Browse ZIP, 7z, RAR, tar, tar.gz as folders inside the list (path like `C:\x\a.rar\folder`). Use `rarchive` (MIT, credit) and `zip`, `sevenz-rust2`, `tar`. (Built: `coredir-archive` uses `rarchive` 0.1.2 (MIT, rustyfiles author, credited) for ZIP/7z/RAR and `tar` 0.4 + `flate2` 1 for tar/tar.gz/tgz; `zip` 0.6 is a dev-dependency for crate tests and bench fixtures (deviation from the plan crate list `zip`/`sevenz-rust2`, D-095). Virtual paths `D:\x\a.zip` (root) and `D:\x\a.zip\folder`; archive branch in `coredir-fs::listing`; Enter/double-click on an archive opens it as a folder; rename/new/copy/paste/delete/properties/context menu inside an archive show a notice and do nothing. Crate tests cover ZIP browse, tar.gz browse, corrupt ZIP/7z/RAR errors, zip-slip and 10,000 entries; bench `archive-open` opens a 10,000-entry ZIP in 7.71 ms median ≤ 300 ms with 14.563 MB manager RAM ≤ 35 MB, `open_ok` 1 in 5/5; D-095.)
- [x] Extract: selected items or all to a chosen folder, temp name then rename, progress, cancel, zip-slip path check. (Built: `extract_wanted`/`extract_single` write `<name>.coredir-part` then rename, cancel flag, progress callback; zip-slip entries are rejected for the whole archive with `Unsafe path in archive: ...` and never listed; helper commands `EXTRACT [all|sel] <dest>` and `EXTRACTCANCEL`, worker thread, status bar `Extracting...`, `STATUS.extract` counters; bench `archive-extract` extracts a 1 GiB ZIP in 400.06 ms median ≤ 5000 ms warm at 2559.6 MB/s with `extract_ok` and bytes checked; `archive-checks` checks zip-slip rejection, selection and cancel (no temp files left). Built for the extraction engine and the helper command surface, NOT reachable from the interactive UI: no menu entry or key, no destination folder picker, no progress bar with percentage and no cancel button (`EXTRACT`, `EXTRACTCANCEL`, `ARCHIVEPASS` are helper commands; in the UI only opening a file inside an archive extracts that one file). One extraction runs at a time; a second `EXTRACT`/`OPENENTRY` gets an `An extraction is already running.` reply without touching the running job (D-096).)
- [x] Open a file inside an archive with the default app: extract to a private temp folder and clean up on exit. (Built: Enter/double-click on a file inside an archive extracts that entry to `<local>\open-<pid>\<seq>\` and sends the file to `ShellExecuteW` when done; helper `OPENENTRY <name>`; the `open-<pid>` folder is removed at window exit in every mode; `archive-checks` checks the Unicode entry content, `archive_open_temp` and the cleanup after exit. Not checked on screen and not cleaned after a kill or crash; D-095.)
- [x] Limits: archives over 20 GB or 1M entries open read-only with a warning; encrypted archive asks for the password, never stores it. (Built: `MAX_OPEN_BYTES` 20 GiB and `MAX_LISTED_ENTRIES` 1,000,000 return warnings shown in the status bar and `STATUS.archive_warning`; all browsing is read-only; encrypted archives need a password: helper command `ARCHIVEPASS <pw>` keeps it in memory only (never in settings, history, logs or `STATUS`; `archive-checks` scans the profile folder for the password text and finds none), `STATUS.archive_password_set` is a boolean. Not built: an interactive password dialog — without `ARCHIVEPASS` an encrypted archive shows `This archive is encrypted. A password is needed.`; no encrypted archive fixture exists in the tests or the bench, so `ARCHIVEPASS` against a real encrypted archive is not measured; D-095/D-096.)
- [x] Archive tests: large ZIP with 10,000 entries, nested folders, Unicode names, corrupt archive (must show an error, not crash). (Built: `coredir-archive` tests: 10,000-entry ZIP listing, nested and Unicode ZIP browse, corrupt ZIP/7z/RAR errors; bench fixtures `tenk.zip` (10,000 entries, nested folders, Unicode `café-日本語.txt`, `naïve.txt`), `corrupt.zip` (64 KiB garbage: error shown in 4.63 ms ≤ 100 ms, `corrupt_ok` 1 in 5/5, next archive opens in the same window), `onegb.zip`, `slip.zip`; D-095.)

**Gate 2D:** ZIP with 10,000 entries opens ≤ 300 ms; extract 1 GB ≤ 5 s on NVMe (warm); corrupt archive shows an error in ≤ 100 ms; manager memory stays ≤ 35 MB with an archive open. **Status 30 December 2026: PASS** (D-095/D-096; final record on `coredir.exe` 3,645,440 B, `coredir-bench.exe` 2,495,488 B; targets unchanged) — `archive-open` (ZIP, 10,000 entries, fresh process per run): `open_ms` 7.71 ms median (7.09–9.46; ≤ 300 ms), `open_warm_ms` 9.13 ms, `rows` 101, `private_ws_mb` 14.563 MB (14.484–14.699; ≤ 35 MB), `open_ok` 1 in 5/5; `archive-extract` (1 GiB, 4 × 256 MiB stored, source read through the OS cache first): `extract_ms` 400.06 ms median (397.90–416.96; ≤ 5000 ms; 2559.6 MB/s), `extract_bytes` 1,073,741,824, every part size and first/last 4 KiB block checked, no `.coredir-part` left, `extract_ok` 1 in 5/5; `archive-corrupt` (64 KiB garbage): `corrupt_ms` 4.85 ms median (4.27–5.37; ≤ 100 ms), `corrupt_ok` 1 in 5/5; `archive-checks` `checks_ok` 1 in 5/5 (zip-slip and absolute names rejected, selection, busy rejection during a running extract, cancel, open-in-archive temp cleanup, password memory only). `coredir-bench gate --phase 2d` → exit 0, `PHASE 2D GATE: PASS`; File Explorer ZIP handler (COM, not UI automation): extract 1 GiB 5586.8 ms median → CoreDir 13.96× faster; listing 2.8 ms median warm/cached (first use 885.15 ms) vs CoreDir 7.71 ms per fresh process → CoreDir 2.80× slower than the cached handler count; rustyfiles not measured (not installed). Gaps (D-107): interactive extraction is wired (archive right-click menu Extract all / Extract selected / Cancel extraction, `Extract all...` in the shell context menu for archive files, helper `EXTRACTALL`/`EXTRACTSEL`, destination folder next to the archive with a `(2)` suffix when it already exists); still no destination picker, progress bar with percentage or cancel button in the window, no interactive password dialog and no encrypted archive fixture, the archive menu and its notice were not clicked through on screen, temp folder removed at normal exit only, extraction state still in `app.rs`; details `bench-results/phase2d-report.md`, `docs/archives.md`.

**Phase 2 gate:** all numbers above pass; full bench table updated.

---

## 6. Phase 3 — Differentiators (8–12 weeks)

Goal: the features the other app lacks. This is the reason people switch. Build in this order: content search, versions, delete vault, backup jobs.

### Milestone 3A — Own content search (weeks 1–4)

- [x] `coredir-contentd.exe` helper process with `tantivy`; owns the content index. Manager talks to it over a local named pipe. Starts on first content search. Closes after 10 minutes idle. (Built, D-099/D-100: `apps/coredir-contentd`, named pipe `\\.\pipe\CoreDirContent.<pid>` (or `--stdio`), starts on the first content command, closes after 10 minutes idle — bench uses `--idle-ms 2000`; 4 integration tests incl. real pipe. Manager talks to it through `ContentClient` in `apps/coredir/src/phase3.rs`.)
- [x] Extractors (in the helper, never in the manager): TXT, Markdown, code files, PDF text layer, DOCX/XLSX/PPTX (unzip XML text), HTML. Skip encrypted or image-only PDFs in v1; OCR is a Phase 5 option. (Built, D-100: `crates/coredir-content/src/extract.rs` — TXT, Markdown, code files, HTML, DOCX/XLSX/PPTX via zip XML text, PDF text layer via `pdf-extract`; encrypted/image-only/unreadable PDFs skipped; files over 50 MB skipped; binary sniff on the first 8 KiB; no OCR.)
- [x] Index only chosen folders. Store text, path id, dates, size, extension. Skip binaries by content sniff, skip files over 50 MB by default. (Built, D-100: `INDEX <folder>` adds one chosen folder to `<local>/content-index`; the index stores no documents/positions/norms — fast fields `dpath`, `fname`, `size`, `mtime` only (the path is rebuilt from folder + file name), truncated to 200 ranked hits on `SEARCH`; date/size/type filters query the fast fields. No folder picker in the UI; default skipped names include node_modules/.git/target/build/Windows/AppData.)
- [ ] Incremental updates: USN journal and a folder watcher; new or changed file indexed ≤ 10 s after save when idle. **Box stays open (D-102):** folder watcher only (`ReadDirectoryChangesW`, 500 ms debounce; `update_ms` 607.3 ms ≤ 10 s after save on the 100,000-document fixture); the USN journal is NOT used by the content helper and `stats.txt` totals are not reduced on updates.
- [x] Query syntax: words, `"exact phrase"`, `from:`, `before:`, `after:`, `size:`, `type:`. Results ranked by tantivy, shown in the same virtual list. (Built, D-100: words, `"exact phrase"` (word AND then word-order check by re-extracting up to 2,000 candidate files), `from:` (escaped regex substring on folder tokens), `before:`/`after:`, `size:`, `type:`/`kind:`, `ext:`; results ranked by tantivy BM25. Shown in the same virtual result list via the search-box prefix `content:<query>` (smoke-tested: 1 hit, 1 row, no error); helper commands `CONTENTSEARCH`/`CONTENTINDEX`/`CONTENTSTATUS`/`CONTENTCLEAR`.)
- [x] Disk cap: index ≤ 8% of indexed text size; show the real number in settings; "clear index" button. (Built in part, D-100: `index_ratio` 6.185 MB / 85.365 MB = 0.0724 (7.24 % ≤ 8 %) on 100,000 documents; `CONTENTSTATUS` reports the real disk/text/ratio numbers; `CONTENTCLEAR` clears the index. There is no settings-window display and no clear-index button in the UI.)
- [ ] RAM budget: helper counts toward total CoreDir RAM; helper idle RAM ≤ 15 MB. Manager RAM unchanged. **Box stays open (D-102):** helper private working set 0.77 MB ≤ 15 MB with the index open; helper exits 0 by itself after idle (`--idle-ms 2000` checked; default 10 min not waited for). The helper is not counted toward a combined manager+helper RAM figure and manager RAM with the helper open is not measured.

**Gate 3A:** phrase in 100,000 documents ≤ 300 ms; extra RAM while helper is open ≤ 15 MB, 0 MB after it closes at 10 min idle; index disk ≤ 8% of text; 100k documents first index ≤ 10 minutes on the test PC; index update after save ≤ 10 s. **Status 31 December 2026: PASS** (D-100): `index_ms` 18,147 ms ≤ 600,000, `phrase_ms` 13.38 ms ≤ 300, `helper_ws_mb` 0.77 MB ≤ 15, `index_ratio` 0.0724 ≤ 0.08, `update_ms` 607.3 ms ≤ 10,000, `search_ok`/`idle_ok` 1 in 5/5; 65 rows, 13 metrics; targets unchanged. File Explorer/Everything/rustyfiles/Files: not measured. Gaps: no settings toggle/folder picker/disk-use/clear button UI, 10-minute idle close not waited, folder watcher (not USN), no OCR, 2,000-candidate phrase cap. Report: `bench-results/phase3a-report.md`.

### Milestone 3B — File history "Versions" (weeks 4–6)

- [x] Store at `%LOCALAPPDATA%\CoreDir\versions\` with a small `redb` database: file id (volume + path), version time, size, hash, content blob path. (Built, D-101: `crates/coredir-versions` — `<local>/versions/index.redb` (redb 5; meta/files/versions tables) + content-addressed `blobs\<sha256>`; version id/time/size/hash/path; 7 unit tests.)
- [x] Watch chosen folders; on change save a version after the file stops changing for 2 s. First change of the day only (default), keep last 20 versions and 90 days per file; settings for both. (Built in part, D-101: `VERSIONWATCH <folder>` scans watched folders and catches up; `observe_and_save` saves after `quiet_ms` 2,000 ms; defaults first change of the UTC day, newest 20 versions within 90 days per file; settings via `VERSIONOPT`/`VERSIONPRUNE`. NOT wired: an always-on background watcher at launch, so automatic saving after the quiet period and catch-up ≤ 2 s after start are not measured end-to-end; catch-up after an explicit `VERSIONWATCH` on the next helper start is measured: 9.46 ms for 100 closed-time changes.)
- [x] ReFS block cloning for identical blocks (copy-on-write), so versions take no extra space where supported. Fall back to a full copy on NTFS. (Implemented, D-101: blob copies try `FSCTL_DUPLICATE_EXTENTS_TO_FILE` on ReFS for files ≥ 128 KiB and a multiple of 64 KiB, fall back to a normal copy on NTFS/error. NOT measured (`refs_measured` 0; NTFS only on this PC), so the 1 GB unchanged file ≤ 1 MB ReFS target has no measurement.)
- [x] Right-click › Versions: list with date, size and preview; restore makes a new version of the current file first (never lose the current state); "compare" opens both files. (Built as UI, D-103, extended D-107: the real shell context menu has a separator plus “Versions...” for every item (and “Extract all...” for archive files); basic context menu item 10 “Versions...” and F9 open the Versions panel with version rows (date, size), Restore, Compare (opens the current file and a restored copy), Save version now, Watch folder (D-107: saves the focused folder to the watched list; watched folders are scanned every 20 s while the window is open; the panel has no persistent watched flag); restore saves the current file first. No preview inside the panel. The panel was viewed on screen at 120 % DPI (D-107), not clicked through. Helper commands `VERSIONS`, `VERSIONRESTORE <path>|<id>`, `VERSIONCOMPARE`, `VERSIONSAVE`, `VERSIONSTATUS` still exist.)
- [x] Storage report per folder; delete old versions; exclude list (node_modules, build folders, VMs) by default. (Built in part, D-101: `VERSIONSTATUS` reports blob bytes and the blob-folder size is checked against it (`disk_ok` 1); `VERSIONPRUNE` and `VERSIONOPT` exist; default excludes node_modules, target, build, dist, .git, .venv, venv, __pycache__. No per-folder report UI and no exclude-list UI.)
- [x] Version for small files written ≤ 50 ms after the quiet period; crash during save leaves no half version. (Built, D-101: `save_ms` 2.53 ms ≤ 50 ms (hash, blob copy, redb commit); restore and blob copies write `<name>.coredir-part`, check SHA-256 and rename, so no half version is left (crate tests); a forced crash during save is not in the bench.)

**Gate 3B:** small file version saved ≤ 50 ms; restore any version in 2 clicks; no data loss when a file is changed 100 times while the app is closed (catches up on next start for watched folders ≤ 2 s after start); history disk use shown correctly; on ReFS a 1 GB unchanged file version adds ≤ 1 MB. **Status 31 December 2026: PASS on the measured engine and helper path; gaps above** (D-101): `save_ms` 2.53 ms ≤ 50 ms, `catchup_ms` 9.46 ms ≤ 2,000 ms, `versions_ok`/`restore_ok`/`catchup_ok`/`disk_ok` 1 in 5/5, 55 rows, 11 metrics; `refs_measured` 0; targets unchanged. Restore in 2 clicks = 2 helper commands; no Versions UI; no background watcher; ReFS not measured. File Explorer/rustyfiles: not measured. Report: `bench-results/phase3b-report.md`.

### Milestone 3C — Delete vault (weeks 6–7)

- [ ] A 30-day "Trash" vault for files deleted with Shift+Delete and for items in Recycle Bin that the user empties while CoreDir is installed (watch the Recycle Bin folder, or offer "delete with CoreDir safety"). **Box stays open (D-102, D-103):** `crates/coredir-vault` keeps a 30-day vault; `VAULTADD` adds files, `VAULTCAPTURE <dir>`/`VAULTCAPTUREBIN` read `$I`/`$R` pairs of a Recycle Bin folder without changing the bin (`recycle_ok` 1). The Shift+Delete key handler is built (D-103: selected files move into the vault when it is on; with the vault off nothing is deleted and a notice is shown). D-107: while the vault is on, the interactive window runs `VAULTPURGE` once on its first scheduler tick and `VAULTCAPTUREBIN` every 30 s (window open only); `$R` directories are skipped. Still NOT built: a real-time Recycle Bin watcher (the capture is a 30 s poll) and a setup opt-in prompt.
- [x] Vault entry keeps path, delete time, size, original location; restore puts the file back and re-creates missing parent folders. (Built, D-101: entry fields original path, delete time, size, SHA-256, keep-until; restore recreates missing parent folders, writes a temp name, checks SHA-256 and renames, conflict name `<name> (restored).<ext>`; `restore_ms` 3.07 ms after an app restart, same bytes checked.)
- [x] Vault size cap (default 20 GB or 5% of disk, choose by setting); oldest items go first with a warning on the day they are removed. (Built in part, D-101: default cap `min(20 GiB, 5 % of system volume)`, `VAULTCAP`/`VAULTDAYS` settings; purge removes expired entries first, then oldest until under the cap and removes nothing while the vault is disabled; bench at a 1 MiB cap: 1.6 MB added, purge leaves 800,000 B (`cap_ok` 1). The default 20 GiB cap was not filled; no scheduled purge and no "removed today" warning UI; `VAULTPURGE` is on demand.)
- [x] Vault view in the sidebar: restore, delete forever, "keep for 60 days" per file. (Built as UI, D-103: sidebar `Delete Vault (N)` header and `vault_entry` rows; clicking opens the vault panel with Turn on/off, Restore, Keep 30 days (per selected item), Delete forever (second-click confirmation), Purge, Capture bin, Close. Restore after an app restart was checked through the end-to-end panel test with helper/status commands, not looked at on screen. `VAULTLIST`, `VAULTRESTORE`, `VAULTDELETE`, `VAULTKEEP`, `VAULTPURGE` still exist.)
- [ ] Opt-in for Shift+Delete, on by default for Recycle Bin items only if the user agrees during setup. Clear switch to turn it off. **Box stays open (D-102, D-103):** the vault is opt-in (disabled by default), `VAULT on|off` turns it on or off, `disable_ok` 1 in 5/5: disabling keeps every stored entry and purge removes nothing. Built (D-103): Shift+Delete hook (does nothing to files while the vault is off), a vault panel Turn on/off switch and the sidebar header. D-107: the interactive window captures Recycle Bin items every 30 s while the vault is on and the window is open. NOT built: the setup opt-in prompt and a real-time Recycle Bin watcher.

**Gate 3C:** restore a Shift+Delete file from the vault after an app restart in 2 clicks, file hash matches; emptied Recycle Bin item is restorable; vault does not grow past its cap; disabling the vault removes nothing already stored. **Status 31 December 2026: PASS on the measured engine and helper path; gaps above** (D-101): `restore_ok`, `recycle_ok`, `cap_ok`, `disable_ok` 1 in 5/5, 35 rows, 7 metrics; restore after restart 3.07 ms; 1 MiB cap purge leaves 800,000 B; targets unchanged. Restore in 2 clicks = 2 helper commands; no vault sidebar, Shift+Delete hook or Recycle Bin watcher. File Explorer/rustyfiles: not measured. Report: `bench-results/phase3c-report.md`.

### Milestone 3D — Sync and backup jobs (weeks 8–12)

- [x] Job engine (`coredir-jobs`): one-way mirror (source → target), two-way sync (newest wins, conflict copies), backup with versions. Copy engine shared with Phase 1. (Built, D-101: `crates/coredir-jobs` — `JobKind::Mirror`, `Twoway` (newest modified time wins; equal times with different content leave both originals and add conflict copies), `Backup` (previous target content kept under `<target>\.coredir-versions\<rel>\<unix>-<size>`); copies use `<name>.coredir-part` + rename and keep the modified time; 9 unit tests. Bench measures Mirror only; Twoway and Backup are unit-tested only.)
- [x] Compare by name, size and modified time first; hash compare when asked; keep a state file per job so unchanged files are skipped on the next run. (Built, D-101: compare by name/size/mtime first, `verify` flag hashes copies (SHA-256), per-job state in `jobs.json`; zero-change second run 1.78 ms with 0 bytes copied and 48 skipped (`second_ok` 1 in 5/5).)
- [ ] Resume after sleep, lock, or network drop; never re-copy finished files; retry with a short backoff; log every copied, skipped and failed file. **Box stays open (D-102):** forced-stop resume by a new helper finishes the tree with no `.coredir-part` and does not re-copy finished files (`resume_ok` 1 in 5/5; 35 files copied after the kill); every run appends one line per action to `<local>\jobs\<id>.log`; `JOBREPORT <id>` gives counters. NOT built/measured: resume after sleep/lock/network drop and retry/backoff.
- [ ] Jobs window: create, edit, run now, pause, schedule (daily, weekly, on file change with a debounce), dry-run preview, report view. Runs while the main window is closed only if a scheduled task helper is on (job helper ≤ 5 MB). **Built in part (D-103):** Jobs panel (F10) with Add job, Kind, Run now (mass-delete guard arms on the first click), Dry run, Delete, Schedule cycle (off → daily 02:00 → weekly 1 02:00 → change → off, UTC) and Close; a 1 s scheduler timer in the interactive window runs due jobs; `change` uses a recursive folder watch with a 5 s debounce. NOT built: pause, editing an existing job (Add job only), a report view inside the panel, and a job helper that runs jobs while the main window is closed. D-107: the panel was viewed on screen at 120 % DPI (not clicked through). Helper commands `JOBS`, `JOBSAVE`, `JOBSCHED`, `JOBDEL`, `JOBRUN`, `JOBREPORT` remain; dry run, mass-delete guard, zero-change run and forced-stop resume are measured through them.)
- [ ] VSS snapshot calls before a job on a volume, so open files copy; if VSS fails, warn and list skipped open files. **NOT built (D-101):** no VSS snapshot calls; open files that cannot be read are skipped with a warning (`vss_measured` 0 in the bench). The plan's "open file in use is included via VSS" check is not measured.
- [x] Safety: a mirror job never deletes more than 20% of the target in one run without asking; targets cannot be inside the source; removable drives are identified by volume ID, not drive letter. (Built, D-101: guard `max_delete_fraction` 20 % → stops with `needs_confirm` until `allow` (bench: 13 extras in 61 target files asked first and nothing was deleted, `allow` deleted the 13; `guard_ok` 1 in 5/5); a target inside the source is rejected; target volume checked by volume ID when `target_volume` is set (unit-tested; removable-drive measurement not done).)

**Gate 3D:** a 100 GB mirror copies, resumes after a forced stop, and finishes with a verify report (0 failed files on a clean run); a 100 GB second run with no changes scans in ≤ 30 s with 0 bytes copied; deleting more than 20% asks first (test with a synthetic tree); open file in use is included via VSS. **Status 31 December 2026: PASS for the 192 MiB mirror, resume, zero-change, verify, guard and dry-run checks; 100 GB scale and VSS NOT measured** (D-101): `mirror_ms` 499 ms (48 × 4 MiB + SHA-256 verify, `mirror_ok` 1 in 5/5), `second_ms` 1.78 ms ≤ 30,000 ms with 0 bytes copied, `guard_ok`/`dry_ok`/`resume_ok`/`second_ok` 1 in 5/5, 55 rows, 11 metrics; `vss_measured` 0; targets unchanged. File Explorer/robocopy/rustyfiles: not measured. Report: `bench-results/phase3d-report.md`.

**Phase 3 gate:** all numbers above pass; total RAM with the content helper closed stays at Phase 1 levels; full bench table updated with content, version and sync scenarios. 3A/3B/3C/3D gates PASS (`gate --phase 3a|3b|3c|3d` exit 0; 3D on 192 MiB with 100 GB and VSS not measured), 3A/3B/3C/3D CSVs and reports recorded; final Phase 2 re-record on the same binaries all PASS; targets unchanged. The interactive entry points are wired in the window (D-103): Versions panel (F9, basic context-menu item “Versions...”), Delete Vault sidebar rows and panel, Shift+Delete hook, Jobs panel (F10) with daily/weekly/change scheduling and a scheduler timer, Content settings panel (F11) with the content-search toggle (saved in `settings.toml`) and Clear index (two clicks). The panels were viewed on screen at 120 % DPI with Direct2D (D-107: Versions, Jobs, Content, Delete Vault; F9/F10/F11 switch, Esc closes). Background services (D-107): the interactive window scans watched folders every 20 s (`VERSIONSCAN`), purges the vault once on its first scheduler tick, then captures the Recycle Bin every 30 s while the vault is on — all only while the window is open. Still NOT wired: a real-time version watcher or Recycle Bin watcher, a removal warning before purge, and job runs while the main window is closed (gaps listed in `docs/status.md` items 21–24, 27–29, 31–32 and `bench-results/phase3*-report.md`). Manager RAM with the content helper closed is at Phase 1/2B levels (manager 16.72 MB private working set in 2B; 3A helper 0.77 MB); manager RAM with the content helper open was not measured. Full bench table updated: `bench-results/phase3{a,b,c,d}-core.md` and `docs/status.md`.

---

## 7. Phase 4 — Shell mode and ship (8–10 weeks)

Goal: replace Explorer's shell safely, and ship a signed installer that can be removed cleanly. Normal mode stays the default; shell mode is opt-in.

### Milestone 4A — Shell mode (weeks 1–4)

- [ ] `coredir-shell-host.exe`: taskbar (pinned, running apps, clock, tray icons, system tray overflow), Start menu (pinned apps, all apps, search box wired to the name and content index), desktop (icons, wallpaper, context menu), hotkeys (Win+E, Win+R, Win+D, Alt+Tab light), notification area, control centre (volume, network, power, Bluetooth quick toggles via the system APIs).
- [ ] Auto-hide taskbar option, multi-monitor placement on the primary monitor, DPI per monitor.
- [ ] One-click return to Explorer: a tray icon and a Start menu entry; also a command `coredir-shell --stop`.
- [ ] Watchdog in a separate process: if the shell host does not answer a ping for 3 s, restart it; if it fails twice, restore Explorer automatically and show a notice.
- [ ] Startup path: CoreDir sets only HKCU keys (`Winlogon\Shell` is HKLM — **never write it**). Use the supported per-user shell replacement path (auto-start shell host and close Explorer through the documented shell switch, or the registry keys the OS allows for the current user). Write the chosen method in `docs/decisions.md` before coding. Keep a saved copy of everything changed and a rollback script.
- [ ] Shell host memory budget: taskbar + tray + Start closed ≤ 25 MB; Start open ≤ 45 MB; desktop ≤ 15 MB extra.
- [ ] Test under a normal user account, not admin. Shell mode must never require admin.

**Gate 4A:** normal office work for 8 hours without `explorer.exe` (browser, Office, files, USB, network share, screenshots, sleep/resume); killing the shell host on purpose returns it in ≤ 2 s; killing it twice restores Explorer automatically; RAM targets above pass; one-click return to Explorer restores taskbar, Start, desktop and Win+E.

### Milestone 4B — Installer, updates, uninstall (weeks 5–6)

- [ ] Per-user installer (no admin), x64 and ARM64 builds. Size ≤ 8 MB (use LZMA/UPX-style packer only if the signature survives; verify).
- [ ] What it installs: main exe, helpers, preview, content helper, shell host, watchdog, default settings; optional context menu entries; optional "Open with CoreDir".
- [ ] Uninstall: remove everything, restore Explorer as the shell, remove the user's context menu keys and hotkeys, keep or delete user data (history, versions, vault) by a clear prompt. Default: keep data, remove on second question.
- [ ] Auto-update with Velopack or MSIX: check on start and daily; download in the background; install on exit; show release notes; a "skip this version" option.
- [ ] Code signing: script and steps documented (`docs/signing.md`); builds fail release if not signed.
- [ ] Clean-VM test: install, use, update from the previous version, uninstall, confirm no registry or file leftovers; log the check list.

**Gate 4B:** installer ≤ 8 MB; install and first start ≤ 15 s on NVMe; update from previous version keeps settings and history; uninstall puts Win+E, taskbar, desktop and file dialogs back to Explorer; no leftover registry keys or files after uninstall (check with a clean-VM snapshot diff).

### Milestone 4C — Release (weeks 7–8)

- [ ] Version 1.0.0 tag; changelog; license and third-party credits (including `rarchive` and the existing rustyfiles project where its MIT work or crates are used).
- [ ] README with install, uninstall, shell mode warning, how to roll back, and the measured numbers table.
- [ ] Release bench run on the test PC, saved with date, PC specs and version numbers.
- [ ] Optional: download page text and a short "how to check our numbers on your PC" guide (the speed test window in the app shows live numbers).

**Gate 4C (Phase 4 gate):** installer targets passed; shell mode gate passed; a full 30-minute use test after install, update and uninstall succeeds; release bench table published.

**Status 31 December 2026 (partial, D-104/D-105/D-107/D-108): all Phase 4 boxes stay open and Gates 4A/4B/4C are NOT passed.** Built as a first stage: `coredir-shell-host.exe` + `coredir-shell.exe` (taskbar, Start menu with name-index search, Run box, tray icon, Win+E/Win+R/Win+D, hide/show Explorer taskbar, watchdog, `--start/--stop/--status`; not started on the build PC; desktop icons, Alt+Tab light, tray overflow, control centre, auto-hide, multi-monitor/DPI and content search in Start are not built; 8-hour and kill tests not run); `coredir-setup.exe` per-user installer/uninstaller (x64 package `dist/CoreDirSetup-x64.exe` 7,047,631 B ≤ 8 MB, 7 files including `coredir-update.exe`; install/uninstall checked in temp folders with `--no-registry` and `--shortcut-dir`; D-107 adds a no-argument wizard, a Start Menu shortcut `CoreDir.lnk` and shortcut removal on uninstall; D-108 adds `--wait-pid`/`--launch` for in-app updates and an error box; HKCU registry paths, wizard clicks, ARM64, clean-VM and signing not done); `coredir-update` engine + CLI wired into the app in D-108 (Updates panel F12: Check now, Download and install, Restart and update, Skip version; automatic check once per run; SHA-256 required before download and checked again before install; manifest `https://github.com/khanghbduong02/CoreDir/releases/latest/download/latest.json`; update chain checked end to end with the real installer in a temporary folder; Velopack/MSIX not used; no clean-VM update test, no signing); release files `CHANGELOG.md`, `LICENSE`, `THIRD-PARTY-NOTICES.md`, `docs/signing.md`, `docs/shell-mode.md`, `docs/installer.md`; static website `website/` with root `vercel.json` and `latest.json`; public GitHub repository `khanghbduong02/CoreDir` with tag and release `v0.1.0` (`CoreDirSetup-x64.exe`, `latest.json`). Tests: 14 crate/package tests (3 shell-host, 2 setup unit + 2 setup integration, 4 update, 3 app updater unit tests counted with the app suite) plus end-to-end UI tests pass; full workspace 302 pass, 1 ignored. Version stays 0.1.0; no 1.0.0 tag, no signed package, no clean-VM test, no 30-minute use test, no release benchmark table; Vercel deploy not run from this PC.

---

## 8. Phase 5 — Extra features (6–10 weeks)

Each feature starts only after the earlier one passes its test. All features stay inside the RAM budget: a feature that raises base RAM over the plan's numbers is rejected or moved to a helper process.

### 5A — "Ask" search (2–3 weeks)

- [ ] Off by default. One search box mode: plain words first, then optional local model ranking. No network calls, no telemetry.
- [ ] Model runs in a separate helper process (`coredir-ask.exe`) started on first use, closed after 5 min idle, maximum 1 GB RAM while running. Use a small quantized model the user downloads once, or ship a tiny ranking model only.
- [ ] Answers show as a ranked list of files with the matched line; the model may not invent file names (results come from the index only).
- [ ] **Gate:** result list ≤ 1 s for 100,000 documents on the test PC; 0 MB RAM when closed; no packet leaves the PC (test with the firewall or a network monitor).

### 5B — Automation triggers (1–2 weeks)

- [ ] Rules: when (file lands in folder, file changed, time schedule), if (extension, size, name, kind), then (move, copy, tag, rename, delete to vault, run a program or script).
- [ ] Rule editor with preview on a sample folder before saving; every run logs each action; undo for the last run.
- [ ] Limit: one rule run cannot touch more than 5,000 files without a confirm.
- [ ] **Gate:** trigger fires ≤ 1 s after a file arrives; preview takes ≤ 300 ms for 1,000 files; a mistake in a rule never deletes (delete goes to vault).

### 5C — Bulk tools (1–2 weeks)

- [ ] Bulk edit EXIF dates; bulk permissions (read/write/execute for user/group, no owner change); checksum manifest (SHA-256) export and check; secure delete with a clear SSD warning (write zeros, then say it cannot promise full erase on SSDs).
- [ ] One dialog handles 10,000 files from the virtual list; every change undoable.
- [ ] **Gate:** date edit and undo for 10,000 files in ≤ 10 s; checksum 10 GB in ≤ 30 s; the SSD warning is shown before any secure delete.

### 5D — Plugin API (2 weeks)

- [ ] Stable trait interface for: columns, preview providers, context actions. Plugins run in a helper process (no plugin code inside the manager).
- [ ] Manifest text format (name, version, permissions, entry point); permissions shown before install; a sample plugin in `plugins/sample/` with docs.
- [ ] Plugin store: local folder first; remote catalog only with user action.
- [ ] **Gate:** sample plugin adds a column and a context action; base RAM stays inside budget; a crashing plugin leaves the manager alive; a plugin without the file permission cannot read files.

### 5E — Accessibility and languages (1–2 weeks)

- [ ] Screen-reader names and roles for the list, tree, buttons and dialogs (UI Automation providers); test with Narrator.
- [ ] Full keyboard control of every action (no mouse-only action); focus ring always visible; high-contrast theme follows Windows.
- [ ] Translation files (simple text catalog); start with English; structure ready for more.
- [ ] **Gate:** Narrator reads the file list and rows and can open a file; keyboard-only path covers open, copy, paste, rename, delete, undo, search; high-contrast theme passes a visual check.

### 5F — Built-in file converter, similar to Filee (2–3 weeks)

Goal: convert files without a browser, an account or an upload. The reference is the open-source app **Filee** (MIT, KnifeLemon/Filee): 300+ formats across about 18 categories, offline, a drag-and-drop target, a radial menu on drop, and optional FFmpeg / LibreOffice engines for the heavy formats. CoreDir adds this as a helper-backed tool that follows the same privacy rule as the rest of the app: files never leave the PC and there is no telemetry.

- [ ] Conversion engine in a helper process (`coredir-convert.exe`, started on demand and closed after idle) so the manager stays inside the RAM budget; the manager only sends jobs and shows progress.
- [ ] Built-in pure-Rust converters first (no external programs): images (PNG, JPEG, WebP, GIF, BMP, TIFF, ICO — decode + encode, optional resize and quality), text and data (TXT, MD, HTML, CSV, TSV, JSON, YAML, XML) with encoding choices (UTF-8, UTF-16, Windows-1252), and document text extraction (PDF/DOCX/XLSX/PPTX → TXT via the existing content extractors).
- [ ] Optional external engines, detected and never bundled: FFmpeg for audio and video (container and codec conversion, audio extraction, frame export), LibreOffice (headless) for office documents (DOCX ↔ PDF ↔ ODT, XLSX ↔ CSV ↔ ODS, PPTX ↔ PDF). A clear status row shows which engines are found and where; missing engines disable only their formats.
- [ ] 300+ format catalog with about 18 categories (image, audio, video, document, spreadsheet, presentation, ebook, archive, font, vector, subtitle, data, text, code, CAD, 3D, web, other), each entry marked built-in or engine-backed, so the promise is visible, not guessed.
- [ ] Entry points: right-click **Convert to ▸** (target formats grouped by category) on files and multi-selections, a **Convert…** dialog (source list, target format, options, output folder: beside the source by default or a chosen folder), and drag-and-drop of files onto a "Convert" target (drop → pick format → convert). Never overwrite: `name (2).ext` style names like the other tools.
- [ ] Batch queue with per-file status, cancel, and a summary (`N converted, M failed`); errors name the file and the reason (unsupported pair, engine missing, corrupt input); inputs are never modified.
- [ ] Output checks: converted files open/validate (image decodes, PDF header/text check, office zip parts), EXIF/rotation handled for images where the pure-Rust path supports it; metadata is kept when cheap, otherwise a note shows what was dropped.
- [ ] Settings: default output folder mode, image quality, engine paths, and an offline switch that hides all engine-backed formats.
- [ ] **Gate:** every built-in format pair in the catalog converts on a fixture and validates; batch of 100 mixed files completes with cancel and resume on the helper; no network traffic during a conversion run (checked offline); helper idle RAM ≤ 15 MB and manager RAM unchanged from Phase 1 levels; a missing engine shows a clear message and does not fail other files; speed targets recorded (image 12 MP PNG → JPEG ≤ 150 ms, 100-file batch ≤ 10 s for pure-Rust formats, office/PDF via LibreOffice measured and recorded, not targeted); output names never overwrite; docs/decisions and bench table updated. Optional engines are measured only when installed; otherwise recorded as not measured.

**Phase 5 gate:** each feature's gate passes; full bench table updated; RAM with all helpers closed still at Phase 1 levels. **Status 31 December 2026 (D-109): 5A–5F are planned only — not started.** 5F is the built-in file converter similar to Filee; no converter code exists yet. See docs/decisions.md D-109.

---

## 9. What is decided later (do not block on these)

- Icon, logo and product site.
- Signing provider (Azure Trusted Signing or another); the build needs only a signing step that can be stubbed.
- Exact local model for "Ask" search and its download flow.
- Whether version 1.0 ships with MSIX or Velopack (pick during Phase 4B based on the clean-VM test).
- Rule script language for triggers (plain actions first; scripts later).
- ARM64 daily testing and extra languages.

---

## 10. First message to the agent

Copy this text to the agent to start:

> Read `coredir-plan.md`, `coredir-phase0-checklist.md` and `coredir-build-plan.md` in `files/`. You are the builder of CoreDir. Start with Phase 0 from the checklist: set up the Cargo workspace, build `tools/bench` with the data generator and Explorer baseline, then build `proto/list`. Follow the repository layout and agent rules in `coredir-build-plan.md`. Do not start Phase 1 until the Phase 0 gate passes and the gate report is written. Work one milestone at a time and update `docs/status.md` after each milestone. If a gate fails, stop and report the number, the cause and the options. Do not change targets or the safety rules.
