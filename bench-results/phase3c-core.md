# CoreDir Phase 3C benchmark results

Generated 2026-12-31T23:23:31Z from `bench-results/phase3c-runs.csv`.

Test PC: Intel(R) Core(TM) i9-14900KF (24/32 threads), 32 GB RAM, Patriot P400L 2000GB + Micron_5400_MTFDDAV480TGA, Microsoft Windows 11 Home, 26300.10251 26H2, en-US

First run: 2026-12-31T23:23:29Z. Rows in CSV: 35.

Memory values follow the notes per metric: `private_ws_mb` is the private working set (Task Manager "Memory" column), sampled from outside the process. Median, min and max are over the runs of this CSV.

| Target | Version | Scenario | Metric | Unit | Median | Min | Max | Runs | Target limit | Status | File Explorer | rustyfiles |
|---|---|---|---|---|---:|---:|---:|---:|---|---|---|---|
| coredir | coredir 0.2.0 | vault-trash | `cap_bytes` | bytes | 1048576 | 1048576 | 1048576 | 5 |  |  | — | — |
| coredir | coredir 0.2.0 | vault-trash | `cap_ok` | bool | 1 | 1 | 1 | 5 |  |  | — | — |
| coredir | coredir 0.2.0 | vault-trash | `disable_ok` | bool | 1 | 1 | 1 | 5 |  |  | — | — |
| coredir | coredir 0.2.0 | vault-trash | `recycle_ok` | bool | 1 | 1 | 1 | 5 |  |  | — | — |
| coredir | coredir 0.2.0 | vault-trash | `restore_ms` | ms | 3.68 | 3.506 | 3.881 | 5 |  |  | — | — |
| coredir | coredir 0.2.0 | vault-trash | `restore_ok` | bool | 1 | 1 | 1 | 5 |  |  | — | — |
| coredir | coredir 0.2.0 | vault-trash | `usage_bytes` | bytes | 800000 | 800000 | 800000 | 5 |  |  | — | — |

Comparison columns: File Explorer and rustyfiles medians from saved baseline CSVs in `bench-results`: phase0-baseline.csv, phase1e-baseline-explorer.csv, phase1e-baseline-rustyfiles.csv, phase2d-baseline-explorer.csv. `—` = not a time or memory metric.

## Comparison with File Explorer and rustyfiles

No timing or memory metrics in this CSV.

## Notes per metric

- **vault-trash / `cap_bytes` (coredir):** VAULTCAP 1 (1 MiB)
- **vault-trash / `cap_ok` (coredir):** 1 = 1.6 MB added under a 1 MB cap, purge removed the oldest and usage is <= cap
- **vault-trash / `disable_ok` (coredir):** 1 = VAULT off then VAULTPURGE removed nothing and kept every entry
- **vault-trash / `recycle_ok` (coredir):** 1 = $I/$R fixture captured, bin files removed, VAULTRESTORE recreates the item with the same bytes
- **vault-trash / `restore_ms` (coredir):** VAULTRESTORE <id> round trip after an app restart
- **vault-trash / `restore_ok` (coredir):** 1 = file added, helper restarted, VAULTLIST shows it, VAULTRESTORE returns the same bytes (2 helper commands)
- **vault-trash / `usage_bytes` (coredir):** vault usage after purging 1.6 MB down to the 1 MB cap
