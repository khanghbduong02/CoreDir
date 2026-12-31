# CoreDir Phase 1E benchmark results (Defender exclusion)

Generated 2026-12-25T08:12:20Z from `bench-results/phase1e-runs-defender-exclusion.csv`.

Test PC: Intel(R) Core(TM) i9-14900KF (24/32 threads), 32 GB RAM, Patriot P400L 2000GB + Micron_5400_MTFDDAV480TGA, Microsoft Windows 11 Home, 26300.10251 26H2, en-US

First run: 2026-12-25T08:08:06Z. Rows in CSV: 205.

Memory is the private working set (Task Manager "Memory" column), sampled from outside the process. Median, min and max are over the runs of this CSV.

| Target | Version | Scenario | Metric | Unit | Median | Min | Max | Runs | Target limit | Status |
|---|---|---|---|---|---:|---:|---:|---:|---|---|
| coredir | coredir 0.1.0 | copy-10k | `bytes_ok` | bytes | 40960000 | 40960000 | 40960000 | 5 | 40960000..40960000 bytes | PASS |
| coredir | coredir 0.1.0 | copy-10k | `copy_ms` | ms | 2565.68 | 2560.1 | 2984.77 | 5 | 0..800 ms | FAIL |
| coredir | coredir 0.1.0 | copy-10k | `disk_bytes` | bytes | 40960000 | 40960000 | 40960000 | 5 |  |  |
| coredir | coredir 0.1.0 | copy-10k | `disk_files` | files | 10000 | 10000 | 10000 | 5 | 10000..10000 files | PASS |
| coredir | coredir 0.1.0 | copy-10k | `failed` | files | 0 | 0 | 0 | 5 | <= 0 files | PASS |
| coredir | coredir 0.1.0 | copy-10k | `files_ok` | files | 10000 | 10000 | 10000 | 5 | 10000..10000 files | PASS |
| coredir | coredir 0.1.0 | copy-10k | `ok` | bool | 1 | 1 | 1 | 5 | 1..1 bool | PASS |
| coredir | coredir 0.1.0 | copy-10k | `skipped` | files | 0 | 0 | 0 | 5 |  |  |
| coredir | coredir 0.1.0 | copy-10k | `wall_ms` | ms | 2581.158 | 2573.63 | 3005.524 | 5 |  |  |
| coredir | coredir 0.1.0 | copy-large | `bytes_ok` | bytes | 4617089024 | 4617089024 | 4617089024 | 5 | 4617089024..4617089024 bytes | PASS |
| coredir | coredir 0.1.0 | copy-large | `copy_ms` | ms | 3061.18 | 2712.63 | 3745.89 | 5 | 0..1300 ms | FAIL |
| coredir | coredir 0.1.0 | copy-large | `dest_files` | files | 1 | 1 | 1 | 5 |  |  |
| coredir | coredir 0.1.0 | copy-large | `failed` | files | 0 | 0 | 0 | 5 | <= 0 files | PASS |
| coredir | coredir 0.1.0 | copy-large | `ok` | bool | 1 | 1 | 1 | 5 | 1..1 bool | PASS |
| coredir | coredir 0.1.0 | copy-large | `size_ok` | bool | 1 | 1 | 1 | 5 | 1..1 bool | PASS |
| coredir | coredir 0.1.0 | copy-large | `wall_ms` | ms | 3070.636 | 2721.508 | 3754.708 | 5 |  |  |
| coredir | coredir 0.1.0 | delete-20k | `delete_ms` | ms | 9733.18 | 9541.9 | 10786.7 | 5 | 0..500 ms | FAIL |
| coredir | coredir 0.1.0 | delete-20k | `delete_ok` | bool | 1 | 1 | 1 | 5 |  |  |
| coredir | coredir 0.1.0 | delete-20k | `failed` | files | 0 | 0 | 0 | 5 | <= 0 files | PASS |
| coredir | coredir 0.1.0 | delete-20k | `files_back` | files | 20000 | 20000 | 20000 | 5 | 20000..20000 files | PASS |
| coredir | coredir 0.1.0 | delete-20k | `files_deleted` | files | 20000 | 20000 | 20000 | 5 | 20000..20000 files | PASS |
| coredir | coredir 0.1.0 | delete-20k | `files_restored` | files | 20000 | 20000 | 20000 | 5 | 20000..20000 files | PASS |
| coredir | coredir 0.1.0 | delete-20k | `redoable` | ops | 1 | 1 | 1 | 5 |  |  |
| coredir | coredir 0.1.0 | delete-20k | `status_undoable` | ops | 0 | 0 | 0 | 5 |  |  |
| coredir | coredir 0.1.0 | delete-20k | `undo_failed` | files | 0 | 0 | 0 | 5 | <= 0 files | PASS |
| coredir | coredir 0.1.0 | delete-20k | `undo_ms` | ms | 5648.42 | 5385.72 | 8164.8 | 5 | 0..2000 ms | FAIL |
| coredir | coredir 0.1.0 | delete-20k | `undo_ok` | bool | 1 | 1 | 1 | 5 | 1..1 bool | PASS |
| coredir | coredir 0.1.0 | delete-20k | `undoable` | ops | 0 | 0 | 0 | 5 |  |  |
| coredir | coredir 0.1.0 | delete-20k | `undoable_after_delete` | ops | 1 | 1 | 1 | 5 |  |  |
| coredir | coredir 0.1.0 | delete-20k | `wall_delete_ms` | ms | 9779.364 | 9586.303 | 10824.42 | 5 |  |  |
| coredir | coredir 0.1.0 | delete-20k | `wall_undo_ms` | ms | 5667.726 | 5404.567 | 8183.913 | 5 |  |  |
| coredir | coredir 0.1.0 | kill-safety | `bad_files` | files | 0 | 0 | 0 | 5 | <= 0 files | PASS |
| coredir | coredir 0.1.0 | kill-safety | `broken_journal` | ops | 0 | 0 | 0 | 5 | <= 0 ops | PASS |
| coredir | coredir 0.1.0 | kill-safety | `iterations_copy` | kills | 8 | 8 | 8 | 5 |  |  |
| coredir | coredir 0.1.0 | kill-safety | `iterations_delete` | kills | 6 | 6 | 6 | 5 |  |  |
| coredir | coredir 0.1.0 | kill-safety | `iterations_move` | kills | 6 | 6 | 6 | 5 |  |  |
| coredir | coredir 0.1.0 | kill-safety | `journaled` | kills | 15 | 14 | 15 | 5 |  |  |
| coredir | coredir 0.1.0 | kill-safety | `kill_pass` | bool | 1 | 1 | 1 | 5 | 1..1 bool | PASS |
| coredir | coredir 0.1.0 | kill-safety | `kills` | kills | 20 | 20 | 20 | 5 | 20..20 kills | PASS |
| coredir | coredir 0.1.0 | kill-safety | `leftover_temps` | files | 5 | 4 | 7 | 5 |  |  |
| coredir | coredir 0.1.0 | kill-safety | `restore_bad` | files | 0 | 0 | 0 | 5 | <= 0 files | PASS |

## Notes per metric

- **copy-10k / `bytes_ok` (coredir):** bytes copied (40,960,000 for 10,000 x 4,096)
- **copy-10k / `copy_ms` (coredir):** app measure: OPCOPY start to completion for 10,000 files x 4,096 bytes (temp name then rename per file, parallel workers)
- **copy-10k / `disk_bytes` (coredir):** file bytes counted on disk in the destination
- **copy-10k / `disk_files` (coredir):** files counted on disk in the destination after the copy
- **copy-10k / `failed` (coredir):** files that failed
- **copy-10k / `files_ok` (coredir):** files copied (op_files_done)
- **copy-10k / `ok` (coredir):** 1 = the copy reported success
- **copy-10k / `skipped` (coredir):** files skipped
- **copy-10k / `wall_ms` (coredir):** bench round trip (write command to reply line)
- **copy-large / `bytes_ok` (coredir):** bytes copied (4,617,089,024 expected)
- **copy-large / `copy_ms` (coredir):** app measure: OPCOPY start to completion for one 4,617,089,024-byte file (CopyFileEx into a temp name, then rename)
- **copy-large / `dest_files` (coredir):** files found in the destination after the copy
- **copy-large / `failed` (coredir):** files that failed
- **copy-large / `ok` (coredir):** 1 = the copy reported success
- **copy-large / `size_ok` (coredir):** 1 = big.bin exists in the destination with the exact 4,617,089,024-byte size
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
