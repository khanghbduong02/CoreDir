# CoreDir Phase 3C report (delete vault)

Date: 31 December 2026 (UTC; recorded in the evening of 30 December local time)
Verdict: **engine Gate 3C PASS on the measured subset** (the full plan Gate 3C is NOT met: no Shift+Delete hook, no automatic Recycle Bin watch, no vault sidebar/2-click restore UI) — all 4 gate checks pass (`restore_ok`, `recycle_ok`, `cap_ok`, `disable_ok` = 1 in 5/5 runs): a file added to the vault survives an app restart and restores with the same bytes, a captured Recycle Bin item is restorable after the bin files are removed, a 1.6 MB add under a 1 MB cap purges the oldest entries to 800,000 bytes, and disabling the vault keeps every entry and makes purge remove nothing. Targets unchanged. CSV: `bench-results/phase3c-runs.csv` (35 rows, 7 metrics), report `bench-results/phase3c-core.md`, gate output `bench-results/phase3c-gate.txt`. Final binaries: `coredir.exe` 5,242,880 B, `coredir-bench.exe` 2,655,744 B.

## What was built

- **`crates/coredir-vault`** (6 unit tests): `Vault` in `<local>/vault/` with `entries.txt` (one entry per line; original path and text fields hex encoded), `data\<id>` content blobs, and `config.txt` (`enabled`, `days`, `cap_bytes`).
  - An entry keeps the original path, delete time, size, SHA-256 and keep-until time (default 30 days, per-file "keep for 60 days" supported).
  - Restore recreates missing parent folders, writes to a temporary name, checks the SHA-256 and renames the file into place; if the original path is in use, the file is restored as `<name> (restored).<ext>`.
  - Purge removes nothing while the vault is disabled. When enabled it removes expired entries first, then the oldest entries until the vault fits its cap. Default limits: `enabled` false (opt-in), 30 days, cap `min(20 GiB, 5 % of the system volume)`.
  - Recycle Bin capture (`capture_recycle_from`) reads `$I`/`$R` pairs in a Recycle Bin folder and copies the files into the vault; the Recycle Bin itself is not changed. Recycle Bin folders (`$R` directories) are skipped.
  - `set_limits` turns the vault on or off and never deletes stored entries.
- **App command layer** (`apps/coredir/src/phase3.rs`): `VAULT on|off`, `VAULTCAP <mb>`, `VAULTDAYS <days>`, `VAULTADD <paths>`, `VAULTCAPTURE <dir>`, `VAULTCAPTUREBIN`, `VAULTLIST`, `VAULTSTATUS`, `VAULTRESTORE <id>`, `VAULTRESTORETO <id> <dir>`, `VAULTDELETE <id>`, `VAULTKEEP <id> <days>`, `VAULTPURGE`; one JSON reply line each.
- **Bench Phase 3C** (`tools/bench/src/phase3.rs`, `gate.rs`): `run --phase 3c`, `gate --phase 3c`.

## Scenario `vault-trash`

Each run uses a fresh temporary local folder and creates a separate helper session for each stage (so a restart is real): `VAULT on`, add a file with `VAULTADD`; fresh helper: `VAULTLIST` shows it, `VAULTRESTORE` returns the same bytes; a `$I`/`$R` Recycle Bin fixture is captured with `VAULTCAPTURE`, the bin files are removed, `VAULTRESTORE` recreates the item with the same bytes; `VAULTCAP 1` (1 MiB) then 1.6 MB is added and `VAULTPURGE` removes the oldest entries and leaves usage ≤ cap; `VAULT off` then `VAULTPURGE` removes nothing and keeps every entry.

## Recorded numbers (5 runs, final binaries, 31 December 2026)

| Metric | Median | Min–max | Meaning |
|---|---:|---:|---|
| `restore_ms` (`VAULTRESTORE` round trip after an app restart) | 3.07 ms | 2.81–3.34 | time only; no gate limit |
| `cap_bytes` | 1,048,576 | 1,048,576 | `VAULTCAP 1` (1 MiB) |
| `usage_bytes` (after purging 1.6 MB down to the 1 MB cap) | 800,000 | 800,000 | ≤ cap |
| `restore_ok` | 1 | 1 in 5/5 | add, restart, list, restore same bytes (2 helper commands) |
| `recycle_ok` | 1 | 1 in 5/5 | `$I`/`$R` fixture captured, bin removed, restore same bytes |
| `cap_ok` | 1 | 1 in 5/5 | oldest removed, usage ≤ cap |
| `disable_ok` | 1 | 1 in 5/5 | `VAULT off` then purge removed nothing and kept every entry |

Gate output (`coredir-bench gate --phase 3c --csv bench-results/phase3c-runs.csv` → exit 0):

```
Phase 3C gate (from bench-results\phase3c-runs.csv)
  vault-trash / restore_ok: median 1.000 (5 runs) limit = 1 in every run -> PASS
  vault-trash / recycle_ok: median 1.000 (5 runs) limit = 1 in every run -> PASS
  vault-trash / cap_ok: median 1.000 (5 runs) limit = 1 in every run -> PASS
  vault-trash / disable_ok: median 1.000 (5 runs) limit = 1 in every run -> PASS
PHASE 3C GATE: PASS
  Comparison with saved baselines: File Explorer and rustyfiles not measured for these scenarios
```

## Competitors

File Explorer (Recycle Bin) and rustyfiles: **not measured** for a delete vault (no baseline; vault feature absent or not installed). Every bench output shows `not measured`.

## Not done, limits

- **No interactive UI entry point.** There is no sidebar vault view, no restore / delete-forever / "keep for 60 days" buttons, no Shift+Delete key handler, no Recycle Bin folder watcher, no setup opt-in prompt, and no settings toggle/clear switch in the UI. The vault is opt-in (disabled by default) and is operated by the `coredir.exe --stdio` commands listed above. "Restore in 2 clicks" is measured as 2 helper commands.
- **Recycle Bin capture is on demand** (`VAULTCAPTURE <dir>` / `VAULTCAPTUREBIN`), not a background watch while CoreDir runs; `$R` directories are skipped (files only).
- **Purge is on demand** (`VAULTPURGE`); there is no scheduled purge or "warning on the day items are removed" notice.
- **Cap test uses a 1 MiB cap** (`VAULTCAP 1`) and a 1.6 MB add; the default 20 GiB / 5 % cap was not filled. "Vault does not grow past its cap" is checked on the 1 MiB test.
- **Restore conflict path** (`<name> (restored).<ext>`) is covered by crate tests, not by the bench.
- **No on-screen check.**

## Files

- `crates/coredir-vault/src/lib.rs` — `Vault`, `VaultLimits`, `VaultEntry`, add/capture/restore/delete/keep/purge, tests.
- `apps/coredir/src/phase3.rs` — vault commands; `apps/coredir/src/app.rs` — command parsing and worker dispatch.
- `tools/bench/src/phase3.rs`, `gate.rs`, `main.rs` — `vault-trash` scenario, 3C gate.
- `bench-results/phase3c-runs.csv`, `phase3c-core.md`, `phase3c-gate.txt`, this report.

## Update 31 December 2026 (D-103)

The vault UI is now wired: the sidebar shows `Delete Vault (N)` / `Delete Vault (off)` and vault entry rows; clicking opens the vault panel with Turn on/off, Restore, Keep 30 days, Delete forever (second-click confirmation), Purge and Capture bin. Shift+Delete moves selected files into the vault when it is on; with the vault off nothing is deleted and a notice is shown. These paths are checked by the end-to-end test through helper/status commands, not on screen. Still open: no automatic Recycle Bin watcher (capture is on demand), no setup opt-in prompt, no scheduled purge or “removed today” warning, default 20 GiB cap not filled, no on-screen observation. The 3C numbers above were re-recorded on the D-103 binaries (all ok metrics 1 in 5/5; gate PASS).

## Final record on the D-106 binaries (31 December 2026)

Re-recorded on the rebuilt binaries after the D-106 audit fixes (`coredir.exe` 5,408,768 B, `coredir-bench.exe` 2,655,744 B; first run 2026-12-31T02:41:15Z for 2A and the same session for the others): restore 3.60 ms, restore/recycle/cap/disable ok 1 in 5/5. `gate --phase 3c` exit 0 PASS, report regenerated (`bench-results/phase3c-core.md`, `phase3c-gate.txt`, `phase3c-runs.csv`). File Explorer and rustyfiles: not measured (saved Explorer baseline only).

## Final record on the D-107 binaries (31 December 2026)

Re-recorded on the rebuilt binaries after the D-107 audit fixes (`coredir.exe` 5,423,616 B, `coredir-bench.exe` 2,655,744 B; 35 rows, first run 2026-12-31T07:22:25Z): restore 3.80 ms (3.68-4.05), restore/recycle/cap/disable ok 1 in 5/5. `gate --phase 3c --csv bench-results/phase3c-runs.csv` exit 0 PASS; report regenerated (`bench-results/phase3c-runs.csv`, `phase3c-core.md`, `phase3c-gate.txt`).

## Final record on the D-108 binaries (31 December 2026)

Re-recorded on the rebuilt binaries after the D-108 changes (`coredir.exe` 5,564,928 B, `coredir-bench.exe` 2,655,744 B; 35 rows, first run 2026-12-31T10:05:55Z): restore 5.59 ms, restore/recycle/cap/disable ok 1 in 5/5. `gate --phase 3c --csv bench-results/phase3c-runs.csv` exit 0 PASS; report regenerated (`bench-results/phase3c-runs.csv`, `phase3c-core.md`, `phase3c-gate.txt`).
