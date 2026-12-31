# CoreDir Phase 2B benchmark results

Generated 2026-12-31T09:58:05Z from `bench-results/phase2b-runs.csv`.

Test PC: Intel(R) Core(TM) i9-14900KF (24/32 threads), 32 GB RAM, Patriot P400L 2000GB + Micron_5400_MTFDDAV480TGA, Microsoft Windows 11 Home, 26300.10251 26H2, en-US

First run: 2026-12-31T09:58:02Z. Rows in CSV: 65.

Memory values follow the notes per metric: `private_ws_mb` is the private working set (Task Manager "Memory" column), sampled from outside the process. Median, min and max are over the runs of this CSV.

| Target | Version | Scenario | Metric | Unit | Median | Min | Max | Runs | Target limit | Status | File Explorer | rustyfiles |
|---|---|---|---|---|---:|---:|---:|---:|---|---|---|---|
| coredir | coredir 0.1.0 | index-filter-5m | `entries` | entries | 5000000 | 5000000 | 5000000 | 5 | 5000000..5000000 entries | PASS | — | — |
| coredir | coredir 0.1.0 | index-filter-5m | `filter_max_ms` | ms | 7.939 | 7.776 | 235.234 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | index-filter-5m | `filter_ms` | ms | 0.02 | 0.019 | 0.48 | 5 | 0..40 ms | PASS | — | — |
| coredir | coredir 0.1.0 | index-filter-5m | `filter_ok` | bool | 1 | 1 | 1 | 5 | 1..1 bool | PASS | — | — |
| coredir | coredir 0.1.0 | index-filter-5m | `queries` | queries | 12 | 12 | 12 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | search-ui | `hits` | hits | 10000 | 10000 | 10000 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | search-ui | `private_ws_mb` | MB | 16.391 | 16.152 | 16.707 | 5 | 0..35 MB | PASS | — | — |
| coredir | coredir 0.1.0 | search-ui | `rows` | rows | 10000 | 10000 | 10000 | 5 | 10000..10000 rows | PASS | — | — |
| coredir | coredir 0.1.0 | search-ui | `search_ms` | ms | 11.47 | 11.33 | 12.36 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | search-ui | `search_ok` | bool | 1 | 1 | 1 | 5 | 1..1 bool | PASS | — | — |
| coredir | coredir 0.1.0 | search-ui | `search_query_ms` | ms | 6.17 | 5.84 | 6.22 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | search-ui | `type_ms` | ms | 52.74 | 51 | 195.73 | 5 | 0..100 ms | PASS | — | — |
| coredir | coredir 0.1.0 | search-ui | `type_query_ms` | ms | 14.26 | 14.18 | 156.95 | 5 |  |  | — | — |

Comparison columns: File Explorer and rustyfiles medians from saved baseline CSVs in `bench-results`: phase0-baseline.csv, phase1e-baseline-explorer.csv, phase1e-baseline-rustyfiles.csv, phase2d-baseline-explorer.csv. `—` = not a time or memory metric.

## Comparison with File Explorer and rustyfiles

No timing or memory metrics in this CSV.

## Notes per metric

- **index-filter-5m / `entries` (coredir):** 5,000,000 synthetic names in the index
- **index-filter-5m / `filter_max_ms` (coredir):** slowest of the 12 filtered queries
- **index-filter-5m / `filter_ms` (coredir):** median of 12 filtered queries (words with ext:/kind:/size:/before:/after:/from:), limit 50 hits, over 5,000,000 names
- **index-filter-5m / `filter_ok` (coredir):** 1 = every query returned hits that satisfy the words and every filter and numbered min(50, expected) from an independent count (every hit satisfies the words and all filters, each query returned min(50, expected) hits (independent count from the synthetic formulas), date bounds and bad values checked)
- **index-filter-5m / `queries` (coredir):** filtered queries in the median
- **search-ui / `hits` (coredir):** hits returned for the 10,000-hit query (limit 10,000)
- **search-ui / `private_ws_mb` (coredir):** process private working set (GetProcessMemoryInfo, same as Task Manager) while the 10,000-hit result list is shown
- **search-ui / `rows` (coredir):** rows in the virtual result list for the 10,000-hit query
- **search-ui / `search_ms` (coredir):** SEARCH command to painted results for the 10,000-hit query `report ext:png`
- **search-ui / `search_ok` (coredir):** 1 = typed queries, 10,000-hit list, bad-value error, local history/pins and Quick Find default all passed (5 typed queries ok, 10,000-hit list ok, bad filter value reported, history/pins/clear ok, quick find hotkey default Ctrl+Shift+F)
- **search-ui / `search_query_ms` (coredir):** index query time of the 10,000-hit query (inside the worker thread)
- **search-ui / `type_ms` (coredir):** worst time from the last typed key to the painted result list of 5 queries (30 ms debounce + index query + row fill + paint), search box in coredir.exe
- **search-ui / `type_query_ms` (coredir):** worst index query time of the 5 typed queries (inside the worker thread)
