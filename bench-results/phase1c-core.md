# CoreDir Phase 1C benchmark results

Generated 2026-12-25T02:02:23Z from `bench-results/phase1c-runs.csv`.

Test PC: Intel(R) Core(TM) i9-14900KF (24/32 threads), 32 GB RAM, Patriot P400L 2000GB + Micron_5400_MTFDDAV480TGA, Microsoft Windows 11 Home, 26300.10251 26H2, en-US

First run: 2026-12-25T02:02:03Z. Rows in CSV: 145.

Memory is the private working set (Task Manager "Memory" column), sampled from outside the process. Median, min and max are over the runs of this CSV.

| Target | Version | Scenario | Metric | Unit | Median | Min | Max | Runs | Target limit | Status |
|---|---|---|---|---|---:|---:|---:|---:|---|---|
| coredir | coredir 0.1.0 | empty-window | `private_commit_mb` | MB | 65.898 | 64.801 | 66.602 | 5 |  |  |
| coredir | coredir 0.1.0 | empty-window | `private_ws_mb` | MB | 12.516 | 12.32 | 12.531 | 5 | <= 22 MB | PASS |
| coredir | coredir 0.1.0 | empty-window | `renderer_d2d` | bool | 1 | 1 | 1 | 5 |  |  |
| coredir | coredir 0.1.0 | empty-window | `tabs_open` | tabs | 1 | 1 | 1 | 5 |  |  |
| coredir | coredir 0.1.0 | empty-window | `visible_rows` | rows | 37 | 37 | 37 | 5 |  |  |
| coredir | coredir 0.1.0 | empty-window | `working_set_mb` | MB | 45.555 | 45.356 | 45.578 | 5 |  |  |
| coredir | coredir 0.1.0 | tab-extra-ram | `after_ws_mb` | MB | 18.707 | 18.453 | 18.781 | 5 |  |  |
| coredir | coredir 0.1.0 | tab-extra-ram | `before_ws_mb` | MB | 18.461 | 18.207 | 18.551 | 5 |  |  |
| coredir | coredir 0.1.0 | tab-extra-ram | `painted_rows` | rows | 37 | 37 | 37 | 5 |  |  |
| coredir | coredir 0.1.0 | tab-extra-ram | `rows` | rows | 100000 | 100000 | 100000 | 5 |  |  |
| coredir | coredir 0.1.0 | tab-extra-ram | `tab_delta_mb` | MB | 0.246 | 0.231 | 0.246 | 5 | <= 2 MB | PASS |
| coredir | coredir 0.1.0 | tab-extra-ram | `tab_new_wall_ms` | ms | 2.623 | 2.5 | 4.352 | 5 |  |  |
| coredir | coredir 0.1.0 | tab-extra-ram | `tabs_open` | tabs | 2 | 2 | 2 | 5 |  |  |
| coredir | coredir 0.1.0 | tabs-open-9 | `painted_rows` | rows | 37 | 37 | 37 | 5 |  |  |
| coredir | coredir 0.1.0 | tabs-open-9 | `rows` | rows | 100000 | 100000 | 100000 | 5 |  |  |
| coredir | coredir 0.1.0 | tabs-open-9 | `tab_new_ms_max` | ms | 2.862 | 2.554 | 4.096 | 5 |  |  |
| coredir | coredir 0.1.0 | tabs-open-9 | `tabs_delta_mb` | MB | 0.246 | 0.246 | 0.375 | 5 |  |  |
| coredir | coredir 0.1.0 | tabs-open-9 | `tabs_open` | tabs | 10 | 10 | 10 | 5 |  |  |
| coredir | coredir 0.1.0 | tabs-open-9 | `tabs_open_ms` | ms | 20.713 | 20.117 | 23.094 | 5 | <= 200 ms | PASS |
| coredir | coredir 0.1.0 | tabs-open-9 | `visible_rows` | rows | 37 | 37 | 37 | 5 |  |  |
| coredir | coredir 0.1.0 | tab-cycles-50 | `after_ws_mb` | MB | 12.902 | 12.695 | 13.043 | 5 |  |  |
| coredir | coredir 0.1.0 | tab-cycles-50 | `before_ws_mb` | MB | 12.484 | 12.285 | 12.543 | 5 |  |  |
| coredir | coredir 0.1.0 | tab-cycles-50 | `cycles` | cycles | 50 | 50 | 50 | 5 |  |  |
| coredir | coredir 0.1.0 | tab-cycles-50 | `cycles_ms` | ms | 1106.841 | 1088.333 | 1124.203 | 5 |  |  |
| coredir | coredir 0.1.0 | tab-cycles-50 | `memory_growth_mb` | MB | 0.434 | 0.359 | 0.5 | 5 | <= 2 MB | PASS |
| coredir | coredir 0.1.0 | tab-cycles-50 | `private_commit_mb` | MB | 66.289 | 65.231 | 66.785 | 5 |  |  |
| coredir | coredir 0.1.0 | tab-cycles-50 | `rows` | rows | 0 | 0 | 0 | 5 |  |  |
| coredir | coredir 0.1.0 | tab-cycles-50 | `state` | state | 0 | 0 | 0 | 5 |  |  |
| coredir | coredir 0.1.0 | tab-cycles-50 | `tabs_open` | tabs | 1 | 1 | 1 | 5 |  |  |

## Notes per metric

- **empty-window / `private_commit_mb` (coredir):** private bytes (commit), external sample
- **empty-window / `private_ws_mb` (coredir):** external sample, empty window (sidebar + one blank tab), 400 ms after ready
- **empty-window / `renderer_d2d` (coredir):** 1 = Direct2D target active; 0 = GDI fallback
- **empty-window / `tabs_open` (coredir):** open tabs in the empty window
- **empty-window / `visible_rows` (coredir):** list capacity at the bench window size (1600x1000 DIPs, sidebar on)
- **empty-window / `working_set_mb` (coredir):** total working set (private + shared)
- **tab-extra-ram / `after_ws_mb` (coredir):** private working set with two tabs (250 ms after TAB new)
- **tab-extra-ram / `before_ws_mb` (coredir):** private working set with one tab on 100,000 rows
- **tab-extra-ram / `painted_rows` (coredir):** rows drawn in the last frame (visible rows only)
- **tab-extra-ram / `rows` (coredir):** rows in the listed folder (still shared)
- **tab-extra-ram / `tab_delta_mb` (coredir):** private working set after one extra tab minus before (100,000 rows listed, same folder shared in the new tab)
- **tab-extra-ram / `tab_new_wall_ms` (coredir):** TAB new round trip (command write to status line)
- **tab-extra-ram / `tabs_open` (coredir):** open tabs after TAB new
- **tabs-open-9 / `painted_rows` (coredir):** rows drawn in the last frame (visible rows only)
- **tabs-open-9 / `rows` (coredir):** rows in the listed folder
- **tabs-open-9 / `tab_new_ms_max` (coredir):** slowest single TAB new round trip
- **tabs-open-9 / `tabs_delta_mb` (coredir):** private working set after 9 extra tabs minus before
- **tabs-open-9 / `tabs_open` (coredir):** open tabs after 9 TAB new
- **tabs-open-9 / `tabs_open_ms` (coredir):** sum of the 9 TAB new round trips (command write to status line; each paints a frame), 10 tabs on 100,000 rows
- **tabs-open-9 / `visible_rows` (coredir):** window capacity (1600x1000 DIPs)
- **tab-cycles-50 / `after_ws_mb` (coredir):** private working set 500 ms after the last close (empty tab)
- **tab-cycles-50 / `before_ws_mb` (coredir):** private working set before the cycles (empty tab)
- **tab-cycles-50 / `cycles` (coredir):** open/load/close tab cycles
- **tab-cycles-50 / `cycles_ms` (coredir):** time for the 50 cycles (150 commands incl. 50 x 100,000-row loads)
- **tab-cycles-50 / `memory_growth_mb` (coredir):** private working set 500 ms after 50 open/close tab cycles minus before (each cycle loads and drops 100,000 rows)
- **tab-cycles-50 / `private_commit_mb` (coredir):** private bytes (commit) after the cycles
- **tab-cycles-50 / `rows` (coredir):** rows in the active tab after the cycles (empty tab: 0)
- **tab-cycles-50 / `state` (coredir):** 0 = session is back on the empty tab (state none)
- **tab-cycles-50 / `tabs_open` (coredir):** open tabs after the cycles (1)
