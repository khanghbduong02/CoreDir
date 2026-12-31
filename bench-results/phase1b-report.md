# CoreDir Phase 1B report

Date: 24 December 2026
Verdict: **PASS**

Phase 1B (the file list) is built and passes its gate on the test PC. Work stopped at the 1B gate; Phase 1C is not started.

## Test PC

- CPU: Intel Core i9-14900KF (24 cores, 32 threads)
- RAM: 32 GB
- Disks: Patriot P400L 2000GB NVMe (holds `D:\CoreDir`), 2 × Micron 5400 480GB
- OS: Microsoft Windows 11 Home, build 26300.10251 (26H2), en-US, display scaling 125%
- Toolchain: rustc 1.100.1, `stable-x86_64-pc-windows-gnu`, release profile
- CoreDir under test: `coredir 0.1.0` (`apps/coredir`, `coredir-ui 0.1.0`)

## Gate 1B (median of 5 runs)

| Gate | Measured | Min–max | Target | Result |
|---|---|---|---|---|
| 100,000 files open, warm (`open-100k-warm/open_ms`) | **24.86 ms** | 24.63–25.29 ms | ≤ 70 ms | PASS |
| 100,000 files open, cold (`open-100k-cold/open_ms`) | **30.45 ms** | 29.63–30.53 ms | ≤ 160 ms | PASS |
| Private memory, 100,000 rows (`ram-100k/private_ws_mb`) | **18.04 MB** | 17.99–18.24 MB | ≤ 35 MB | PASS |
| Painted rows per frame, scroll (`scroll-100k/painted_rows`) | **39 rows** | 39–39 | 30..50 rows | PASS |
| Max painted rows in a session (`scroll-100k/max_painted_rows`) | **39 rows** | 39–39 | ≤ 50 rows | PASS |

`coredir-bench gate --phase 1b` exit code: 0. Raw runs: `bench-results/phase1b-runs.csv` (230 rows, 5 runs of 4 scenarios, recorded from the final binary after the review pass). Each 100k runner fails the run when an open reply does not show 100,000 rows with `error` null (`check_100k`), so a short or failed listing cannot pass a gate check. Generated table: `bench-results/phase1b-core.md`. Gate output: `bench-results/phase1b-gate.txt`.

## Other measurements (median of 5 runs)

| Scenario | Metric | Median | Min–max |
|---|---|---:|---:|
| open-100k-warm | read_ms (IOCP worker, `NtQueryDirectoryFile`) | 19.96 ms | 19.68–20.26 |
| open-100k-warm | sort_ms (natural name sort, folders first) | 2.23 ms | 2.18–2.35 |
| open-100k-warm | frame_ms (first list frame, Direct2D) | 1.76 ms | 1.67–1.83 |
| open-100k-warm | arena_mb (names + rows + index list) | 7.625 MB | 7.625–7.625 |
| open-100k-warm | private_ws_mb (300 ms after open and scroll) | 18.09 MB | 17.86–18.18 |
| open-100k-warm | private_commit_mb | 73.46 MB | 72.66–74.02 |
| open-100k-warm | scroll_frame_ms (max of the 2 scroll frames) | 1.47 ms | 1.45–1.54 |
| open-100k-warm | top_row_mid / top_row_last (`SCROLL 50000` / `999999`) | 50000 / 99961 | exact |
| open-100k-warm | selected_count after open and scroll | 0 | 0–0 |
| open-100k-cold | open_ms (`main()` entry to the frame with the rows) | 30.45 ms | 29.63–30.53 |
| open-100k-cold | frame_ms (that frame, GDI first frame) | 2.77 ms | 2.73–2.88 |
| open-100k-cold | read_ms / sort_ms | 21.72 / 2.32 ms | 21.08–21.88 / 2.31–2.35 |
| open-100k-cold | private_ws_mb right after the first list frame | 9.06 MB | 8.90–9.23 |
| open-100k-cold | private_commit_mb right after the first list frame | 12.37 MB | 12.34–12.63 |
| open-100k-cold | wall_ms (process spawn to metric line) | 36.67 ms | 36.62–36.85 |
| ram-100k | working_set_mb (private + shared) | 50.91 MB | 50.83–51.10 |
| ram-100k | private_commit_mb | 73.51 MB | 72.23–74.07 |
| ram-100k | renderer_d2d (1 = Direct2D active) | 1 | 1–1 |
| scroll-100k | frame_ms (max of the two scroll frames) | 1.50 ms | 1.41–1.53 |
| scroll-100k | frame_ms_first (scroll to row 50,000) | 1.46 ms | 1.41–1.53 |
| scroll-100k | frame_ms_last (scroll to the last page) | 1.44 ms | 1.40–1.53 |
| scroll-100k | open_ms (helper OPEN) | 24.89 ms | 24.86–25.18 |

Notes:

- "Private memory" is the private working set (Task Manager "Memory" column), sampled from outside the process 400 ms after the rows are listed (`ram-100k`).
- Warm = a `--stdio` helper with Direct2D already active; `open_ms` runs from the `OPEN` command to the reply sent right after the painted frame. Cold = a new `coredir.exe --bench --folder data\100k` process; `open_ms` runs from `main()` entry to the frame that paints the folder rows. That first list frame is painted by GDI while Direct2D initializes on a worker thread (`renderer_d2d` = 0 for the cold frame); the handoff paints one Direct2D frame when the backend message arrives (~150 ms, outside `open_ms`).
- The painted-rows counter is in the helper JSON lines (`painted_rows` for the last frame in `ready`, `STATUS`, the `open` and `scroll` replies and the cold metric; `max_painted_rows` for the session high in the `open` reply and `STATUS`) and in the trace line for each frame (`frame N (d2d) 1.44 ms rows 39`). In every run of every scenario it stayed at 39, the visible-row count of the 1600 × 1000 DIP bench window, including the scroll to row 50,000 and to the last page (top row 99,961).
- The cold `open_ms` breaks down as ~4.7 ms from `main()` to the folder request, ~21–23 ms folder read, ~2.3 ms sort and a ~2.8 ms GDI frame; Direct2D creation on the worker does not enter the number (see the trace below).

## Cold-start trace (one run, 100k folder)

`(sleep 1) | COREDIR_UI_TRACE=1 ./target/release/coredir.exe --bench --folder data/100k` (one run; stdin kept open so the bench does not close the window early):

```
[trace]     2.57 ms  window created
[trace]     2.80 ms  settings + crash notice read (worker)
[trace]     4.66 ms  open requested: D:\CoreDir\data\100k
[trace]    11.03 ms  frame 1 (gdi) 3.06 ms  rows 0
[trace]    11.10 ms  first frame (gdi) presented
[trace]    12.35 ms  settings + notice applied
[trace]    12.85 ms  frame 2 (gdi) 0.19 ms  rows 0
[trace]    28.59 ms  list ready: 100000 rows (read 22.55 ms, sort 2.31 ms)
[trace]    31.45 ms  frame 3 (gdi) 2.83 ms  rows 39
{"event":"metric","kind":"cold","rows":100000,"ms":31.464,"frame_ms":2.831,"painted_rows":39,"visible_rows":39,"dpi":120.0,"frames":3,"renderer":"gdi","read_ms":22.554,"sort_ms":2.315,"error":null,...}
[trace]   150.55 ms  Direct2D backend ready
[trace]   156.91 ms  frame 4 (d2d) 6.31 ms  rows 39
```

The window shows the empty list shell at ~11 ms, the 100,000 rows at ~31 ms (GDI frame 3), and Direct2D takes over at ~157 ms (frame 4). The GDI list frame stays on screen until the Direct2D frame replaces it; the `cold` metric line is printed at the 31.45 ms frame.

## What was built

- **`crates/coredir-core`**:
  - `natural_cmp` (case-insensitive natural order: digit runs compare by value, leading zeros ignored, `file2` before `file10`; ties by raw bytes) and `cmp_ext` (ASCII-case-insensitive extension compare); `SortKey::Type` compares extension then natural name, so `.TXT` and `.txt` are one type group.
  - `settings.rs`: `folders_first` bool (default true).
  - Arena and index-list sort unchanged from Phase 0 (`Vec<u32>` order, 32-byte rows, UTF-8 names).
- **`crates/coredir-fs`**:
  - `listing.rs`: `ListPool` worker pool (2 threads) on a private I/O completion port. One asynchronous `NtQueryDirectoryFile(FileDirectoryInformation)` stream per request (1 MB read buffer, ~8,000 entries per buffer) fills the arena with names, attributes, sizes and last-write times in one pass; the file is opened with `CreateFileW` (`FILE_LIST_DIRECTORY`, `FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OVERLAPPED`). Results come back as `ListDone { generation, opened, arena, error, read_ms, sort_ms, sort }`; the worker sorts the index list itself (`arena.sort`) so the UI thread only swaps the finished arena in. Requests carry a generation; a result whose sort spec is older than the current one is re-sorted on the worker instead of being shown.
- **`crates/coredir-ui`**:
  - `scene.rs`: shared draw scene (rects, text runs, roles) built once per frame and drawn by either renderer, so GDI and Direct2D draw the same picture.
  - `list.rs`: list state — load state (`None / Loading / Sorting / Ready / Error`), top row, selection (`Vec<u32>` sorted row indexes), focus, anchor, keyboard movement, Shift range, type-to-select (800 ms prefix buffer), marquee band, status-bar text.
  - `format.rs`: size (`10 B`, `1.2 KB`, …), type (`File folder`, `TXT File`, `File`), local modified date.
  - `layout.rs`: header/row/status/notice geometry and column rectangles and header hit-testing.
  - `d2d.rs`: `D2D1_PRESENT_OPTIONS_IMMEDIATELY` so `EndDraw` does not wait for VSync (D-034); `gdi.rs` draws the same scene for the first frame and fallback.
- **`apps/coredir`** (`coredir.exe`):
  - File list window: details view with `Name / Type / Size / Modified` columns, header-click sorting (same column toggles, new column ascending, ▲/▼), vertical scrollbar, mouse wheel, click / Ctrl+click / Shift+click / marquee / Ctrl+A selection, arrows / PageUp / PageDown / Home / End (Shift extends) / type-to-select / Enter / Backspace / Escape, double-click opens, status bar item count, selected count and total size.
  - Helper commands `OPEN`, `SCROLL`, `SORT name|size|date|type [asc|desc]`, `FOLDERS first|off`, `RESIZE WxH`, `DISMISS`, `STATUS`, `QUIT`; JSON `ready`, `open`, `scroll`, `cold` and `status` lines with the painted-rows counters.
  - Message loop on the raw app pointer (no `&mut App` across `DispatchMessageW`, D-039); trace lines to stderr or `COREDIR_UI_TRACE_FILE` (D-038).
- **`tools/bench`**: `PHASE1B` scenarios (`open-100k-warm`, `open-100k-cold`, `ram-100k`, `scroll-100k`), `run/gate/report --phase 1b`, `run --phase 1b` as default, Phase 1A scenarios kept, Phase 0 scenarios retired (`run --phase 0` exits 2 with a message; saved CSVs still gate and render).
- **`proto/list` deleted** (D-037, executes D-021).
- Tests: `cargo test --release --workspace` → 58 tests pass (core 22, fs 6, ui 18, app 4, bench 8).

## How the 1B deliverables were checked

| Item | Check | Result |
|---|---|---|
| `coredir-core`: flat arena, natural sort | unit tests (`natural_cmp`, `cmp_ext`, type sort, folders first) | 22 core tests pass; type sort groups `.TXT`/`.txt` together (`type_sort_ignores_extension_case`) |
| `coredir-fs`: listing on the IOCP worker pool | 4 `listing.rs` tests against real temp folders + 100k helper runs | 6 fs tests pass; warm 100k read 19.96 ms, sort 2.23 ms on the worker; cold 21.72 ms |
| Names + attributes, then sizes and dates | single-pass read: `FileDirectoryInformation` returns name, attributes, size and last-write time together; UI-level two-stage: worker never blocks the UI, `Reading folder...` / old frame kept while `Sorting`, only visible rows formatted | warm `open_ms` 24.86 ms includes read + sort + frame; cold first frame is GDI; no UI stall (D-029) |
| Sort name / size / date / type; folders-first option; 32-bit index list on worker | helper `SORT` / `FOLDERS` + header clicks (e2e); unit tests | e2e: `SORT name`, header name desc/asc, type asc, size asc/desc, date, `FOLDERS off` (alpha.txt, Beta.TXT, Docs, file2.txt, file10.txt) and `FOLDERS first`; 100k sort 2.23 ms; order is a `Vec<u32>` (4 B per row, arena 7.625 MB with 100k names) |
| Details view (multi-column) | screenshot; e2e header hit-tests | `Name ▲ / Type / Size / Modified` columns, values aligned right for Size/Modified; grid and columns views deferred to 1D (D-032) |
| Selection: click, Ctrl+click, Shift+click, marquee, Ctrl+A | e2e helper: plain click (1 selected), click on empty body clears, marquee drag selects 3 rows / 42 B; unit tests: Ctrl+click toggle, Shift+click up/down from anchor, empty click, `select_all`, marquee with Ctrl adds to the press-time selection | plain click and marquee PASS e2e. **Ctrl+click, Shift+click, Ctrl+A, Shift+arrow and Ctrl+marquee were not sent as real OS key input**: the test driver could not activate the window on this PC (`foreground_unavailable`; Windows kept foreground on another window), and posted messages cannot carry modifier state. They are covered by `coredir-ui/src/list.rs` unit tests (`click`, `nav` with Shift, `select_all`, `select_band` with Ctrl) only |
| Keyboard: arrows, PageUp/Down, Home/End, type-to-select, Enter, Backspace | e2e helper: Down, Down+Up, End/Home, PageDown/PageUp, type `b` (Beta.TXT), type `file1` (file10.txt), Enter opens `Docs`, Backspace returns, double-click opens `Docs` | PASS (28/28 e2e checks on the final binary) |
| Status bar: item count, selected count, total size | e2e STATUS + screenshots; unit tests (`status_bar_counts_and_sizes`, `one_item_is_singular`) | `7 items`, `7 items  |  1 selected  |  10 B`, `3 selected | 42 B`; singular `1 item` in unit test |
| Gate 1B numbers | `coredir-bench run --target coredir --phase 1b --out bench-results/phase1b-runs.csv --runs 5`, then `gate --phase 1b --csv …`, then `report …` | 230 rows, gate exit 0 PASS, report 46 metrics |
| Painted-rows counter in debug logs | trace line per frame + helper JSON; 100k scroll runs | `rows 39` on every list frame; `painted_rows` 39 and `max_painted_rows` 39 in all 5 scroll runs |
| 1A gate not regressed | saved CSVs re-gated; one 1A run on the 1B binary | `gate --phase 0 --csv bench-results/phase0-core-runs.csv` exit 0 PASS; `gate --phase 1a --csv bench-results/phase1a-runs.csv` exit 0 PASS; 1B build: idle private_ws 12.32 MB, cpu 0.00%, renderer d2d, cold empty open 10.29 ms |
| Phase 0 scenario retirement | `run --phase 0` | exit 2, message "Phase 0 scenarios are retired: proto-list was removed in Phase 1B; the saved results are in bench-results/phase0-*" |
| Mouse wheel and scrollbar | helper on `data\1k` (1,000 files, 39 visible, max top row 961): posted `WM_MOUSEWHEEL` (−120 ×2, then +120) and `WM_VSCROLL` (`SB_LINEDOWN` ×2, `SB_PAGEDOWN`, `SB_BOTTOM`, `SB_TOP`, `SB_LINEUP` at top), STATUS after each | open top 0 / 39 painted; wheel down ×2 → top 6; wheel up ×1 → top 3; line down ×2 → 5; page down → 44; bottom → 961 (39 painted); top → 0; line up at top stays 0; clean exit 0 |
| Clean exit | helper `QUIT` exit code 0; interactive window `WM_CLOSE` | no leftover `coredir.exe` process; `%LOCALAPPDATA%\CoreDir` has no `crash.log` |

### E2E helper run (final binary, 28/28 PASS)

`coredir.exe --stdio` on a 6-item temp folder (`Docs/`, `alpha.txt` 10 B, `Beta.TXT` 30 B, `file2.txt` 2 B, `file10.txt` 10 B, `notes.md` 0 B; 52 B total), driven by a PowerShell script kept outside the repo:

- open: 6 rows, `state=ready`, `painted_rows=6`; top names `Docs, alpha.txt, Beta.TXT, file2.txt, file10.txt` (natural order, folders first)
- click row → 1 selected / 2 B; click empty body → 0 selected
- arrows (Down, Up), End/Home, PageUp/PageDown (top row returns to 0)
- type-select `b` → Beta.TXT (30 B); type `file1` → file10.txt (10 B)
- Enter on `Docs` opens it (1 row: `inner.txt`); Backspace goes back (6 rows); double-click on `Docs` opens it
- header clicks: Name desc (`Docs, notes.md, file10.txt, file2.txt, Beta.TXT`), Name asc, Type asc (`Docs, notes.md, alpha.txt, Beta.TXT, file2.txt`), Size asc (`Docs, notes.md, file2.txt, alpha.txt, file10.txt`), Size desc (`Docs, Beta.TXT, alpha.txt, file10.txt, file2.txt`), Date (ready, 6 rows)
- helper commands: `SORT name`, `FOLDERS off` (`alpha.txt, Beta.TXT, Docs, file2.txt, file10.txt`), `FOLDERS first`, `SORT size desc` (`Docs, Beta.TXT, alpha.txt, file10.txt, file2.txt`)
- marquee drag over three file rows → 3 selected / 42 B
- `RESIZE 800x400` → 14 visible rows; back → 39
- GDI fallback helper (`COREDIR_UI_GDI=1`): open + click → 1 selected / 2 B; arrow key → 1 selected, 6 painted rows
- interactive window: title `CoreDir - <folder>`; `WM_CLOSE` → exit code 0
- helper `QUIT` → exit code 0

### Visual checks (window screenshots, 125% DPI)

- Interactive window, light theme, 7-item folder (`Docs`, `Zeta`, `alpha.txt` 10 B, `Beta.TXT` 30 B, `file2.txt` 2 B, `file10.txt` 10 B, `notes.md` 0 B) on the **GDI path** (`COREDIR_UI_GDI=1`), screenshot viewed: title `CoreDir - <folder>`; header `Name ▲ | Type | Size | Modified`; folders first (`Docs`, `Zeta`, `File folder`); type column `TXT File` for `.txt`/`.TXT`, `MD File` for `.md`; sizes right-aligned; modified `2026-12-24 17:03`; status bar `7 items` (left) and `GDI fallback - 125% DPI` (right); scrollbar present but disabled (all rows fit).
- After a plain click on `alpha.txt` (same window), screenshot viewed: `alpha.txt` row highlighted in the selection color, status bar `7 items  |  1 selected  |  10 B`.
- **The Direct2D-presented pixels were not viewed on this PC.** The test session's windows are reported occluded to DXGI: `ID2D1HwndRenderTarget::CheckWindowState` returned `D2D1_WINDOW_STATE_OCCLUDED` after `EndDraw` in every interactive launch, including a topmost window, and a desktop screen capture (`CopyFromScreen`) returned only the wallpaper. For an occluded window DXGI skips the present while `EndDraw` still returns S_OK, so `PrintWindow` of the Direct2D window shows the earlier GDI frame (and the off-screen helper window captures as blank). Direct2D's layout comes from the same `Scene` that GDI drew in the screenshots above; for Direct2D itself this phase verified `EndDraw` success, `renderer_d2d` = 1 with `d2d_error` null, frame times of 1.4–3 ms, and all helper/e2e checks. **Check the Direct2D pixels on a PC with a visible desktop before Phase 1 ships.**
- This also means the 1A statement "screenshot viewed, Direct2D active" showed the same GDI first frame; the status bar text read `GDI fallback - 125% DPI` in it. The layout is shared, so the check still covered layout, not Direct2D's present.

## Notes and limitations

1. **One-pass read instead of the plan's two-pass metadata split.** `NtQueryDirectoryFile(FileDirectoryInformation)` delivers names, attributes, sizes and dates in the same buffer, so the arena is complete after one pass (~20 ms for 100k). The two-stage behavior lives at the UI level (worker off the UI thread, `Reading folder...` state, old frame kept while sorting, only visible rows formatted per frame). A name-only first pass is parked as an idea if slow media ever needs it (D-029).
2. **Direct2D present is not visually verified here** (see Visual checks). Code path: `D2D1_PRESENT_OPTIONS_IMMEDIATELY` (D-034); `EndDraw` blocking measured with both settings (default 24–45 ms, immediate 1–4 ms).
3. **Ctrl/Shift modifiers were not e2e-tested.** Real modifier clicks and keys need foreground input, which the test driver could not deliver on this PC. Unit tests cover the selection logic; the app glue reads `GetKeyState(VK_CONTROL/VK_SHIFT)` in `on_lbutton_down` / `on_key_down` and `VK_A` with Ctrl in `on_key_down`.
4. **Other views out of scope for 1B:** grid and columns views are deferred to 1D (D-032). No tabs, sidebar, address bar, icons or refresh (F5) yet — those are 1C/1D. Enter / double-click on a file calls `ShellExecuteW("open")`.
5. **IOCP details that cost time and are recorded in D-029:** a new port must be created with `CreateIoCompletionPort(INVALID_HANDLE_VALUE, HANDLE::default(), 0, 0)` (a null `FileHandle` fails with error 6 on this PC); `NtQueryDirectoryFile` posts a completion packet only with a non-NULL `ApcContext`; `GetQueuedCompletionStatus` returning FALSE with a non-NULL overlapped pointer is a failed or warning-status packet that still belongs to a job.
6. **Sorting while a sort is running:** a new sort request bumps the generation; a finished result with an older spec is re-sorted on the worker rather than shown, and results of older generations are dropped. Header clicks never wait for a reply; the `SORT` / `FOLDERS` helper commands reply with STATUS after the sorted frame.
7. **Cold `open_ms` does not include the Direct2D handoff** (~150 ms). The handoff paints one Direct2D frame synchronously; the GDI list frame stays on screen until then.
8. **`run --phase 0` no longer runs** (exit 2, retired message). Saved Phase 0/1A evidence files are unchanged and still pass `gate --phase 0` / `gate --phase 1a` / `report`.
9. **`COREDIR_UI_TRACE_FILE=<path>`** writes the trace to a file (GUI app without a console); `COREDIR_UI_TRACE=1` still writes to stderr.
10. **Mouse wheel and scrollbar were checked with posted messages, not real pointer input** (the helper check in the table above; `WM_MOUSEWHEEL` and `WM_VSCROLL` sent with `PostMessage`). Real wheel/scrollbar dragging on screen was not exercised on this PC for the same foreground reason as the modifier keys.

## Hardening after the review pass

An independent review of the Phase 1B work found the gaps below; the worthwhile ones were fixed in the final build without changing the gate numbers.

- **Window procedure borrows.** The normal-message match no longer holds one `&mut App` across the whole match: every arm borrows the app through the stored pointer for one statement only, and `SetFocus`, `SetWindowPos` and `UpdateWindow` sit outside those borrows. `WM_LBUTTONUP` takes the press state (`end_press`) before `ReleaseCapture`, because `ReleaseCapture` sends `WM_CAPTURECHANGED` synchronously and that re-enters the window procedure (D-039).
- **Bench runners fail on a short or failed listing.** `check_100k` makes `open-100k-warm`, `open-100k-cold`, `ram-100k` and `scroll-100k` return a run error when `rows` is not 100,000 or `error` is not null, so an empty or failed open can no longer record a small `open_ms`/memory and pass warm, cold or RAM checks (unit test `check_100k_requires_full_listing_and_no_error`).
- **`select_all` sets the anchor to the focus row**, so a Shift+click after Ctrl+A extends from the focus instead of a stale anchor (unit test updated).
- **Doc corrections:** folder open uses `CreateFileW` (not `NtCreateFile`); an empty folder ends with `STATUS_NO_MORE_FILES` or zero bytes returned (no special `STATUS_NO_SUCH_FILE` case); the painted-rows counters are listed per JSON line; the scroll `frame_ms` is the max of the two scroll frames and `frame_ms_first` / `frame_ms_last` are separate rows; the type-select description matches the code (typing the same letter inside 800 ms extends the prefix instead of cycling).
- **Not changed (follow-ups, parked in `docs/ideas.md`):** split `apps/coredir/src/app.rs` into smaller modules; deduplicate the bench phase machinery (three gate printers, `PHASE0` metadata table, version-prefix filter); the plan's two-stage metadata read stays a single `FileDirectoryInformation` pass at the UI's two-stage display (D-029, an owner decision if the name-only first pass is wanted); the type-select repeat-letter behavior stays as documented; `open-100k-warm` still re-measures the two scroll frames that `scroll-100k` owns.

## Reproduce

From the repository root (Git Bash on this PC):

```bash
export PATH="$HOME/.cargo/bin:$PATH"
cargo build --release --workspace
cargo test --release --workspace

# Gate 1B: 5 runs of open-100k-warm, open-100k-cold, ram-100k, scroll-100k
./target/release/coredir-bench.exe run --target coredir --phase 1b --out bench-results/phase1b-runs.csv --runs 5
./target/release/coredir-bench.exe gate --phase 1b --csv bench-results/phase1b-runs.csv
./target/release/coredir-bench.exe report --csv bench-results/phase1b-runs.csv --out bench-results/phase1b-core.md --title "CoreDir Phase 1B benchmark results"

# Trace a cold 100k open to a file, then read it
COREDIR_UI_TRACE_FILE="$TEMP/coredir-trace.txt" ./target/release/coredir.exe --bench --folder data/100k
cat "$TEMP/coredir-trace.txt"

# GDI list window with a folder (no Direct2D)
COREDIR_UI_GDI=1 ./target/release/coredir.exe data/1k
```
