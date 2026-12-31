# CoreDir Phase 1F report

Date: 25 December 2026
Verdict: **Gate 1F PASS** — the Phase 1 aggregate gate is **STOP** because Gate 1E fails its timing targets (see `bench-results/phase1-gate.md`).

Phase 1F adds the warm helper process, per-user "Open folder with CoreDir" shell entry, optional global hotkey, and the full Phase 1 bench + gate run.

## Gate 1F (median of 5 runs)

| Gate | Measured | Min–max | Target | Result |
|---|---|---|---|---|
| Warm helper idle private memory (`helper-idle/helper_ws_mb`) | **0.95 MB** | 0.941–0.953 | ≤ 6 MB | PASS |
| Helper exits by itself after the idle timeout (`helper-idle/helper_exit`, `helper_left`) | **1** (exit 1, 0 left), exit after 2531 ms for a 2500 ms idle timeout | exact | exit 1, 0 left | PASS |

`coredir-bench gate --phase 1f` exit code: 0, output in `bench-results/phase1f-gate.txt`. Raw runs: `bench-results/phase1f-runs.csv` (25 rows, 5 metrics × 5 runs). Generated table: `bench-results/phase1f-core.md`.

Method (`helper-idle`): the bench starts `coredir.exe --helper --idle-ms 2500` with `COREDIR_LOCAL_DIR` pointing to a temp folder, samples the helper's private working set 600 ms after spawn from outside, waits for the process to exit by itself, and checks that no `coredir.exe` process is left 4 s after the timeout.

## What was built

- **`coredir.exe --helper [--idle-ms N]`**: no window, no message loop; creates the manual-reset event `Local\CoreDir.HelperStop` and exits at once if it already exists (one helper per session); waits on the event with a timeout of `--idle-ms` (default 30 minutes = 1,800,000 ms) and exits when the event is set or the timeout passes. Private working set 0.95 MB (measured by the bench), 1.4 MB in a manual sample; total working set ~7.8 MB (includes shared exe and system pages).
- **Helper lifecycle with the interactive window**: `run_window` sets the stop event when an interactive window starts (a leftover helper exits); `WM_DESTROY` spawns a detached `coredir.exe --helper` (`CREATE_NO_WINDOW | DETACHED_PROCESS`) when `settings.helper` is true (default). Verified by hand: interactive window on `data/1k` → `WM_CLOSE` → exit code 0 → one `coredir.exe` process left with no window (the helper) → setting `Local\CoreDir.HelperStop` → no process left.
- **Per-user folder shell entry**: `HKCU\Software\Classes\Directory\shell\CoreDir` with default value `Open folder with CoreDir`, `Icon` = the exe path, `command` = `"<exe>" "%1"`. `SET shell on|off` installs/removes it; `STATUS.shell_installed` reads the registry. No admin rights needed. Verified: `SET shell on` → `shell_installed: true`; `SET shell off` → `false`.
- **Global hotkey (default off)**: `settings.hotkey = ""` by default; `parse_hotkey("Ctrl+Alt+K")` accepts Ctrl/Alt/Shift/Win plus one letter or digit; the interactive window calls `RegisterHotKey` and `WM_HOTKEY` shows and foregrounds the window; `STATUS.hotkey_registered` reports the real result. `SET hotkey Ctrl+Alt+K` sets and registers it (`SET hotkey ""` clears it).
- **Settings**: `theme`, `folders_first`, `verify_copy`, `helper`, `hotkey`, `view`, `details_columns`; saved atomically (temp + rename) to `%APPDATA%\CoreDir\settings.toml`; when `COREDIR_LOCAL_DIR` is set the profile is `<local_dir>/profile/settings.toml` so bench helpers and tests never touch the user's real settings.
- **Bench/gate**: `run/gate` default phase is now `1f`; `gate --phase 1` checks every Phase 1 CSV in `bench-results/`; `report` renders each CSV.

## Phase 1 status (full run, 25 December 2026)

| Gate | Result | Source |
|---|---|---|
| 1A app shell | PASS | saved CSV `phase1a-runs.csv` |
| 1B file list | PASS | saved CSV `phase1b-runs.csv` |
| 1C navigation | PASS | saved CSV `phase1c-runs.csv` |
| 1D shell look and feel | PASS | `phase1d-runs.csv` |
| 1E file actions | **STOP** (timing targets failed; crash test passed) | `phase1e-runs.csv`, `phase1-gate.md` |
| 1F warm helper | PASS | `phase1f-runs.csv` |
| Phase 1 aggregate | **STOP** | `gate --phase 1` |

Later owner decision (26 December 2026, D-081): Gate 1E is accepted as STOP with the targets unchanged; the machine gate still prints `PHASE 1 GATE: FAIL` (this report is the 25 December snapshot; see `bench-results/phase1-gate.md`).

Not verified and not part of the automated gate:

- **30-minute manual use test** — not done; needs the owner (or a person at a visible desktop) to use the app for 30 minutes.
- **rustyfiles / Files baselines** — neither app is installed on the test PC.
- **Direct2D on-screen present** — the test session reports windows occluded to DXGI; the interactive window was checked for life and clean exit, not captured in this pass.
- **Unbuilt 1D/1E bullets** — OLE drag & drop, progress window, conflict dialog, settings window (D-064).

## Reproduce

```bash
export PATH="$HOME/.cargo/bin:$PATH"
./target/release/coredir-bench.exe run --target coredir --phase 1f --out bench-results/phase1f-runs.csv --runs 5
./target/release/coredir-bench.exe gate --phase 1f --csv bench-results/phase1f-runs.csv
./target/release/coredir-bench.exe gate --phase 1 --csv bench-results
```
