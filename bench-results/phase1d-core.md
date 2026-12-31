# CoreDir Phase 1D benchmark results

Generated 2026-12-31T09:57:45Z from `bench-results/phase1d-runs.csv`.

Test PC: Intel(R) Core(TM) i9-14900KF (24/32 threads), 32 GB RAM, Patriot P400L 2000GB + Micron_5400_MTFDDAV480TGA, Microsoft Windows 11 Home, 26300.10251 26H2, en-US

First run: 2026-12-31T09:57:28Z. Rows in CSV: 160.

Memory values follow the notes per metric: `private_ws_mb` is the private working set (Task Manager "Memory" column), sampled from outside the process. Median, min and max are over the runs of this CSV.

| Target | Version | Scenario | Metric | Unit | Median | Min | Max | Runs | Target limit | Status | File Explorer | rustyfiles |
|---|---|---|---|---|---:|---:|---:|---:|---|---|---|---|
| coredir | coredir 0.1.0 | icon-cache | `icon_cache_cap_mb` | MB | 4 | 4 | 4 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | icon-cache | `icon_cache_mb` | MB | 0.006 | 0.006 | 0.006 | 5 | <= 4 MB | PASS | not measured | not measured |
| coredir | coredir 0.1.0 | icon-cache | `icon_cache_mb_after_flood` | MB | 3.991 | 3.991 | 3.991 | 5 | <= 4 MB | PASS | not measured | not measured |
| coredir | coredir 0.1.0 | icon-cache | `icon_evictions` | evictions | 0 | 0 | 0 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | icon-cache | `icon_evictions_after_flood` | evictions | 353 | 353 | 353 | 5 | >= 300 evictions | PASS | — | — |
| coredir | coredir 0.1.0 | icon-cache | `icon_wait_ms` | ms | 52.758 | 52.55 | 53.011 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | icon-cache | `icons_loaded` | icons | 4 | 4 | 4 | 5 | >= 1 icons | PASS | — | — |
| coredir | coredir 0.1.0 | icon-cache | `rows` | rows | 5000 | 5000 | 5000 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | icon-cache | `visible_rows` | rows | 37 | 37 | 37 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | menu-20 | `menu_fallback` | bool | 0 | 0 | 0 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | menu-20 | `menu_items` | items | 20 | 20 | 20 | 5 | >= 20 items | PASS | — | — |
| coredir | coredir 0.1.0 | menu-20 | `menu_ms` | ms | 0.08 | 0.05 | 0.13 | 5 | <= 60 ms | PASS | not measured | not measured |
| coredir | coredir 0.1.0 | menu-20 | `menu_wall_ms` | ms | 2.214 | 2.193 | 2.54 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | menu-20 | `real_menu_items` | items | 17 | 17 | 17 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | menu-20 | `real_menu_ms` | ms | 15.11 | 14.75 | 16.52 | 5 | <= 60 ms | PASS | not measured | not measured |
| coredir | coredir 0.1.0 | menu-20 | `real_menu_ok` | bool | 1 | 1 | 1 | 5 | 1..1 bool | PASS | — | — |
| coredir | coredir 0.1.0 | menu-20 | `real_menu_wall_ms` | ms | 175.732 | 171.031 | 199.489 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | menu-20 | `rows` | rows | 1000 | 1000 | 1000 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | menu-hang | `hang_caught_ms` | ms | 1900.09 | 1891.78 | 1909.62 | 5 | 0..2000 ms | PASS | not measured | not measured |
| coredir | coredir 0.1.0 | menu-hang | `menu_fallback` | bool | 1 | 1 | 1 | 5 | 1..1 bool | PASS | — | — |
| coredir | coredir 0.1.0 | menu-hang | `menu_pending_after` | bool | 0 | 0 | 0 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | menu-hang | `menu_pending_at_request` | bool | 1 | 1 | 1 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | menu-hang | `ping_max_ms` | ms | 0.864 | 0.743 | 1.082 | 5 | 0..100 ms | PASS | not measured | not measured |
| coredir | coredir 0.1.0 | menu-hang | `pings` | pings | 20 | 20 | 20 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | photos-5k-warm | `icons_at_open` | icons | 0 | 0 | 0 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | photos-5k-warm | `icons_later_ms` | ms | 27.589 | 27.486 | 28.353 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | photos-5k-warm | `icons_loaded_after` | icons | 4 | 4 | 4 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | photos-5k-warm | `open_ms` | ms | 6.81 | 6.66 | 7.5 | 5 | 0..120 ms | PASS | not measured | not measured |
| coredir | coredir 0.1.0 | photos-5k-warm | `painted_rows` | rows | 37 | 37 | 37 | 5 | 1..50 rows | PASS | — | — |
| coredir | coredir 0.1.0 | photos-5k-warm | `rows` | rows | 5000 | 5000 | 5000 | 5 | 5000..5000 rows | PASS | — | — |
| coredir | coredir 0.1.0 | photos-5k-warm | `visible_rows` | rows | 37 | 37 | 37 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | photos-5k-warm | `wall_ms` | ms | 11.005 | 10.507 | 14.778 | 5 |  |  | — | — |

Comparison columns: File Explorer and rustyfiles medians from saved baseline CSVs in `bench-results`: phase0-baseline.csv, phase1e-baseline-explorer.csv, phase1e-baseline-rustyfiles.csv, phase2d-baseline-explorer.csv. `—` = not a time or memory metric.

## Comparison with File Explorer and rustyfiles

- File Explorer: explorer.exe 10.0.26100.10068, explorer.exe 10.0.26100.10068 (ZIP folder handler via Shell.Application COM)
- rustyfiles: rustyfiles 1.3.4

| Scenario | Metric | CoreDir (median, runs) | File Explorer | rustyfiles | CoreDir vs File Explorer | CoreDir vs rustyfiles |
|---|---|---:|---:|---:|---:|---:|
| icon-cache | `icon_cache_mb` | 0.01 MB (n=5) | not measured | not measured | — | — |
| icon-cache | `icon_cache_mb_after_flood` | 3.99 MB (n=5) | not measured | not measured | — | — |
| menu-20 | `menu_ms` | 0.1 ms (n=5) | not measured | not measured | — | — |
| menu-20 | `real_menu_ms` | 15.1 ms (n=5) | not measured | not measured | — | — |
| menu-hang | `hang_caught_ms` | 1900.1 ms (n=5) | not measured | not measured | — | — |
| menu-hang | `ping_max_ms` | 0.9 ms (n=5) | not measured | not measured | — | — |
| photos-5k-warm | `open_ms` | 6.8 ms (n=5) | not measured | not measured | — | — |

Smaller is better for every metric in this table. `not measured` = no saved baseline row.
Partial baselines (some runs missing or failed): phase1e-baseline-explorer.csv (see the `note` column of the CSV).

## Notes per metric

- **icon-cache / `icon_cache_cap_mb` (coredir):** icon cache cap reported by the app
- **icon-cache / `icon_cache_mb` (coredir):** icon cache bytes accounted after real shell icons loaded for the open photo folder
- **icon-cache / `icon_cache_mb_after_flood` (coredir):** icon cache bytes after 800 synthetic 48x48 icons were inserted through the LRU cache (cap must hold)
- **icon-cache / `icon_evictions` (coredir):** LRU evictions before the flood
- **icon-cache / `icon_evictions_after_flood` (coredir):** LRU evictions after the flood (proves the cap evicts)
- **icon-cache / `icon_wait_ms` (coredir):** time from OPEN reply until at least one real icon was loaded (max 2 s)
- **icon-cache / `icons_loaded` (coredir):** real shell icons decoded on the icon worker so far
- **icon-cache / `rows` (coredir):** rows in the open photo folder
- **icon-cache / `visible_rows` (coredir):** visible item rows (1600x1000 DIP window, sidebar on)
- **menu-20 / `menu_fallback` (coredir):** 1 = the basic fallback menu was used
- **menu-20 / `menu_items` (coredir):** menu items added by the 20 handlers
- **menu-20 / `menu_ms` (coredir):** app measure: request to menu built with 20 handlers (synthetic in-process handlers, no shell extension install)
- **menu-20 / `menu_wall_ms` (coredir):** bench round trip of MENU test20
- **menu-20 / `real_menu_items` (coredir):** items in the real system menu
- **menu-20 / `real_menu_ms` (coredir):** app measure: QueryContextMenu of the real system context menu (IContextMenu) for the open folder
- **menu-20 / `real_menu_ok` (coredir):** 1 = the real system menu was built
- **menu-20 / `real_menu_wall_ms` (coredir):** bench round trip of MENU real
- **menu-20 / `rows` (coredir):** rows in the open folder (data/1k)
- **menu-hang / `hang_caught_ms` (coredir):** app measure: hung-handler request to fallback menu (timeout 1.9 s)
- **menu-hang / `menu_fallback` (coredir):** 1 = the basic fallback menu replaced the hung handler menu
- **menu-hang / `menu_pending_after` (coredir):** menu_pending after the catch (expected 0)
- **menu-hang / `menu_pending_at_request` (coredir):** menu_pending in the reply to MENU hang (expected 1)
- **menu-hang / `ping_max_ms` (coredir):** slowest of 20 STATUS round trips while the handler was hung (window keeps answering)
- **menu-hang / `pings` (coredir):** STATUS commands sent while the handler was hung
- **photos-5k-warm / `icons_at_open` (coredir):** real icons already loaded when the OPEN reply arrived (expected 0: icons load later)
- **photos-5k-warm / `icons_later_ms` (coredir):** time after the OPEN reply until the first real icon was loaded (max 2.2 s)
- **photos-5k-warm / `icons_loaded_after` (coredir):** real icons loaded after the wait
- **photos-5k-warm / `open_ms` (coredir):** OPEN command to the painted frame (warm helper; 5,000 photos, icons load after the list)
- **photos-5k-warm / `painted_rows` (coredir):** rows painted in the first frame (virtual list)
- **photos-5k-warm / `rows` (coredir):** rows in the open folder (5,000 photos)
- **photos-5k-warm / `visible_rows` (coredir):** visible item rows (1600x1000 DIP window)
- **photos-5k-warm / `wall_ms` (coredir):** bench round trip of OPEN
