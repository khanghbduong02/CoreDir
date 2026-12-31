# CoreDir Phase 0 core results (proto-list)

Generated 2026-12-24T02:16:28Z from `bench-results/phase0-core-runs.csv`.

Test PC: Intel(R) Core(TM) i9-14900KF (24/32 threads), 32 GB RAM, Patriot P400L 2000GB + Micron_5400_MTFDDAV480TGA, Microsoft Windows 11 Home, 26300.10251 26H2, en-US

First run: 2026-12-24T02:15:56Z. Rows in CSV: 280.

Memory is the private working set (Task Manager "Memory" column), sampled from outside the process. Median, min and max are over the runs of this CSV.

| Target | Version | Scenario | Metric | Unit | Median | Min | Max | Runs | Target limit | Status |
|---|---|---|---|---|---:|---:|---:|---:|---|---|
| coredir | proto-list 0.1.0 | open-1k-warm | `open_ms` | ms | 4.393 | 3.667 | 7.287 | 5 |  |  |
| coredir | proto-list 0.1.0 | open-1k-warm | `painted_rows` | rows | 39 | 39 | 39 | 5 |  |  |
| coredir | proto-list 0.1.0 | open-1k-warm | `private_commit_mb` | MB | 83.844 | 83.387 | 84.586 | 5 |  |  |
| coredir | proto-list 0.1.0 | open-1k-warm | `private_ws_mb` | MB | 11.938 | 11.867 | 12.051 | 5 |  |  |
| coredir | proto-list 0.1.0 | open-1k-warm | `rows` | rows | 1000 | 1000 | 1000 | 5 |  |  |
| coredir | proto-list 0.1.0 | open-1k-warm | `visible_rows` | rows | 39 | 39 | 39 | 5 |  |  |
| coredir | proto-list 0.1.0 | open-1k-warm | `wall_ms` | ms | 4.731 | 4.064 | 8.049 | 5 |  |  |
| coredir | proto-list 0.1.0 | open-10k-warm | `open_ms` | ms | 5.856 | 5.261 | 12.162 | 5 |  |  |
| coredir | proto-list 0.1.0 | open-10k-warm | `painted_rows` | rows | 39 | 39 | 39 | 5 |  |  |
| coredir | proto-list 0.1.0 | open-10k-warm | `private_commit_mb` | MB | 84.961 | 84.391 | 85.852 | 5 |  |  |
| coredir | proto-list 0.1.0 | open-10k-warm | `private_ws_mb` | MB | 12.895 | 12.867 | 13.227 | 5 |  |  |
| coredir | proto-list 0.1.0 | open-10k-warm | `rows` | rows | 10000 | 10000 | 10000 | 5 |  |  |
| coredir | proto-list 0.1.0 | open-10k-warm | `visible_rows` | rows | 39 | 39 | 39 | 5 |  |  |
| coredir | proto-list 0.1.0 | open-10k-warm | `wall_ms` | ms | 6.305 | 5.626 | 12.789 | 5 |  |  |
| coredir | proto-list 0.1.0 | open-100k-warm | `open_ms` | ms | 32.714 | 32.173 | 142.883 | 5 | <= 70 ms | PASS |
| coredir | proto-list 0.1.0 | open-100k-warm | `painted_rows` | rows | 39 | 39 | 39 | 5 |  |  |
| coredir | proto-list 0.1.0 | open-100k-warm | `private_commit_mb` | MB | 91.848 | 90.781 | 93.156 | 5 |  |  |
| coredir | proto-list 0.1.0 | open-100k-warm | `private_ws_mb` | MB | 17.652 | 17.629 | 17.742 | 5 |  |  |
| coredir | proto-list 0.1.0 | open-100k-warm | `rows` | rows | 100000 | 100000 | 100000 | 5 |  |  |
| coredir | proto-list 0.1.0 | open-100k-warm | `visible_rows` | rows | 39 | 39 | 39 | 5 |  |  |
| coredir | proto-list 0.1.0 | open-100k-warm | `wall_ms` | ms | 33.209 | 32.519 | 143.754 | 5 |  |  |
| coredir | proto-list 0.1.0 | open-100k-cold | `open_ms` | ms | 185.568 | 177.778 | 348.355 | 5 |  |  |
| coredir | proto-list 0.1.0 | open-100k-cold | `painted_rows` | rows | 39 | 39 | 39 | 5 |  |  |
| coredir | proto-list 0.1.0 | open-100k-cold | `private_commit_mb` | MB | 91.086 | 90.703 | 92.356 | 5 |  |  |
| coredir | proto-list 0.1.0 | open-100k-cold | `private_ws_mb` | MB | 17.992 | 17.902 | 18.098 | 5 |  |  |
| coredir | proto-list 0.1.0 | open-100k-cold | `rows` | rows | 100000 | 100000 | 100000 | 5 |  |  |
| coredir | proto-list 0.1.0 | open-100k-cold | `wall_ms` | ms | 192.347 | 184 | 362.576 | 5 |  |  |
| coredir | proto-list 0.1.0 | open-2k-photos-warm | `open_ms` | ms | 5.076 | 4.049 | 8.823 | 5 |  |  |
| coredir | proto-list 0.1.0 | open-2k-photos-warm | `painted_rows` | rows | 39 | 39 | 39 | 5 |  |  |
| coredir | proto-list 0.1.0 | open-2k-photos-warm | `private_commit_mb` | MB | 84.219 | 82.961 | 84.457 | 5 |  |  |
| coredir | proto-list 0.1.0 | open-2k-photos-warm | `private_ws_mb` | MB | 12.043 | 11.863 | 12.106 | 5 |  |  |
| coredir | proto-list 0.1.0 | open-2k-photos-warm | `rows` | rows | 2000 | 2000 | 2000 | 5 |  |  |
| coredir | proto-list 0.1.0 | open-2k-photos-warm | `visible_rows` | rows | 39 | 39 | 39 | 5 |  |  |
| coredir | proto-list 0.1.0 | open-2k-photos-warm | `wall_ms` | ms | 5.576 | 4.43 | 9.263 | 5 |  |  |
| coredir | proto-list 0.1.0 | ram-100k | `arena_mb` | MB | 7.625 | 7.625 | 7.625 | 5 |  |  |
| coredir | proto-list 0.1.0 | ram-100k | `private_commit_mb` | MB | 91.711 | 91.074 | 92.336 | 5 |  |  |
| coredir | proto-list 0.1.0 | ram-100k | `private_ws_mb` | MB | 17.695 | 17.609 | 17.773 | 5 | <= 35 MB full pass; <= 50 MB pass with work | PASS |
| coredir | proto-list 0.1.0 | ram-100k | `rows` | rows | 100000 | 100000 | 100000 | 5 |  |  |
| coredir | proto-list 0.1.0 | ram-100k | `working_set_mb` | MB | 49.691 | 49.621 | 49.789 | 5 |  |  |
| coredir | proto-list 0.1.0 | scroll-synthetic-100k | `frame_ms` | ms | 3.743 | 3.515 | 3.934 | 5 |  |  |
| coredir | proto-list 0.1.0 | scroll-synthetic-100k | `frame_ms_first` | ms | 2.673 | 1.325 | 3.622 | 5 |  |  |
| coredir | proto-list 0.1.0 | scroll-synthetic-100k | `frame_ms_last` | ms | 3.743 | 3.515 | 3.934 | 5 |  |  |
| coredir | proto-list 0.1.0 | scroll-synthetic-100k | `painted_rows` | rows | 39 | 39 | 39 | 5 |  |  |
| coredir | proto-list 0.1.0 | scroll-synthetic-100k | `rows` | rows | 100000 | 100000 | 100000 | 5 |  |  |
| coredir | proto-list 0.1.0 | scroll-synthetic-100k | `synthetic_open_ms` | ms | 27.936 | 26.399 | 28.635 | 5 |  |  |
| coredir | proto-list 0.1.0 | scroll-synthetic-100k | `top_row_first` | row | 50000 | 50000 | 50000 | 5 |  |  |
| coredir | proto-list 0.1.0 | scroll-synthetic-100k | `top_row_last` | row | 99961 | 99961 | 99961 | 5 |  |  |
| coredir | proto-list 0.1.0 | idle-cpu-100k | `cpu_pct` | % | 0 | 0 | 0 | 5 |  |  |
| coredir | proto-list 0.1.0 | idle-cpu-100k | `private_ws_mb` | MB | 17.711 | 17.602 | 17.871 | 5 |  |  |
| coredir | proto-list 0.1.0 | open-empty-warm | `open_ms` | ms | 3.376 | 2.17 | 4.653 | 5 |  |  |
| coredir | proto-list 0.1.0 | open-empty-warm | `painted_rows` | rows | 0 | 0 | 0 | 5 |  |  |
| coredir | proto-list 0.1.0 | open-empty-warm | `private_commit_mb` | MB | 74.664 | 73.906 | 74.981 | 5 |  |  |
| coredir | proto-list 0.1.0 | open-empty-warm | `private_ws_mb` | MB | 11.867 | 11.828 | 11.93 | 5 |  |  |
| coredir | proto-list 0.1.0 | open-empty-warm | `rows` | rows | 0 | 0 | 0 | 5 |  |  |
| coredir | proto-list 0.1.0 | open-empty-warm | `visible_rows` | rows | 39 | 39 | 39 | 5 |  |  |
| coredir | proto-list 0.1.0 | open-empty-warm | `wall_ms` | ms | 3.647 | 2.613 | 4.969 | 5 |  |  |

## Notes per metric

- **open-1k-warm / `open_ms` (coredir):** proto: folder read + arena fill + sort + scrollbar + first frame
- **open-1k-warm / `painted_rows` (coredir):** rows drawn in the first frame (virtual list)
- **open-1k-warm / `private_commit_mb` (coredir):** private bytes (commit), external sample
- **open-1k-warm / `private_ws_mb` (coredir):** external sample, Task Manager Memory column
- **open-1k-warm / `rows` (coredir):** rows in arena
- **open-1k-warm / `visible_rows` (coredir):** window capacity
- **open-1k-warm / `wall_ms` (coredir):** bench round trip (command write to metric line)
- **open-10k-warm / `open_ms` (coredir):** proto: folder read + arena fill + sort + scrollbar + first frame
- **open-10k-warm / `painted_rows` (coredir):** rows drawn in the first frame (virtual list)
- **open-10k-warm / `private_commit_mb` (coredir):** private bytes (commit), external sample
- **open-10k-warm / `private_ws_mb` (coredir):** external sample, Task Manager Memory column
- **open-10k-warm / `rows` (coredir):** rows in arena
- **open-10k-warm / `visible_rows` (coredir):** window capacity
- **open-10k-warm / `wall_ms` (coredir):** bench round trip (command write to metric line)
- **open-100k-warm / `open_ms` (coredir):** proto: folder read + arena fill + sort + scrollbar + first frame
- **open-100k-warm / `painted_rows` (coredir):** rows drawn in the first frame (virtual list)
- **open-100k-warm / `private_commit_mb` (coredir):** private bytes (commit), external sample
- **open-100k-warm / `private_ws_mb` (coredir):** external sample, Task Manager Memory column
- **open-100k-warm / `rows` (coredir):** rows in arena
- **open-100k-warm / `visible_rows` (coredir):** window capacity
- **open-100k-warm / `wall_ms` (coredir):** bench round trip (command write to metric line)
- **open-100k-cold / `open_ms` (coredir):** proto: from main() entry to first frame presented (includes window + Direct2D + folder read + sort)
- **open-100k-cold / `painted_rows` (coredir):** rows drawn in the first frame
- **open-100k-cold / `private_commit_mb` (coredir):** private bytes (commit), external sample
- **open-100k-cold / `private_ws_mb` (coredir):** external sample after first frame
- **open-100k-cold / `rows` (coredir):** rows in arena
- **open-100k-cold / `wall_ms` (coredir):** bench: process spawn to metric line
- **open-2k-photos-warm / `open_ms` (coredir):** proto: folder read + arena fill + sort + scrollbar + first frame
- **open-2k-photos-warm / `painted_rows` (coredir):** rows drawn in the first frame (virtual list)
- **open-2k-photos-warm / `private_commit_mb` (coredir):** private bytes (commit), external sample
- **open-2k-photos-warm / `private_ws_mb` (coredir):** external sample, Task Manager Memory column
- **open-2k-photos-warm / `rows` (coredir):** rows in arena
- **open-2k-photos-warm / `visible_rows` (coredir):** window capacity
- **open-2k-photos-warm / `wall_ms` (coredir):** bench round trip (command write to metric line)
- **ram-100k / `arena_mb` (coredir):** arena buffer capacity (names + 32-byte rows + 4-byte order list)
- **ram-100k / `private_commit_mb` (coredir):** private bytes (commit)
- **ram-100k / `private_ws_mb` (coredir):** external sample 300 ms after 100,000 rows loaded
- **ram-100k / `rows` (coredir):** rows in arena
- **ram-100k / `working_set_mb` (coredir):** total working set (private + shared)
- **scroll-synthetic-100k / `frame_ms` (coredir):** max of 2 scroll-and-paint frames (to row 50,000 and to the last page); includes repaint after scrollbar update
- **scroll-synthetic-100k / `frame_ms_first` (coredir):** scroll to row 50,000
- **scroll-synthetic-100k / `frame_ms_last` (coredir):** scroll to the last page
- **scroll-synthetic-100k / `painted_rows` (coredir):** rows drawn per scroll frame (stays at the visible count)
- **scroll-synthetic-100k / `rows` (coredir):** rows in arena
- **scroll-synthetic-100k / `synthetic_open_ms` (coredir):** fill arena with 100,000 synthetic rows + sort + first frame
- **scroll-synthetic-100k / `top_row_first` (coredir):** first visible row after scroll to 50,000
- **scroll-synthetic-100k / `top_row_last` (coredir):** first visible row after scroll to the last page (= rows - visible_rows)
- **idle-cpu-100k / `cpu_pct` (coredir):** percent of one core over 2 s idle with 100,000 rows loaded
- **idle-cpu-100k / `private_ws_mb` (coredir):** external sample after the idle window
- **open-empty-warm / `open_ms` (coredir):** proto: folder read + arena fill + sort + scrollbar + first frame
- **open-empty-warm / `painted_rows` (coredir):** rows drawn in the first frame (virtual list)
- **open-empty-warm / `private_commit_mb` (coredir):** private bytes (commit), external sample
- **open-empty-warm / `private_ws_mb` (coredir):** external sample, Task Manager Memory column
- **open-empty-warm / `rows` (coredir):** rows in arena
- **open-empty-warm / `visible_rows` (coredir):** window capacity
- **open-empty-warm / `wall_ms` (coredir):** bench round trip (command write to metric line)
