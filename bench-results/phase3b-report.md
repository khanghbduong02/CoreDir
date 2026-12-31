# CoreDir Phase 3B report (file history "Versions")

Date: 31 December 2026 (UTC; recorded in the evening of 30 December local time)
Verdict: **engine Gate 3B PASS on the measured subset** (the full plan Gate 3B is NOT met: no 2-click Versions UI, no always-on watcher measured, ReFS not measured) — all 6 gate checks pass on the median of 5 runs: small-file version saved in 2.53 ms (≤ 50 ms), catch-up after 100 changes made while closed in 9.46 ms (≤ 2,000 ms), `versions_ok`, `restore_ok`, `catchup_ok` and `disk_ok` = 1 in 5/5 runs. Targets unchanged. CSV: `bench-results/phase3b-runs.csv` (55 rows, 11 metrics), report `bench-results/phase3b-core.md`, gate output `bench-results/phase3b-gate.txt`. Final binaries: `coredir.exe` 5,242,880 B, `coredir-bench.exe` 2,655,744 B.

## What was built

- **`crates/coredir-versions`** (7 unit tests): `VersionStore` in `<local>/versions/` with a `redb` 5 database (`index.redb`: meta, files and versions tables) and content blobs in `blobs\<sha256>` (content-addressed: identical content is stored once). The state per file is its size and modified time, so a scan can catch up on changes made while the app was closed.
  - Defaults (`VersionOptions`): a changed file is saved after it stays unchanged for `quiet_ms` 2,000 ms (`observe_and_save`); only the first change of the UTC day when `first_of_day` is true; keep the newest `max_versions` 20 versions within `max_days` 90 days per file; excluded folder names: `node_modules`, `target`, `build`, `dist`, `.git`, `.venv`, `venv`, `__pycache__`.
  - Restore: saves the current file as a new version first (never loses the current state), writes the blob to `<name>.coredir-part`, checks its SHA-256, then renames it over the file.
  - ReFS block cloning: `FSCTL_DUPLICATE_EXTENTS_TO_FILE` is attempted for blob copies on ReFS (files ≥ 128 KiB and a multiple of 64 KiB) and falls back to a normal copy on NTFS or on error. **Not measured** (`refs_measured` 0): this PC has NTFS volumes only.
  - Storage report (`VersionStore::status`), prune/delete old versions, `VERSIONCOMPARE` (hash/size compare of two versions), watched folder list.
- **App command layer** (`apps/coredir/src/phase3.rs`): `VERSIONWATCH <folder>`, `VERSIONSTATUS`, `VERSIONS <path>`, `VERSIONSAVE <path>`, `VERSIONRESTORE <path>|<id>`, `VERSIONCOMPARE <path>|<id>`, `VERSIONPRUNE`, `VERSIONOPT key value` — all run on the worker thread of `coredir.exe --stdio` and reply with one JSON line.
- **Transport note**: commands run through the app helper (`coredir.exe --stdio`); the version store code is in the manager process (same as the plan's "manager" store; it is not a separate helper process).
- **Bench Phase 3B** (`tools/bench/src/phase3.rs`, `gate.rs`): `run --phase 3b`, `gate --phase 3b`.

## Scenario `version-history`

Watched folder with small files; baseline `VERSIONWATCH` (first version), two content changes saved with `VERSIONSAVE` (3 versions for the file, current content saved before a restore), `VERSIONS` list, `VERSIONRESTORE` puts the old bytes back, `VERSIONSTATUS` storage compared with the blob folder size on disk, then 100 changes are made while no helper is running and a fresh helper runs `VERSIONWATCH` (catch-up on the next start) and requires the latest content to be saved.

## Recorded numbers (5 runs, final binaries, 31 December 2026)

| Metric | Median | Min–max | Target | Gate |
|---|---:|---:|---:|---|
| `watch_ms` (VERSIONWATCH baseline scan and first version) | 7.71 ms | 6.68–8.44 | — | — |
| `save_ms` (VERSIONSAVE: hash, blob copy, redb commit) | **2.53 ms** | 2.46–2.91 | ≤ 50 ms | PASS |
| `restore_ms` (VERSIONRESTORE round trip: save current, copy blob, hash check, rename) | 8.83 ms | 7.54–11.03 | — | — |
| `catchup_ms` (next helper start: VERSIONWATCH after 100 closed-time changes) | **9.46 ms** | 8.90–9.76 | ≤ 2,000 ms | PASS |
| `versions_before` (versions kept after baseline + two saves) | 3 | 3 | — | — |
| `disk_bytes` (blob folder on disk, matches VERSIONSTATUS) | 103 | 103 | — | — |
| `versions_ok` (3 versions exist; current content saved before restore) | 1 | 1 in 5/5 | 1 every run | PASS |
| `restore_ok` (old bytes back via `VERSIONS` + `VERSIONRESTORE`) | 1 | 1 in 5/5 | 1 every run | PASS |
| `catchup_ok` (latest of 100 closed-time changes saved on next start) | 1 | 1 in 5/5 | 1 every run | PASS |
| `disk_ok` (VERSIONSTATUS blob_bytes equals blob folder size) | 1 | 1 in 5/5 | 1 every run | PASS |
| `refs_measured` (ReFS block cloning) | 0 | 0 | — | — |

Gate output (`coredir-bench gate --phase 3b --csv bench-results/phase3b-runs.csv` → exit 0):

```
Phase 3B gate (from bench-results\phase3b-runs.csv)
  version-history / save_ms: median 2.529 (5 runs) limit 0..50 ms -> PASS
  version-history / catchup_ms: median 9.463 (5 runs) limit 0..2000 ms -> PASS
  version-history / versions_ok: median 1.000 (5 runs) limit = 1 in every run -> PASS
  version-history / restore_ok: median 1.000 (5 runs) limit = 1 in every run -> PASS
  version-history / catchup_ok: median 1.000 (5 runs) limit = 1 in every run -> PASS
  version-history / disk_ok: median 1.000 (5 runs) limit = 1 in every run -> PASS
PHASE 3B GATE: PASS
  Comparison with saved baselines: File Explorer and rustyfiles not measured for these scenarios
```

## Competitors

File Explorer (Previous Versions / File History), Everything and rustyfiles: **not measured** for file version history (not installed or no automation; no baseline CSV exists). Every bench output shows `not measured`.

## Not done, limits

- **No interactive UI entry point.** The plan's "Right-click › Versions" menu, version list with date/size/preview, restore button and compare action are not wired; the features exist as engine plus `coredir.exe --stdio` commands (`VERSIONS`, `VERSIONRESTORE`, `VERSIONCOMPARE`, `VERSIONPRUNE`, `VERSIONOPT`, `VERSIONSTATUS`, `VERSIONWATCH`, `VERSIONSAVE`). "Restore in 2 clicks" is therefore measured as 2 helper commands (list + restore), not as mouse clicks.
- **No always-on watcher service.** `VERSIONWATCH` scans and saves versions when called; `observe_and_save` (2 s quiet period) and the file watcher loop are in the crate, but the manager does not start a background watcher at launch, so automatic saving after a 2 s quiet period and catch-up "≤ 2 s after start" are not measured end-to-end. The bench measures catch-up after an explicit `VERSIONWATCH` on the next helper start (9.46 ms for 100 changes).
- **ReFS block cloning is not measured** (NTFS only on this PC); the NTFS fallback copy is tested by crate tests. The plan target "on ReFS a 1 GB unchanged file version adds ≤ 1 MB" has no measurement.
- **Storage report per folder / exclude list UI** are not wired; excludes are a crate default (`VersionOptions.exclude`) and `VERSIONOPT` sets options.
- **Crash during save** is covered by the temp-file + rename write and crate tests, not by a forced-kill bench scenario.
- **No on-screen check.**

## Files

- `crates/coredir-versions/src/lib.rs` — `VersionStore`, `VersionOptions`, redb tables, blobs, restore, ReFS block clone attempt, tests.
- `apps/coredir/src/phase3.rs` — version commands; `apps/coredir/src/app.rs` — command parsing and worker dispatch.
- `tools/bench/src/phase3.rs`, `gate.rs`, `main.rs` — `version-history` scenario, 3B gate.
- `bench-results/phase3b-runs.csv`, `phase3b-core.md`, `phase3b-gate.txt`, this report.

## Update 31 December 2026 (D-103)

The Versions UI is now wired: the basic context menu item “Versions...” and F9 open an in-window Versions panel with the version list (date, size), Restore, Compare and Save version now; restore returns “Restored to ...” and saves the current file first. “Restore in 2 clicks” is now two panel actions, checked by the end-to-end test through helper/status commands, not with real mouse clicks. Still open: no always-on background watcher, no storage report per folder or exclude-list UI, ReFS not measured, no preview inside the panel, no on-screen observation. The 3B numbers above were re-recorded on the D-103 binaries (`save_ms` 2.647 ms, `catchup_ms` 8.584 ms, all ok metrics 1 in 5/5; gate PASS).

## Final record on the D-106 binaries (31 December 2026)

Re-recorded on the rebuilt binaries after the D-106 audit fixes (`coredir.exe` 5,408,768 B, `coredir-bench.exe` 2,655,744 B; first run 2026-12-31T02:41:15Z for 2A and the same session for the others): save 2.51 ms, catch-up 8.74 ms, restore 7.80 ms, ok metrics 1 in 5/5. `gate --phase 3b` exit 0 PASS, report regenerated (`bench-results/phase3b-core.md`, `phase3b-gate.txt`, `phase3b-runs.csv`). File Explorer and rustyfiles: not measured (saved Explorer baseline only).

## Final record on the D-107 binaries (31 December 2026)

Re-recorded on the rebuilt binaries after the D-107 audit fixes (`coredir.exe` 5,423,616 B, `coredir-bench.exe` 2,655,744 B; 55 rows, first run 2026-12-31T07:22:21Z): save 2.65 ms, catch-up 10.29 ms, restore 9.71 ms, ok metrics 1 in 5/5. `gate --phase 3b --csv bench-results/phase3b-runs.csv` exit 0 PASS; report regenerated (`bench-results/phase3b-runs.csv`, `phase3b-core.md`, `phase3b-gate.txt`).

## Final record on the D-108 binaries (31 December 2026)

Re-recorded on the rebuilt binaries after the D-108 changes (`coredir.exe` 5,564,928 B, `coredir-bench.exe` 2,655,744 B; 55 rows, first run 2026-12-31T10:05:51Z): save 2.67 ms, catch-up 9.95 ms, restore 8.86 ms, versions/restore/catchup/disk ok 1 in 5/5. `gate --phase 3b --csv bench-results/phase3b-runs.csv` exit 0 PASS; report regenerated (`bench-results/phase3b-runs.csv`, `phase3b-core.md`, `phase3b-gate.txt`).
