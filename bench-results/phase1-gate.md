# CoreDir Phase 1 gate

Date: 26 December 2026
Binary: release build with the round-5 engine (D-076) and the D-077 copy-metadata follow-up; 1E bench re-run with the D-079 copy-metadata check (D-079; the D-077 re-run is kept as `bench-results/phase1e-runs-d077.csv`)
Tests: `cargo test --release --workspace` = **141 pass**, 0 fail (1 ignored: `perf_probe`)
Command: `./target/release/coredir-bench.exe gate --phase 1 --csv bench-results` → exit code 1

## Result: PHASE 1 GATE: FAIL

Gate 1D (shell look and feel), Gate 1F (warm helper) and the Phase 0 / 1A–1C gates pass. Gate 1E (file actions) is **STOP**: all operations are correct and crash-safe, the copied attributes and timestamps are verified by the bench, copy-large passes its 1300 ms target, but three timing targets fail (copy-10k 2.4× over, delete-20k 21.6× over, undo-20k 3.4× over). The plan's stop rule applied: the owner reviewed the options and accepted Gate 1E as STOP, with the targets unchanged (26 December 2026, D-081). The gate command stays STOP / FAIL; see "Owner decision" below.

| Milestone | Result | Key measured values (median of 5 runs) |
|---|---|---|
| Phase 0 — Proof | PASS | (see `bench-results/phase0-report.md`) |
| Phase 1A — App skeleton | PASS | (see `bench-results/phase1a-report.md`) |
| Phase 1B — The file list | PASS | (see `bench-results/phase1b-report.md`) |
| Phase 1C — Navigation | PASS | (see `bench-results/phase1c-report.md`) |
| Phase 1D — Shell look and feel | PASS | 5 runs (see `bench-results/phase1d-report.md`) |
| Phase 1E — File actions | **STOP** (FAIL) | copy-10k 1904.7 ms (target ≤ 800 ms, FAIL 2.4×); copy-large 1050.6 ms (target ≤ 1300 ms, **PASS**, 4 of 5 runs under 1300 ms, one run 1504.7 ms above the target, `content_ok` 1, `attrs_ok` 1, `times_ok` 1); delete-20k 10784.8 ms (target ≤ 500 ms, FAIL 21.6×); undo-20k 6747.9 ms (target ≤ 2000 ms, FAIL 3.4×); kill safety PASS 5/5 |
| Phase 1F — Warm helper, settings | PASS | 5 runs (see `bench-results/phase1f-report.md`) |

## Owner decision (26 December 2026, D-081)

**Decision: accept Gate 1E as STOP and move on (gate doc option 3).** The three timing targets stay unchanged in the plan and in `coredir-bench`: copy-10k ≤ 800 ms, delete-20k ≤ 500 ms, undo-20k ≤ 2000 ms. No target number was changed. Copy-large passes (1050.6 ms ≤ 1300 ms); correctness, copied attributes/timestamps and kill safety pass in 5/5 runs.

Why: each missed target is below the measured raw floor on this PC with Defender real-time protection on — copy-10k 0.8 s vs 1110–1282 ms just to create and write 10,000 4 KB files (and 738–902 ms to create 10,000 empty files); delete-20k 0.5 s vs 7.3–8.3 s of raw `$R` move and `$I` write work; undo-20k 2.0 s vs 4.8 s of raw move-back and `$I` delete work. Rounds 1–6 (D-080) found no faster safe method; the Defender exclusion experiment (D-068) still failed all four targets on the round-2 binary, and round 5 with Defender on is faster than it for copy-10k. CoreDir is the fastest of the three apps in every 1E row with comparison data (rustyfiles 1.48×–7.07× slower, File Explorer 4.38×–16.24× slower).

Effect: the machine gate is unchanged — `gate --phase 1e` exits 1 with `PHASE 1E GATE: STOP` and `gate --phase 1` exits 1 with `PHASE 1 GATE: FAIL`. The owner accepts the STOP and moves on; the next milestone is Phase 2 (not started). The three timing gaps are carried as an open file-actions performance item for a later phase. Other open Phase 1 items stay listed in `docs/status.md` (30-minute manual use test not done; unbuilt 1D/1E bullets of D-064).

## Gate 1E numbers (D-079 re-run, current binary)

| Gate | Median (min–max) | Round 5 median | Round 4 median | Round 3 median | Target | Result |
|---|---|---|---|---|---|---|
| `copy-10k/copy_ms` | **1904.7 ms** (1888.5–1919.4) | 1758.5 ms | 2884.2 ms | 2775.3 ms | ≤ 800 ms | FAIL (2.4×) |
| `copy-large/copy_ms` | **1050.6 ms** (1032.4–1504.7; 4 of 5 runs 1032.4–1090.4, one run 1504.7 above the target; `ok 1`, `size_ok 1`, `content_ok 1`, `attrs_ok 1`, `times_ok 1` in 5/5) | 1037.6 ms | 1049.7 ms | 1330.7 ms | ≤ 1300 ms | **PASS** (249 ms under) |
| `delete-20k/delete_ms` | **10784.8 ms** (10143.3–11931.6) | 9501.0 ms | 10039.4 ms | 9665.2 ms | ≤ 500 ms | FAIL (21.6×) |
| `delete-20k/undo_ms` | **6747.9 ms** (6300.4–6979.2) | 5593.4 ms | 6224.9 ms | 5465.3 ms | ≤ 2000 ms | FAIL (3.4×) |
| `kill-safety/kill_pass` | **1** in 5/5 runs (bad_files 0, broken_journal 0, restore_bad 0; 12–13 of 20 kills hit a written journal; leftover temps 488–565, median 538) | 1 | 1 | 1 | 1 | PASS |

Every operation was correct in 5/5 runs (`ok = 1`, `failed = 0`, `files_ok` 10000, `files_deleted` 20000, `files_back` 20000, `undo_ok` 1, `size_ok` 1, `content_ok` 1). Copy metadata (D-079): `attrs_ok` 1, `times_ok` 1 and `meta_files` 10000 (copy-10k) / 1 (copy-large) in 5/5 runs; both booleans are gate conditions and fail the gate when 0 or missing. Raw CSV: `bench-results/phase1e-runs.csv` (240 rows, 48 metrics, D-079 re-run). Generated table: `bench-results/phase1e-core.md`. Raw gate output: `bench-results/phase1e-gate.txt` and `bench-results/phase1-gate.txt`. Earlier 1E sets: `bench-results/phase1e-runs-before-opt.csv` (round 1), `bench-results/phase1e-runs-round2.csv`, `bench-results/phase1e-runs-round3.csv`, `bench-results/phase1e-runs-round4a.csv` (first round-4 set), `bench-results/phase1e-runs-before-round5.csv` (round-4 final set, D-075), `bench-results/phase1e-runs-round5.csv` (round-5 final set, D-076), `bench-results/phase1e-runs-d077.csv` (D-077 re-run, D-078), `bench-results/phase1e-runs-defender-exclusion.csv` (D-068). Full report: `bench-results/phase1e-report.md`.

## Comparison with File Explorer and rustyfiles

Medians from saved baseline CSVs on the same PC and the same data sets (D-069). `coredir-bench run`, `report` and `gate` always print this comparison.

| Check | CoreDir (5 runs) | File Explorer | rustyfiles 1.3.4 (5 runs) | Target | CoreDir vs File Explorer | CoreDir vs rustyfiles |
|---|---:|---:|---:|---:|---:|---:|
| Copy 10,000 small files | **1904.7 ms** | 30925 ms (5 runs) | 5064 ms | ≤ 800 ms | 16.24× faster | 2.66× faster |
| Copy one 4.3 GiB file | **1050.6 ms** | 4603.4 ms (2 valid runs; partial) | 7427.6 ms | ≤ 1300 ms | 4.38× faster | 7.07× faster |
| Delete 20,000 files to Recycle Bin | **10784.8 ms** | 84652 ms (1 run; partial) | 54155.1 ms | ≤ 500 ms | 7.85× faster | 5.02× faster |
| Undo restores 20,000 files | **6747.9 ms** | not completed (automation failed after 263 s) | 9966.6 ms | ≤ 2000 ms | — | 1.48× faster |

CoreDir is the fastest of the three in every row where the other app completed; rustyfiles is 1.48×–7.07× slower, File Explorer 4.38×–16.24× slower (partial baseline: copy-10k 5 runs, copy-large 2 runs, delete-20k 1 run, undo not completed). The rustyfiles baseline has 5 valid runs for each scenario, all `ok = 1`. The File Explorer 1E numbers came from one temporary UI-automation pass (foreground keyboard and clipboard); the bench does not re-run it. Evidence: `bench-results/phase1e-baseline-rustyfiles.csv`, `bench-results/phase1e-baseline-explorer.csv`.

## Fifth optimization round (D-076)

- **copy-10k:** tree copies (`run_tree_copy` → `copy_small_direct`) now use one `CopyFileExW` call per small file on 5 workers (`TREE_WORKERS`) instead of open + read + write + close on 2 workers; cancel is checked before and after each file, a failed or canceled call removes the temp file, verify (`files_equal`) is unchanged. Probes on the bench's 10,000 source files: `CopyFileEx` 5 workers 1450–1500 ms (4 passes), 4 workers 1492–1509, 3 workers 1567–1617, 6 workers 1481–1591; `CopyFile2` 5 workers 1421–1534; the old loop 2 workers 2365 ms (thread sweep 1–16 workers 2204–2691). Rejected: `COPY_FILE_NO_BUFFERING` (1469 ms, no gain), `CopyFile2` (equal), `CREATE_NEW`, no `SEQUENTIAL_SCAN`, exclusive share, short-read EOF, unbuffered write (2190–3723 ms).
- **Recorded result (round-5 set, kept as `bench-results/phase1e-runs-round5.csv`):** copy-10k median **1758.5 ms** (runs 1729.4–1800.9), down from 2884.2 ms in round 4 (**−39.0 %**) and 2775.3 ms in round 3; 2.2× over the 800 ms target at that time.
- **delete-20k and undo-20k:** probes (4,000-file runs scaled to 20k; real `D:` Recycle Bin folder, probe tags restored and deleted) found no repeatable win: raw `$R` move 166–193 µs/file (handle rename 169–174, NT relative open + set 168–178, 2 threads ~1200 µs, 4 threads ~5900–7400 µs), raw `$I` write 186–217 µs/file (2 workers best; NT relative 202–210, unbuffered 212–337), raw `$I` delete 62–83 µs/file (NT disposition 68–74), replicated delete pipeline 364 µs/file (7.3 s at 20k; chunk 8192: 7.4 s), concurrent undo moves + `$I` deletes 15–20 % slower than chunked, tag order and worker-block layout no gain, journal work ~25 ms per 20k entries, engine trace delete 8.28 s = 0.04 prepass + 0.02 journal + 3.87 moves + 4.34 `$I` writes + 0.02 journal update, undo 5.15 s = 3.66 moves + 1.46 `$I` deletes. **No engine change was kept for delete or undo.** Their round-5 recorded medians are delete 9501.0 ms (−5.4 % vs round 4; −1.7 % vs round 3: 9665.2 ms) and undo 5593.4 ms (−10.1 % vs round 4; round 3: 5465.3 ms) — session variance on unchanged code.
- **copy-large:** code unchanged in round 5 (round-4 unbuffered pipeline, D-074/D-075); round-5 median 1037.6 ms (PASS). Four runs 1008.7–1090.7 ms and one slow run 3355.5 ms where the drive stalled (consistent with the `CopyFileEx` fallback; the CSV does not record which path finished). `content_ok` 1 in 5/5.
- **Kill safety (round-5 set):** PASS 5/5, `bad_files` 0, `broken_journal` 0, `restore_bad` 0; 12–14 of 20 kills hit a written journal per run; leftover temps 513–603 per run (median 574; files inside the destination's `.coredir-part` folder, counted as temp). The count is higher than round 4 (358–383) because the 5 copy workers write more files into the part folder before a kill lands.
- **Tests:** 139 pass at D-078 (now 141: app 4, bench 20, core 35, fs 28 + 1 ignored `perf_probe`, ui 54). New tests: `tree_copy_handles_empty_and_exact_block_files` (0-byte, 1-byte, 4096 and 4096 + 17-byte files in a tree copy with verify, round 5), `read_only_copy_undo_redo_keeps_attributes_and_times` (read-only + hidden + system source; single-file, merge and tree copy → undo → redo keep the attributes, last-write time and copy-time creation/access; source metadata changed before redo; D-077) and `old_journal_record_without_meta_parses` (pre-D-077 4-field journal record; D-077).
- **Bench notes:** the copy-10k note now describes `CopyFileEx` per file on 5 workers into a temp `.coredir-part` folder, then one folder rename. Gates and targets unchanged. Probe code, logs and the temporary trace code were removed; the real Recycle Bin was checked for probe leftovers (none).
- **Copy metadata follow-up (D-077):** single-file copies, merges, large files and redo now keep the source read-only, hidden, system and temporary attributes and the last-write time like tree copies (`CopyFileExW`); a new copy gets ARCHIVE and the copy-time creation/last-access times. Undo records the copied file's attributes and last-write time for redo and clears read-only before removing it. The tree `copy-10k` path is unchanged. The bench was re-run after D-077 (D-078) and then with the new bench metadata check (D-079); both sets are in the sections below.

## D-077 re-run (D-078, kept as `bench-results/phase1e-runs-d077.csv`)

- **Binary:** release build at that time = round-5 engine (D-076) + D-077 copy metadata. No engine change after D-077.
- **Recorded result (5 runs, kept as `bench-results/phase1e-runs-d077.csv`):** copy-10k 2430.8, 1953.6, 1955.7, 2017.8, 1975.0 → median **1975.0 ms** (FAIL 2.5×; 4 of 5 runs 1953.6–2017.8 ms; tree copy path unchanged, round-5 median 1758.5 ms); copy-large 2892.1, 1089.2, 1042.9, 1028.1, 1032.1 → median **1042.9 ms PASS** (257 ms under; 4 of 5 runs under 1300 ms, one slow run 2892.1 ms, likely the `CopyFileEx` fallback, not recorded in the CSV; `content_ok` 1 in 5/5); delete-20k 10661.4, 10436.4, 9867.1, 9878.9, 10235.8 → median **10235.8 ms** (FAIL 20.5×; recycle/undo logic unchanged, D-077 adds two zero fields to each journal `E` line); undo-20k 6209.8, 6376.9, 6249.2, 6199.7, 6342.8 → median **6249.2 ms** (FAIL 3.1×; same logic, a few ms more journal work at 20k entries); kill safety PASS 5/5 (bad_files 0, broken_journal 0, restore_bad 0; journal hit 11–13 of 20 kills (13, 12, 13, 11, 13); leftover temps 514–557, median 522).
- **Correctness:** `ok = 1`, `failed = 0` in 5/5 runs; 10,000 files / 40,960,000 bytes and `disk_files` 10,000; copy-large `size_ok` 1 and `content_ok` 1; 20,000 files deleted, restored and back; journal `undoable_after_delete` 1, `undoable` 0, `redoable` 1, `status_undoable` 0.
- **Comparison (saved baselines, D-069):** copy-10k Explorer 30925 ms (15.66×), rustyfiles 5064 ms (2.56×); copy-large 4603.4 ms (4.41×), 7427.6 ms (7.12×); delete 84652 ms (8.27×), 54155.1 ms (5.29×); undo not measured, 9966.6 ms (1.59×).
- **Variance:** the three paths whose logic did not change are 7.7–12.3 % slower than the round-5 set (copy-10k +12.3 %, delete-20k +7.7 %, undo-20k +11.7 %; copy-large +0.5 %), consistent with run-to-run variance on this PC (a busy disk; no control run); the tree copy-10k path did not change and the recycle/undo logic did not change (D-077 adds two zero fields to each journal `E` line; a few ms at 20k entries). Round-5 set kept as `bench-results/phase1e-runs-round5.csv`.
- **Regenerated:** `bench-results/phase1e-runs.csv`, `bench-results/phase1e-gate.txt`, `bench-results/phase1-gate.txt`, `bench-results/phase1e-core.md`; gates and targets unchanged at that time. This set is superseded by the D-079 re-run and kept as `bench-results/phase1e-runs-d077.csv`.

## Copy-metadata bench check and re-run (D-079)

- **Bench change (`tools/bench/src/phase1.rs`, `gate.rs`, `Cargo.toml`):** source setup — all 10,000 `copy-10k` source files get old known times (creation 2020-01-01 00:00:00 UTC, last access +1 s, last write +2 s; cached, checked by a metadata scan and re-applied when out of date); 11 files spread across the tree carry the four single attributes, three pairs, three triples and all four (read-only, hidden, system, temporary) and the other 9,989 carry ARCHIVE only; the `copy-large` source `big.bin` carries all four copied attributes and the same old times. After each copy the bench compares every destination file with its source: `attrs_ok` (copied attributes match the source, ARCHIVE set), `times_ok` (last-write equals the source; creation and last access fall in the copy window, ±5 s tolerance, not the old 2020 source times), `meta_files` (10,000 / 1 files compared). Both booleans are gate conditions for both copy scenarios (like `content_ok`, D-075); gate unit tests cover 0 and missing rows; a missing metric is an error. The check runs after the operation reply, so `copy_ms` is not timed with it. `clean_dir` clears hidden/system/read-only/temporary attributes before removing bench folders. New bench tests `copy_meta_check_detects_attribute_and_time_changes` and `tree_copy_meta_check_counts_bad_files`; `Cargo.toml` adds the `Win32_Storage_FileSystem` feature to `windows`. Timing targets unchanged.
- **Recorded result (5 runs, `bench-results/phase1e-runs.csv`, 240 rows, 48 metrics; D-077 re-run kept as `bench-results/phase1e-runs-d077.csv`):** copy-10k 1888.5, 1919.4, 1904.7, 1894.8, 1914.9 → median **1904.7 ms** (FAIL 2.4×; source workload now has the old times and 11 special-attribute files; D-078: 1975.0 ms, −3.6 %; round 5: 1758.5 ms); copy-large 1090.4, 1050.6, 1048.6, 1504.7, 1032.4 → median **1050.6 ms PASS** (249 ms under; 4 of 5 runs 1032.4–1090.4 ms, one run 1504.7 ms above 1300 ms, likely the `CopyFileEx` fallback, not recorded in the CSV; `content_ok` 1, `size_ok` 1 in 5/5; +0.7 % vs D-078); delete-20k 11375.9, 10784.8, 10487.1, 11931.6, 10143.3 → median **10784.8 ms** (FAIL 21.6×; +5.4 % vs D-078); undo-20k 6747.9, 6979.2, 6422.8, 6949.4, 6300.4 → median **6747.9 ms** (FAIL 3.4×; +8.0 % vs D-078); kill safety PASS 5/5 (bad_files 0, broken_journal 0, restore_bad 0; journal hit 12–13 of 20 kills (12, 13, 12, 13, 13); leftover temps 488–565, median 538).
- **Copy metadata (D-077 fidelity measured by the bench):** copy-10k `attrs_ok` 1, `times_ok` 1, `meta_files` 10000 in 5/5 runs; copy-large `attrs_ok` 1, `times_ok` 1, `meta_files` 1 in 5/5 runs. All copied attributes and timestamps are checked on every copied file (10,000 tree files; the one large file) after each copy.
- **Correctness:** `ok = 1`, `failed = 0` in 5/5 runs; 10,000 files / 40,960,000 bytes and `disk_files` 10,000; copy-large `size_ok` 1, `content_ok` 1, `attrs_ok` 1, `times_ok` 1; 20,000 files deleted, restored and back; journal `undoable_after_delete` 1, `undoable` 0, `redoable` 1, `status_undoable` 0.
- **Comparison (saved baselines, D-069):** copy-10k Explorer 30925 ms (16.24×), rustyfiles 5064 ms (2.66×); copy-large 4603.4 ms (4.38×), 7427.6 ms (7.07×); delete 84652 ms (7.85×), 54155.1 ms (5.02×); undo not measured, 9966.6 ms (1.48×).
- **Variance:** engine and app code did not change in D-079. Times vs the D-077 set: copy-10k −3.6 %, copy-large +0.7 %, delete-20k +5.4 %, undo-20k +8.0 %; copy-10k sources also changed slightly (old timestamps on all 10,000; special attributes on 11 files). Consistent with session variance on this PC (a busy disk; no control run). Round-5 set kept as `bench-results/phase1e-runs-round5.csv`; D-077 set kept as `bench-results/phase1e-runs-d077.csv`.
- **Regenerated:** `bench-results/phase1e-runs.csv`, `bench-results/phase1e-gate.txt` (exit 1, STOP), `bench-results/phase1-gate.txt` (exit 1, FAIL), `bench-results/phase1e-core.md` (48 metrics); gates extended with `attrs_ok`/`times_ok` for both copy scenarios, timing targets unchanged.

## Round-6 speed trials (D-080, no engine change)

- **Trials (full tables in `bench-results/phase1e-report.md`, Round 6):** temporary probe code over the bench data, removed after the trials (probe items removed; Recycle Bin back to 17,472 `$I` / 14,455 `$R`). copy-10k: `CopyFileExW` flags 0 / `FAIL_IF_EXISTS` / `NO_BUFFERING` (2894–3703 ms, slower), `CopyFileW`, `CopyFile2`, workers 4–16 and `THREAD_PRIORITY_HIGHEST` were equal to or slower than `CopyFileExW` on 5 workers; raw 1511–2038 ms and engine 1979–2096 ms (trace 2000.5 ms = plan 6.5 + journal/setup 8.5 + dirs 0.2 + worker pass 1963.4 + rename 7.8 + finish 14.1 ms). delete-20k / undo-20k: shell `IFileOperation` batch delete 2.5 s for 1,000 files (1.9 ms/file, ~50 s for 20,000) — rejected; raw 10,000-file delete 4,913–5,376 ms (one 6,654 ms late-session repeat) vs overlapped mover + `$I` writers 11,258–11,875 ms (slower); undo 2,859–3,374 ms vs overlapped 3,305 ms (slower); no repeatable gain from `$I` attributes, delete `$I` workers 1–4 or chunks 256–10000.
- **Result:** no faster safe method found; engine, bench data, recorded CSV (`phase1e-runs.csv`, 240 rows, 48 metrics) and gate outputs are unchanged from D-079. Tests: 141 pass (bench 20). Targets unchanged.

## Earlier rounds (kept)

- **Round 1:** `COPY_WORKERS = 2`, `RENAME_WORKERS = 1` from probes; round 1 medians copy-10k 5570.4 ms, copy-large 3376.3 ms, delete-20k 12122.4 ms, undo-20k 7725.0 ms.
- **Round 2 (D-066):** handle rename for small files, `CopyFileEx` for large files, chunked `$R`/`$I` work for delete and undo: copy-10k 4809.9 ms, copy-large 3435.5 ms, delete-20k 9866.9 ms, undo-20k 5968.8 ms. Audit fixes D-067 (Recycle Bin error paths).
- **Round 3 (D-071):** folder `.coredir-part` copy + one folder rename for copy-10k; buffered two-buffer 16 MiB pipeline for large files: copy-10k 2775.3 ms, copy-large 1330.7 ms, delete-20k 9665.2 ms, undo-20k 5465.3 ms. Rejected: `SHFileOperationW` delete (36.2 s, rc 80, 5,941 left), 4 threads for `$I` writes, `SetEndOfFile` preallocation.
- **Round 4 (D-074, D-075):** large-file pipeline writes unbuffered with 4 KiB-aligned 16 MiB buffers and a buffered tail write; `CopyFileEx` slow-drive fallback unchanged; `content_ok` added as a gate condition and short non-final unaligned chunks rejected. copy-large 1049.7 ms (PASS); copy-10k 2884.2 ms, delete-20k 10039.4 ms, undo-20k 6224.9 ms unchanged.
- **Round 6 (D-080):** speed trials for copy-10k, delete-20k and undo-20k (copy API flags, worker counts, thread priority, `$I` attributes, chunk sizes, overlapped move/`$I` pipeline, shell `IFileOperation`) found no faster method; engine unchanged; recorded numbers stay the D-079 set. See the Round-6 section above and `bench-results/phase1e-report.md`.
- **Defender exclusion experiment (D-068, round-2 binary, owner-approved temporary exclusions, removed after):** copy-10k 2565.7 ms, copy-large 3061.2 ms, delete-20k 9733.2 ms, undo-20k 5648.4 ms; all four targets failed. With Defender on, round 5 reached 1758.5 ms (copy-10k) and 1037.6 ms (copy-large); the D-077 re-run reached 1975.0 ms and 1042.9 ms and the D-079 re-run 1904.7 ms and 1050.6 ms without any exclusion.

## Cause of the remaining failures (measured on this PC)

- **copy-10k (target 0.8 s):** 1904.7 ms = 190 µs per file for one `CopyFileEx` call in a `.coredir-part` folder + one folder rename (round 5: 1758.5 ms = 176 µs per file; D-077 re-run: 1975.0 ms = 198 µs per file; tree copy path unchanged). Raw floors with Defender real-time protection on: create 10,000 empty files 738 ms (1 thread) to 902 ms (16 threads); read 10,000 files 294–510 ms; create + write 4 KB 1110–1282 ms. 0.8 s is below the create + read + write floor.
- **copy-large (target 1.30 s):** PASS at 1050.6 ms median; four runs 1032.4–1090.4 ms, one run 1504.7 ms above the target (drive stall; likely the `CopyFileEx` fallback, not recorded in the CSV). `content_ok`, `attrs_ok` and `times_ok` are 1 in 5/5 runs. Probe: unbuffered pipeline 1003–1061 ms in 10 of 10 runs, flush 0.3–0.4 ms.
- **delete-20k (target 0.5 s):** 20,000 `$R` moves (~170–190 µs each ≈ 3.4–3.9 s) + 20,000 `$I` files (~190–215 µs each ≈ 3.8–4.3 s) + prepass/journal (~0.08 s) = 7.3–8.3 s of raw work; recorded 10784.8 ms. Target = 25 µs per file for two NTFS operations and a file write. `SHFileOperationW` was slower and incomplete.
- **undo-20k (target 2.0 s):** 20,000 moves back (~170 µs each ≈ 3.4 s) + 20,000 `$I` deletes (~70 µs each ≈ 1.4 s) = 4.8 s of raw work; recorded 6747.9 ms. Target = ~100 µs per file.
- Defender real-time protection and the NTFS folder-index lock make same-folder renames much slower with 2+ threads (1 thread 166–193 µs, 2 threads ~1200 µs, 4 threads ~5900–7400 µs). Disabling Defender was not done (system security setting, needs the owner). All three apps (CoreDir, Explorer, rustyfiles) run with Defender on.

## Owner options (reviewed; option 3 chosen, D-081)

The list below is kept for the record only; none of these actions is open. The owner chose option 3 (D-081): accept Gate 1E as STOP and move on, with the targets unchanged.

1. **Accept new Gate 1E targets** (not chosen; example numbers not adopted): for example copy-10k ≤ 2 s, copy-large ≤ 1.30 s (already met), delete-20k ≤ 12 s, undo-20k ≤ 7 s, with the measured comparison against Explorer and rustyfiles; would have needed a target change and a new `gate --phase 1` run.
2. **Or change the environment / plan** (not chosen): for example a Defender exclusion for the bench folders (D-068: still failed all four targets on the round-2 binary, and round 5 already beats its copy-10k result with Defender on), another disk or filesystem, or a plan change to per-file shell APIs (`IFileOperation`; tried in D-080 and much slower: 2.5 s for 1,000 files; Explorer and rustyfiles are slower).
3. **Or accept Gate 1E as STOP and move on** (chosen, D-081): with the three timing gaps documented (the engine is correct and crash-safe; copy-large passes).

**Gate 1E PASS conditions:** copy-10k ≤ 800 ms with `ok`, `failed` 0, `files_ok` 10000, `bytes_ok` 40,960,000, `disk_files` 10000, `attrs_ok` 1 and `times_ok` 1; copy-large ≤ 1300 ms with `ok`, `failed` 0, `bytes_ok` 4,617,089,024, `size_ok`, `content_ok`, `attrs_ok` and `times_ok` = 1; delete-20k ≤ 500 ms and undo-20k ≤ 2000 ms with `delete_ok` / `undo_ok` = 1 and the 20,000-file counts; kill safety `kill_pass` = 1 with no bad file / broken journal / unrestored source. The timing targets were not changed; `attrs_ok` and `times_ok` are new correctness conditions (D-079) like `content_ok` (D-075). Gate 1E is STOP while any condition fails. `gate --phase 1 --csv bench-results` prints `PHASE 1 GATE: FAIL` until Gate 1E passes. The owner decision (D-081) does not change these conditions or targets.

**Audit passes:** rounds 1–2 were audited (round-2 audit fixes: D-067). Round-3 audit fixes: large-copy test coverage and bench notes (D-072/D-073); round-4 audit fixes: `content_ok` as a gate condition, non-final short unaligned chunk rejection, two chunk-boundary tests, stale comments (D-075). Round-5 audit fixes: probe table numbers aligned with the record in `ops.rs` (`TREE_WORKERS` comment); the slow copy-large run's fallback marked as inferred (not recorded in the CSV); the copy-fidelity difference between tree copies and single-file/merge/redo copies documented in the report, D-076 and `docs/ideas.md`. Follow-up D-077 closed that gap: copy attributes and last-write time match tree copies on single-file, merge, large and redo copies, with a read-only copy → undo → redo test. The 1E bench was re-run on the D-077 binary (D-078): gate outputs, generated table and docs regenerated; `cargo test --release --workspace` = 139 pass (fs 28 + 1 ignored). D-079 added the bench metadata check for both copy scenarios (`attrs_ok`, `times_ok`, `meta_files`; both booleans gated and unit-tested), two bench unit tests, the re-run and doc updates; `cargo test --release --workspace` = 141 pass (bench 20 + 1 ignored).

## Other open items

- **Kill-safety coverage:** the 20 forced kills per run are 8 during copy, 6 during move and 6 during delete; a forced kill during a > 64 MiB file copy is not in the gate (cancel before start and in flight is unit-tested; the file stays a `.coredir-part` temp until complete). Leftover temp files after a kill during copy: 488–565 per run (median 538; files inside the `.coredir-part` folder, counted as temp by `is_temp_path`); `undo` removes them and the part folder; the kill test removes its work folder. The gate pass condition is met.
- **Cross-volume paths** are unit-tested but not benchmarked (all bench data is on `D:`).
- **UI:** no progress window or conflict dialog yet (status bar `Working...`; pause/resume/cancel in the engine and helper only; interactive paste uses `ConflictPolicy::Rename`).

## Reproduce

```bash
export PATH="$HOME/.cargo/bin:$PATH"
cargo test --release --workspace
./target/release/coredir-bench.exe run --target coredir --phase 1e --out bench-results/phase1e-runs.csv --runs 5
./target/release/coredir-bench.exe gate --phase 1e --csv bench-results/phase1e-runs.csv
./target/release/coredir-bench.exe gate --phase 1 --csv bench-results
./target/release/coredir-bench.exe report --csv bench-results/phase1e-runs.csv --out bench-results/phase1e-core.md --title "CoreDir Phase 1E benchmark results"
```

## Stop rule

Gate 1E is STOP. Owner decision (D-081): accept the STOP and move on; targets unchanged. The gate stays STOP/FAIL until the three timing targets are met.
