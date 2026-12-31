# CoreDir Phase 3D benchmark results

Generated 2026-12-31T10:06:07Z from `bench-results/phase3d-runs.csv`.

Test PC: Intel(R) Core(TM) i9-14900KF (24/32 threads), 32 GB RAM, Patriot P400L 2000GB + Micron_5400_MTFDDAV480TGA, Microsoft Windows 11 Home, 26300.10251 26H2, en-US

First run: 2026-12-31T10:06:00Z. Rows in CSV: 55.

Memory values follow the notes per metric: `private_ws_mb` is the private working set (Task Manager "Memory" column), sampled from outside the process. Median, min and max are over the runs of this CSV.

| Target | Version | Scenario | Metric | Unit | Median | Min | Max | Runs | Target limit | Status | File Explorer | rustyfiles |
|---|---|---|---|---|---:|---:|---:|---:|---|---|---|---|
| coredir | coredir 0.1.0 | jobs-sync | `dry_ok` | bool | 1 | 1 | 1 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | jobs-sync | `guard_ok` | bool | 1 | 1 | 1 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | jobs-sync | `mirror_mb` | MB | 192 | 192 | 192 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | jobs-sync | `mirror_ms` | ms | 494 | 480 | 549 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | jobs-sync | `mirror_ok` | bool | 1 | 1 | 1 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | jobs-sync | `resume_bytes` | bytes | 150994944 | 146800640 | 155189248 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | jobs-sync | `resume_copied` | files | 36 | 35 | 37 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | jobs-sync | `resume_ok` | bool | 1 | 1 | 1 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | jobs-sync | `second_ms` | ms | 1.798 | 1.726 | 3.695 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | jobs-sync | `second_ok` | bool | 1 | 1 | 1 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | jobs-sync | `vss_measured` | bool | 0 | 0 | 0 | 5 |  |  | — | — |

Comparison columns: File Explorer and rustyfiles medians from saved baseline CSVs in `bench-results`: phase0-baseline.csv, phase1e-baseline-explorer.csv, phase1e-baseline-rustyfiles.csv, phase2d-baseline-explorer.csv. `—` = not a time or memory metric.

## Comparison with File Explorer and rustyfiles

No timing or memory metrics in this CSV.

## Notes per metric

- **jobs-sync / `dry_ok` (coredir):** 1 = dry run reported the new file as copied and wrote nothing to the target
- **jobs-sync / `guard_ok` (coredir):** 1 = 13 extras in 61 target files asked first (needs_confirm, nothing deleted), allow run deleted the 13
- **jobs-sync / `mirror_mb` (coredir):** fixture size (48 x 4 MiB files); the plan's 100 GB scale is not run in this bench
- **jobs-sync / `mirror_ms` (coredir):** JOBRUN <mirror>|verify: copy 48 files + SHA-256 verify each copy
- **jobs-sync / `mirror_ok` (coredir):** 1 = 48 files copied, 192 MiB reported, verify_failed 0, 3 spot files byte-equal
- **jobs-sync / `resume_bytes` (coredir):** bytes copied after the forced stop
- **jobs-sync / `resume_copied` (coredir):** files copied by the helper after a forced stop during the first run
- **jobs-sync / `resume_ok` (coredir):** 1 = killed run resumed by a new helper: final tree complete, no .coredir-part left, finished files not copied again
- **jobs-sync / `second_ms` (coredir):** second JOBRUN with no changes: round trip of the scan of source + target (plan <= 30 s)
- **jobs-sync / `second_ok` (coredir):** 1 = second run ok, copied 0, bytes_copied 0, skipped 48
- **jobs-sync / `vss_measured` (coredir):** VSS snapshot not built: open files are skipped with a warning (no VSS test); 100 GB scale not run
