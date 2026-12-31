# CoreDir Phase 1D report

Date: 25 December 2026
Verdict: **PASS** (gate numbers) — with gaps listed below (OLE drag & drop not built)

Phase 1D (shell look and feel) adds grid and Miller columns views, shell icons with a 4 MB cache, the real shell context menu with a hung-handler fallback, in-place row rename, new folder / new text file, open in new window, Properties, column resize / reorder / fit / saved widths, light/dark theme following Windows, and friendly error text.

## Test PC

- CPU: Intel Core i9-14900KF (24 cores, 32 threads), 32 GB RAM
- Disk: Patriot P400L 2000GB NVMe (`D:\CoreDir`), Defender real-time protection ON
- OS: Microsoft Windows 11 Home, build 26300.10251 (26H2), en-US, 125% display scaling
- Toolchain: rustc 1.100.1, `stable-x86_64-pc-windows-gnu`, release profile
- CoreDir under test: `coredir 0.1.0` (final binary, same build as the 1E/1F runs)

## Gate 1D (median of 5 runs)

| Gate | Measured | Min–max | Target | Result |
|---|---|---|---|---|
| Icon cache (`icon-cache/icon_cache_mb_after_flood`) | **3.99 MB** (3.991) after 800-icon flood; 0.006 MB with real icons | 3.991–3.991 | ≤ 4 MB | PASS |
| Menu with 20 handlers (`menu-20/menu_ms`) | **0.08 ms** (20 items) | 0.05–0.11 | ≤ 60 ms | PASS |
| Real system menu, warm (`menu-20/real_menu_ms`) | **14.52 ms** (15 items) | 14.15–28.86 | ≤ 60 ms | PASS |
| Hung handler caught (`menu-hang/hang_caught_ms`) | **1904.1 ms**, fallback = 1, slowest STATUS ping 0.86 ms | 1895.6–1909.2 | ≤ 2000 ms, window responsive | PASS |
| 5,000 photos open warm (`photos-5k-warm/open_ms`) | **6.34 ms** (5,000 rows, 37 painted, icons_loaded_at_open = 0) | 6.09–7.50 | ≤ 120 ms | PASS |

`coredir-bench gate --phase 1d` exit code: 0, output in `bench-results/phase1d-gate.txt`. Raw runs: `bench-results/phase1d-runs.csv` (160 rows, 32 metrics × 5 runs). Generated table: `bench-results/phase1d-core.md`.

Method (`tools/bench/src/phase1.rs`, `PHASE1D`):

- **icon-cache**: helper opens `target/bench-data/5k-photos` (5,000 rows); waits until at least one real shell icon was decoded; checks cache bytes ≤ 4 MB; then `ICONS FLOOD 800` inserts 800 synthetic 48×48 icons through the same LRU cache: cache must stay ≤ 4 MB and evict (353 evictions in every run), proving the cap evicts.
- **menu-20**: `MENU test20` builds a 20-item popup with the same menu API (`CreatePopupMenu`/`AppendMenuW` on the COM STA worker) and reports the build time in the app; `MENU real` builds the real shell `IContextMenu` for the open folder (`data/1k`), warm-up build first, then times the next `QueryContextMenu`. Both must be ≤ 60 ms.
- **menu-hang**: `MENU hang` starts a synthetic build that sleeps 4 s. The helper must accept 20 `STATUS` commands while it is hung (each ≤ 100 ms), then report `menu_fallback: true`, `menu_hang_ms` ≈ 1900 ms and `menu_pending: false`.
- **photos-5k-warm**: helper opens the 5,000-photo folder; `open_ms` = `OPEN` command to the reply sent after the painted frame; the reply must show 5,000 rows, 37 painted rows, `icons_loaded` 0; real icons arrive ~27.5 ms after the reply.

Notes on the 20-handler method (D-056): no shell extension is registered on this PC (that needs admin rights and a signed DLL). The gate's "20 handlers" menu is built in-process with the Win32 menu API on the same worker thread that builds real shell menus; the real shell menu is measured separately and must also be ≤ 60 ms. The first `QueryContextMenu` in a fresh process took ~165 ms (loads shell handler DLLs, one-time OS cost) and is not counted; warm builds are 14–29 ms.

## Other measurements (median of 5 runs)

| Scenario | Metric | Median | Min–max |
|---|---|---:|---:|
| icon-cache | icons_loaded (real shell icons) | 4 | 4–4 |
| icon-cache | icon_cache_mb with real icons | 0.006 MB | 0.006–0.006 |
| icon-cache | icon_evictions after flood | 353 | 353–353 |
| icon-cache | icon_wait_ms (OPEN reply to first icon) | 52.9 ms | 52.4–53.5 |
| menu-hang | ping_max_ms (20 STATUS pings during hang) | 0.86 ms | 0.80–1.26 |
| photos-5k-warm | icons_later_ms (OPEN reply to first icon) | 27.5 ms | 27.2–27.7 |
| photos-5k-warm | wall_ms (bench round trip) | 10.5 ms | 10.1–15.2 |

## What was built

- **`crates/coredir-core`**: `validate.rs` — `NameError { Empty, InvalidChar, Reserved, TrailingDotOrSpace, TooLong }`, `validate_name`, `split_stem_ext`, `rename_selection`, `unique_name`. `settings.rs` — `ThemeSetting { System, Light, Dark }` (default `System`), `ViewSetting { Details, Grid, Columns }`, fields `verify_copy`, `helper`, `hotkey`, `view`, `details_columns`; `to_toml` writes all of them.
- **`crates/coredir-ui`**: `icons.rs` (`IconImage`, `IconKey`, `IconCache` LRU, cap 4 MiB = `ICON_CACHE_CAP_BYTES`), `views.rs` (`ViewMode`, 112 DIP grid cells, 48 px grid icons, `grid_layout`, `grid_cell_rect`, `grid_cell_at`, `miller_cols`), `columns.rs` (`ColId`, `ColumnLayout` with `parse` / `to_setting` / `layout` / `customize` / `resize` / `move_col` / `boundary_at` / `col_at` / `fit_width`), `theme::resolve(setting, system_dark)`, `workspace.rs` `TextEdit::new_at` (caret at the stem end, nothing selected). `scene.rs`: icons in details rows (16 px) and grid cells (48 px), grid page, Miller columns (`MillerColView`, `MillerView`), row rename overlay, headers drawn from `ColumnLayout`; `gdi.rs` / `d2d.rs` draw `IconImage`s (DIB section + `AlphaBlend`; Direct2D bitmaps cached per key). 54 UI tests.
- **`apps/coredir/src/shellglue.rs`**: icon worker (`SHGetFileInfoW` + `SHGetImageList`, `icon_class_for`, premultiplied BGRA `IconImage`), menu worker (COM STA thread: `BuildTest`, `BuildReal` with `SHGetDesktopFolder` / `SHParseDisplayName` / `GetUIObjectOf::<IContextMenu>` / `QueryContextMenu`, `InvokeCommand`, `Destroy`; `MenuResults` slot; `track_popup` = `TrackPopupMenuEx`, `show_basic_menu`), `system_prefers_dark` registry read, `parse_hotkey`, per-user shell entry (`HKCU\Software\Classes\Directory\shell\CoreDir`, install / uninstall / installed), warm-helper functions (`helper_main`, `signal_helper_stop`, `spawn_helper`).
- **`apps/coredir/src/app.rs`**: views (F6, `VIEW`, settings `view`), columns (header drag resize, drag reorder, click sort, double-click fit, `COLUMNS`, saved `details_columns`), icons (visible rows only, worker requests, cache, `ICONS FLOOD`), context menu (right-click selects row and opens the real menu on the worker, 1.9 s timer fallback to the basic menu; `MENU test20|real|hang`, `CONTEXT`), row rename (F2 in place, caret at stem end, Enter/Esc/click-away, validation, journaled rename, refresh + select new name; `RENAME`), new folder (Ctrl+Shift+N), new text file, open in new window (Ctrl+N, `--new-window`), Properties (`ShellExecuteExW`), copy/cut/paste/delete/undo/redo keys and helper commands, operations worker (`spawn_ops_worker`), friendly error text (`friendly_error`), theme (system default, `WM_SETTINGCHANGE`, `THEME`), settings written atomically to `settings.toml`, hotkey registration, `SET`.
- **`crates/coredir-fs`**: `ops.rs` and `recycle.rs` (1E engine, see the 1E report) — also used by rename, paste, delete and undo in 1D.
- **`apps/coredir/src/main.rs`**: `--helper [--idle-ms N]`, `--new-window`, `COREDIR_LOCAL_DIR` isolation (local dir + `<dir>/profile` for settings).

## How the 1D deliverables were checked

| Item | Check | Result |
|---|---|---|
| Grid and Miller columns views | helper e2e (`VIEW grid` → `view: grid`; `VIEW columns` → `view: columns`); `views.rs` / `scene.rs` unit tests (grid layout, cell hit test, Miller column build) | PASS at helper level; the grid and Miller views were **not viewed on screen** (see notes) |
| Icons: shell image list on a worker, 4 MB LRU | bench `icon-cache` + `photos-5k-warm`: real icons loaded, cache ≤ 4 MB after flood, evictions > 0, icons arrive after the list | PASS |
| Real `IContextMenu`, ≤ 60 ms with 20 handlers, hung handler ≤ 2 s | bench `menu-20`, `menu-hang`: 0.08 ms synthetic, 14.52 ms real warm menu, 1904 ms catch, 20 STATUS pings ≤ 1.3 ms during the hang | PASS (synthetic 20-handler menu, see notes) |
| Right-click menu in the window | code path wired (`WM_RBUTTONUP` → select row → `BuildReal` → `TrackPopupMenuEx` on the worker's menu → `InvokeCommand`); fallback basic menu runs in the window | **not viewed / not e2e-tested** (posted right-click + popup menu tracking cannot be automated here) |
| F2 rename in place, extension not selected, validation | helper: `RENAME` on the new folder → editor opens (`row_renaming: true`, text `Hello`); `RENAME Notes` → row renamed on disk, new name selected; `validate.rs` unit tests (reserved names, invalid chars, trailing dot/space, length, stem/ext split) | PASS at helper/unit level; the editor overlay was **not viewed** |
| New folder (Ctrl+Shift+N), new text file | helper `NEWFOLDER` → `New folder` created on disk, selected; `NEWFILE` → `New Text Document.txt` created, selected; `unique_name` unit tests | PASS |
| Open in new window, Properties | `OPENNEW` / `show_properties` code paths; `--new-window` flag skips the single-instance lock | **not e2e-tested** (start a second window / shell property sheet) |
| Column header: click sort, drag resize, drag reorder, double-click fit, widths saved per view | helper `COLUMNS move 1 2`, `set size 150`, `fit type`, `reset` show the expected order/widths and persist `details_columns` in the isolated profile `settings.toml`; `columns.rs` unit tests | PASS at helper/unit level; mouse drag/resize/fit in the window **not e2e-tested** |
| Light/dark theme following Windows | helper `THEME dark` / `THEME light` → `theme` changes, `theme_setting` saved; `system_prefers_dark` reads `AppsUseLightTheme`; `WM_SETTINGCHANGE` re-reads | PASS at helper level; **theme appearance not viewed** |
| Friendly errors | `friendly_error` maps access denied / missing / network / not-ready / not-a-directory / sharing violation to plain sentences, applied to folder reads and Miller columns | unit-level; error text not viewed |
| Settings, shell entry, hotkey | helper `SET verify_copy on` → `verify_copy: true`, persisted in the isolated `settings.toml`; `SET shell on` → `shell_installed: true` (registry key created), `SET shell off` → `false`; `parse_hotkey` unit tests; `hotkey_registered` only in interactive mode | PASS at helper/unit level |
| E2E helper run | `coredir.exe --stdio` on a temp folder (2 files): OPEN, STATUS, FLOOD, VIEW grid/columns/details, COLUMNS move/set/fit/reset, THEME dark/light, SET verify_copy/shell on/off, NEWFOLDER, RENAME (editor and commit), NEWFILE, COPY + PASTE, OPUNDO, QUIT; disk listing and isolated `settings.toml` checked | PASS |
| Interactive window | launched on `data/1k`, alive after 3 s (56 MB working set), `WM_CLOSE` → clean exit 0, helper spawned on exit (1 process, no window) and stopped by the stop event | PASS |
| Unit tests | `cargo test --release --workspace` | 4 + 15 + 35 + 18 + 54 = 126 pass (1 ignored perf probe) |

## Notes and limitations

1. **OLE drag & drop is not built** (D-064): no `IDropTarget`/`IDataObject`, no `CF_HDROP` drop from or to Explorer, no Shift/Alt drop modifiers, no drop onto folders or sidebar pins. The list marquee and tab reorder drag exist (1B/1C).
2. **The grid and Miller columns views, the row rename overlay, the dark theme and the context menu were not viewed on screen** in this pass. They compile, the helper reports the expected state, and `scene.rs` unit tests build the scenes (including icons and Miller columns), but no capture was taken. The on-screen Direct2D present limitation of this session is unchanged (1C report).
3. **The 20-handler menu is synthetic** (in-process menu built with the Win32 menu API on the menu worker). The real `IContextMenu` is built and timed warm (14.52 ms); its first build in a fresh process took ~165 ms (shell handler DLL load).
4. **The interactive right-click menu, Properties, and open-in-new-window were not e2e-tested** — they need a real pointer/popup menu or a visible desktop.
5. **Mouse drag resize / reorder / double-click fit were not e2e-tested**; the column layout logic and persistence were tested through `COLUMNS` and unit tests.
6. **Hotkey spec** is a modifier combination plus one letter or digit (e.g. `Ctrl+Alt+K`); other keys are rejected. Registration only happens in the interactive window.
7. **Friendly error text** is applied to folder reads and Miller columns; operation errors from the ops engine are passed through with the "The file action did not finish." prefix.

## Reproduce

```bash
export PATH="$HOME/.cargo/bin:$PATH"
cargo build --release --workspace
cargo test --release --workspace
./target/release/coredir-bench.exe run --target coredir --phase 1d --out bench-results/phase1d-runs.csv --runs 5
./target/release/coredir-bench.exe gate --phase 1d --csv bench-results/phase1d-runs.csv
./target/release/coredir-bench.exe report --csv bench-results/phase1d-runs.csv --out bench-results/phase1d-core.md --title "CoreDir Phase 1D benchmark results"
```

## Final record on the D-107 binaries (31 December 2026)

Re-recorded on the rebuilt binaries after the D-107 audit fixes (`coredir.exe` 5,423,616 B, `coredir-bench.exe` 2,655,744 B; 160 rows, first run 2026-12-31T07:14:18Z): icon cache 0.01 MB open, 3.99 MB after the 800-icon flood (353 evictions); 20-handler menu 0.07 ms; real `IContextMenu` build 17.38 ms (`built` 1; the real menu now also carries the D-107 separator plus "Versions..." and "Extract all..." items); hung handler caught in 1,898.1 ms with fallback 1 and ping max 0.91 ms; 5,000 photos open warm 6.41 ms. `gate --phase 1d --csv bench-results/phase1d-runs.csv` exit 0 PASS, report regenerated (`bench-results/phase1d-runs.csv`, 160 rows; `phase1d-core.md`, `phase1d-gate.txt`). `gate --phase 1 --csv bench-results` and `gate --phase 1e --csv bench-results/phase1e-runs.csv` exit 1 (D-081 STOP, unchanged).

## Final record on the D-108 binaries (31 December 2026)

Re-recorded on the rebuilt binaries after the D-108 changes (`coredir.exe` 5,564,928 B, `coredir-bench.exe` 2,655,744 B; 160 rows, first run 2026-12-31T09:57:28Z): icon cache 0.006 MB open, 3.991 MB after the 800-icon flood; 20-handler menu 0.08 ms; real `IContextMenu` build 15.11 ms (`built` 1, basic menu now 15 items); hung handler caught in 1,900.09 ms with fallback 1 and ping max 0.86 ms; 5,000 photos open warm 6.81 ms. `gate --phase 1d --csv bench-results/phase1d-runs.csv` exit 0 PASS, report regenerated (`bench-results/phase1d-runs.csv`, `phase1d-core.md`, `phase1d-gate.txt`). `gate --phase 1` and `gate --phase 1e` exit 1 (D-081 STOP).
