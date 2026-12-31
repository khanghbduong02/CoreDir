# CoreDir Phase 1C report

Date: 25 December 2026
Verdict: **PASS**

Phase 1C (navigation) is built and passes its gate on the test PC: tabs, dual pane, sidebar, address bar, per-tab history (Back / Forward / Up) and refresh. Work stopped at the 1C gate; Phase 1D (shell look and feel) is not started.

## Test PC

- CPU: Intel Core i9-14900KF (24 cores, 32 threads)
- RAM: 32 GB
- Disks: Patriot P400L 2000GB NVMe (holds `D:\CoreDir`), 2 × Micron 5400 480GB
- OS: Microsoft Windows 11 Home, build 26300.10251 (26H2), en-US, display scaling 125%
- Toolchain: rustc 1.100.1, `stable-x86_64-pc-windows-gnu`, release profile
- CoreDir under test: `coredir 0.1.0` (`apps/coredir`, `coredir-ui 0.1.0`)

## Gate 1C (median of 5 runs)

| Gate | Measured | Min–max | Target | Result |
|---|---|---|---|---|
| Empty window private memory (`empty-window/private_ws_mb`) | **12.52 MB** | 12.32–12.53 MB | ≤ 22 MB | PASS |
| One extra tab on 100,000 rows (`tab-extra-ram/tab_delta_mb`) | **0.25 MB** | 0.231–0.246 MB | ≤ 2 MB | PASS |
| 9 extra tabs open on 100,000 rows (`tabs-open-9/tabs_open_ms`) | **20.71 ms** | 20.12–23.09 ms | ≤ 200 ms | PASS |
| 50 open/close tab cycles, memory growth (`tab-cycles-50/memory_growth_mb`) | **0.43 MB** | 0.359–0.500 MB | ≤ 2 MB | PASS |

`coredir-bench gate --phase 1c` exit code: 0. Raw runs: `bench-results/phase1c-runs.csv` (145 rows, 29 metrics × 5 runs, recorded from the final binary after the review pass). Generated table: `bench-results/phase1c-core.md`. Gate output: `bench-results/phase1c-gate.txt`.

Method (`tools/bench/src/scenarios.rs`, `PHASE1C`):

- **empty-window**: `coredir.exe --stdio` helper (Direct2D ready, settings loaded, sidebar filled, one blank tab); private memory sampled from outside the process 400 ms after the `ready` line. Visible rows: 37 (1600 × 1000 DIP window, sidebar on).
- **tab-extra-ram**: helper opens `data/100k` (100,000 rows verified); private memory sampled; `TAB new` sent (the reply must show `tabs_open` 2 with 100,000 rows); memory sampled again 250 ms later. The new tab opens on the same folder and sort as the active tab, so the rows are shared, not read again.
- **tabs-open-9**: helper opens `data/100k`, then 9 × `TAB new`; `tabs_open_ms` is the sum of the 9 round trips (command write to the `status` line sent after the painted frame); the last reply must show `tabs_open` 10.
- **tab-cycles-50**: helper starts on a blank tab; 50 × { `TAB new`, `OPEN data/100k` (100,000 rows verified), `TAB close` }; after each close the reply must show `tabs_open` 1, state `none`, rows 0. Private memory sampled before the first cycle and 500 ms after the last close.

## Other measurements (median of 5 runs)

| Scenario | Metric | Median | Min–max |
|---|---|---:|---:|
| empty-window | private_commit_mb | 65.90 MB | 64.80–66.60 |
| empty-window | working_set_mb (private + shared) | 45.56 MB | 45.36–45.58 |
| empty-window | renderer_d2d (1 = Direct2D active) | 1 | 1–1 |
| empty-window | tabs_open / visible_rows | 1 / 37 | exact |
| tab-extra-ram | private_ws_mb before / after `TAB new` | 18.46 / 18.71 MB | 18.21–18.55 / 18.45–18.78 |
| tab-extra-ram | tab_new_wall_ms (`TAB new` round trip) | 2.62 ms | 2.50–4.35 |
| tab-extra-ram | tabs_open / rows / painted_rows | 2 / 100,000 / 37 | exact |
| tabs-open-9 | tab_new_ms_max (slowest of the 9) | 2.86 ms | 2.55–4.10 |
| tabs-open-9 | tabs_delta_mb (private memory after 9 extra tabs) | 0.246 MB | 0.246–0.375 |
| tabs-open-9 | tabs_open / rows / painted_rows / visible_rows | 10 / 100,000 / 37 / 37 | exact |
| tab-cycles-50 | private_ws_mb before / after the cycles | 12.48 / 12.90 MB | 12.29–12.54 / 12.70–13.04 |
| tab-cycles-50 | cycles_ms (150 commands incl. 50 × 100k opens) | 1106.84 ms | 1088.33–1124.20 |
| tab-cycles-50 | private_commit_mb after the cycles | 66.29 MB | 65.23–66.79 |
| tab-cycles-50 | tabs_open / rows / state (0 = back on the blank tab) | 1 / 0 / 0 | exact |

Notes:

- "Private memory" is the private working set (Task Manager "Memory" column), sampled from outside the process.
- The 50 cycles took ~1.11 s: about 22 ms per cycle, of which a 100,000-row folder load is ~18–20 ms warm (1B). `painted_rows` stayed at 37 (visible rows only) in every scenario.
- The 9-tab time is tab creation plus a painted frame per tab on a folder that is already loaded. A new tab on a folder that is not loaded costs a normal open (~18–25 ms warm for 100k, 1B).

## What was built

- **`crates/coredir-core`**: `path::breadcrumbs` (display path → crumb labels and targets; `C:\` root handling) and `path::last_component` (default tab title), both with tests. 24 tests.
- **`crates/coredir-ui`**:
  - `workspace.rs`: `Tab` (folder, sort, top, custom title, back and forward history; `navigate_to`, `back`, `forward`, `up`, `default_title` / `display_title`), `Tabs` (new, duplicate, select, step, move, rename, close → `CloseResult`; history cap 50), `Recent` (cap 30; `suggest` returns at most 8: path-prefix first, then leaf-name prefix, then contains; newest first within each group), `TextEdit` and `AddressEdit` (cursor, selection, suggestion index, complete / accept).
  - `sidebar.rs`: `Sidebar` (visible, pins, drives, `drives_open`), `SidebarData`, `SidebarPin`, `SidebarDrive`, `apply`.
  - `layout.rs`: pane layout for single and dual pane, 210 DIP sidebar, sidebar rows (24 DIP) and hit test, `tab_boxes` (measured titles, × close box, + button), `crumb_boxes` (with `…` ellipsis when too long), address edit and suggestion geometry, `address_box`, adaptive column widths (the detail columns shrink towards their minimum widths in a narrow pane so the Name column keeps at least 150 DIP; wide panes keep the 1B widths).
  - `list.rs`: `reset_view`, `reset_none`, `restore_keep` with `KeepSel` (capture and remap selection, focus and anchor by name after a refresh), `restore_top`.
  - `scene.rs`: multi-pane scene — notice banner, sidebar (Quick Access header, pins, `▾ This PC`, drives with free space, Network, Recycle Bin), and per pane: tab strip (active tab with accent line, titles, ×, +), address bar (breadcrumbs with `›` separators and `…`, or edit box with suggestion list), column header, rows, scrollbar, status bar.
  - `gdi.rs`: centered text (`Align::Center`) and `TextMeasure` (DPI-aware width measure used by the layout). `d2d.rs`: centered text format. `theme.rs`: `Accent`. `format.rs`: `fmt_free` (compact drive free space). `sys.rs`: `load_sidebar_data` (Quick Access known folders; drives via `GetLogicalDrives` / `GetDriveTypeW` / `GetDiskFreeSpaceExW` with free-space text) on the settings worker; returns a memory sample too.
  - 37 tests.
- **`apps/coredir`** (`coredir.exe`, `app.rs`):
  - Panes and tabs: `Vec<Pane>` (1 or 2); each `Pane` owns one `ListState`, its `Tabs`, layout, tab boxes, crumbs, address edit, rename edit and scrollbar drag. `Tab` keeps folder, sort, scroll top, title and history; the rows stay in the pane's one list. Same-folder tab switch reuses the loaded arena, a sort difference re-sorts on the worker, a folder difference opens the folder with the tab's saved top. Dual pane (F8), focus (`Tab`, `PANE left|right`), sidebar (F4), address bar (Ctrl+L), Back / Forward / Up (Alt+Left / Right / Up), refresh (F5, Ctrl+R).
  - Mouse: tab click, tab ×, +, tab drag reorder (press, move, release), double-click tab to rename; breadcrumb click navigates, click on the right 140 DIP of the address bar edits, suggestion click commits, click elsewhere cancels the edit and handles the click; sidebar clicks (This PC collapse/expand, drives and pins navigate, Network / Recycle Bin open the shell folder through `ShellExecuteW`); header sorting, row selection, scrollbar, wheel, marquee per pane. A plain list click releases the mouse capture on button up; tab drags and marquees do too.
  - Keyboard: the 1B keys plus Ctrl+T, Ctrl+W, Ctrl+D, Ctrl+F2, Ctrl+R, Ctrl+L, Ctrl+Tab / Ctrl+Shift+Tab, Ctrl+PgDn / Ctrl+PgUp (Shift moves the tab), Ctrl+1..9, F8, F4, F5, Tab (dual pane), Alt+Left/Right/Up; Backspace = Back, Left arrow = parent folder. Address editor (typing, Left/Right/Home/End, Up/Down/Tab suggestions, Ctrl+A select all, Enter, Esc) and tab rename editor (opens with the title selected; Enter commits, Esc cancels).
  - Helper JSON: `ready` adds `sidebar`, `tabs_open`; `status` adds `address_editing`, `address_text`, `address_suggestions`, `address_suggestion_sel`, `renaming`, `rename_text`, `recent`, `sidebar_items[{kind,label,detail,path}]`, `panes[{focused,folder,state,top,selected,active_tab,address_editing,renaming,tabs[...]}]`. The active tab's `top` and `sort` follow the live list. New commands: `TAB new|dup|close|next|prev|select N|move A B|rename [text]`, `PANE toggle|on|off|left|right`, `NAV back|forward|up`, `REFRESH`, `SIDEBAR [on|off|toggle]`, `ADDRESS`.
  - 2 tests.
- **`tools/bench`**: `PHASE1C` scenarios (`empty-window`, `tab-extra-ram`, `tabs-open-9`, `tab-cycles-50`), `run --phase 1c` and `gate --phase 1c` (now the defaults for run and gate), gate limits `EMPTY_RAM_LIMIT_MB` 22, `TAB_DELTA_LIMIT_MB` 2.0, `TABS_OPEN_9_LIMIT_MS` 200.0, `TAB_CYCLES_GROWTH_LIMIT_MB` 2.0, `evaluate_phase1c` / `cmd_gate_phase1c`, report table selection for 1C, `list` prints PHASE1C. 9 tests.
- Tests: `cargo test --release --workspace` → 78 tests pass (core 24, fs 6, ui 37, app 2, bench 9).

## How the 1C deliverables were checked

| Item | Check | Result |
|---|---|---|
| Tabs: new, close, rename, reorder, duplicate; each tab keeps folder, sort and scroll, not a copy of the rows | e2e helper checks 13–33, 65–66; `workspace.rs` unit tests; bench `tab-extra-ram` (0.25 MB for an extra tab on 100,000 rows) | PASS: new tab inherits folder and sort at top 0 while the old tab keeps its top; duplicate copies folder, top, title and history; `TAB move 3 1` keeps the moved tab active; rename editor commits; closing the last tab gives a blank tab; drag reorder moves tab 0 to the end |
| Dual pane toggled with one key; each pane has its own tab strip | e2e checks 34–42 (`PANE on/right/left/off`); posted F8 to the interactive window (dual-pane captures below) | PASS: 2 panes, focus stays on the left pane (active pane 1) after toggle on; the right pane starts on the focused tab's folder and sort; panes list, refresh and navigate independently; toggle off drops the right pane |
| Sidebar: Quick Access pins, drives with free space, network, Recycle Bin, This PC, collapsible | e2e checks 4, 43–50 (`SIDEBAR off/on/toggle`, posted clicks on This PC and a drive); screenshots | PASS: items header, pin ×4, this_pc, drive ×3 with path `X:\` and detail ending in " free", network, recycle_bin; click on This PC collapses and expands the drives; click on a drive navigates to its root |
| Address bar: breadcrumb path, editable (Ctrl+L / click right end / `ADDRESS`), autocomplete | e2e checks 51–58 (typing `data` through posted key-down messages translated to characters, then Down, Tab, Esc, Enter); layout unit tests (`crumb_boxes`, ellipsis); screenshots | PASS: edit starts with the full path selected; typing replaces the selection and filters the suggestion list; Down selects, Tab completes, Esc cancels, Enter navigates to the typed folder (empty folder, 0 rows) |
| Back / Forward / Up with history per tab; Alt+Left, Alt+Right, Alt+Up | e2e checks 19–24, 41 (helper `NAV back|forward|up`); `workspace.rs` tests | PASS: OPEN pushes the old folder to Back; back → 1k, forward → 10k, up → `data` (6 rows); `TAB dup` copies the history; up in the left pane changes only that pane |
| F5 refresh, Ctrl+R; refresh keeps the selection where the name still exists | e2e checks 40, 60–62 (`REFRESH` after Down ×2, SCROLL 100; refresh+sort and error+sort races); `list.rs` `KeepSel` unit tests | PASS: refresh keeps top 100 and the selected row (selected_count 1) on the 1k folder; refresh + immediate sort keeps the selection; an open error + immediate sort keeps the error state |
| Gate 1C numbers | `coredir-bench run --target coredir --phase 1c --out bench-results/phase1c-runs.csv --runs 5`, then `gate --phase 1c`, then `report` | 145 rows, gate exit 0 PASS, report 29 metrics |
| 1B / 1A gates not regressed | saved CSVs re-gated; fresh 5-run 1B and 1A runs on the final binary (temp CSV, saved evidence files unchanged) | `gate --phase 0/1a/1b` on saved CSVs: exit 0 PASS. Final binary: 1B gate PASS (warm 18.63 ms, cold 22.71 ms, RAM 18.45 MB, 37 painted rows and 37 max), 1A gate PASS (idle 12.48 MB, CPU 0.00%, cold empty open 8.46 ms) |
| Visible UI | interactive window captures (full window, single and dual pane, GDI and Direct2D paths), viewed | see Visual checks |
| Clean exit | helper `QUIT`; interactive `WM_CLOSE`; process list | exit code 0 both ways, no leftover `coredir.exe` |

### E2E helper run (final binary, 71/71 PASS)

`coredir.exe --stdio` on the repository test data (`data/1k`, `data/10k`, `data/empty`), driven by a PowerShell script kept outside the repo (posted keys, characters and mouse messages in DIPs; `STATUS` after each step):

- start: `ready` (renderer d2d, tabs_open 1, sidebar on, 37 visible rows); helper window found
- list: `OPEN data\1k` (1000 rows, 37 painted); `SCROLL 100`; STATUS tab top follows the live list; `SORT size desc`; STATUS tab sort and top follow the live list; `TAB rename Work`
- tabs: `TAB new` (2 tabs, active 1, reuses folder and sort, top 0, old tab keeps its top, default title, no history); `OPEN data\10k`; `NAV back` → 1k, forward set; `NAV forward` → 10k; `NAV up` → `data` (6 rows); `TAB dup` (3 tabs, active 2, copies folder and history); `TAB move 3 1` (order `[data copy, 1k, data]`, active tab stays on the moved tab); `TAB select 2` restores 1k at its saved top; `TAB rename` opens the inline editor (title selected), posted `Work notes` + Enter commits, default title unchanged; `TAB select 1` → data copy; `TAB close` → 1k remains with its custom title; `TAB close` → one tab (data original); `TAB close` on the last tab → blank tab, title `New tab`
- dual pane: `PANE on` (2 panes, focus stays left); right pane starts on the left tab's folder; `PANE right` focuses pane 2; `OPEN data\empty` in the right pane; panes independent; `PANE left` focuses pane 1; `REFRESH` left; `NAV up` in the left pane only; `PANE off` drops the right pane
- sidebar: item kinds header, pin, this_pc, drive, network, recycle_bin; drive path `X:\`, detail ends in " free"; `SIDEBAR off/on`, toggle twice; posted click on This PC collapses the drives, second click expands them; posted click on the first drive navigates to its root (ready, `can_back` true)
- address bar: `ADDRESS` enters edit (text = current path, suggestions shown); typing `data` as four key-down/key-up pairs (the characters come from `TranslateMessage`, the real key path) gives the text `data`; suggestions filter; Down selects suggestion 0; Tab completes the text; Esc cancels; `ADDRESS`, typed path, Enter → navigates to that folder (empty, 0 rows); reopened and cancelled
- list: Down ×2 selects 1 row; `SCROLL 100` then `REFRESH` keeps top 100 and 1 selected; pipelined `REFRESH` + `SORT size desc` ends ready on 1k with the selection kept; pipelined `OPEN README.md` + `SORT name asc` ends in state error with the Windows error text; `RESIZE 800x400` → 12 visible rows; `RESIZE 1600x1000` → 37
- drag: tabs `[1k, 10k, 10k copy]` active 2; posted mouse press on tab 0 (x 235 DIP), move to x 520 DIP, release → order `[10k, 10k, 1k]` with the dragged tab active (index 2)
- exit: helper `QUIT` → exit code 0; interactive window created, title `CoreDir - D:\CoreDir\data\1k`; a posted plain click on a list row leaves no mouse capture (`GetGUIThreadInfo` `hwndCapture` = 0); `WM_CLOSE` → exit code 0

### Visual checks (full-window captures, 125% DPI)

Interactive `coredir.exe` on a 13-item temp folder (5 folders incl. `Annual Meeting Notes 2026`, 8 files), captured from outside with a DPI-aware `GetWindowRect` + `PrintWindow(hwnd, hdc, PW_RENDERFULLCONTENT=2)` and viewed: window 1414 × 947 px, client area 1100 × 720 DIP (1375 × 900 px). The GDI captures use `COREDIR_UI_GDI=1`, the default captures use Direct2D. F8 was posted to the window for the dual-pane captures.

- Single pane (GDI and Direct2D): title bar `CoreDir - <folder>` with the standard window buttons; sidebar `Quick Access` with `Desktop`, `Downloads`, `Documents`, `Pictures`, `▾ This PC`, `Local Disk (C:) 414 GB free`, `New Volume (D:) 374 GB free`, `New Volume (E:) 894 GB free`, `Network`, `Recycle Bin`; tab strip with the active tab `demo` (accent line on top, `×`) and `+`; breadcrumbs `C: › Users › sugar › AppData › Local › Temp › shot2 › demo`; header `Name ▲ | Type | Size | Modified`; folders first, then files with type text, right-aligned sizes and modified dates; status bar `13 items` (left) and `1-13 of 13  |  GDI 120% DPI` or `Direct2D 120% DPI` (right); vertical scrollbar present (all rows fit).
- Dual pane after F8 (GDI and Direct2D): two panes of equal width, each with its own tab strip (active `demo` with accent line, `×`, `+`), its own breadcrumbs, its own header and list, its own status bar; sidebar only on the left. At 1100 DIP both panes show all four columns (`Name | Type | Size | Modified`): the adaptive widths give Name 150 DIP and the detail columns 67 / 63 / 111 DIP, so type text, sizes (`1 B`) and dates (`2026-12-24 20:01`) fit.
- The long folder name is 25 characters: in the dual pane the GDI capture shows `Annual Meeting Notes 20...` (GDI text trimming adds the ellipsis) and the Direct2D capture shows `Annual Meeting Notes 202` (DirectWrite clips at the column edge; no ellipsis). Names that fit the column are never clipped in either path.
- **Defect found and fixed while viewing:** in the first Direct2D capture the drive detail touched the drive label (`New Volume (D:)373.78 GB free`) while the GDI capture had a gap — DirectWrite draws the text wider than GDI measures it. Fix: compact free-space text in `format.rs` (`fmt_free`: `414 GB free`, `41.6 GB free`, `2.0 TB free`). The captures above show a clear gap in both renderers.
- **Correction:** the first 1C captures were taken by a DPI-unaware script (1131 × 758 px, a virtualized crop of the upper left 81 % of the window), so the right edge and the status bar were not in those images, and the report first said the right pane's columns were clipped by the window edge. The DPI-aware full-window captures above replace that; the dual-pane clipping claim was wrong.
- The Direct2D captures draw text with DirectWrite metrics (the overlap that only the first Direct2D capture had, and the missing ellipsis), so they contain the Direct2D frame, not only the GDI first frame. The DXGI desktop present on an occluded session window (1B limitation) is unchanged: confirm the on-screen present on a PC with a visible desktop before Phase 1 ships.

## Hardening after the review pass

An independent review of the Phase 1C work reproduced three defects and found a layout roughness; they were fixed in the final build, and the gate, e2e and capture evidence above were re-recorded on the fixed binary.

- **Address editor `a` key (real bug).** `on_key_down` routed every key to the address editor before reading modifiers, and the editor's `VK_A` branch set select-all without checking Ctrl, so a plain `a` selected the whole path and the following character wiped it. Fixed: `address_key` receives Ctrl and selects all only for Ctrl+A. Covered now by the e2e check that types `data` through key-down/key-up messages and `TranslateMessage`.
- **Mouse capture left held after a plain list click.** `WM_LBUTTONUP` released the capture only when a tab press or a marquee was active, so a plain click on a row kept the capture. Fixed: `end_press` also counts the pending list press (`drag`). Covered by the e2e `GetGUIThreadInfo` check.
- **Sort racing a folder load.** When the sort changed while an open was running, the stale-sort branch re-queued the sort and dropped the open's error and the refresh selection (`keep`). Fixed: a failed open is applied with its error instead of being re-sorted; `restore_top` and `keep` wait for the sort result and are applied after it. Covered by the two e2e race checks.
- **Narrow-pane columns.** In a dual pane at 1100 DIP the Name column was ~80 DIP and names were clipped mid-word. Fixed: `layout::columns_in` shrinks the detail columns towards minimum widths so Name keeps at least 150 DIP; wide panes keep the 1B widths (unit test updated).
- **STATUS tab values.** `panes[].tabs[].top` / `sort` for the active tab were snapshots that lagged SCROLL and SORT; they now follow the live list while a folder is loaded.
- **Dead code removed:** a no-op `if` in `status_json`, unused `changed` bindings, the unused `Sidebar.loaded` field, a duplicated `VK_F2` condition.
- **Docs corrected:** the visual-check section, the capture method (DPI-aware, full window, 1414 × 947 px) and the dual-pane column statement (D-051).
- **Not changed (parked):** split `apps/coredir/src/app.rs` (~3,200 lines); merge the two pending-reply paths (`finish_pending` and `PaintPending`) and avoid the double paint on a list result; a shared JSON writer; DirectWrite ellipsis for clipped cells; the helper protocol stays lock-step (one command, wait for its reply — a second command sent while a reply is pending replaces it; an unrecognized command is ignored without a reply).

## Notes and limitations

1. **Modifier keys were not sent as real OS input.** Posted key messages carry no Ctrl/Alt/Shift state, so Ctrl+T/W/D/F2/R/L/A, Ctrl+Tab, Ctrl+Shift+Tab, Ctrl+PgUp/PgDn, Ctrl+Shift+PgUp/PgDn, Ctrl+1..9 and Alt+Left/Right/Up are not in the e2e run. They are covered by the helper equivalents (`TAB`, `PANE`, `NAV`, `REFRESH`, `ADDRESS`, `SIDEBAR`), the `TAB move` / `PANE` checks and the `workspace.rs` / `layout.rs` unit tests. Keys without a modifier (F8, F4, F5, Tab, Esc, Enter, arrows), typed characters (translated from key-down messages), posted mouse clicks, tab drag and sidebar clicks were exercised e2e. Real pointer and keyboard input on screen stays untested on this PC for the 1B foreground reason.
2. **Sidebar clicks on pins, Network and Recycle Bin were not e2e-tested.** This PC, drives and the item list were tested. A Network or Recycle Bin click queues `ShellExecuteW` on `shell:NetworkPlacesFolder` / `shell:RecycleBinFolder` (opens a shell window), so it was left out of the scripted run; pins use the same `navigate_to` path as drives.
3. **Address suggestions come from the session's recent folders**, not from a disk index: `Recent::suggest` ranks path prefix, then leaf name prefix, then contains, newest first, at most 8 rows; the recent list is not saved between runs. Autocomplete from the name index is Phase 2.
4. **The 9-tab metric** is 9 × `TAB new` on an already loaded 100,000-row folder (rows shared): 20.71 ms is tab creation and a painted frame per tab. A tab on another folder reads that folder (warm 100k open ~18–25 ms, 1B).
5. **37 visible rows instead of 39.** The tab strip and address bar take about 48 DIP above the list, so the 1600 × 1000 DIP bench window shows 37 rows with the sidebar on; still inside the 1B gate range 30..50. The 1B gate passes on the final binary with 37 painted rows.
6. **Session state is not persisted.** Tabs, pane layout, sidebar visibility, `This PC` collapse state and recent folders live for one run; settings stay `version`, `theme`, `folders_first`.
7. **Pins are fixed:** Desktop, Downloads, Documents, Pictures from the shell known folders. User-chosen pins are not in 1C scope.
8. **Long names in a narrow pane.** In Direct2D a name longer than the Name column is clipped at the column edge without an ellipsis (the GDI path adds `...`). With the adaptive columns the Name column is 150 DIP in a dual pane at 1100 DIP and 1236 DIP at 1600 DIP single pane, so this only affects long names in narrow panes.
9. **`apps/coredir/src/app.rs` is still one file** (~3,200 lines); the split parked in 1B is not done. `run --phase` and `gate --phase` now default to `1c`; `1a`, `1b` and saved `0` CSVs still work.
10. **The helper protocol is lock-step.** Send one command and read its reply before the next; a pipelined second command replaces a pending reply, and an unrecognized command line is ignored. The two race checks use pipelining on purpose and account for the single immediate reply.
11. **A posted mouse message on this PC is scaled by Windows** (125% DPI), so the e2e script posts DIP coordinates directly; the app converts back to DIPs. Not an app issue, recorded for the next test script.

## Reproduce

From the repository root (Git Bash on this PC):

```bash
export PATH="$HOME/.cargo/bin:$PATH"
cargo build --release --workspace
cargo test --release --workspace

# Gate 1C: 5 runs of empty-window, tab-extra-ram, tabs-open-9, tab-cycles-50
./target/release/coredir-bench.exe run --target coredir --phase 1c --out bench-results/phase1c-runs.csv --runs 5
./target/release/coredir-bench.exe gate --phase 1c --csv bench-results/phase1c-runs.csv
./target/release/coredir-bench.exe report --csv bench-results/phase1c-runs.csv --out bench-results/phase1c-core.md --title "CoreDir Phase 1C benchmark results"

# Earlier phases still gate on their saved CSVs
./target/release/coredir-bench.exe gate --phase 1b --csv bench-results/phase1b-runs.csv
./target/release/coredir-bench.exe gate --phase 1a --csv bench-results/phase1a-runs.csv
./target/release/coredir-bench.exe gate --phase 0 --csv bench-results/phase0-core-runs.csv

# Interactive window (Direct2D; add COREDIR_UI_GDI=1 for the GDI path)
./target/release/coredir.exe data/1k
```
