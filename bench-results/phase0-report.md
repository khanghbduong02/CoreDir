# CoreDir Phase 0 report

Date: 24 December 2026
Verdict: **PASS**

Both Phase 0 exit gates pass on the test PC with room to spare. Phase 1 has not started.

## Test PC

- CPU: Intel Core i9-14900KF (24 cores, 32 threads)
- RAM: 32 GB
- Disks: Patriot P400L 2000GB NVMe (holds `D:\CoreDir`), 2 × Micron 5400 480GB
- GPU: NVIDIA GeForce RTX 5070 Ti (display scaling 125%)
- OS: Microsoft Windows 11 Home, build 26300.10251 (26H2), en-US
- Toolchain: rustc 1.100.1, `stable-x86_64-pc-windows-gnu`, release profile
- CoreDir under test: `proto-list 0.1.0` (Phase 0 throwaway prototype)

## Exit gate (median of 5 runs)

| Gate | Measured | Min–max | Target | Result |
|---|---|---|---|---|
| Warm open, 100,000 files (`open-100k-warm/open_ms`) | **32.71 ms** | 32.17–142.88 ms | ≤ 70 ms | PASS |
| Private memory, 100,000 rows (`ram-100k/private_ws_mb`) | **17.70 MB** | 17.61–17.77 MB | ≤ 35 MB full pass (≤ 50 MB pass with work) | FULL PASS |

Run 1 of this suite was 142.88 ms; it ran right after a rebuild (the new exe was not yet in the OS cache). Runs 2–5 were 32.17, 32.51, 32.71 and 38.17 ms. The gate uses the median of all 5 runs.

"Private memory" is the private working set (Task Manager "Memory" column), sampled from outside the process (`GetProcessMemoryInfo`, `PROCESS_MEMORY_COUNTERS_EX2.PrivateWorkingSetSize`).

## CoreDir prototype results (median of 5 runs)

| Scenario | Metric | Median | Min–max |
|---|---|---:|---|
| open-100k-warm | open_ms (read + fill + sort + scrollbar + first frame) | 32.71 ms | 32.17–142.88 |
| open-100k-warm | wall_ms (bench round trip) | 33.21 ms | 32.52–143.75 |
| open-100k-warm | painted_rows (of 39 visible) | 39 | 39–39 |
| open-100k-cold | open_ms (from `main()` to first frame) | 185.57 ms | 177.78–348.36 |
| open-100k-cold | wall_ms (process spawn to metric line) | 192.35 ms | 184.00–362.58 |
| open-100k-cold | private_ws_mb | 17.99 MB | 17.90–18.10 |
| ram-100k | private_ws_mb | 17.70 MB | 17.61–17.77 |
| ram-100k | private_commit_mb | 91.71 MB | 91.07–92.34 |
| ram-100k | working_set_mb (private + shared) | 49.69 MB | 49.62–49.79 |
| ram-100k | arena_mb (arena buffer capacity) | 7.625 MB | 7.625 |
| open-1k-warm | open_ms | 4.39 ms | 3.67–7.29 |
| open-10k-warm | open_ms | 5.86 ms | 5.26–12.16 |
| open-2k-photos-warm | open_ms | 5.08 ms | 4.05–8.82 |
| open-empty-warm | open_ms | 3.38 ms | 2.17–4.65 |
| open-empty-warm | private_ws_mb (empty list window) | 11.87 MB | 11.83–11.93 |
| scroll-synthetic-100k | frame_ms (max of scroll to row 50,000 and to the last page) | 3.74 ms | 3.52–3.93 |
| scroll-synthetic-100k | painted_rows per scroll frame | 39 | 39–39 |
| scroll-synthetic-100k | top_row_last (first visible row on the last page) | 99,961 | 99,961 (= 100,000 − 39) |
| scroll-synthetic-100k | synthetic_open_ms (fill 100k + sort + first frame) | 27.94 ms | 26.40–28.64 |
| idle-cpu-100k | cpu_pct over 2 s idle (% of one core) | 0.00% | 0.00–0.00 |
| idle-cpu-100k | private_ws_mb | 17.71 MB | 17.60–17.87 |

The cold scenario also had its slowest run right after the rebuild (348.36 ms); the other four runs were 177.78, 183.38, 185.57 and 201.84 ms.

Raw runs: `bench-results/phase0-core-runs.csv` (280 rows). Generated table with notes: `bench-results/phase0-core.md`.

Memory budget check against the plan's 35 MB target:

| Part | Plan budget | Phase 0 measured |
|---|---:|---:|
| Process with an empty list window (runtime, window, Direct2D/DirectWrite) | 8 MB (window, drawing, input) | 11.87 MB |
| File list for 100k rows (delta over the empty window) | 9 MB | 5.83 MB (17.70 − 11.87); arena capacity 7.63 MB (rows 4.0 MB, names 3.1 MB, order 0.5 MB) |
| Icons, thumbnails, shell integration, search index, spare | 18 MB | not built yet |
| **Total with 100,000 rows** | **35 MB** | **17.70 MB** (17.30 MB headroom) |

## Baseline: File Explorer on the same PC (median of 5 runs)

`explorer.exe` 10.0.26100.10068. Method: `Shell.Application.Open(folder)` opens a new window; "ready" is when UI Automation sees the expected item count in the status bar; memory is `explorer.exe` private working set 200 ms later.

| Scenario | Explorer open_ms | Explorer private_ws_mb | CoreDir proto open_ms | CoreDir proto private_ws_mb |
|---|---:|---:|---:|---:|
| open-empty | 370.00 ms | 164.10 MB | 3.38 ms (warm) | 11.87 MB |
| open-1k | 414.81 ms | 167.34 MB | 4.39 ms (warm) | 11.94 MB |
| open-10k | 417.02 ms | 174.62 MB | 5.86 ms (warm) | 12.90 MB |
| open-100k | 534.10 ms | 191.98 MB | 32.71 ms (warm) | 17.65–17.70 MB |
| open-2k-photos | 442.88 ms | 170.72 MB | 5.08 ms (warm) | 12.04 MB |

Caveats:

- Explorer runs inside one long-lived `explorer.exe` process (taskbar, desktop, all windows), so its memory includes the whole shell and drifts up across the 5 runs (100k run range 176.8–212.1 MB). The open times are the direct comparison; memory shows the order of magnitude.
- The Explorer open time includes the script's UI Automation polling and status-bar update; it is a black-box, end-to-end number.
- CoreDir numbers are warm (helper in background). The cold 100k open is 185.57 ms, still 2.9× faster than Explorer's warm 100k open on this PC.

Raw runs: `bench-results/phase0-baseline.csv` (77 rows). Generated table: `bench-results/phase0-baseline.md`.

### rustyfiles and Files

Neither app is installed on this PC, so no numbers were taken. The baseline CSV carries `status/installed = 0` rows for both. This is an open item for the four-app comparison table, not a Phase 0 gate item (the gate is defined on CoreDir's own numbers). See `docs/status.md`.

## Findings to carry into Phase 1

1. **The flat arena and virtual list meet the targets with margin.** 100k rows cost 7.6 MB of arena, 39 painted rows per frame regardless of list size, and a scroll-and-paint frame to the last page takes under 4 ms.
2. **Cold start is limited by Direct2D device creation, not by the list.** `COREDIR_PROTO_TRACE=1` on a cold 100k open (one traced run):

   ```
   [trace]     0.19 ms  D2D1CreateFactory done
   [trace]     0.29 ms  DWriteCreateFactory done
   [trace]     2.22 ms  window created
   [trace]   142.89 ms  App::new (text formats + render target + brushes) done
   [trace]   181.72 ms  initial folder read + sort done
   [trace]   188.11 ms  first frame presented
   ```

   The first `CreateHwndRenderTarget` takes ~140 ms on this PC; the folder read is 24.6 ms, the sort 1.4 ms, the first paint 4.5 ms. The Phase 1B cold target (≤ 160 ms) therefore needs the window and a GDI first frame to appear before the D2D device is created (or device creation on a worker thread), as the plan's GDI fallback intends. Warmed up, the same open takes about 33 ms.
3. **Read and sort are cheap.** `FindFirstFileExW(FindExInfoBasic, FIND_FIRST_EX_LARGE_FETCH)` reads 100,000 entries in ~24.6 ms warm; the index-list sort takes ~1.4 ms. A worker pool is still needed in Phase 1B to keep the window responsive on slow or cold media.
4. **Empty-window baseline is 11.87 MB private working set**, so the Phase 1A target (≤ 22 MB) has 10.1 MB of room for the real app before icons, shell integration and settings load.

## What was built

- Workspace: `crates/coredir-core` (arena, sort, path building; 9 tests), `crates/coredir-fs` (directory read; 4 tests), `tools/bench` (`coredir-bench`; 5 tests), `proto/list` (`proto-list`, throwaway).
- `coredir-bench` commands: `gen`, `list`, `run`, `baseline`, `report`, `gate`.
- Bench-results files: `phase0-core-runs.csv`, `phase0-baseline.csv`, `phase0-core.md`, `phase0-baseline.md`, `phase0-gate.txt`, `phase0-report.md`.

## Reproduce

From the repository root (Git Bash on this PC):

```bash
export PATH="$HOME/.cargo/bin:$PATH"
cargo build --release
./target/release/coredir-bench.exe gen
./target/release/coredir-bench.exe run --target coredir --out bench-results/phase0-core-runs.csv --runs 5
./target/release/coredir-bench.exe gate --csv bench-results/phase0-core-runs.csv
./target/release/coredir-bench.exe baseline --out bench-results/phase0-baseline.csv --runs 5
./target/release/coredir-bench.exe report --csv bench-results/phase0-core-runs.csv --out bench-results/phase0-core.md
```
