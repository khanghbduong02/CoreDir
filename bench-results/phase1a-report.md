# CoreDir Phase 1A report

Date: 24 December 2026
Verdict: **PASS**

Phase 1A (App skeleton) builds and passes its gate on the test PC. Phase 1B (the file list) is not started.

## Test PC

- CPU: Intel Core i9-14900KF (24 cores, 32 threads)
- RAM: 32 GB
- Disks: Patriot P400L 2000GB NVMe (holds `D:\CoreDir`), 2 × Micron 5400 480GB
- OS: Microsoft Windows 11 Home, build 26300.10251 (26H2), en-US, display scaling 125%
- Toolchain: rustc 1.100.1, `stable-x86_64-pc-windows-gnu`, release profile
- CoreDir under test: `coredir 0.1.0` (`apps/coredir`, `coredir-ui 0.1.0`)

## Gate 1A (median of 5 runs)

| Gate | Measured | Min–max | Target | Result |
|---|---|---|---|---|
| Empty window private memory (`idle-empty/private_ws_mb`) | **12.25 MB** | 12.05–12.28 MB | ≤ 22 MB | PASS |
| Cold empty open (`open-empty-cold/open_ms`) | **6.66 ms** | 6.44–6.91 ms | ≤ 120 ms | PASS |
| Idle CPU, empty window (`idle-empty/cpu_pct`, 2 s) | **0.00%** | 0.00–0.78% (four runs 0.00%) | 0% | PASS |

`coredir-bench gate --phase 1a` exit code: 0. Raw runs: `bench-results/phase1a-runs.csv` (70 rows). Generated table: `bench-results/phase1a-core.md`. Gate output: `bench-results/phase1a-gate.txt`.

## Other measurements (median of 5 runs)

| Scenario | Metric | Median | Min–max |
|---|---|---:|---:|
| idle-empty | private_commit_mb | 65.45 MB | 64.71–66.08 |
| idle-empty | working_set_mb (private + shared) | 44.60 MB | 44.43–44.65 |
| idle-empty | d2d_init_ms (`main()` entry to Direct2D target ready) | 134.48 ms | 131.19–147.25 |
| idle-empty | renderer_d2d (1 = Direct2D active) | 1 | 1–1 |
| idle-empty | frames_before_ready | 3 (2 GDI + 1 Direct2D) | 3–3 |
| idle-empty | visible_rows (1600 × 1000 DIPs) | 39 | 39–39 |
| open-empty-cold | wall_ms (process spawn to metric line) | 12.95 ms | 12.60–13.96 |
| open-empty-cold | frame_ms (first frame paint, GDI) | 3.13 ms | 3.00–3.21 |
| open-empty-cold | private_ws_mb (right after first frame, before Direct2D allocates) | 1.34 MB | 1.32–1.38 |
| open-empty-cold | private_commit_mb (right after first frame) | 1.97 MB | 1.90–2.03 |

Notes:

- "Private memory" is the private working set (Task Manager "Memory" column), sampled from outside the process.
- The gated memory number is the idle empty window **after** Direct2D is ready. The cold `private_ws_mb` row is sampled right after the GDI first frame and does not include Direct2D yet.
- `open_ms` runs from `main()` entry to the first frame presented. The first frame is painted with GDI while the Direct2D/DirectWrite target is created on a worker thread.
- This CSV is from the final binary, after the review fixes below. Bench/helper windows open just outside the visible desktop (D-027), so pointer input on the PC cannot land in a measurement. One idle-empty run (run 2) read 0.78% CPU: a single Direct2D/DXGI runtime thread used one 15.6 ms tick during the idle sample and no frame was painted (frames stayed 3). The same tick appears with an on-screen window (1 of 15 runs), so it is not caused by off-screen placement; the 5-run median is 0.00%.

## Cold-start trace

`COREDIR_UI_TRACE=1` on a `--stdio` start (one run):

```
[trace]     2.57 ms  window created
[trace]     2.85 ms  settings + crash notice read (worker)
[trace]     7.23 ms  frame 1 (gdi) 2.95 ms
[trace]     7.26 ms  first frame (gdi) presented
[trace]     7.40 ms  settings + notice applied
[trace]     7.73 ms  frame 2 (gdi) 0.17 ms
[trace]   151.97 ms  Direct2D backend ready
[trace]   155.28 ms  frame 3 (d2d) 3.24 ms
```

The Phase 0 prototype spent ~140 ms in `CreateHwndRenderTarget` before the window could show anything. In Phase 1A the window and its GDI first frame are up in ~7 ms, and Direct2D takes over in the background at ~130–150 ms (250–270 ms when the PC is busy). The worker, not the first frame, pays that cost. For the Phase 1B cold 100k target (≤ 160 ms), the list must be painted by GDI while Direct2D initializes, then handed over (decision D-023).

## What was built

- **`crates/coredir-core`** (no UI, no Win32 calls; uses `std` file I/O for settings and crash log):
  - `settings.rs`: flat TOML subset (`version`, `theme = "light" | "dark"`), defaults, atomic default-file creation, unit tests.
  - `crash.rs`: panic hook writes a small `crash.log`; `take_notice` reads a short summary and renames the file to `crash.last.log`.
  - `time.rs`: UTC timestamp helper (pure arithmetic).
- **`crates/coredir-ui`**:
  - `theme.rs`: light/dark color tokens including the notice banner.
  - `layout.rs`: DIP layout (header, rows, notice, status, columns).
  - `gdi.rs`: GDI fallback renderer (header, list body, notice banner, status bar).
  - `d2d.rs`: Direct2D/DirectWrite renderer; target created by a worker thread on a multithreaded factory, recreate on resize/DPI change, device loss drops the target and the app falls back to GDI.
  - `window.rs`: per-monitor DPI v2 awareness, class registration, window creation, DIP client sizing.
  - `sys.rs`: private memory query.
- **`apps/coredir`** (`coredir.exe`, GUI subsystem):
  - One Win32 window (`PER_MONITOR_AWARE_V2`), `WM_DPICHANGED` suggested-rect handling, `WM_SIZE` recreate, `WM_PAINT` dispatch; minimized windows keep their target and skip painting.
  - First frame painted with GDI; Direct2D worker handoff through a channel + `WM_APP_BACKEND`.
  - Settings and crash-notice worker; theme applied when it arrives; no splash screen.
  - Crash notice banner; click or `DISMISS` removes it.
  - Single instance: named mutex + `WM_COPYDATA` folder forwarding.
  - Modes: interactive, `--bench` (cold first-frame metric), `--stdio` (bench helper: `STATUS`, `RESIZE WxH`, `DISMISS`, `QUIT`).
- **`tools/bench`**: `PHASE1A` scenario table (`idle-empty`, `open-empty-cold`), `run --phase 1a`, `gate --phase 1a`, `--app` path; `report` shows gates for both phases. Phase 0 scenarios still run against `proto-list.exe` (decision D-021).
- Tests: `cargo test --workspace` → 30 tests pass (core 15, fs 4, ui 3, bench 6, app 2; doc/empty suites listed as 0).

## How the 1A deliverables were checked

| Item | Check | Result |
|---|---|---|
| Workspace with `coredir-core`, `coredir-fs`, `coredir-ui`, `apps/coredir` | `cargo build --release --workspace`, `cargo test --workspace` | clean release build, 30 tests pass |
| One Win32 window, per-monitor DPI v2 | window at 125% DPI; 1600 × 1000 DIP bench client = 39 visible rows; screenshot viewed (1A build; drawing code unchanged in the cleanup) | title bar, header (Name / Size / Modified), body, status bar drawn at 125%; `WM_DPICHANGED` handler compiles but was **not** exercised on a mixed-DPI multi-monitor setup |
| Direct2D + DirectWrite target, recreate on resize | `--stdio`: `RESIZE 900x600`, `RESIZE 1100x720`; STATUS after each (final build) | renderer `d2d`, one new frame per resize (`d2d_frames` 1 → 2 → 3), visible rows 22 then 27, `d2d_error` null |
| GDI fallback for the list | `COREDIR_UI_GDI=1` helper: resize and STATUS (final build); screenshots viewed on the earlier build (same layout) | renderer `gdi`, one new frame per resize (`gdi_frames` 2 → 3), visible rows 22 then 27, status bar shows "GDI fallback - 125% DPI" |
| Cold empty open ≤ 120 ms | `open-empty-cold` × 5 via `--bench` | 6.66 ms median |
| Empty window ≤ 22 MB private | `idle-empty` × 5 via `--stdio` helper after Direct2D + settings are ready | 12.25 MB median |
| Idle CPU 0% | `idle-empty`: 2 s CPU sample after 700 ms settle | 0.00% median (four runs 0.00%, one run 0.78% from a Direct2D runtime-thread tick; see notes) |
| Minimized window stays idle | PowerShell: `--stdio` helper, `ShowWindow(SW_MINIMIZE)`, STATUS twice, `ShowWindow(SW_RESTORE)`, STATUS (final build) | frames stayed 3 while minimized (no painting); restore added one Direct2D frame (`frames` 4, `d2d_frames` 2, rows 39, `d2d_error` null); helper exited cleanly |
| Off-screen helper measures the same as on-screen | temporary patch to open the helper at the interactive position (80, 60); 5 runs each, same build and code | medians within noise: empty private memory 12.25 vs 12.18 MB, cold open 7.15 vs 7.68 ms, Direct2D ready 140 vs 139 ms; 3 frames, 39 rows, renderer `d2d` in every run; idle CPU median 0.00% in both. The 0.78% runtime-thread tick appeared in both setups (see notes) |
| Closed stdout on a command reply | PowerShell: close the helper's stdout read end after `ready`, send `STATUS` (final build) | helper exited with code 0, no leftover process, no `crash.log` |
| Settings `%APPDATA%\CoreDir\settings.toml`, defaults, worker load | first start created `version = 1`, `theme = "light"`; edited to `"dark"` → ready JSON `theme: "dark"`; restored to `"light"` | works; invalid/unknown values covered by unit tests |
| Crash log + next-start notice | unit test: panic hook writes `crash.log` with thread, message, location; e2e: fake `crash.log` → next start `ready.notice = true`, banner screenshot viewed, `crash.log` renamed to `crash.last.log`; second start `notice = false`; click and `DISMISS` clear the banner; bench runs leave `crash.log` in place, the next interactive start consumes it (checked on the 1A build; this code did not change in the cleanup) | works |
| Single instance | PowerShell: start with `data\empty`, then start again with `data\10k` (checked on the 1A build; this code did not change in the cleanup) | second process exited in 24 ms with code 0; one process remained; title changed from `CoreDir - D:\CoreDir\data\empty` to `CoreDir - D:\CoreDir\data\10k`; window closed cleanly on `WM_CLOSE` |
| Bench scenarios `idle-empty`, `open-empty-cold` | `coredir-bench run --target coredir --phase 1a --out bench-results/phase1a-runs.csv --runs 5` | 70 rows, exit 0 |
| Gate command | `coredir-bench gate --phase 1a --csv bench-results/phase1a-runs.csv` | exit 0, PASS; wrong CSV gives exit 2 |

### Visual checks (window screenshots, 125% DPI)

- Light theme, folder `D:\CoreDir\data\empty` (1A build before the cleanup, Direct2D active; the drawing code did not change in the cleanup): title `CoreDir - D:\CoreDir\data\empty`, list header `Name / Size / Modified`, body shows the folder path and "The file list is added in Phase 1B.", status bar "0 items" and "Direct2D - 125% DPI".
- Crash notice: yellow banner at the top of the body with the panic summary, the `crash.last.log` path and "(click to dismiss)". A background click on the banner removed it and the empty-list text moved up.
- GDI fallback (`COREDIR_UI_GDI=1`, screenshot from the earlier build, same drawing code and layout): status bar "GDI fallback - 125% DPI".

The file list itself is not in Phase 1A. The window shows the shell: folder path in the title and body, column headers, status bar. The placeholder copy says the list arrives in Phase 1B.

## Hardening after the review pass

An independent review of the Phase 1A work found the gaps below; all were fixed in the final build and the gate was re-run on it. A second pass then reviewed those fixes with fresh eyes, simplified some of them, and re-ran the checks; the notes include what that pass changed.

- **`coredir.exe` is now a GUI-subsystem binary** (`#![windows_subsystem = "windows"]`), so launching it opens no console window. `--help`, `--bench` and `--stdio` still write to stdout when it is piped or redirected; checked with `file` (PE32+ GUI) and live runs of all three modes.
- **Stale Direct2D target on hand-off.** The render target is checked against the window's current client size and DPI when the worker hands it over (`D2dRenderer::sync_to_window`); if the window was resized or moved before that, the target is dropped and recreated on the next paint.
- **First Direct2D frame is painted synchronously** when the backend message arrives, before `ready` is printed. Earlier the swap waited for the next `WM_PAINT` and could land 1–2 s later inside the idle sample, which made the idle CPU sample fail intermittently (`frames_before_ready` is now 3: 2 GDI + 1 Direct2D). The second pass moved forced paints to `window::paint_now` (`InvalidateRect` + `UpdateWindow`), so the frame goes through `WM_PAINT` and consumes the update region; one request now gives exactly one frame (checked: `RESIZE` adds one frame, `STATUS` adds none; the old direct `GetDC` draw left the region invalid and could paint twice). `WM_APP_BACKEND` and the helper commands run with short reborrows because `UpdateWindow` re-enters the window procedure. `COREDIR_UI_TRACE=1` now also prints each frame's backend and paint time.
- **Minimized windows stay idle.** `WM_SIZE` with `SIZE_MINIMIZED` keeps the Direct2D target and skips painting until the window is restored. Checked live: with the helper minimized, two `STATUS` replies showed `frames` 3 (no new paint); restore produced exactly one Direct2D frame (frames 4, `d2d_frames` 2, rows 39, no error).
- **Bench/helper windows open just outside the virtual screen.** During the first re-run of the gate the PC was in active use: the pointer sat over the helper window, `WM_MOUSEMOVE` messages and a click on its title bar (which minimized it) made the idle CPU sample read 0.78–3.9% of one core. Off-screen placement removes that interference; the interactive window still opens at its normal position. **Equivalence check:** the same build was patched to open the helper at the interactive position and run 5 times on-screen and 5 times off-screen. Medians agree within run-to-run noise (empty private memory 12.25 vs 12.18 MB; cold open 7.15 vs 7.68 ms; Direct2D ready 140 vs 139 ms; working set 44.54 vs 44.46 MB), and every run on both sides painted 3 frames, showed 39 rows and used Direct2D. **One trait of the measurement:** in about 1 of 7 runs (on-screen and off-screen alike) a single Direct2D/DXGI runtime thread uses one 15.6 ms tick during the 2 s idle sample, which reads 0.78% for that run. Per-thread sampling showed a new process thread or a graphics-stack thread taking exactly 15.625 ms, with no frame painted (`frames` stayed 3); an on-screen run showed it too (1 of 15). The 5-run median stays 0.00% unless 3 runs hit it; the final gate had one such run.
- **Helpers never consume the crash notice.** Only an interactive launch reads `crash.log` and shows the banner; `--bench` and `--stdio` runs leave the file untouched (checked with a fake `crash.log`).
- **A stalled worker cannot hang the bench.** The bench waits with timeouts (30 s for `ready` and cold metrics, 60 s for command replies; 3 s for a closing helper to exit before it is killed) instead of blocking forever. The second pass removed the helper's 5 s readiness watchdog: that path was never tested, and it would have printed `ready` with GDI fallback as if the run were normal, hiding the stall. Now a stalled worker prints no `ready` and the run fails with a timeout error. This path was checked by reading the code only; no worker stall was simulated.
- **No `&mut App` across re-entrant Win32 calls.** `WM_CLOSE`, `WM_DESTROY` and `WM_ERASEBKGND` are handled before any state borrow. Helper commands are now posted as one window message each (`WM_APP_STATUS`, `WM_APP_RESIZE` with width in `wParam` and height in `lParam`, `WM_APP_DISMISS`; `QUIT` and end of input post `WM_CLOSE`), so the global command queue, mutex and raw-pointer command loop are gone. Each command branch uses short reborrows around `SetWindowPos`/`UpdateWindow`; checked with `STATUS`, `RESIZE`, `DISMISS` and `QUIT` runs in both renderers.
- **All helper JSON writes quit on a closed pipe**, not only the `ready` line: a failed write posts `WM_CLOSE`; closed stdin also closes the window. Checked on the final build: closing the stdout read end before `STATUS` makes the helper exit with code 0, and `--stdio < /dev/null` leaves no process and no `crash.log`. (A closed stdout alone, with stdin still open and no further command, cannot be noticed until the next write; the bench always sends `QUIT` and closes stdin.)
- **Smaller cleanups:** `wait_or_kill` is shared by graceful close and cold runs; the unreachable zero-size check in `on_size` is gone; `SendInit` no longer carries an always-`Some` option; the two scenario-list loops share one helper; test counts and comments that overstated "no OS calls" / "no allocation" / "appends" were corrected.

## Findings and notes for Phase 1B

1. **Empty window starts far below the 22 MB limit** (12.25 MB, 9.8 MB headroom) and the cold GDI first frame is 6.66 ms against a 120 ms limit.
2. **Direct2D becomes ready at ~134 ms** (131–147 ms in the final run; 250–270 ms when the PC is busy) — close to the 160 ms cold target for 100k files. The 1A design keeps it off the first-frame path; 1B must let the list paint with GDI and swap to Direct2D when the backend message arrives, without a blank frame.
3. **GDI fallback is a real path, not a stub.** It is used for the first frame(s) on every start and whenever Direct2D fails. The `COREDIR_UI_GDI=1` test hook forces it for checks.
4. **Writing to a closed stdout pipe must not panic.** A helper whose bench reader closed the pipe used to panic on `println!` and write `crash.log`; helper output now never panics, a failed write or closed stdin makes the helper quit, and bench waits have timeouts (D-028).
5. **`proto/list` is kept until 1B** so the Phase 0 scenarios stay runnable; it is not part of the product crates (D-021).
6. **DPI change path is untested on hardware.** `WM_DPICHANGED` uses the suggested window rectangle and recreates the Direct2D target; this PC only has one scaling (125%). Test on a mixed-DPI multi-monitor setup before the Phase 1 gate.
7. **Idle CPU can occasionally read 0.78%.** A single Direct2D/DXGI runtime thread uses one 15.6 ms tick during the 2 s sample in about 1 of 7 runs, on-screen and off-screen alike; no frame is painted. The 1A gate uses the median of 5 runs, so it tolerates up to two such runs; remember this if a later gate shows 0.78% and check the per-run rows before suspecting a repaint loop.

## Reproduce

From the repository root (Git Bash on this PC):

```bash
export PATH="$HOME/.cargo/bin:$PATH"
cargo build --release
cargo test --workspace
./target/release/coredir-bench.exe run --target coredir --phase 1a --out bench-results/phase1a-runs.csv --runs 5
./target/release/coredir-bench.exe gate --phase 1a --csv bench-results/phase1a-runs.csv
./target/release/coredir-bench.exe report --csv bench-results/phase1a-runs.csv --out bench-results/phase1a-core.md --title "CoreDir Phase 1A benchmark results"

# Trace a cold-ish start (window + worker + frame timings)
{ sleep 0.6; echo QUIT; } | COREDIR_UI_TRACE=1 ./target/release/coredir.exe --stdio

# Force the GDI fallback and resize the window
{ sleep 0.7; echo "RESIZE 900x600"; sleep 0.3; echo "RESIZE 1100x720"; sleep 0.3; echo QUIT; } | COREDIR_UI_GDI=1 ./target/release/coredir.exe --stdio

# Interactive window; a second launch sends its folder to the first
./target/release/coredir.exe data/empty
./target/release/coredir.exe data/10k
```
