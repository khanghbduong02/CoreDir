# CoreDir Phase 3A benchmark results

Generated 2026-12-31T10:05:49Z from `bench-results/phase3a-runs.csv`.

Test PC: Intel(R) Core(TM) i9-14900KF (24/32 threads), 32 GB RAM, Patriot P400L 2000GB + Micron_5400_MTFDDAV480TGA, Microsoft Windows 11 Home, 26300.10251 26H2, en-US

First run: 2026-12-31T09:58:54Z. Rows in CSV: 65.

Memory values follow the notes per metric: `private_ws_mb` is the private working set (Task Manager "Memory" column), sampled from outside the process. Median, min and max are over the runs of this CSV.

| Target | Version | Scenario | Metric | Unit | Median | Min | Max | Runs | Target limit | Status | File Explorer | rustyfiles |
|---|---|---|---|---|---:|---:|---:|---:|---|---|---|---|
| coredir | coredir 0.1.0 | content-search | `docs` | docs | 100000 | 100000 | 100000 | 5 | 100000..100000 docs | PASS | — | — |
| coredir | coredir 0.1.0 | content-search | `helper_ws_mb` | MB | 0.824 | 0.824 | 0.895 | 5 | 0..15 MB | PASS | — | — |
| coredir | coredir 0.1.0 | content-search | `idle_close_ms` | ms | 2000 | 2000 | 2000 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | content-search | `idle_ok` | bool | 1 | 1 | 1 | 5 | 1..1 bool | PASS | — | — |
| coredir | coredir 0.1.0 | content-search | `index_mb` | MB | 6.185 | 6.185 | 6.185 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | content-search | `index_ms` | ms | 18038.887 | 17938.245 | 329428.499 | 5 | 0..600000 ms | PASS | — | — |
| coredir | coredir 0.1.0 | content-search | `index_ratio` | ratio | 0.072 | 0.072 | 0.072 | 5 | 0..0.08 ratio | PASS | — | — |
| coredir | coredir 0.1.0 | content-search | `phrase_fresh_ms` | ms | 14.638 | 13.208 | 17.318 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | content-search | `phrase_ms` | ms | 13.529 | 12.98 | 14.302 | 5 | 0..300 ms | PASS | — | — |
| coredir | coredir 0.1.0 | content-search | `search_ms` | ms | 7.277 | 6.638 | 11.439 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | content-search | `search_ok` | bool | 1 | 1 | 1 | 5 | 1..1 bool | PASS | — | — |
| coredir | coredir 0.1.0 | content-search | `text_mb` | MB | 85.365 | 85.365 | 85.365 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | content-search | `update_ms` | ms | 607.766 | 606.866 | 608.037 | 5 | 0..10000 ms | PASS | — | — |

Comparison columns: File Explorer and rustyfiles medians from saved baseline CSVs in `bench-results`: phase0-baseline.csv, phase1e-baseline-explorer.csv, phase1e-baseline-rustyfiles.csv, phase2d-baseline-explorer.csv. `—` = not a time or memory metric.

## Comparison with File Explorer and rustyfiles

No timing or memory metrics in this CSV.

## Notes per metric

- **content-search / `docs` (coredir):** documents indexed from 100 folders x 1,000 text files in target/bench-content/docs
- **content-search / `helper_ws_mb` (coredir):** coredir-contentd.exe private working set with the index open (after a phrase query)
- **content-search / `idle_close_ms` (coredir):** idle helper (--idle-ms 2000 override; default is 10 min) closed itself with exit code 0
- **content-search / `idle_ok` (coredir):** 1 = helper exited by itself with code 0 after the idle timeout, no process left
- **content-search / `index_mb` (coredir):** content index size on disk (index_bytes / text_bytes = index_ratio)
- **content-search / `index_ms` (coredir):** INDEX <folder> to reply: 100,000 text files read, extracted, tokenized and committed to the tantivy index
- **content-search / `index_ratio` (coredir):** index disk bytes / indexed text bytes; plan cap is 0.08 (8%)
- **content-search / `phrase_fresh_ms` (coredir):** the same phrase query in the helper that just built the index
- **content-search / `phrase_ms` (coredir):** SEARCH "quick brown fox" (phrase query) from command to reply on the existing index
- **content-search / `search_ms` (coredir):** SEARCH "annual budget report" from:d03 (phrase + folder filter) on the same index
- **content-search / `search_ok` (coredir):** 1 = 100,000 docs indexed, phrase hits read back contain the phrase, folder-filter query returns hits
- **content-search / `text_mb` (coredir):** indexed text size (bytes of extracted text)
- **content-search / `update_ms` (coredir):** new file saved in the indexed folder to the first SEARCH that finds it (folder watcher + 500 ms debounce + index update)
