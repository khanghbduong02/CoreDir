# CoreDir Phase 1E benchmark results

Generated 2026-12-26T19:55:01Z from `bench-results/phase1e-runs.csv`.

Test PC: Intel(R) Core(TM) i9-14900KF (24/32 threads), 32 GB RAM, Patriot P400L 2000GB + Micron_5400_MTFDDAV480TGA, Microsoft Windows 11 Home, 26300.10251 26H2, en-US

First run: 2026-12-26T19:31:11Z. Rows in CSV: 240.

Memory is the private working set (Task Manager "Memory" column), sampled from outside the process. Median, min and max are over the runs of this CSV.

| Target | Version | Scenario | Metric | Unit | Median | Min | Max | Runs | Target limit | Status | File Explorer | rustyfiles |
|---|---|---|---|---|---:|---:|---:|---:|---|---|---|---|
| coredir | coredir 0.1.0 | copy-10k | `attrs_ok` | bool | 1 | 1 | 1 | 5 | 1..1 bool | PASS | — | — |
| coredir | coredir 0.1.0 | copy-10k | `bytes_ok` | bytes | 40960000 | 40960000 | 40960000 | 5 | 40960000..40960000 bytes | PASS | — | — |
| coredir | coredir 0.1.0 | copy-10k | `copy_ms` | ms | 1904.67 | 1888.51 | 1919.35 | 5 | 0..800 ms | FAIL | 30925 ms (n=5, PARTIAL) | 5064 ms (n=5) |
| coredir | coredir 0.1.0 | copy-10k | `disk_bytes` | bytes | 40960000 | 40960000 | 40960000 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | copy-10k | `disk_files` | files | 10000 | 10000 | 10000 | 5 | 10000..10000 files | PASS | — | — |
| coredir | coredir 0.1.0 | copy-10k | `failed` | files | 0 | 0 | 0 | 5 | <= 0 files | PASS | — | — |
| coredir | coredir 0.1.0 | copy-10k | `files_ok` | files | 10000 | 10000 | 10000 | 5 | 10000..10000 files | PASS | — | — |
| coredir | coredir 0.1.0 | copy-10k | `meta_files` | files | 10000 | 10000 | 10000 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | copy-10k | `ok` | bool | 1 | 1 | 1 | 5 | 1..1 bool | PASS | — | — |
| coredir | coredir 0.1.0 | copy-10k | `skipped` | files | 0 | 0 | 0 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | copy-10k | `times_ok` | bool | 1 | 1 | 1 | 5 | 1..1 bool | PASS | — | — |
| coredir | coredir 0.1.0 | copy-10k | `wall_ms` | ms | 1924.832 | 1915.964 | 1944.589 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | copy-large | `attrs_ok` | bool | 1 | 1 | 1 | 5 | 1..1 bool | PASS | — | — |
| coredir | coredir 0.1.0 | copy-large | `bytes_ok` | bytes | 4617089024 | 4617089024 | 4617089024 | 5 | 4617089024..4617089024 bytes | PASS | — | — |
| coredir | coredir 0.1.0 | copy-large | `content_ok` | bool | 1 | 1 | 1 | 5 | 1..1 bool | PASS | — | — |
| coredir | coredir 0.1.0 | copy-large | `copy_ms` | ms | 1050.57 | 1032.38 | 1504.67 | 5 | 0..1300 ms | PASS | 4603.4 ms (n=2, PARTIAL) | 7427.6 ms (n=5) |
| coredir | coredir 0.1.0 | copy-large | `dest_files` | files | 1 | 1 | 1 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | copy-large | `failed` | files | 0 | 0 | 0 | 5 | <= 0 files | PASS | — | — |
| coredir | coredir 0.1.0 | copy-large | `meta_files` | files | 1 | 1 | 1 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | copy-large | `ok` | bool | 1 | 1 | 1 | 5 | 1..1 bool | PASS | — | — |
| coredir | coredir 0.1.0 | copy-large | `size_ok` | bool | 1 | 1 | 1 | 5 | 1..1 bool | PASS | — | — |
| coredir | coredir 0.1.0 | copy-large | `times_ok` | bool | 1 | 1 | 1 | 5 | 1..1 bool | PASS | — | — |
| coredir | coredir 0.1.0 | copy-large | `wall_ms` | ms | 1063.57 | 1045.617 | 1529.571 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | delete-20k | `delete_ms` | ms | 10784.76 | 10143.25 | 11931.57 | 5 | 0..500 ms | FAIL | 84652 ms (n=1, PARTIAL) | 54155.1 ms (n=5) |
| coredir | coredir 0.1.0 | delete-20k | `delete_ok` | bool | 1 | 1 | 1 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | delete-20k | `failed` | files | 0 | 0 | 0 | 5 | <= 0 files | PASS | — | — |
| coredir | coredir 0.1.0 | delete-20k | `files_back` | files | 20000 | 20000 | 20000 | 5 | 20000..20000 files | PASS | — | — |
| coredir | coredir 0.1.0 | delete-20k | `files_deleted` | files | 20000 | 20000 | 20000 | 5 | 20000..20000 files | PASS | — | — |
| coredir | coredir 0.1.0 | delete-20k | `files_restored` | files | 20000 | 20000 | 20000 | 5 | 20000..20000 files | PASS | — | — |
| coredir | coredir 0.1.0 | delete-20k | `redoable` | ops | 1 | 1 | 1 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | delete-20k | `status_undoable` | ops | 0 | 0 | 0 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | delete-20k | `undo_failed` | files | 0 | 0 | 0 | 5 | <= 0 files | PASS | — | — |
| coredir | coredir 0.1.0 | delete-20k | `undo_ms` | ms | 6747.9 | 6300.39 | 6979.16 | 5 | 0..2000 ms | FAIL | not measured | 9966.6 ms (n=5) |
| coredir | coredir 0.1.0 | delete-20k | `undo_ok` | bool | 1 | 1 | 1 | 5 | 1..1 bool | PASS | — | — |
| coredir | coredir 0.1.0 | delete-20k | `undoable` | ops | 0 | 0 | 0 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | delete-20k | `undoable_after_delete` | ops | 1 | 1 | 1 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | delete-20k | `wall_delete_ms` | ms | 10827.508 | 10193.973 | 11971.375 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | delete-20k | `wall_undo_ms` | ms | 6783.668 | 6336.995 | 7001.028 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | kill-safety | `bad_files` | files | 0 | 0 | 0 | 5 | <= 0 files | PASS | — | — |
| coredir | coredir 0.1.0 | kill-safety | `broken_journal` | ops | 0 | 0 | 0 | 5 | <= 0 ops | PASS | — | — |
| coredir | coredir 0.1.0 | kill-safety | `iterations_copy` | kills | 8 | 8 | 8 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | kill-safety | `iterations_delete` | kills | 6 | 6 | 6 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | kill-safety | `iterations_move` | kills | 6 | 6 | 6 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | kill-safety | `journaled` | kills | 13 | 12 | 13 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | kill-safety | `kill_pass` | bool | 1 | 1 | 1 | 5 | 1..1 bool | PASS | — | — |
| coredir | coredir 0.1.0 | kill-safety | `kills` | kills | 20 | 20 | 20 | 5 | 20..20 kills | PASS | — | — |
| coredir | coredir 0.1.0 | kill-safety | `leftover_temps` | files | 538 | 488 | 565 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | kill-safety | `restore_bad` | files | 0 | 0 | 0 | 5 | <= 0 files | PASS | — | — |

Comparison columns: File Explorer and rustyfiles medians from saved baseline CSVs in `bench-results`: phase0-baseline.csv, phase1e-baseline-explorer.csv, phase1e-baseline-rustyfiles.csv. `—` = not a time or memory metric.

## Comparison with File Explorer and rustyfiles

- File Explorer: explorer.exe 10.0.26100.10068
- rustyfiles: rustyfiles 1.3.4

| Scenario | Metric | CoreDir (median, runs) | File Explorer | rustyfiles | CoreDir vs File Explorer | CoreDir vs rustyfiles |
|---|---|---:|---:|---:|---:|---:|
| copy-10k | `copy_ms` | 1904.7 ms (n=5) | 30925 ms (n=5, PARTIAL) | 5064 ms (n=5) | 16.24x faster | 2.66x faster |
| copy-large | `copy_ms` | 1050.6 ms (n=5) | 4603.4 ms (n=2, PARTIAL) | 7427.6 ms (n=5) | 4.38x faster | 7.07x faster |
| delete-20k | `delete_ms` | 10784.8 ms (n=5) | 84652 ms (n=1, PARTIAL) | 54155.1 ms (n=5) | 7.85x faster | 5.02x faster |
| delete-20k | `undo_ms` | 6747.9 ms (n=5) | not measured | 9966.6 ms (n=5) | — | 1.48x faster |

Smaller is better for every metric in this table. `not measured` = no saved baseline row.
Partial baselines (some runs missing or failed): phase1e-baseline-explorer.csv (see the `note` column of the CSV).

## Notes per metric

- **copy-10k / `attrs_ok` (coredir):** 1 = all 10,000 copies keep the source read-only, hidden, system and temporary attributes and have ARCHIVE set (11 source files carry the four single attributes, three pairs, three triples and all four; the other 9,989 carry ARCHIVE only)
- **copy-10k / `bytes_ok` (coredir):** bytes copied (40,960,000 for 10,000 x 4,096)
- **copy-10k / `copy_ms` (coredir):** app measure: OPCOPY start to completion for 10,000 files x 4,096 bytes (CopyFileEx per file on 5 workers into a temp .coredir-part folder, then one folder rename)
- **copy-10k / `disk_bytes` (coredir):** file bytes counted on disk in the destination
- **copy-10k / `disk_files` (coredir):** files counted on disk in the destination after the copy
- **copy-10k / `failed` (coredir):** files that failed
- **copy-10k / `files_ok` (coredir):** files copied (op_files_done)
- **copy-10k / `meta_files` (coredir):** files compared for copied attributes and timestamps (source vs destination after the copy)
- **copy-10k / `ok` (coredir):** 1 = the copy reported success
- **copy-10k / `skipped` (coredir):** files skipped
- **copy-10k / `times_ok` (coredir):** 1 = all 10,000 copies keep the source last-write time (2020-01-01 00:00:02 UTC) and have creation and last-access in the copy window, not the old source times
- **copy-10k / `wall_ms` (coredir):** bench round trip (write command to reply line)
- **copy-large / `attrs_ok` (coredir):** 1 = big.bin keeps the source read-only, hidden, system and temporary attributes and has ARCHIVE set
- **copy-large / `bytes_ok` (coredir):** bytes copied (4,617,089,024 expected)
- **copy-large / `content_ok` (coredir):** 1 = first, middle and last 1 MiB of big.bin match the source byte for byte (spot check after the copy)
- **copy-large / `copy_ms` (coredir):** app measure: OPCOPY start to completion for one 4,617,089,024-byte file (two-buffer pipeline with unbuffered destination writes, or CopyFileEx fallback, into a temp name, then rename)
- **copy-large / `dest_files` (coredir):** files found in the destination after the copy
- **copy-large / `failed` (coredir):** files that failed
- **copy-large / `meta_files` (coredir):** files compared for copied attributes and timestamps (big.bin source vs destination after the copy)
- **copy-large / `ok` (coredir):** 1 = the copy reported success
- **copy-large / `size_ok` (coredir):** 1 = big.bin exists in the destination with the exact 4,617,089,024-byte size
- **copy-large / `times_ok` (coredir):** 1 = big.bin keeps the source last-write time (2020-01-01 00:00:02 UTC) and has creation and last-access in the copy window, not the old source times
- **copy-large / `wall_ms` (coredir):** bench round trip (write command to reply line)
- **delete-20k / `delete_ms` (coredir):** app measure: OPRECYCLE start to completion for 20,000 files (batch $I/$R move to the Recycle Bin, journaled)
- **delete-20k / `delete_ok` (coredir):** 1 = the delete reported success
- **delete-20k / `failed` (coredir):** files that failed to delete
- **delete-20k / `files_back` (coredir):** files counted in the folder after undo (20,000 expected)
- **delete-20k / `files_deleted` (coredir):** files moved to the Recycle Bin
- **delete-20k / `files_restored` (coredir):** files restored by undo
- **delete-20k / `redoable` (coredir):** redoable journal operations after undo (1)
- **delete-20k / `status_undoable` (coredir):** undoable reported by a separate OPSTATUS
- **delete-20k / `undo_failed` (coredir):** files that failed to restore
- **delete-20k / `undo_ms` (coredir):** app measure: OPUNDO start to completion for 20,000 files (move back from the Recycle Bin $R names)
- **delete-20k / `undo_ok` (coredir):** 1 = undo reported success
- **delete-20k / `undoable` (coredir):** undoable journal operations after undo (0)
- **delete-20k / `undoable_after_delete` (coredir):** undoable journal operations after the delete (1)
- **delete-20k / `wall_delete_ms` (coredir):** bench round trip of OPRECYCLE
- **delete-20k / `wall_undo_ms` (coredir):** bench round trip of OPUNDO
- **kill-safety / `bad_files` (coredir):** complete-looking files with wrong content/size, unexpected files, or lost sources after a kill
- **kill-safety / `broken_journal` (coredir):** restarted helpers whose undo failed or left the journal non-empty
- **kill-safety / `iterations_copy` (coredir):** kills during OPCOPY
- **kill-safety / `iterations_delete` (coredir):** kills during OPRECYCLE
- **kill-safety / `iterations_move` (coredir):** kills during OPMOVE
- **kill-safety / `journaled` (coredir):** iterations where a journal record existed after the kill
- **kill-safety / `kill_pass` (coredir):** 1 = no bad file, no broken journal, all sources restored after 20 forced kills
- **kill-safety / `kills` (coredir):** forced kills (8 during copy, 6 during move, 6 during delete)
- **kill-safety / `leftover_temps` (coredir):** leftover .coredir-part temp files seen (allowed; they never look complete)
- **kill-safety / `restore_bad` (coredir):** source files not back with the original content after undo
