# CoreDir Phase 1A benchmark results

Generated 2026-12-24T21:36:01Z from `bench-results/phase1a-runs.csv`.

Test PC: Intel(R) Core(TM) i9-14900KF (24/32 threads), 32 GB RAM, Patriot P400L 2000GB + Micron_5400_MTFDDAV480TGA, Microsoft Windows 11 Home, 26300.10251 26H2, en-US

First run: 2026-12-24T21:35:24Z. Rows in CSV: 70.

Memory is the private working set (Task Manager "Memory" column), sampled from outside the process. Median, min and max are over the runs of this CSV.

| Target | Version | Scenario | Metric | Unit | Median | Min | Max | Runs | Target limit | Status |
|---|---|---|---|---|---:|---:|---:|---:|---|---|
| coredir | coredir 0.1.0 | idle-empty | `cpu_pct` | % | 0 | 0 | 0.781 | 5 | <= 0 % | PASS |
| coredir | coredir 0.1.0 | idle-empty | `d2d_init_ms` | ms | 134.481 | 131.191 | 147.252 | 5 |  |  |
| coredir | coredir 0.1.0 | idle-empty | `frames_before_ready` | frames | 3 | 3 | 3 | 5 |  |  |
| coredir | coredir 0.1.0 | idle-empty | `private_commit_mb` | MB | 65.449 | 64.707 | 66.082 | 5 |  |  |
| coredir | coredir 0.1.0 | idle-empty | `private_ws_mb` | MB | 12.246 | 12.055 | 12.277 | 5 | <= 22 MB | PASS |
| coredir | coredir 0.1.0 | idle-empty | `renderer_d2d` | bool | 1 | 1 | 1 | 5 |  |  |
| coredir | coredir 0.1.0 | idle-empty | `visible_rows` | rows | 39 | 39 | 39 | 5 |  |  |
| coredir | coredir 0.1.0 | idle-empty | `working_set_mb` | MB | 44.602 | 44.426 | 44.652 | 5 |  |  |
| coredir | coredir 0.1.0 | open-empty-cold | `frame_ms` | ms | 3.134 | 2.997 | 3.214 | 5 |  |  |
| coredir | coredir 0.1.0 | open-empty-cold | `open_ms` | ms | 6.663 | 6.444 | 6.906 | 5 | <= 120 ms | PASS |
| coredir | coredir 0.1.0 | open-empty-cold | `private_commit_mb` | MB | 1.969 | 1.898 | 2.027 | 5 |  |  |
| coredir | coredir 0.1.0 | open-empty-cold | `private_ws_mb` | MB | 1.344 | 1.32 | 1.375 | 5 |  |  |
| coredir | coredir 0.1.0 | open-empty-cold | `visible_rows` | rows | 39 | 39 | 39 | 5 |  |  |
| coredir | coredir 0.1.0 | open-empty-cold | `wall_ms` | ms | 12.954 | 12.597 | 13.964 | 5 |  |  |

## Notes per metric

- **idle-empty / `cpu_pct` (coredir):** percent of one core over 2 s idle, empty window after startup finished
- **idle-empty / `d2d_init_ms` (coredir):** main() entry to Direct2D target ready on the worker thread (raised in the background after the first frame)
- **idle-empty / `frames_before_ready` (coredir):** frames painted from start to ready
- **idle-empty / `private_commit_mb` (coredir):** private bytes (commit), external sample
- **idle-empty / `private_ws_mb` (coredir):** external sample, empty window after 2 s idle (Task Manager Memory column)
- **idle-empty / `renderer_d2d` (coredir):** 1 = Direct2D target active; 0 = GDI fallback
- **idle-empty / `visible_rows` (coredir):** list capacity at the bench window size (1600x1000 DIPs)
- **idle-empty / `working_set_mb` (coredir):** total working set (private + shared)
- **open-empty-cold / `frame_ms` (coredir):** paint time of the first frame (GDI)
- **open-empty-cold / `open_ms` (coredir):** from main() entry to first frame presented (empty window; GDI first frame while Direct2D initializes on a worker)
- **open-empty-cold / `private_commit_mb` (coredir):** private bytes (commit), external sample
- **open-empty-cold / `private_ws_mb` (coredir):** external sample right after the first frame
- **open-empty-cold / `visible_rows` (coredir):** list capacity at the bench window size (1600x1000 DIPs)
- **open-empty-cold / `wall_ms` (coredir):** bench: process spawn to metric line
