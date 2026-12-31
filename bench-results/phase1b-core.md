# CoreDir Phase 1B benchmark results

Generated 2026-12-24T23:37:51Z from `bench-results/phase1b-runs.csv`.

Test PC: Intel(R) Core(TM) i9-14900KF (24/32 threads), 32 GB RAM, Patriot P400L 2000GB + Micron_5400_MTFDDAV480TGA, Microsoft Windows 11 Home, 26300.10251 26H2, en-US

First run: 2026-12-24T23:37:45Z. Rows in CSV: 230.

Memory is the private working set (Task Manager "Memory" column), sampled from outside the process. Median, min and max are over the runs of this CSV.

| Target | Version | Scenario | Metric | Unit | Median | Min | Max | Runs | Target limit | Status |
|---|---|---|---|---|---:|---:|---:|---:|---|---|
| coredir | coredir 0.1.0 | open-100k-warm | `arena_mb` | MB | 7.625 | 7.625 | 7.625 | 5 |  |  |
| coredir | coredir 0.1.0 | open-100k-warm | `frame_ms` | ms | 1.757 | 1.67 | 1.829 | 5 |  |  |
| coredir | coredir 0.1.0 | open-100k-warm | `max_painted_rows` | rows | 39 | 39 | 39 | 5 |  |  |
| coredir | coredir 0.1.0 | open-100k-warm | `open_ms` | ms | 24.855 | 24.632 | 25.286 | 5 | <= 70 ms | PASS |
| coredir | coredir 0.1.0 | open-100k-warm | `painted_rows` | rows | 39 | 39 | 39 | 5 |  |  |
| coredir | coredir 0.1.0 | open-100k-warm | `private_commit_mb` | MB | 73.457 | 72.66 | 74.016 | 5 |  |  |
| coredir | coredir 0.1.0 | open-100k-warm | `private_ws_mb` | MB | 18.09 | 17.863 | 18.18 | 5 |  |  |
| coredir | coredir 0.1.0 | open-100k-warm | `read_ms` | ms | 19.956 | 19.684 | 20.258 | 5 |  |  |
| coredir | coredir 0.1.0 | open-100k-warm | `renderer_d2d` | bool | 1 | 1 | 1 | 5 |  |  |
| coredir | coredir 0.1.0 | open-100k-warm | `rows` | rows | 100000 | 100000 | 100000 | 5 |  |  |
| coredir | coredir 0.1.0 | open-100k-warm | `scroll_frame_ms` | ms | 1.469 | 1.449 | 1.539 | 5 |  |  |
| coredir | coredir 0.1.0 | open-100k-warm | `selected_count` | rows | 0 | 0 | 0 | 5 |  |  |
| coredir | coredir 0.1.0 | open-100k-warm | `sort_ms` | ms | 2.232 | 2.182 | 2.353 | 5 |  |  |
| coredir | coredir 0.1.0 | open-100k-warm | `top_row_last` | row | 99961 | 99961 | 99961 | 5 |  |  |
| coredir | coredir 0.1.0 | open-100k-warm | `top_row_mid` | row | 50000 | 50000 | 50000 | 5 |  |  |
| coredir | coredir 0.1.0 | open-100k-warm | `visible_rows` | rows | 39 | 39 | 39 | 5 |  |  |
| coredir | coredir 0.1.0 | open-100k-warm | `wall_ms` | ms | 24.954 | 24.731 | 25.395 | 5 |  |  |
| coredir | coredir 0.1.0 | open-100k-cold | `frame_ms` | ms | 2.768 | 2.729 | 2.875 | 5 |  |  |
| coredir | coredir 0.1.0 | open-100k-cold | `open_ms` | ms | 30.455 | 29.631 | 30.534 | 5 | <= 160 ms | PASS |
| coredir | coredir 0.1.0 | open-100k-cold | `painted_rows` | rows | 39 | 39 | 39 | 5 |  |  |
| coredir | coredir 0.1.0 | open-100k-cold | `private_commit_mb` | MB | 12.371 | 12.344 | 12.629 | 5 |  |  |
| coredir | coredir 0.1.0 | open-100k-cold | `private_ws_mb` | MB | 9.059 | 8.898 | 9.231 | 5 |  |  |
| coredir | coredir 0.1.0 | open-100k-cold | `read_ms` | ms | 21.72 | 21.077 | 21.875 | 5 |  |  |
| coredir | coredir 0.1.0 | open-100k-cold | `renderer_d2d` | bool | 0 | 0 | 0 | 5 |  |  |
| coredir | coredir 0.1.0 | open-100k-cold | `rows` | rows | 100000 | 100000 | 100000 | 5 |  |  |
| coredir | coredir 0.1.0 | open-100k-cold | `sort_ms` | ms | 2.318 | 2.308 | 2.354 | 5 |  |  |
| coredir | coredir 0.1.0 | open-100k-cold | `visible_rows` | rows | 39 | 39 | 39 | 5 |  |  |
| coredir | coredir 0.1.0 | open-100k-cold | `wall_ms` | ms | 36.665 | 36.623 | 36.851 | 5 |  |  |
| coredir | coredir 0.1.0 | ram-100k | `arena_mb` | MB | 7.625 | 7.625 | 7.625 | 5 |  |  |
| coredir | coredir 0.1.0 | ram-100k | `max_painted_rows` | rows | 39 | 39 | 39 | 5 |  |  |
| coredir | coredir 0.1.0 | ram-100k | `private_commit_mb` | MB | 73.508 | 72.227 | 74.07 | 5 |  |  |
| coredir | coredir 0.1.0 | ram-100k | `private_ws_mb` | MB | 18.043 | 17.988 | 18.242 | 5 | <= 35 MB | PASS |
| coredir | coredir 0.1.0 | ram-100k | `renderer_d2d` | bool | 1 | 1 | 1 | 5 |  |  |
| coredir | coredir 0.1.0 | ram-100k | `rows` | rows | 100000 | 100000 | 100000 | 5 |  |  |
| coredir | coredir 0.1.0 | ram-100k | `working_set_mb` | MB | 50.91 | 50.832 | 51.102 | 5 |  |  |
| coredir | coredir 0.1.0 | scroll-100k | `frame_ms` | ms | 1.498 | 1.414 | 1.534 | 5 |  |  |
| coredir | coredir 0.1.0 | scroll-100k | `frame_ms_first` | ms | 1.464 | 1.414 | 1.534 | 5 |  |  |
| coredir | coredir 0.1.0 | scroll-100k | `frame_ms_last` | ms | 1.436 | 1.401 | 1.528 | 5 |  |  |
| coredir | coredir 0.1.0 | scroll-100k | `max_painted_rows` | rows | 39 | 39 | 39 | 5 | <= 50 rows | PASS |
| coredir | coredir 0.1.0 | scroll-100k | `open_ms` | ms | 24.889 | 24.863 | 25.179 | 5 |  |  |
| coredir | coredir 0.1.0 | scroll-100k | `painted_rows` | rows | 39 | 39 | 39 | 5 | 30..50 rows | PASS |
| coredir | coredir 0.1.0 | scroll-100k | `rows` | rows | 100000 | 100000 | 100000 | 5 |  |  |
| coredir | coredir 0.1.0 | scroll-100k | `selected_count` | rows | 0 | 0 | 0 | 5 |  |  |
| coredir | coredir 0.1.0 | scroll-100k | `top_row_first` | row | 50000 | 50000 | 50000 | 5 |  |  |
| coredir | coredir 0.1.0 | scroll-100k | `top_row_last` | row | 99961 | 99961 | 99961 | 5 |  |  |
| coredir | coredir 0.1.0 | scroll-100k | `visible_rows` | rows | 39 | 39 | 39 | 5 |  |  |

## Notes per metric

- **open-100k-warm / `arena_mb` (coredir):** arena buffer capacity (names + 32-byte rows + 4-byte order list)
- **open-100k-warm / `frame_ms` (coredir):** paint time of the first frame with rows (Direct2D)
- **open-100k-warm / `max_painted_rows` (coredir):** highest row count drawn in any frame of this session
- **open-100k-warm / `open_ms` (coredir):** OPEN command to the painted frame: folder read + natural sort on the IOCP worker + first list frame (Direct2D active, warm process)
- **open-100k-warm / `painted_rows` (coredir):** rows drawn in the first frame (virtual list)
- **open-100k-warm / `private_commit_mb` (coredir):** private bytes (commit), external sample
- **open-100k-warm / `private_ws_mb` (coredir):** external sample 300 ms after the open and scroll (helper process, Direct2D active)
- **open-100k-warm / `read_ms` (coredir):** directory read on the IOCP worker (NtQueryDirectoryFile) for 100,000 entries
- **open-100k-warm / `renderer_d2d` (coredir):** 1 = Direct2D target active on the helper before the open; 0 = GDI fallback
- **open-100k-warm / `rows` (coredir):** rows in arena
- **open-100k-warm / `scroll_frame_ms` (coredir):** max paint time of the two scroll frames (row 50,000 and last page)
- **open-100k-warm / `selected_count` (coredir):** selected rows after open and scroll (0)
- **open-100k-warm / `sort_ms` (coredir):** natural name sort on the worker (32-bit index list, folders first)
- **open-100k-warm / `top_row_last` (coredir):** first visible row after SCROLL 999999 (= rows - visible_rows)
- **open-100k-warm / `top_row_mid` (coredir):** first visible row after SCROLL 50000
- **open-100k-warm / `visible_rows` (coredir):** window capacity (1600x1000 DIPs)
- **open-100k-warm / `wall_ms` (coredir):** bench round trip (command write to metric line)
- **open-100k-cold / `frame_ms` (coredir):** paint time of that frame
- **open-100k-cold / `open_ms` (coredir):** from main() entry to the frame that paints the folder rows: window + GDI first frame while Direct2D initializes on a worker + read + sort
- **open-100k-cold / `painted_rows` (coredir):** rows drawn in the first list frame
- **open-100k-cold / `private_commit_mb` (coredir):** private bytes (commit), external sample
- **open-100k-cold / `private_ws_mb` (coredir):** external sample right after the first list frame (Direct2D still initializing)
- **open-100k-cold / `read_ms` (coredir):** directory read on the IOCP worker for 100,000 entries
- **open-100k-cold / `renderer_d2d` (coredir):** 1 = that frame was painted by Direct2D; 0 = GDI first frame
- **open-100k-cold / `rows` (coredir):** rows in arena
- **open-100k-cold / `sort_ms` (coredir):** natural name sort on the worker (32-bit index list)
- **open-100k-cold / `visible_rows` (coredir):** window capacity (1600x1000 DIPs)
- **open-100k-cold / `wall_ms` (coredir):** bench: process spawn to metric line
- **ram-100k / `arena_mb` (coredir):** arena buffer capacity (names + 32-byte rows + 4-byte order list)
- **ram-100k / `max_painted_rows` (coredir):** highest row count drawn in any frame of this session
- **ram-100k / `private_commit_mb` (coredir):** private bytes (commit), external sample
- **ram-100k / `private_ws_mb` (coredir):** external sample 400 ms after 100,000 rows are listed (worker pool + Direct2D active; Task Manager Memory column)
- **ram-100k / `renderer_d2d` (coredir):** 1 = Direct2D target active; 0 = GDI fallback
- **ram-100k / `rows` (coredir):** rows in arena
- **ram-100k / `working_set_mb` (coredir):** total working set (private + shared)
- **scroll-100k / `frame_ms` (coredir):** max of the 2 scroll-and-paint frames (Direct2D)
- **scroll-100k / `frame_ms_first` (coredir):** scroll to row 50,000
- **scroll-100k / `frame_ms_last` (coredir):** scroll to the last page
- **scroll-100k / `max_painted_rows` (coredir):** highest row count drawn in any frame of the session
- **scroll-100k / `open_ms` (coredir):** OPEN command to the painted frame (warm helper)
- **scroll-100k / `painted_rows` (coredir):** rows drawn per frame: first list frame and both scroll frames (stays at the visible count)
- **scroll-100k / `rows` (coredir):** rows in arena
- **scroll-100k / `selected_count` (coredir):** selected rows after scrolling (0)
- **scroll-100k / `top_row_first` (coredir):** first visible row after SCROLL 50000
- **scroll-100k / `top_row_last` (coredir):** first visible row after SCROLL 999999 (= rows - visible_rows)
- **scroll-100k / `visible_rows` (coredir):** window capacity (1600x1000 DIPs)
