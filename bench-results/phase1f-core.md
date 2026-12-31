# CoreDir Phase 1F benchmark results

Generated 2026-12-25T04:05:46Z from `bench-results/phase1f-runs.csv`.

Test PC: Intel(R) Core(TM) i9-14900KF (24/32 threads), 32 GB RAM, Patriot P400L 2000GB + Micron_5400_MTFDDAV480TGA, Microsoft Windows 11 Home, 26300.10251 26H2, en-US

First run: 2026-12-25T04:04:17Z. Rows in CSV: 25.

Memory is the private working set (Task Manager "Memory" column), sampled from outside the process. Median, min and max are over the runs of this CSV.

| Target | Version | Scenario | Metric | Unit | Median | Min | Max | Runs | Target limit | Status |
|---|---|---|---|---|---:|---:|---:|---:|---|---|
| coredir | coredir 0.1.0 | helper-idle | `helper_exit` | bool | 1 | 1 | 1 | 5 | 1..1 bool | PASS |
| coredir | coredir 0.1.0 | helper-idle | `helper_exit_ms` | ms | 2531.193 | 2514.041 | 2536.977 | 5 |  |  |
| coredir | coredir 0.1.0 | helper-idle | `helper_idle_ms` | ms | 2500 | 2500 | 2500 | 5 |  |  |
| coredir | coredir 0.1.0 | helper-idle | `helper_left` | procs | 0 | 0 | 0 | 5 | <= 0 procs | PASS |
| coredir | coredir 0.1.0 | helper-idle | `helper_ws_mb` | MB | 0.953 | 0.941 | 0.953 | 5 | 0..6 MB | PASS |

## Notes per metric

- **helper-idle / `helper_exit` (coredir):** 1 = the helper exited by itself after the idle timeout
- **helper-idle / `helper_exit_ms` (coredir):** spawn to helper exit (idle timeout + startup)
- **helper-idle / `helper_idle_ms` (coredir):** idle timeout passed to --helper for this run (30 minutes in normal use)
- **helper-idle / `helper_left` (coredir):** 1 = the helper was still running after idle timeout + 4 s (killed by the bench)
- **helper-idle / `helper_ws_mb` (coredir):** external sample of the --helper process private working set 600 ms after spawn (idle, no window)
