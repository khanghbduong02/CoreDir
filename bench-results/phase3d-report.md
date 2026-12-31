# CoreDir Phase 3D report (sync and backup jobs)

Date: 31 December 2026 (UTC; recorded in the evening of 30 December local time)
Verdict: **engine Gate 3D PASS on the 192 MiB scenario**; the plan's full Gate 3D (100 GB mirror, VSS) is **NOT met** — all 6 gate checks pass: 192 MiB mirror copied and SHA-256 verified in 499 ms, second run with no changes in 1.78 ms with 0 bytes copied (≤ 30,000 ms), mass-delete guard asks first and deletes nothing without `allow`, dry run writes nothing, forced-stop resume finishes with no `.coredir-part` left and finished files not copied again; `mirror_ok`, `second_ok`, `guard_ok`, `dry_ok`, `resume_ok` = 1 in 5/5 runs. **Not measured:** the plan's 100 GB scale and VSS (`vss_measured` 0). Targets unchanged. CSV: `bench-results/phase3d-runs.csv` (55 rows, 11 metrics), report `bench-results/phase3d-core.md`, gate output `bench-results/phase3d-gate.txt`. Final binaries: `coredir.exe` 5,242,880 B, `coredir-bench.exe` 2,655,744 B.

## What was built

- **`crates/coredir-jobs`** (9 unit tests): the job engine in the manager process; it uses the Phase 1 copy rules (data copied to `<name>.coredir-part` then renamed in one step, modified time kept, finished files never copied again after a stop).
  - Three job kinds: `Mirror` (one-way source → target: copy new/changed files, delete target files not in the source; never deletes more than `max_delete_fraction` 20 % of target files in one run without `allow_mass_delete`, stops with `needs_confirm`), `Twoway` (newest modified time wins; equal times with different content leave both originals and add conflict copies), `Backup` (copy new/changed files, keep previous target content under `<target>\.coredir-versions\<rel>\<unix>-<size>` before an overwrite, keep target files whose source disappeared).
  - Compare by name, size and modified time first; hash compare when asked (`verify`), state file per job (`jobs.json`) so unchanged files are skipped on the next run; every run appends one line per action to `<dir>\<id>.log`; `JobReport` with copied/skipped/failed counters and bytes.
  - Safety: target inside the source is rejected; the target volume is checked by volume ID (not drive letter) when `target_volume` is set; open files that cannot be read are skipped with a warning.
  - Options: `dry_run`, `allow_mass_delete`, `verify`.
- **App command layer** (`apps/coredir/src/phase3.rs`): `JOBS`, `JOBSAVE <kind>|<source>|<target>|<name>`, `JOBDEL <id>`, `JOBRUN <id>|<flags>` (`dry`, `allow`, `verify`), `JOBREPORT <id>`; stored definitions in `<local>/jobs.json`.
- **Bench Phase 3D** (`tools/bench/src/phase3.rs`, `gate.rs`): `run --phase 3d`, `gate --phase 3d`.

## Scenario `jobs-sync`

Fixture: 192 MiB = 48 × 4 MiB files, source and target in temporary folders (removed after each run). Each run: `JOBSAVE mirror`, first `JOBRUN ...|verify` copies 48 files and verifies each copy by SHA-256 (3 spot files compared byte for byte; second and mirror bytes checked); a second `JOBRUN` with no changes must copy 0 files and 0 bytes and skip 48; a mass-delete guard test creates 13 extra files in a 61-file target and requires the run to reply `needs_confirm` and delete nothing, then `allow` deletes the 13; a dry run with a new source file reports it as copied and writes nothing; a resume test starts a mirror, kills the helper process during the run, starts a new helper and runs the job again — the tree must be complete, no `.coredir-part` left, and finished files must not be copied again (`resume_copied` files copied after the stop).

## Recorded numbers (5 runs, final binaries, 31 December 2026)

| Metric | Median | Min–max | Meaning |
|---|---:|---:|---|
| `mirror_mb` | 192 MB | 192 | fixture size (48 × 4 MiB); **100 GB scale not run** |
| `mirror_ms` (`JOBRUN mirror|verify`: copy 48 files + SHA-256 each) | 499 ms | 490–504 | time only; no gate limit |
| `second_ms` (no-change run: scan source + target, 0 copied) | **1.78 ms** | 1.66–2.44 | ≤ 30,000 ms (plan ≤ 30 s for 100 GB; this is 192 MiB) |
| `resume_copied` (files copied after the forced stop) | 35 | 33–36 | not finished before the stop; finished files not copied again |
| `resume_bytes` (bytes copied after the forced stop) | 146,800,640 | 138,412,032–150,994,944 | — |
| `mirror_ok` | 1 | 1 in 5/5 | 48 files copied, 192 MiB reported, verify_failed 0, 3 spot files byte-equal |
| `second_ok` | 1 | 1 in 5/5 | second run ok, copied 0, bytes_copied 0, skipped 48 |
| `guard_ok` | 1 | 1 in 5/5 | 13 extras in 61 target files → `needs_confirm`, nothing deleted; `allow` deleted the 13 |
| `dry_ok` | 1 | 1 in 5/5 | dry run reported the new file, wrote nothing to target |
| `resume_ok` | 1 | 1 in 5/5 | killed run resumed by a new helper: tree complete, no `.coredir-part`, finished files not copied again |
| `vss_measured` | 0 | 0 | VSS snapshot not built; open files skipped with a warning |

Gate output (`coredir-bench gate --phase 3d --csv bench-results/phase3d-runs.csv` → exit 0):

```
Phase 3D gate (from bench-results\phase3d-runs.csv)
  jobs-sync / mirror_ok: median 1.000 (5 runs) limit = 1 in every run -> PASS
  jobs-sync / second_ok: median 1.000 (5 runs) limit = 1 in every run -> PASS
  jobs-sync / second_ms: median 1.777 (5 runs) limit 0..30000 ms -> PASS
  jobs-sync / guard_ok: median 1.000 (5 runs) limit = 1 in every run -> PASS
  jobs-sync / resume_ok: median 1.000 (5 runs) limit = 1 in every run -> PASS
  jobs-sync / dry_ok: median 1.000 (5 runs) limit = 1 in every run -> PASS
PHASE 3D GATE: PASS
  Comparison with saved baselines: File Explorer and rustyfiles not measured for these scenarios
```

## Competitors

Windows Explorer (copy), robocopy, FreeFileSync, rustyfiles: **not measured** for sync/backup jobs (no baseline; no job-feature automation exists; Everything, rustyfiles and Files are not installed here). Every bench output shows `not measured`.

## Not done, limits

- **100 GB scale not run.** The plan's Gate 3D asks for a 100 GB mirror, a forced stop and resume, a 100 GB no-change second run ≤ 30 s, a verify report with 0 failed files, and VSS for open files. This record covers a 192 MiB mirror (48 × 4 MiB files), forced-stop resume, zero-change second run (1.78 ms), verify (0 failed files on clean runs) and dry-run/guard checks. The 100 GB figures and the 30 s limit at 100 GB are not measured.
- **VSS is not built.** Open files that cannot be read are skipped with a warning; no VSS snapshot is taken and no VSS skipped-file list exists (`vss_measured` 0).
- **No Jobs window.** Create/edit/run now/pause/schedule (daily, weekly, on file change with debounce), dry-run preview and report view in the UI are not wired; there is no scheduler and no job helper for runs while the main window is closed. Jobs are operated by the `coredir.exe --stdio` commands; `JOBREPORT <id>` shows counters, and `<local>\jobs\<id>.log` has one line per action.
- **Only the Mirror kind is measured in the bench.** `Twoway` (newest wins, conflict copies) and `Backup` (versions under `.coredir-versions`) are implemented and covered by crate unit tests, not by a bench scenario.
- **No pause setting** in this build (no `pause` flag; the run completes, is killed for the resume test, or uses `dry_run`). Removable-drive identification by volume ID exists in the crate (`target_volume` option, `volume_id`, `remap_target`) and is unit-tested, not measured with a removable drive. Retry/backoff after sleep, lock or network drop is not measured.
- **No on-screen check.**

## Files

- `crates/coredir-jobs/src/lib.rs` — `JobDef`, `JobKind`, `JobOptions`, `JobReport`, `save_job`, `load_jobs`, `run_job`, `volume_id`, `remap_target`, tests.
- `apps/coredir/src/phase3.rs` — job commands; `apps/coredir/src/app.rs` — command parsing and worker dispatch.
- `tools/bench/src/phase3.rs`, `gate.rs`, `main.rs` — `jobs-sync` scenario, 3D gate.
- `bench-results/phase3d-runs.csv`, `phase3d-core.md`, `phase3d-gate.txt`, this report.

## Update 31 December 2026 (D-103)

The Jobs panel is now wired (F10): Add job, Kind, Run now (mass-delete guard arms on the first click), Dry run, Delete, Schedule cycle (off / daily / weekly / on file change) and Close; a 1 s scheduler in the interactive window runs due jobs, and `change` uses a recursive folder watch with a 5 s debounce. Checked through helper/status commands, not on screen. Still open: no pause, no report view inside the panel, no job helper for runs while the main window is closed, 100 GB scale and VSS not measured/built, Twoway/Backup bench scenarios not run, retry/backoff not measured, no on-screen observation. The 3D numbers above were re-recorded on the D-103 binaries (`second_ms` 1.823 ms, all ok metrics 1 in 5/5; gate PASS).

## Final record on the D-106 binaries (31 December 2026)

Re-recorded on the rebuilt binaries after the D-106 audit fixes (`coredir.exe` 5,408,768 B, `coredir-bench.exe` 2,655,744 B; first run 2026-12-31T02:41:15Z for 2A and the same session for the others): mirror/second/guard/resume/dry ok 1 in 5/5, zero-change second run 1.78 ms. `gate --phase 3d` exit 0 PASS, report regenerated (`bench-results/phase3d-core.md`, `phase3d-gate.txt`, `phase3d-runs.csv`). File Explorer and rustyfiles: not measured (saved Explorer baseline only).

## Final record on the D-107 binaries (31 December 2026)

Re-recorded on the rebuilt binaries after the D-107 audit fixes (`coredir.exe` 5,423,616 B, `coredir-bench.exe` 2,655,744 B; 55 rows, first run 2026-12-31T07:22:29Z): mirror/second/guard/resume/dry ok 1 in 5/5, zero-change second run 1.82 ms. `gate --phase 3d --csv bench-results/phase3d-runs.csv` exit 0 PASS; report regenerated (`bench-results/phase3d-runs.csv`, `phase3d-core.md`, `phase3d-gate.txt`).

## Final record on the D-108 binaries (31 December 2026)

Re-recorded on the rebuilt binaries after the D-108 changes (`coredir.exe` 5,564,928 B, `coredir-bench.exe` 2,655,744 B; 55 rows, first run 2026-12-31T10:06:00Z): mirror/second/guard/resume/dry ok 1 in 5/5, zero-change second run 1.80 ms. `gate --phase 3d --csv bench-results/phase3d-runs.csv` exit 0 PASS; report regenerated (`bench-results/phase3d-runs.csv`, `phase3d-core.md`, `phase3d-gate.txt`).
