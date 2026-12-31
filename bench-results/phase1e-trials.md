# CoreDir Phase 1E trial ledger — all rounds and numbers

Date: 27 December 2026. Companion to `bench-results/phase1e-report.md` and `bench-results/phase1-gate.md`.

Every Gate 1E trial recorded so far, with numbers: the six optimization rounds, the Defender exclusion experiment and the raw-operation floor probes. Test PC: Intel Core i9-14900KF, 32 GB RAM, Patriot P400L 2 TB NVMe (`D:`), Windows 11 26H2 build 26300, Defender real-time protection ON (unless noted). Targets never changed: copy-10k ≤ 800 ms, copy-large ≤ 1300 ms, delete-20k ≤ 500 ms, undo-20k ≤ 2000 ms. Decision record: D-081 (Gate 1E accepted as STOP, targets unchanged).

## 1. Recorded 5-run sets (gate records)

Each set is 5 runs on the release binary of that round. Median (min–max) in ms. Every set had `ok = 1`, `failed = 0` and the right file and byte counts in 5/5 runs; kill safety passed 5/5 runs in every set (20 forced kills, 0 bad files, 0 broken journal entries, 0 unrestored).

| Set | Decision | Engine change in this round | CSV | copy-10k | copy-large | delete-20k | undo-20k |
|---|---|---|---|---:|---:|---:|---:|
| Round 1 | D-060 | Initial engine: per-file temp + `MoveFileEx` rename, 2 copy workers | `bench-results/phase1e-runs-before-opt.csv` | 5570.4 (4161.5–5841.7) | 3376.3 (2917.9–12061.9) | 12122.4 (11740.4–13938.6) | 7725.0 (7545.9–7803.5) |
| Round 2 | D-066 | Handle rename for small files, `CopyFileEx` large copy, chunked Recycle Bin delete/undo (chunk 1024; `$R` 1 thread, `$I` 2 threads) | `bench-results/phase1e-runs-round2.csv` | 4809.9 (4577.7–4852.3) | 3435.5 (2691.2–4091.8) | 9866.9 (9082.3–10513.2) | 5968.8 (5249.5–8178.3) |
| Defender exclusion | D-068 | None (round-2 binary; temporary Defender folder exclusions, removed after) | `bench-results/phase1e-runs-defender-exclusion.csv` | 2565.7 (2560.1–2984.8) | 3061.2 (2712.6–3745.9) | 9733.2 (9541.9–10786.7) | 5648.4 (5385.7–8164.8) |
| Round 3 | D-071 | Folder copy into one `.coredir-part` folder + one rename; two-buffer 16 MiB large-file pipeline with `CopyFileEx` fallback | `bench-results/phase1e-runs-round3.csv` | 2775.3 (2762.6–2838.2) | 1330.7 (1200.4–2676.5) | 9665.2 (9508.6–17154.3) | 5465.3 (5241.8–5491.6) |
| Round 4 first set | D-074 | Unbuffered destination writes in the large-file pipeline (before D-075 audit fixes) | `bench-results/phase1e-runs-round4a.csv` | 2857.2 (2855.3–16952.0) | 1052.3 (1029.6–4992.7) | 10316.4 (10277.2–10989.3) | 6646.8 (6412.0–7210.3) |
| Round 4 final | D-075 | Same engine + D-075 audit fixes (`content_ok` gate) | `bench-results/phase1e-runs-before-round5.csv` | 2884.2 (2872.8–2904.3) | 1049.7 (1019.0–1090.0) | 10039.4 (9773.9–10269.9) | 6224.9 (6200.6–6768.0) |
| Round 5 | D-076 | Tree copies use one `CopyFileExW` call per small file on 5 workers (`TREE_WORKERS`) | `bench-results/phase1e-runs-round5.csv` | 1758.5 (1729.4–1800.9) | 1037.6 (1008.7–3355.5) | 9501.0 (9274.4–11247.5) | 5593.4 (5094.0–7020.4) |
| Re-run after D-077 | D-078 | Copy attributes + last-write time on every copy path (bench unchanged) | `bench-results/phase1e-runs-d077.csv` | 1975.0 (1953.6–2430.8) | 1042.9 (1028.1–2892.1) | 10235.8 (9867.1–10661.4) | 6249.2 (6199.7–6376.9) |
| D-079 re-run (gate record) | D-079 | Bench copy-metadata check (`attrs_ok`, `times_ok`) on both copy scenarios | `bench-results/phase1e-runs.csv` | 1904.7 (1888.5–1919.4) | 1050.6 (1032.4–1504.7) | 10784.8 (10143.3–11931.6) | 6747.9 (6300.4–6979.2) |

Slow copy-large runs (1504.7 ms in D-079, 2892.1 ms in D-077, 3355.5 ms in round 5) are consistent with the 1.5 s `CopyFileEx` fallback; the CSV does not record which path finished. Unchanged paths in the D-077, D-078 and D-079 re-runs moved by up to ±12 % (session variance on a busy disk); no control run was made. Gate outputs: `bench-results/phase1e-gate.txt` (STOP), `bench-results/phase1-gate.txt` (FAIL); generated table `bench-results/phase1e-core.md`.

## 2. copy-10k trials (10,000 × 4 KB bench source files)

| Round | Trial | Time | Notes / verdict |
|---|---|---:|---|
| 1 | Initial engine (per-file temp + `MoveFileEx`, 2 workers, per-entry stat) | 5570.4 ms median (4161.5–5841.7) | recorded set |
| 2 | Temp + handle rename (`SetFileInformationByHandle`), 2,000 files, 2 threads | 577 ms | vs temp + `MoveFileEx` 978 ms; selected (D-066) |
| 2 | Copy of 10,000 fresh files vs 10,000 bench files | 2.6–3.4 s vs 4.4–4.6 s | gap follows file content / Defender scan (D-068) |
| 2 | Temp + write + handle rename, 10,000 fresh files | 3.56 s | raw floor of the round-2 path |
| 3 | 10,000 bench files into one temp folder + one folder rename | 2430–2437 ms + 6–9 ms rename | selected (D-071); recorded 2775.3 ms |
| 5 | Current loop: open + read + write + close, 2 workers | 2365 ms | thread sweep 1 / 4 / 8 / 16 workers: 2691 / 2257 / 2323 / 2204 ms |
| 5 | `CopyFileExW` per file, 3 workers | 1567–1617 ms | 4 repeat passes |
| 5 | `CopyFileExW` per file, 4 workers | 1492–1509 ms | 4 repeat passes |
| 5 | **`CopyFileExW` per file, 5 workers** | **1450–1500 ms** | 4 passes (1475, 1450, 1474, 1500); selected (D-076) |
| 5 | `CopyFileExW` per file, 6 workers | 1481–1591 ms | 4 repeat passes |
| 5 | `CopyFile2` per file, 5 workers | 1421–1534 ms | equal to `CopyFileEx` within noise; not selected |
| 5 | `CopyFile2` with `COPY_FILE_NO_BUFFERING` (flag 4) | 1469 ms | no gain |
| 5 | Loop variants: `CREATE_NEW` / no `SEQUENTIAL_SCAN` / exclusive share / short-read EOF / unbuffered write | 2262–2307 / 2238–2501 / 2281–2515 / 2190–2395 / 2315–3723 ms | rejected |
| 5 | Fresh probe files: loop 2 workers vs `CopyFileEx` 4 workers | 1395 vs 1465 ms | loop slightly faster on fresh files; bench data is the recorded scenario |
| 5 | Floors: create 10,000 empty files, 1 / 16 workers; create + write 4 KB, 2–8 workers; read 10,000 files | 738 / 902; 1110–1282; 294–510 ms | 0.8 s is below the create + read + write floor |
| 6 | Raw `CopyFileExW` (current method, 5 workers), first session | 1511, 1595 ms | same method as the engine |
| 6 | Raw `CopyFileExW` (5 workers), second session | 1984, 1932, 1963, 1917 ms | session drift of ~400 ms on the same method |
| 6 | `CopyFileExW` with `COPY_FILE_FAIL_IF_EXISTS` | 1503, 1910, 2038 ms | no gain |
| 6 | `CopyFileExW` with `COPY_FILE_NO_BUFFERING` / `FAIL_IF_EXISTS` + `NO_BUFFERING` | 2894 / 3703 ms | slower |
| 6 | `CopyFileW` / `CopyFile2` (5 workers) | 1524–2008 / 1493–1957 ms | equal to `CopyFileExW` |
| 6 | Workers 4 / 6 / 8 / 10 / 12 / 16 (`FAIL_IF_EXISTS`) | 1587 / 1534 / 1627 / 1568 / 1581 / 1559 ms | no gain over 5 |
| 6 | Worker threads at `THREAD_PRIORITY_HIGHEST` (`CopyFileExW` / `CopyFile2`) | 2059, 1863 / 1856 ms | no gain (normal in the same runs: 1917, 1963 / 1907 ms) |
| 6 | Engine single run `copy_ms` | 1979, 2001 (traced), 2096 ms | raw copy in the same session: 1910–2038 ms |
| 6 | Engine phase trace (2000.5 ms run) | plan 6.5, journal + setup 8.5, tree dirs 0.2, 10,000-file worker pass 1963.4, folder rename 7.8, finish/journal update 14.1 ms (sum 2000.5) | the engine adds ~50–80 ms to the raw copy |

copy-10k gate record: **1904.7 ms** (2.4× over 800 ms). Round 5 cut it by 39.0 % (2884.2 → 1758.5 ms). No faster safe method was found.

## 3. copy-large trials (one 4.3 GiB file, 4,617,089,024 bytes)

| Round | Trial | Time | Notes / verdict |
|---|---|---:|---|
| 1 | Initial engine: unbuffered reader/writer pair, 4 MiB chunks | 3376.3 ms median (2917.9–12061.9) | recorded set |
| 2 | `CopyFileEx` into temp name + progress callback | 2.6–3.0 s | selected in round 2 |
| 2 | `CopyFile2` | 2.6–2.9 s | similar |
| 2 | Double-buffered 16 MiB | 2.4–2.6 s (one run 14 s) | unstable |
| 2 | Unbuffered reader/writer | 3.4–8.6 s | rejected |
| 3 | Two-buffer 16 MiB pipeline | 1.1–1.8 s when write cache has room; 4–15 s when throttled | selected (D-071) |
| 3 | `CopyFileEx` | 2.7–4.1 s | fallback kept |
| 3 | Preallocate temp with `SetEndOfFile` before the pipeline | 5-run median 1350.1 ms vs 1330.7 ms | rejected |
| 4 | Two-buffer pipeline 16 MiB, buffered writes (round-3 engine) | 1179–1193 ms fast; 5930, 6123 ms stalled | 2 of 4 runs stalled |
| 4 | `CopyFileEx` (no callback / progress callback) | 1051–1101 ms fast; slow runs 1375, 11276 ms | slow runs up to 11.3 s |
| 4 | **Two-buffer pipeline 16 MiB, unbuffered destination** | **1003–1061 ms (10 of 10 runs)**; flush 0.3–0.4 ms | selected (D-074) |
| 4 | Same, 8 / 32 / 4 MiB buffers | 7 of 9 / 3 of 4 / 3 of 5 clean; stalls 3156–13428 / 7005 / 3034–6736 ms | rejected (stalls) |
| 4 | Memory-mapped destination + memcpy, 1 / 4 / 8 threads | 6962–7214 / 1613–1616 / 1361–1409 ms; flush up to 12.1 s | rejected |
| 4 | Chunked 256 MiB views | 3020, 3083 ms | rejected |
| 4 | Source-mapped buffered write | 2827, 2855 ms | rejected |
| 4 | Multi-thread ranged writes, 2 / 4 / 8 threads | 1428/1405 / 7671/1423 / 1605/1579 ms | rejected |
| 4 | Ranged unbuffered, 4 threads | 1952, 4218 ms | rejected |
| 4 | `CopyFileEx` with `COPY_FILE_NO_BUFFERING` | 15620, 2991 ms | rejected |
| 4 | `FileAllocationInfo` preallocation | 15359, 5991 ms | rejected |

copy-large gate record: **1050.6 ms PASS** (249 ms under 1300 ms). Round-4 first set median 1052.3 ms; round-4 final 1049.7 ms; round 5 1037.6 ms; D-077 re-run 1042.9 ms; D-079 re-run 1050.6 ms. `content_ok`, `attrs_ok` and `times_ok` were 1 in 5/5 runs.

## 4. delete-20k and undo-20k trials (real `D:` Recycle Bin folder)

| Round | Trial | Time | Notes / verdict |
|---|---|---|---|
| 1 | Initial engine: sequential per-file recycle, 1 thread | delete 12122.4 ms, undo 7725.0 ms (medians) | recorded set |
| 2 | Sequential recycle | 561–653 µs/file | baseline probe |
| 2 | Overlapped pipeline (`$R` + `$I` at the same time) | 930 µs/file | slower |
| 2 | **Phased chunks: `$R` moves on 1 thread, chunk `$I` writes on 2 threads** | **~387 µs/file** | selected (D-066) |
| 2 | Raw `$R` move / raw `$I` write | ~175 µs / ~200 µs per file | floor |
| 3 | Probe, 20,000 fresh files: delete | 8.28–8.5 s = journal 0.06 + `$R` moves 4.02 + `$I` writes 4.43 s | engine trace |
| 3 | Probe, 20,000 fresh files: undo | 5.1 s = moves 3.70 + `$I` deletes 1.38 s | engine trace |
| 3 | 4 threads for `$I` writes (vs 2) | delete 8.35 vs 8.53 s; undo 5.27 vs 5.11 s | no gain |
| 3 | `SHFileOperationW` with `FOF_ALLOWUNDO`, 20,000 files | 36.2 s, rc 80, 5,941 files left | rejected |
| 4 | Delete / undo code unchanged | delete 10039.4 ms (round 4 final), undo 6224.9 ms | recorded set |
| 5 | Raw `$R` move into the Recycle Bin, `MoveFileExW` 1 thread | 166–193 µs/file | 20k: 3.3–3.9 s |
| 5 | Same, handle rename (`SetFileInformationByHandle`) | 169–174 µs/file | no repeatable gain |
| 5 | Same, `NtOpenFile` + `NtSetInformationFile` relative to directory handles | 168–178 µs/file | no gain; same for the undo direction |
| 5 | Moves with 2 / 4 threads | ~1200 / 5945–7401 µs/file | NTFS folder index lock; 1 thread stays |
| 5 | Raw `$I` write: 1 / 2 / 4 / 8 workers | 217 / 186–206 / 194 / 192 µs/file | 2 workers best; 20k: 3.7–4.1 s |
| 5 | `$I` write via relative NT create + write + close | 202–210 µs/file | no gain |
| 5 | `$I` write unbuffered (4 KiB padded) | 212–337 µs/file | slower |
| 5 | Raw `$I` delete: 1 / 2 / 4 / 8 workers | 69 / 62–83 / 71–72 µs/file | 2 workers best; 20k: 1.2–1.7 s |
| 5 | `$I` delete via NT disposition on an open handle | 68–74 µs/file | no gain |
| 5 | Replicated delete pipeline (chunks 1024: moves 1 thread + `$I` 2 threads) | 364 µs/file | 7.3 s at 20k; chunk 8192: 7.4 s (no gain) |
| 5 | Undo: chunked (moves 1 thread, `$I` deletes 2 threads) vs moves + `$I` deletes at the same time | 401 vs 457–475 µs/file | concurrent is 15–20 % slower |
| 5 | Tag order: sorted vs pseudo-random; contiguous vs interleaved worker blocks | e.g. `$I` writes 184–213 vs 179–190 µs; moves 171–193 vs 171–280 µs (noisy) | no repeatable gain |
| 5 | Journal, 20,000 entries: build / write + sync + rename / read / parse | 7.7 / 5.0 / 7.2 / 9.7 ms | not a bottleneck |
| 5 | Prepass, 20,000 files | 37 ms | not a bottleneck |
| 5 | Engine trace, 20,000 fresh files: delete | 8.28 s = prepass 0.037 + journal 0.022 + moves 3.866 + `$I` writes 4.338 + journal update 0.018 s | `recycle_paths` |
| 5 | Engine trace, 20,000 fresh files: undo | 5.15 s = moves 3.658 + `$I` deletes 1.456 s | `undo_recycle_entries` |
| 6 | Shell `IFileOperation` batch delete (`FOF_ALLOWUNDO`, one `DeleteItem` per file, one `PerformOperations`) | 2,515 ms for 1,000 files (0.61 ms queue + 1.90 ms perform per file); 120 ms for 20 files | ~50,000 ms at 20k; rejected |
| 6 | Raw delete, sequential chunks (2 workers, chunk 1024, NORMAL `$I`; current method) | 4,913–5,376 ms for 10,000 files; one late-session repeat 6,654 ms | 20k estimate 9,826–10,752 ms; matches recorded 10,785 ms |
| 6 | Raw delete, overlapped mover + 2 `$I` writers | 11,258, 11,875 ms (plus 11,318 with sequential undo) | 20k estimate ~22,500–23,700 ms; rejected |
| 6 | Delete `$I` workers 1 / 3 / 4 (chunk 1024) | 5,147 / 4,928 / 4,878 ms | no repeatable gain; 2 kept |
| 6 | Delete chunk 256 / 4096 / 10000 (2 workers) | 5,379 / 5,024 / 4,886 ms | within noise; 1024 kept (smaller crash window) |
| 6 | `$I` write attributes NORMAL / TEMPORARY / HIDDEN\|SYSTEM / NORMAL (repeat) | 5,006 / 5,289 / 5,325 / 6,654 ms | no gain; NORMAL kept; 6,654 ms repeat came at the end of a slow-drift session |
| 6 | Raw undo, sequential chunks (current method) | 2,859–3,374 ms for 10,000 files | 20k estimate 5,720–6,750 ms; matches recorded 6,748 ms |
| 6 | Raw undo, overlapped mover + 2 `$I` deleters | 3,305 ms | slower than 3,045 ms sequential in the same pair |
| 6 | Undo `$I` workers 1 / 3 / 4 | 3,079 / 3,255 / 3,039 ms | no repeatable gain; 2 kept |
| 6 | Undo chunk 256 / 1024 / 4096 / 10000 | 2,976 / 2,859–3,374 / 3,126 / 3,269 ms | within noise; 1024 kept |
| 6 | Small 200-file sanity runs, both cleanup paths | sequential delete 90–107 ms, pipelined delete 217 ms, sequential undo 77 ms, pipelined undo 90 ms | verified before the 10,000-file runs |

Both `IFileOperation` runs were checked before cleanup: all deleted files went to the Recycle Bin as `$R` with `$I` records (20 of 20 and 1,000 of 1,000); the probe restored them and removed the new records. After round 6 the probe items were removed and the Recycle Bin counts were back to 17,472 `$I` / 14,455 `$R`. delete-20k gate record: **10784.8 ms** (21.6× over 500 ms); undo-20k gate record: **6747.9 ms** (3.4× over 2000 ms). Delete and undo code did not change after round 2.

## 5. Defender exclusion experiment (D-068)

Round-2 binary; owner-approved temporary Defender folder exclusions for `target\bench-data` and `target\bench-ops` (removed after the run; real-time protection stayed ON):

| Check | With exclusion | Round 2 (no exclusion) | Change | Target | Result |
|---|---:|---:|---:|---:|---|
| copy-10k | 2565.7 ms | 4809.9 ms | −46.7 % | ≤ 800 ms | FAIL (3.2×) |
| copy-large | 3061.2 ms | 3435.5 ms | −10.9 % | ≤ 1300 ms | FAIL (2.4×) |
| delete-20k | 9733.2 ms | 9866.9 ms | −1.4 % | ≤ 500 ms | FAIL (19.5×) |
| undo-20k | 5648.4 ms | 5968.8 ms | −5.4 % | ≤ 2000 ms | FAIL (2.8×) |

Kill safety PASS (journal hit 14–15 of 20 kills). Conclusion: Defender scanning explains about half of the copy-10k time, but not the gap of the other three gates. Round 5 without any exclusion (1758.5 ms copy-10k) was faster than this exclusion run. Files: `bench-results/phase1e-defender-exclusion-report.md`, `bench-results/phase1e-runs-defender-exclusion.csv`, `bench-results/phase1e-core-defender-exclusion.md`, `bench-results/phase1e-gate-defender-exclusion.txt`.

## 6. Measured raw floor on this PC (Defender real-time ON)

| Raw operation | Measured | Scale | Target needs |
|---|---:|---|---|
| Create 10,000 empty files, 1 / 16 workers | 738 / 902 ms | 74–90 µs/file | — |
| Read 10,000 files | 294–510 ms | 29–51 µs/file | — |
| Create + write 4 KB, 2–8 workers | 1110–1282 ms | 111–128 µs/file | copy-10k: 800 ms = 80 µs/file (open + read + create + write + close) |
| Raw `$R` move into the Recycle Bin, 1 thread | 166–193 µs/file | 20k: 3.3–3.9 s | — |
| Raw `$I` write | 186–217 µs/file | 20k: 3.7–4.3 s | — |
| Raw `$I` delete | 62–83 µs/file | 20k: 1.2–1.7 s | — |
| Raw delete total (`$R` move + `$I` write + prepass/journal) | 7.3–8.3 s | 20k files | delete-20k: 500 ms = 25 µs/file |
| Raw undo total (move back + `$I` delete) | ~4.8 s | 20k files | undo-20k: 2000 ms = 100 µs/file |

A 2-thread move in the same folder is ~1200 µs/file and a 4-thread move 5945–7401 µs/file (NTFS folder index lock). Defender real-time protection was on in every number above; disabling it was not done (system security setting, needs the owner).

## 7. Where every number lives

- Raw 5-run sets: `bench-results/phase1e-runs-before-opt.csv` (round 1), `phase1e-runs-round2.csv`, `phase1e-runs-defender-exclusion.csv`, `phase1e-runs-round3.csv`, `phase1e-runs-round4a.csv`, `phase1e-runs-before-round5.csv`, `phase1e-runs-round5.csv`, `phase1e-runs-d077.csv`, `phase1e-runs.csv` (D-079 re-run, current gate record).
- Round 3–6 probe tables and the floor section: `bench-results/phase1e-report.md` (sections "Round 6 speed trials", "Round 5", "Round 4", "Round 3", "Why the remaining timing targets fail", "Defender exclusion experiment").
- Decisions: D-060, D-066, D-068, D-071, D-074, D-075, D-076, D-078, D-079, D-080, D-081 in `docs/decisions.md`.
- Generated tables and gate output: `bench-results/phase1e-core.md`, `bench-results/phase1e-core-defender-exclusion.md`, `bench-results/phase1e-gate.txt`, `bench-results/phase1e-gate-defender-exclusion.txt`, `bench-results/phase1-gate.txt`, `bench-results/phase1-gate.md`.
- Baselines used in comparisons: `bench-results/phase1e-baseline-rustyfiles.csv`, `bench-results/phase1e-baseline-explorer.csv`.

No number in this ledger is new: it collects the numbers already recorded in the files above. No code, CSV, gate output or target changed when the ledger was written (D-082).
