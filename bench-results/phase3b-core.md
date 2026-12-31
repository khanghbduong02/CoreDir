# CoreDir Phase 3B benchmark results

Generated 2026-12-31T10:05:54Z from `bench-results/phase3b-runs.csv`.

Test PC: Intel(R) Core(TM) i9-14900KF (24/32 threads), 32 GB RAM, Patriot P400L 2000GB + Micron_5400_MTFDDAV480TGA, Microsoft Windows 11 Home, 26300.10251 26H2, en-US

First run: 2026-12-31T10:05:51Z. Rows in CSV: 55.

Memory values follow the notes per metric: `private_ws_mb` is the private working set (Task Manager "Memory" column), sampled from outside the process. Median, min and max are over the runs of this CSV.

| Target | Version | Scenario | Metric | Unit | Median | Min | Max | Runs | Target limit | Status | File Explorer | rustyfiles |
|---|---|---|---|---|---:|---:|---:|---:|---|---|---|---|
| coredir | coredir 0.1.0 | version-history | `catchup_ms` | ms | 9.951 | 9.387 | 10.234 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | version-history | `catchup_ok` | bool | 1 | 1 | 1 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | version-history | `disk_bytes` | bytes | 103 | 103 | 103 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | version-history | `disk_ok` | bool | 1 | 1 | 1 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | version-history | `refs_measured` | bool | 0 | 0 | 0 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | version-history | `restore_ms` | ms | 8.864 | 8.327 | 15.204 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | version-history | `restore_ok` | bool | 1 | 1 | 1 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | version-history | `save_ms` | ms | 2.673 | 2.371 | 5.272 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | version-history | `versions_before` | versions | 3 | 3 | 3 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | version-history | `versions_ok` | bool | 1 | 1 | 1 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | version-history | `watch_ms` | ms | 5.714 | 4.981 | 7.433 | 5 |  |  | — | — |

Comparison columns: File Explorer and rustyfiles medians from saved baseline CSVs in `bench-results`: phase0-baseline.csv, phase1e-baseline-explorer.csv, phase1e-baseline-rustyfiles.csv, phase2d-baseline-explorer.csv. `—` = not a time or memory metric.

## Comparison with File Explorer and rustyfiles

No timing or memory metrics in this CSV.

## Notes per metric

- **version-history / `catchup_ms` (coredir):** next helper start: VERSIONWATCH after 100 changes made while closed (plan <= 2 s)
- **version-history / `catchup_ok` (coredir):** 1 = after 100 closed-time changes the latest content was saved on the next start
- **version-history / `disk_bytes` (coredir):** size of the blob folder on disk (matches VERSIONSTATUS storage.blob_bytes)
- **version-history / `disk_ok` (coredir):** 1 = VERSIONSTATUS blob_bytes equals the blob folder size on disk
- **version-history / `refs_measured` (coredir):** ReFS block cloning not measured: no ReFS volume on this PC (NTFS fallback copy tested by crate tests)
- **version-history / `restore_ms` (coredir):** VERSIONRESTORE <path>|<id> round trip (save current, copy blob, hash check, rename)
- **version-history / `restore_ok` (coredir):** 1 = VERSIONRESTORE <path>|<id> put the old bytes back (2 helper commands: list + restore)
- **version-history / `save_ms` (coredir):** VERSIONSAVE of a small changed file: hash, blob copy, redb commit (plan <= 50 ms)
- **version-history / `versions_before` (coredir):** versions kept for the file after two saves
- **version-history / `versions_ok` (coredir):** 1 = baseline + two saves created 3 versions, current content saved before restore
- **version-history / `watch_ms` (coredir):** VERSIONWATCH <watched folder>: baseline scan and first version
