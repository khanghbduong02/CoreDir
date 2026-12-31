# CoreDir Phase 2D benchmark results

Generated 2026-12-31T23:21:22Z from `bench-results/phase2d-runs.csv`.

Test PC: Intel(R) Core(TM) i9-14900KF (24/32 threads), 32 GB RAM, Patriot P400L 2000GB + Micron_5400_MTFDDAV480TGA, Microsoft Windows 11 Home, 26300.10251 26H2, en-US

First run: 2026-12-31T23:21:14Z. Rows in CSV: 65.

Memory values follow the notes per metric: `private_ws_mb` is the private working set (Task Manager "Memory" column), sampled from outside the process. Median, min and max are over the runs of this CSV.

| Target | Version | Scenario | Metric | Unit | Median | Min | Max | Runs | Target limit | Status | File Explorer | rustyfiles |
|---|---|---|---|---|---:|---:|---:|---:|---|---|---|---|
| coredir | coredir 0.2.0 | archive-open | `open_ms` | ms | 7.38 | 7.08 | 7.79 | 5 | 0..300 ms | PASS | 2.8 ms (n=5) | not measured |
| coredir | coredir 0.2.0 | archive-open | `open_ok` | bool | 1 | 1 | 1 | 5 | 1..1 bool | PASS | — | — |
| coredir | coredir 0.2.0 | archive-open | `open_warm_ms` | ms | 8.49 | 8.26 | 8.82 | 5 |  |  | — | — |
| coredir | coredir 0.2.0 | archive-open | `private_ws_mb` | MB | 14.84 | 14.766 | 14.918 | 5 | 0..35 MB | PASS | not measured | not measured |
| coredir | coredir 0.2.0 | archive-open | `rows` | rows | 101 | 101 | 101 | 5 |  |  | — | — |
| coredir | coredir 0.2.0 | archive-extract | `extract_bytes` | bytes | 1073741824 | 1073741824 | 1073741824 | 5 | 1073741824..1073741824 bytes | PASS | — | — |
| coredir | coredir 0.2.0 | archive-extract | `extract_files` | files | 4 | 4 | 4 | 5 |  |  | — | — |
| coredir | coredir 0.2.0 | archive-extract | `extract_mb_s` | MB/s | 2704.773 | 2680.067 | 2756.838 | 5 |  |  | — | — |
| coredir | coredir 0.2.0 | archive-extract | `extract_ms` | ms | 378.59 | 371.44 | 382.08 | 5 | 0..5000 ms | PASS | 5586.8 ms (n=5) | not measured |
| coredir | coredir 0.2.0 | archive-extract | `extract_ok` | bool | 1 | 1 | 1 | 5 | 1..1 bool | PASS | — | — |
| coredir | coredir 0.2.0 | archive-corrupt | `corrupt_ms` | ms | 3.85 | 3.67 | 4.28 | 5 | 0..100 ms | PASS | not measured | not measured |
| coredir | coredir 0.2.0 | archive-corrupt | `corrupt_ok` | bool | 1 | 1 | 1 | 5 | 1..1 bool | PASS | — | — |
| coredir | coredir 0.2.0 | archive-checks | `checks_ok` | bool | 1 | 1 | 1 | 5 | 1..1 bool | PASS | — | — |

Comparison columns: File Explorer and rustyfiles medians from saved baseline CSVs in `bench-results`: phase0-baseline.csv, phase1e-baseline-explorer.csv, phase1e-baseline-rustyfiles.csv, phase2d-baseline-explorer.csv. `—` = not a time or memory metric.

## Comparison with File Explorer and rustyfiles

- File Explorer: explorer.exe 10.0.26100.10068, explorer.exe 10.0.26100.10068 (ZIP folder handler via Shell.Application COM)
- rustyfiles: rustyfiles 1.3.4

| Scenario | Metric | CoreDir (median, runs) | File Explorer | rustyfiles | CoreDir vs File Explorer | CoreDir vs rustyfiles |
|---|---|---:|---:|---:|---:|---:|
| archive-corrupt | `corrupt_ms` | 3.9 ms (n=5) | not measured | not measured | — | — |
| archive-extract | `extract_ms` | 378.6 ms (n=5) | 5586.8 ms (n=5) | not measured | 14.76x faster | — |
| archive-open | `open_ms` | 7.4 ms (n=5) | 2.8 ms (n=5) | not measured | 2.68x slower | — |
| archive-open | `private_ws_mb` | 14.84 MB (n=5) | not measured | not measured | — | — |

Smaller is better for every metric in this table. `not measured` = no saved baseline row.
Partial baselines (some runs missing or failed): phase1e-baseline-explorer.csv (see the `note` column of the CSV).

## Notes per metric

- **archive-open / `open_ms` (coredir):** OPEN <tenk.zip, 10,000 entries> to the painted archive root in coredir.exe --stdio (archive parsed in the list worker)
- **archive-open / `open_ok` (coredir):** 1 = root (101 rows), nested folder dir-42 (100 rows), unicode folder (café-...txt, nested, readme.txt) and the deep folder leaf.txt all listed
- **archive-open / `open_warm_ms` (coredir):** open a folder inside the same ZIP (dir-42, 100 rows)
- **archive-open / `private_ws_mb` (coredir):** process private working set with the 10,000-entry archive open at its root
- **archive-open / `rows` (coredir):** rows listed for the ZIP root (100 folders + unicode)
- **archive-extract / `extract_bytes` (coredir):** bytes written by the extraction (1 GiB = 1,073,741,824)
- **archive-extract / `extract_files` (coredir):** files written by the extraction (4 x 256 MiB)
- **archive-extract / `extract_mb_s` (coredir):** extracted megabytes per second (1 GiB / extract_ms)
- **archive-extract / `extract_ms` (coredir):** EXTRACT <onegb.zip, 1 GiB in 4 stored files> to a folder from command to reply (source read through the OS cache first; destination writes + CRC check + final renames)
- **archive-extract / `extract_ok` (coredir):** 1 = reply ok, 4 files and 1 GiB reported, every part size and first/last 4 KiB block match, no .coredir-part file left
- **archive-corrupt / `corrupt_ms` (coredir):** OPEN <corrupt.zip, 64 KiB garbage with a PK header> to the error reply in coredir.exe --stdio
- **archive-corrupt / `corrupt_ok` (coredir):** 1 = error shown (state error, message present) and the next archive (tenk.zip, 101 rows) opens in the same window
- **archive-checks / `checks_ok` (coredir):** 1 = zip-slip rejected, EXTRACT SEL needs a selection, a second EXTRACT while running is rejected (busy), cancel leaves no temp files, OPENENTRY temp file cleaned on exit, password memory only
