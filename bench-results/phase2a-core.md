# CoreDir Phase 2A benchmark results

Generated 2026-12-31T09:58:01Z from `bench-results/phase2a-runs.csv`.

Test PC: Intel(R) Core(TM) i9-14900KF (24/32 threads), 32 GB RAM, Patriot P400L 2000GB + Micron_5400_MTFDDAV480TGA, Microsoft Windows 11 Home, 26300.10251 26H2, en-US

First run: 2026-12-27T06:12:56Z. Rows in CSV: 400.

Memory values follow the notes per metric: `private_ws_mb` is the private working set (Task Manager "Memory" column), sampled from outside the process. Median, min and max are over the runs of this CSV.

| Target | Version | Scenario | Metric | Unit | Median | Min | Max | Runs | Target limit | Status | File Explorer | rustyfiles |
|---|---|---|---|---|---:|---:|---:|---:|---|---|---|---|
| coredir | coredir 0.1.0 | index-query-5m | `entries` | entries | 5000000 | 5000000 | 5000000 | 5 | 5000000..5000000 entries | PASS | — | — |
| coredir | coredir 0.1.0 | index-query-5m | `folders` | folders | 1001 | 1001 | 1001 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | index-query-5m | `index_mb` | MB | 394.266 | 394.266 | 394.266 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | index-query-5m | `index_ram_mb` | MB | 3.923 | 3.923 | 3.923 | 5 | 0..6 MB | PASS | not measured | not measured |
| coredir | coredir 0.1.0 | index-query-5m | `names` | names | 5001001 | 5001001 | 5001001 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | index-query-5m | `queries` | queries | 25 | 25 | 25 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | index-query-5m | `query_max_ms` | ms | 0.443 | 0.394 | 37.793 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | index-query-5m | `query_ms` | ms | 0.141 | 0.14 | 2.308 | 5 | 0..20 ms | PASS | not measured | not measured |
| coredir | coredir 0.1.0 | index-query-5m | `query_ok` | bool | 1 | 1 | 1 | 5 | 1..1 bool | PASS | — | — |
| coredir | coredir 0.1.0 | index-query-5m | `type_ms` | ms | 30.03 | 30.022 | 31.417 | 5 | 0..50 ms | PASS | not measured | not measured |
| coredir | coredir 0.1.0 | index-build-100k | `build_ms` | ms | 95.416 | 91.3 | 180.071 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | index-build-100k | `build_ok` | bool | 1 | 1 | 1 | 5 | 1..1 bool | PASS | — | — |
| coredir | coredir 0.1.0 | index-build-100k | `entries` | files | 100000 | 100000 | 100000 | 5 | 100000..100000 files | PASS | — | — |
| coredir | coredir 0.1.0 | index-build-100k | `files_scanned` | files | 100000 | 100000 | 100000 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | index-build-100k | `folders` | folders | 0 | 0 | 0 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | index-build-100k | `index_mb` | MB | 9.051 | 9.051 | 9.051 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | index-build-100k | `scan_errors` | errors | 0 | 0 | 0 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | index-build-100k | `scan_ms` | ms | 36.016 | 34.562 | 123.307 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | index-build-100k | `write_ms` | ms | 56.886 | 56.738 | 60.773 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | index-build-1m | `build_ms` | ms | 1033.652 | 1022.568 | 2644.02 | 5 | 0..60000 ms | PASS | not measured | not measured |
| coredir | coredir 0.1.0 | index-build-1m | `build_ok` | bool | 1 | 1 | 1 | 5 | 1..1 bool | PASS | — | — |
| coredir | coredir 0.1.0 | index-build-1m | `elevated` | bool | 0 | 0 | 0 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | index-build-1m | `entries` | files | 1000000 | 1000000 | 1000000 | 5 | 1000000..1000000 files | PASS | — | — |
| coredir | coredir 0.1.0 | index-build-1m | `files_scanned` | files | 1000000 | 1000000 | 1000000 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | index-build-1m | `folders` | folders | 1000 | 1000 | 1000 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | index-build-1m | `index_mb` | MB | 90.133 | 90.133 | 90.133 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | index-build-1m | `scan_errors` | errors | 0 | 0 | 0 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | index-build-1m | `scan_ms` | ms | 366.448 | 363.294 | 1984.275 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | index-build-1m | `write_ms` | ms | 662.059 | 657.266 | 676.698 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | index-build-1m-admin | `build_ms` | ms | 2487.902 | 2418.153 | 4588.519 | 5 | 0..5000 ms | PASS | not measured | not measured |
| coredir | coredir 0.1.0 | index-build-1m-admin | `build_ok` | bool | 1 | 1 | 1 | 5 | 1..1 bool | PASS | — | — |
| coredir | coredir 0.1.0 | index-build-1m-admin | `elevated` | bool | 1 | 1 | 1 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | index-build-1m-admin | `entries` | files | 1000000 | 1000000 | 1000000 | 5 | 1000000..1000000 files | PASS | — | — |
| coredir | coredir 0.1.0 | index-build-1m-admin | `files_scanned` | files | 1000000 | 1000000 | 1000000 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | index-build-1m-admin | `folders` | folders | 1000 | 1000 | 1000 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | index-build-1m-admin | `index_mb` | MB | 90.133 | 90.133 | 90.133 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | index-build-1m-admin | `mft_in_use` | records | 2121642 | 2121642 | 2121642 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | index-build-1m-admin | `mft_mb` | MB | 2076.5 | 2076.5 | 2076.5 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | index-build-1m-admin | `mft_ms` | ms | 1810.907 | 1748.184 | 3937.439 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | index-build-1m-admin | `mft_records` | records | 2126336 | 2126336 | 2126336 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | index-build-1m-admin | `scan_errors` | errors | 0 | 0 | 0 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | index-build-1m-admin | `write_ms` | ms | 655.073 | 618.638 | 722.284 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | index-live | `base_ms` | ms | 1.129 | 1.115 | 1.226 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | index-live | `catchup_ms` | ms | 0.633 | 0.526 | 1.634 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | index-live | `caught_up` | bool | 1 | 1 | 1 | 5 | 1..1 bool | PASS | — | — |
| coredir | coredir 0.1.0 | index-live | `delta_records` | records | 20 | 18 | 21 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | index-live | `elevated` | bool | 0 | 0 | 0 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | index-live | `entries` | files | 200 | 200 | 200 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | index-live | `find_median_ms` | ms | 0.072 | 0.026 | 0.106 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | index-live | `find_ms` | ms | 0.133 | 0.071 | 0.382 | 5 | 0..1000 ms | PASS | not measured | not measured |
| coredir | coredir 0.1.0 | index-live | `live_ok` | bool | 1 | 1 | 1 | 5 | 1..1 bool | PASS | — | — |
| coredir | coredir 0.1.0 | index-live | `reload_ok` | bool | 1 | 1 | 1 | 5 | 1..1 bool | PASS | — | — |
| coredir | coredir 0.1.0 | index-live | `usn_dirs` | folders | 2 | 2 | 2 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | index-live | `usn_dirs_refreshed` | folders | 2 | 2 | 2 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | index-live | `usn_records` | records | 11 | 10 | 11 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | index-live | `usn_unresolved` | folders | 1 | 0 | 1 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | index-autocomplete | `ac_ms` | ms | 33.42 | 32.56 | 34.53 | 5 | 0..50 ms | PASS | not measured | not measured |
| coredir | coredir 0.1.0 | index-autocomplete | `ac_ok` | bool | 1 | 1 | 1 | 5 | 1..1 bool | PASS | — | — |
| coredir | coredir 0.1.0 | index-autocomplete | `elevated` | bool | 0 | 0 | 0 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | index-autocomplete | `entries` | entries | 5000000 | 5000000 | 5000000 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | index-autocomplete | `query_ms` | ms | 0.7 | 0.67 | 1.45 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | index-autocomplete | `suggestions` | suggestions | 8 | 8 | 8 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | index-startup | `caught_up` | bool | 1 | 1 | 1 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | index-startup | `elevated` | bool | 0 | 0 | 0 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | index-startup | `entries` | files | 201 | 201 | 201 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | index-startup | `found_ms` | ms | 147.7 | 146.41 | 149.239 | 5 | 0..1000 ms | PASS | not measured | not measured |
| coredir | coredir 0.1.0 | index-startup | `ping_ms` | ms | 4.624 | 4.538 | 4.905 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | index-startup | `polls` | polls | 1 | 1 | 1 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | index-startup | `startup_ms` | ms | 8.38 | 8.17 | 8.51 | 5 | 0..1000 ms | PASS | not measured | not measured |
| coredir | coredir 0.1.0 | index-startup | `startup_ok` | bool | 1 | 1 | 1 | 5 | 1..1 bool | PASS | — | — |
| coredir | coredir 0.1.0 | index-health | `bad_reported` | bool | 1 | 1 | 1 | 5 | 1..1 bool | PASS | — | — |
| coredir | coredir 0.1.0 | index-health | `disk_mb` | MB | 18.102 | 18.102 | 18.102 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | index-health | `elevated` | bool | 0 | 0 | 0 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | index-health | `health_ok` | bool | 1 | 1 | 1 | 5 | 1..1 bool | PASS | — | — |
| coredir | coredir 0.1.0 | index-health | `pings` | pings | 171 | 147 | 185 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | index-health | `rebuild_ms` | ms | 117.5 | 100.49 | 126.96 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | index-health | `rebuilt_ok` | bool | 1 | 1 | 1 | 5 | 1..1 bool | PASS | — | — |
| coredir | coredir 0.1.0 | index-health | `startup_ms` | ms | 8.18 | 5.97 | 9.27 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | index-health | `ui_ping_ms` | ms | 1.004 | 0.977 | 1.047 | 5 | 0..200 ms | PASS | not measured | not measured |
| coredir | coredir 0.1.0 | index-health | `version` | version | 1 | 1 | 1 | 5 |  |  | — | — |

Comparison columns: File Explorer and rustyfiles medians from saved baseline CSVs in `bench-results`: phase0-baseline.csv, phase1e-baseline-explorer.csv, phase1e-baseline-rustyfiles.csv, phase2d-baseline-explorer.csv. `—` = not a time or memory metric.

## Comparison with File Explorer and rustyfiles

- File Explorer: explorer.exe 10.0.26100.10068, explorer.exe 10.0.26100.10068 (ZIP folder handler via Shell.Application COM)
- rustyfiles: rustyfiles 1.3.4

| Scenario | Metric | CoreDir (median, runs) | File Explorer | rustyfiles | CoreDir vs File Explorer | CoreDir vs rustyfiles |
|---|---|---:|---:|---:|---:|---:|
| index-autocomplete | `ac_ms` | 33.4 ms (n=5) | not measured | not measured | — | — |
| index-build-1m | `build_ms` | 1033.7 ms (n=5) | not measured | not measured | — | — |
| index-build-1m-admin | `build_ms` | 2487.9 ms (n=5) | not measured | not measured | — | — |
| index-health | `ui_ping_ms` | 1 ms (n=5) | not measured | not measured | — | — |
| index-live | `find_ms` | 0.1 ms (n=5) | not measured | not measured | — | — |
| index-query-5m | `index_ram_mb` | 3.92 MB (n=5) | not measured | not measured | — | — |
| index-query-5m | `query_ms` | 0.1 ms (n=5) | not measured | not measured | — | — |
| index-query-5m | `type_ms` | 30 ms (n=5) | not measured | not measured | — | — |
| index-startup | `found_ms` | 147.7 ms (n=5) | not measured | not measured | — | — |
| index-startup | `startup_ms` | 8.4 ms (n=5) | not measured | not measured | — | — |

Smaller is better for every metric in this table. `not measured` = no saved baseline row.
Partial baselines (some runs missing or failed): phase1e-baseline-explorer.csv (see the `note` column of the CSV).

## Notes per metric

- **index-query-5m / `entries` (coredir):** 5,000,000 synthetic names in the index
- **index-query-5m / `folders` (coredir):** folders in the index (1,000 + root)
- **index-query-5m / `index_mb` (coredir):** size of the .cdix file on disk
- **index-query-5m / `index_ram_mb` (coredir):** resident pages of the mapped .cdix view after the queries (QueryWorkingSetEx) plus the in-memory block directory
- **index-query-5m / `names` (coredir):** unique names in the dictionary
- **index-query-5m / `queries` (coredir):** queries in the median
- **index-query-5m / `query_max_ms` (coredir):** slowest of the 25 queries
- **index-query-5m / `query_ms` (coredir):** median of 25 queries (8 exact, 8 prefix, 9 substring), limit 50 hits, over 5,000,000 names
- **index-query-5m / `query_ok` (coredir):** 1 = every query returned valid hits with the right fields and the typed prefixes matched
- **index-query-5m / `type_ms` (coredir):** worst key-to-results time for 8 keys (30 ms debounce + query), limit 50 hits
- **index-build-100k / `build_ms` (coredir):** scan + sort + write of the .cdix snapshot for the real 100,000-file folder (flat, one folder)
- **index-build-100k / `build_ok` (coredir):** 1 = 100,000 entries, 1 folder (root), 0 scan errors, 4 sample files found by name with the right path, size, mtime and attributes (4/4 sample files match path, size, mtime and attributes on disk)
- **index-build-100k / `entries` (coredir):** entries in the index
- **index-build-100k / `files_scanned` (coredir):** files found by the scan
- **index-build-100k / `folders` (coredir):** subfolders found by the scan
- **index-build-100k / `index_mb` (coredir):** size of the .cdix file on disk
- **index-build-100k / `scan_errors` (coredir):** folders or entries the scan could not read
- **index-build-100k / `scan_ms` (coredir):** one FindFirstFileExW / FindNextFileW pass over 100,000 files into memory
- **index-build-100k / `write_ms` (coredir):** dictionary sort, entries sort, trigram index and file write
- **index-build-1m / `build_ms` (coredir):** full build of the real 1,000,000-file tree (1,000 folders) without admin: scan + sort + trigram index + write
- **index-build-1m / `build_ok` (coredir):** 1 = 1,000,000 entries, 1,001 folders (with root), 0 scan errors, 4 sample files in 4 folders found by name with the right path, size, mtime and attributes (4/4 sample files match path, size, mtime and attributes on disk)
- **index-build-1m / `elevated` (coredir):** 0 = the build ran in a normal (not elevated) process
- **index-build-1m / `entries` (coredir):** entries in the index
- **index-build-1m / `files_scanned` (coredir):** files found by the scan
- **index-build-1m / `folders` (coredir):** subfolders found by the scan (1,000 folders of 1,000 files)
- **index-build-1m / `index_mb` (coredir):** size of the .cdix file on disk
- **index-build-1m / `scan_errors` (coredir):** folders or entries the scan could not read
- **index-build-1m / `scan_ms` (coredir):** folder walk of 1,000,000 files into memory with FindFirstFileExW / FindNextFileW, no admin
- **index-build-1m / `write_ms` (coredir):** dictionary sort, entries sort, trigram index and file write
- **index-build-1m-admin / `build_ms` (coredir):** full admin fast build of the 1,000,000-file tree: read the NTFS MFT + add the subtree + sort + trigram index + write
- **index-build-1m-admin / `build_ok` (coredir):** 1 = 1,000,000 entries, 1,001 folders (with root), 0 errors, 4 sample files in 4 folders found by name with the right path, size, mtime and attributes (4/4 sample files match path, size, mtime and attributes on disk)
- **index-build-1m-admin / `elevated` (coredir):** 1 = the build ran with administrator rights (needed to open the volume MFT)
- **index-build-1m-admin / `entries` (coredir):** entries in the index
- **index-build-1m-admin / `files_scanned` (coredir):** files in the subtree added from the MFT
- **index-build-1m-admin / `folders` (coredir):** subfolders in the subtree added from the MFT
- **index-build-1m-admin / `index_mb` (coredir):** size of the .cdix file on disk
- **index-build-1m-admin / `mft_in_use` (coredir):** in-use base records with a name on the volume
- **index-build-1m-admin / `mft_mb` (coredir):** bytes of the MFT data stream read
- **index-build-1m-admin / `mft_ms` (coredir):** read the volume MFT directly and add the 1,000,000-file subtree to the builder
- **index-build-1m-admin / `mft_records` (coredir):** MFT records read on the volume (all records, in use or not)
- **index-build-1m-admin / `scan_errors` (coredir):** subtree or MFT records the build could not parse
- **index-build-1m-admin / `write_ms` (coredir):** dictionary sort, entries sort, trigram index and file write
- **index-live / `base_ms` (coredir):** scan + write of the base snapshot of data/live (200 files, 4 folders)
- **index-live / `catchup_ms` (coredir):** USN journal catch-up: read the journal from the saved USN and re-read the changed folders
- **index-live / `caught_up` (coredir):** 1 = 3 files created and 1 file deleted while the watch was off were found/hidden after the USN catch-up, with no delta errors and no rebuild request
- **index-live / `delta_records` (coredir):** records in the delta file after the run (before cleanup)
- **index-live / `elevated` (coredir):** 0 = the live-update run used no administrator rights
- **index-live / `entries` (coredir):** files in the base snapshot of data/live (200 files in 4 folders)
- **index-live / `find_median_ms` (coredir):** median of the 5 save-to-query-hit times
- **index-live / `find_ms` (coredir):** worst save-to-query-hit time for 5 new files saved one at a time while the ReadDirectoryChangesW watch runs (query polled in a yield loop, 2 s limit per file, right path/size/mtime/attributes required; needs no admin)
- **index-live / `live_ok` (coredir):** 1 = all 5 new files found by query with the right path, size, mtime and attributes, and 0 delta write errors
- **index-live / `reload_ok` (coredir):** 1 = reopening the base snapshot + delta file still finds the caught-up files and hides the deleted one
- **index-live / `usn_dirs` (coredir):** distinct parent folders inside data/live named by the USN records
- **index-live / `usn_dirs_refreshed` (coredir):** changed parent folders re-read from disk and applied to the delta
- **index-live / `usn_records` (coredir):** USN journal records read in the catch-up window (unprivileged read without names; parent folders resolved with OpenFileById)
- **index-live / `usn_unresolved` (coredir):** parent folders whose FRN could not be resolved with OpenFileById (deleted or inaccessible; records outside data/live are ignored)
- **index-autocomplete / `ac_ms` (coredir):** worst time from the ADDRTYPE command (typing) to the painted folder suggestion list over 6 typed prefixes (30 ms debounce + index completion + paint), address bar in coredir.exe
- **index-autocomplete / `ac_ok` (coredir):** 1 = all 6 typed prefixes returned the right folder suggestions in the address-bar edit state (6 typed prefixes returned the right folder suggestions (path prefixes, name prefix/substring, drive root), capped at 8)
- **index-autocomplete / `elevated` (coredir):** 0 = normal shell
- **index-autocomplete / `entries` (coredir):** entries in the synthetic index behind the completion
- **index-autocomplete / `query_ms` (coredir):** worst time inside the index folder completion (5,000,000 entries, 1,000 folders, worker thread)
- **index-autocomplete / `suggestions` (coredir):** number of suggestions for the first typed prefix (path prefix, capped at 8)
- **index-startup / `caught_up` (coredir):** 1 = startup USN catch-up ran without a rebuild request
- **index-startup / `elevated` (coredir):** 0 = normal shell
- **index-startup / `entries` (coredir):** snapshot entries reported at startup (200 data/live files + 1 extra file present when the snapshot was built)
- **index-startup / `found_ms` (coredir):** from launching coredir.exe --stdio to the 3 new files found by SEARCH and the deleted file hidden
- **index-startup / `ping_ms` (coredir):** worst STATUS round trip while the worker started (UI thread responsive; number of STATUS polls in `polls`)
- **index-startup / `polls` (coredir):** STATUS polls sent while waiting for the startup index report
- **index-startup / `startup_ms` (coredir):** worker startup pass at app launch: open the snapshot, USN journal catch-up, start the ReadDirectoryChangesW watch (off the UI thread)
- **index-startup / `startup_ok` (coredir):** 1 = startup report ready, catch-up clean, watch running and a file saved after launch found, volume ok/version 1, 3 new files found, deleted file hidden, 201 entries (startup catch-up found the 3 files saved while the app was closed, hid the deleted file, started the watch (a file saved after launch was found in 4.0 ms); 201 snapshot entries)
- **index-health / `bad_reported` (coredir):** 1 = the snapshot with a wrong version byte is reported with ok false, version 9 and an error that names the version
- **index-health / `disk_mb` (coredir):** index disk use reported by INDEXSTATUS (snapshots + delta files)
- **index-health / `elevated` (coredir):** 0 = normal shell
- **index-health / `health_ok` (coredir):** 1 = INDEXSTATUS reported D (100,000 entries, version 1, disk bytes) and bad-version E (ok false, version 9, error) (health reported D (100,000 entries, version 1) and bad E (version 9, error); rebuild D completed; search and health ok after; UI answered STATUS pings during the rebuild; INDEXREBUILD E repaired the bad-version snapshot (version 1, 100,000 entries))
- **index-health / `pings` (coredir):** STATUS pings answered during the rebuild
- **index-health / `rebuild_ms` (coredir):** index rebuild of data/100k (100,000 files, full scan without admin) in the worker
- **index-health / `rebuilt_ok` (coredir):** 1 = INDEXREBUILD D rebuilt one snapshot, D reports 100,000 entries and rebuilt true, a search finds a file, bad E still reported (health reported D (100,000 entries, version 1) and bad E (version 9, error); rebuild D completed; search and health ok after; UI answered STATUS pings during the rebuild; INDEXREBUILD E repaired the bad-version snapshot (version 1, 100,000 entries))
- **index-health / `startup_ms` (coredir):** worker startup pass with a 100,000-entry snapshot and one bad-version snapshot in the index folder
- **index-health / `ui_ping_ms` (coredir):** worst STATUS round trip while INDEXREBUILD D ran in the worker (UI thread never blocked; number of pings in `pings`)
- **index-health / `version` (coredir):** format version reported for the good snapshot
