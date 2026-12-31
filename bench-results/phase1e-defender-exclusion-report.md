# CoreDir Phase 1E: Defender exclusion experiment

Date: 25 December 2026

**Question:** is the gap to the 1E targets caused by Windows Defender real-time protection?

**Answer:** only partly. With the bench folders excluded from Defender scanning, copy-10k drops 47 % (4.81 s → 2.57 s). copy-large (−11 %), delete-20k (−1 %) and undo-20k (−5 %) stay near their earlier times. All four timing targets are still missed (2.4× to 19.5×), and Gate 1E is still STOP. The targets were not changed.

## Setup

- The owner approved two temporary Defender folder exclusions: `D:\CoreDir\target\bench-data` (the bench data sets: 10k-src, 20k-src, large-src, 5k-photos) and `D:\CoreDir\target\bench-ops` (work folders, destinations and the isolated local profile).
- Added with `Add-MpPreference -ExclusionPath` from an elevated PowerShell, verified with `(Get-MpPreference).ExclusionPath`. Defender real-time protection stayed ON; no other setting was changed.
- The same binary as `phase1e-runs.csv`, the same command and the same PC (other applications were running, as in the other runs).
- After the measurement the two exclusions were removed with `Remove-MpPreference -ExclusionPath` (elevated) and the exclusion list was checked: empty again.
- Raw runs: `bench-results/phase1e-runs-defender-exclusion.csv` (205 rows, 5 runs, started 08:08 UTC). Gate output: `bench-results/phase1e-gate-defender-exclusion.txt` (exit code 1, STOP). Generated table: `bench-results/phase1e-core-defender-exclusion.md`.
- The current CSV (`bench-results/phase1e-runs.csv`, Defender scanning the bench folders) stays the gate record for 1E; the gate and the Phase 1 aggregate still read it.

## Results (median of 5 runs)

| Gate | Exclusion | Min–max | Current (no exclusion) | Change | Target | Result | Gap |
|---|---:|---:|---:|---:|---:|---|---:|
| Copy 10,000 small files (`copy-10k/copy_ms`) | **2565.7 ms** | 2560.1–2984.8 | 4809.9 ms | −46.7 % | ≤ 800 ms | **FAIL** | 3.2× |
| Copy one 4.3 GiB file (`copy-large/copy_ms`) | **3061.2 ms** | 2712.6–3745.9 | 3435.5 ms | −10.9 % | ≤ 1300 ms | **FAIL** | 2.4× |
| Delete 20,000 files to Recycle Bin (`delete-20k/delete_ms`) | **9733.2 ms** | 9541.9–10786.7 | 9866.9 ms | −1.4 % | ≤ 500 ms | **FAIL** | 19.5× |
| Undo restores 20,000 files (`delete-20k/undo_ms`) | **5648.4 ms** | 5385.7–8164.8 | 5968.8 ms | −5.4 % | ≤ 2000 ms | **FAIL** | 2.8× |
| 20 forced kills (`kill-safety/kill_pass`) | **1** (0 bad files, 0 broken journal, 0 unrestored) | 5/5 runs | 1 | — | 1 | PASS | — |

All operations were correct in 5/5 runs (`ok = 1`, `failed = 0`, all 10,000 / 20,000 files and 4,617,089,024 bytes accounted for, `size_ok` 1). Kill-safety: journal hit 14–15 of 20 kills, leftover `.coredir-part` temps 4–7.

copy-10k single runs: 2984.8, 2660.7, 2560.1, 2564.4, 2565.7 ms (4 of 5 runs are 2560–2661 ms).

## What it shows

- **copy-10k: Defender is a large part of the gap.** 4.81 s → 2.57 s (−47 %, 0.26 ms per file). The excluded copy matches the engine's copy of freshly created 4 KB files (2.64–3.4 s in the probes): this shows that the earlier content-dependent cost of the bench files (~1.5 s) was the Defender scan. Even without scanning, 2.57 s is 3.2× above 800 ms: 10,000 temp-file creates + writes + renames on this disk cost about 2.5 s.
- **copy-large: not Defender.** −11 %, median 3.06 s (range 2.71–3.75 s; current range 2.69–4.09 s). The single 4.3 GiB stream runs at ~1.5 GB/s, the same as the raw `CopyFileEx` probe (2.6–3.0 s). The 1.3 s target needs 3.55 GB/s sustained.
- **delete-20k: not Defender.** 9.73 s vs 9.87 s (−1 %). The batch is bound by 20,000 `$R` moves + 20,000 `$I` writes + the journal, not by scanning. 19.5× above 0.5 s.
- **undo-20k: not Defender.** 5.65 s vs 5.97 s (−5 %; both sets include one ~8.2 s outlier). Bound by 20,000 moves back + 20,000 `$I` deletes. 2.8× above 2.0 s.
- **Kill safety** passes with the exclusion as well.

So Defender real-time scanning explains about half of the copy-10k time, but it does not explain the gap to the targets for the other three gates. Even with the exclusion the engine is 2.4× to 19.5× above the targets.

## Reproduce

```bash
# elevated PowerShell:
#   Add-MpPreference -ExclusionPath 'D:\CoreDir\target\bench-data','D:\CoreDir\target\bench-ops'
./target/release/coredir-bench.exe run --target coredir --phase 1e --out bench-results/phase1e-runs-defender-exclusion.csv --runs 5
./target/release/coredir-bench.exe gate --phase 1e --csv bench-results/phase1e-runs-defender-exclusion.csv
./target/release/coredir-bench.exe report --csv bench-results/phase1e-runs-defender-exclusion.csv --out bench-results/phase1e-core-defender-exclusion.md --title "CoreDir Phase 1E benchmark results (Defender exclusion)"
# elevated PowerShell:
#   Remove-MpPreference -ExclusionPath 'D:\CoreDir\target\bench-data','D:\CoreDir\target\bench-ops'
```
