# CoreDir 0.4.0 — competitor comparison (1 January 2027, D-111)

What this file is: an honest comparison of CoreDir 0.4.0 with the file tools found on this PC and with the public numbers of **Arke** and **Filee**. Rules used here:

- Measured numbers come from saved same-PC baseline CSVs in `bench-results/`, the D-109 gate re-record, or the 7-Zip run recorded in `bench-results/d109-7zip-comparison.json`. CoreDir 0.4.0 (D-111) was tested on this PC with the workspace test suite (316 pass, 0 failed, 1 ignored) and its new panels through helper commands, but CoreDir 0.3.0 and 0.4.0 were **not re-benchmarked**; all CoreDir timings below are the 0.2.0 binary record.
- Arke, Filee, Files and rustyfiles are **not installed on this PC now** (rustyfiles has saved baseline CSVs from an earlier installed copy). Arke and Filee numbers below are the developers' own published numbers on different PCs. Different PCs are not apples-to-apples; no win is claimed for a task that was not measured on the same PC.
- The request was to "beat all of them in all measurable aspects". **That is not achieved and is not claimed.** Section 4 lists where CoreDir is behind or unmeasured.

Test PC for everything marked "this PC": ABS Gaming PC, Intel Core i9-14900KF (24 cores / 32 threads, 3.2 GHz), 32 GB RAM (2 × 16 GB Team Group DDR5-6400), NVIDIA GeForce RTX 5070 Ti, Patriot P400L 2000 GB NVMe SSD + 2 × Micron 5400 480 GB SATA SSD (volumes C: 898.9 GB, D: 1100.3 GB, E: 960.2 GB), Windows 11 Home 26H2 build 26300.10251 x64, 125% display scaling, Defender real-time protection ON. CoreDir 0.2.0 release binary for the timings. Medians of 5 runs unless noted.

## 1. Same PC: CoreDir 0.2.0 vs File Explorer, rustyfiles 1.3.4 and 7-Zip 26.02

### 1.1 File operations (Phase 1E record, saved baselines; lower is better)

The CoreDir file-copy/delete engine did not change in 0.2.0; these are the recorded Phase 1E medians. Explorer baselines are partial (delete 1 run, copy-large 2 valid runs). rustFiles 1.3.4 was measured with UI automation on 25 December 2026.

| Task | CoreDir | File Explorer | rustyfiles 1.3.4 | Plan target | Result |
|---|---:|---:|---:|---:|---|
| Copy 10,000 small files | **1,905 ms** | 30,925 ms | 5,064 ms | ≤ 800 ms | target missed; 16.24× faster than Explorer, 2.66× faster than rustyfiles |
| Copy one 4.3 GiB file | **1,051 ms** | 4,603 ms * | 7,428 ms | ≤ 1,300 ms | target met; 4.38× faster than Explorer, 7.07× faster than rustyfiles |
| Delete 20,000 files to the Recycle Bin | **10,785 ms** | 84,652 ms * | 54,155 ms | ≤ 500 ms | target missed; 7.85× faster than Explorer, 5.02× faster than rustyfiles |
| Undo restore of 20,000 files | **6,748 ms** | not completed | 9,967 ms | ≤ 2,000 ms | target missed; 1.48× faster than rustyfiles |

\* Explorer baselines are partial. Three of four 1E targets are missed in absolute terms and the plan targets are unchanged. Gate 1E stays STOP by owner decision D-081. Sources: `bench-results/phase1e-baseline-explorer.csv`, `phase1e-baseline-rustyfiles.csv`, README table.

### 1.2 Archives and ZIP (Gate 2D; Explorer baseline; 7-Zip 26.02 measured 31 December 2026)

7-Zip 26.02 is installed at `C:/Program Files/7-Zip/7z.exe`. The dataset was 200 files, 18,440,550 B (100 text files of 60 KiB, 60 JSON files, 40 random binary files of 256 KiB). Raw runs: `bench-results/d109-7zip-comparison.json`. CoreDir timings are wall time from command to the completion notice and the status `op_ms`; 7-Zip timings are process wall time (`spawnSync`).

| Task | CoreDir 0.2.0 | 7-Zip 26.02 | File Explorer | Result |
|---|---:|---:|---:|---|
| Open ZIP with 10,000 entries | **7.38 ms** (Gate 2D, 5 runs) | not measured | 2.75 ms (5 runs) | Explorer 2.78× faster (cached handler) |
| Extract 1 GiB ZIP (4 × 256 MiB stored) | **378.59 ms** (Gate 2D, 2,704.8 MB/s) | not measured | 5,586.76 ms (5 runs) | CoreDir 14.76× faster than Explorer |
| Compress dataset to ZIP | **63.9 ms** wall / 45.09 ms `op_ms`; ZIP **883,327 B** | `-mx1`: **52.6 ms**; ZIP **560,662 B** (first run 959.5 ms cold) | no create baseline measured | 7-Zip `-mx1` 1.21× faster and 1.58× smaller |
| Compress dataset to ZIP (default) | same CoreDir ZIP | `-mx5`: **65.1 ms**; ZIP **516,282 B** | not measured | CoreDir 1.9% faster in wall time; 7-Zip ZIP 1.71× smaller |
| Extract the same CoreDir-made 200-file ZIP | **204.2 ms** wall (includes opening the archive) | **102.1 ms** (5 runs) | not measured | 7-Zip 2.00× faster on this small ZIP |

Details: CoreDir uses Deflate level 1 via the `zip` crate (`zip = 0.6`, deflate only). 7-Zip `-mx1` beats it on both speed and size, and 7-Zip is 2× faster extracting this small ZIP. CoreDir's measured archive win is against the Explorer ZIP handler on the 1 GiB extraction.

### 1.3 Opening a 100,000-file folder

- File Explorer baseline (Phase 0, warm): **534.1 ms** median of 5 runs (`bench-results/phase0-baseline.csv`).
- CoreDir 0.2.0: no 100,000-file open was recorded in the D-109 re-record. Related recorded facts: the 1D gate opens 5,000 photos warm in **6.61 ms**; the D-103 record states a 100,000-row list uses about 18 MB of RAM. CoreDir does **not** claim a win against Explorer on 100,000-file open here.
- rustyfiles and Files: not measured on 100,000 files here.

## 2. Arke (public numbers; not installed on this PC)

Arke is a Rust + GPUI Windows file manager, AGPL-3.0, x64 and ARM64, single executable, no telemetry. Public features: tabs, layout editor, split view, Quick Look, own context menu, custom themes, list/filter as you type, whole-PC search from an NTFS MFT index, its own Recycle Bin with a folder fast path on local NTFS, tags, workspaces, staging and a photo view.

Arke 0.14 numbers are the developer's own, measured on an **i9-13900 / 64 GB RAM / Samsung 990 PRO / Windows 11 build 26200** PC with Defender as the only antivirus and warm caches (`https://github.com/Koimsurai/Arke/blob/main/docs/benchmarks.md`):

| Task | Arke 0.14 | File Explorer (Arke's PC) | Arke vs Explorer |
|---|---:|---:|---:|
| Copy 20,034 files (198 MB) into another folder | 7.1 s | 41.6 s | 5.86× faster |
| Send that folder (20,034 files) to the Recycle Bin | 0.1 s | 1.5 s | 15× faster |
| Delete a copy of it permanently (Shift+Delete) | 1.1 s | 9.1 s | 8.27× faster |
| Move 20,000 files into another folder on the same drive | 7.0 s | 19.9 s | 2.84× faster |
| Send 20,000 files to the Recycle Bin one by one | 26.7 s | 43.6 s | 1.63× faster |
| Extract 10,293 files from a ZIP | 20.8 s | 27.7 s | 1.33× faster |

Other public Arke claims (same developer, older versions, not verified here): opening a 100,000-file folder in about 0.7 s with about 128 MB RAM (v0.12 docs, quoted by Comss.ru); indexing a ReFS drive with 1.3 million items from scratch in 10.2 s (README); opening a 1,000,000-file folder in 2.5 s with 319 MB (README). A third-party survey (`xnmp/tauri-explorer`, `docs/arke-performance-survey.md`) lists an Arke column of 733 ms to copy 20,000 small files, 148 ms to read a 100,000-file folder, 51 ms to sort it and 0.3 ms for a 96 px thumbnail; that is a third-party measurement on unknown hardware, kept only as reference.

What this means against CoreDir:

- No same-PC test against Arke was possible: Arke is not installed here. The only fair comparison is the ratio to Explorer each app reports on its own PC. CoreDir's measured ratio is larger for copying small files (16.24× vs 5.86×) and for extracting a ZIP (14.76× vs 1.33×, on different data sizes), and smaller for deleting 20,000 individual files to the Recycle Bin (7.85× vs Arke's 1.63× for the same style of task). **CoreDir has no equivalent to Arke's 0.1 s folder-to-Recycle-Bin fast path**; CoreDir uses the Windows Recycle Bin per file.
- CoreDir does **not** beat Arke on: folder recycle speed, tags, workspaces, staging, photo view, layout editor, ARM64 build, MFT whole-disk index claims, or its published 100,000-file open number (not measured for CoreDir 0.2.0).
- CoreDir features Arke's public list does not claim: inside-document content search, per-file version history, Delete Vault, mirror/two-way/backup jobs, five views including Miller columns and List/Tiles, a built-in updater, MIT license (Arke is AGPL-3.0), x64 installer with uninstall entry.

## 3. Feature matrix

"public" = vendor/developer claim, not tested here. "—" = not offered or not documented. "not checked" = no data.

| Capability | CoreDir 0.3.0 | File Explorer | Arke 0.14 (public) | rustyfiles 1.3.4 | 7-Zip 26.02 | Filee (reference) |
|---|---|---|---|---|---|---|
| Fast local copy / delete / undo | measured; faster than Explorer and rustyfiles (1E). 0.3.0 adds a Progress panel (percentage bar, Pause/Resume, Cancel) and a conflict dialog (Replace, Skip, Keep both, Cancel); helper-tested, not clicked | baseline | public; folder recycle 0.1 s | measured slower than CoreDir | — | — |
| File operation progress and name conflicts | Progress panel with Pause/Resume/Cancel for copies, moves, Recycle Bin deletes, undo/redo and ZIP compression; conflict dialog with Replace, Skip, Keep both, Cancel (0.3.0; helper-tested, not clicked) | progress dialog; Replace/Skip dialog (Keep both through rename; no single dialog) | not checked | not checked | — | not checked |
| Settings panel, Properties shortcut | Settings panel (Ctrl+, or sidebar row) for theme, view, folders first, hidden items, verify copies, warm helper; Alt+Enter opens the Windows Properties dialog (0.3.0; helper-tested, not clicked) | Folder Options in a separate dialog; Alt+Enter Properties | not checked | not checked | — | not checked |
| Recycle Bin / Control Panel / shell namespaces in-app | Recycle Bin panel (list across drives, Restore, Delete forever in two clicks, Empty in two clicks, Refresh) and Control Panel launcher (10 pages); other shell namespaces still open in Windows Explorer (0.4.0; helper-tested, not clicked) | yes | own Recycle Bin (public) | not checked | — | — |
| Home/Recent, Group by, Libraries | Home panel (Quick Access pins + recent folders saved to `recent.txt`) and Libraries sidebar (Documents, Music, Pictures, Videos); Group by: **no** (0.4.0; helper-tested, not clicked) | yes | not checked | not checked | — | — |
| Tabs / dual pane / Miller columns | yes / yes / yes | tabs only | tabs + split view | tabs + dual pane (not rechecked) | — | — |
| Views | Details, List, Tiles, Grid, Miller (F6 cycles) | Details, List?, Tiles, Content, Icons | details + photo/thumbnail views (not checked) | details, grid (not rechecked) | — | — |
| Preview | Space: images, text, video frame, PDF pages | Preview pane (fewer formats) | Quick Look | preview pane (not rechecked) | — | — |
| Name search over 1M+ files | index: 5M names 0.14 ms; 1M build 1.06 s non-admin / 2.49 s admin (MFT) | search slow | whole-disk MFT index (public) | quick search (not checked) | — | — |
| Content search inside documents | yes: 100k docs indexed 18.85 s, phrase 16.09 ms, index 7.2% of text | Windows Search | not documented | — | — | — |
| Archive browse / extract | ZIP, 7z, RAR, tar, tar.gz | ZIP only | not checked | same rarchive engine | broadest format set | — |
| Create ZIP | yes (0.2.0; faster than nothing measured, 1.58× larger than 7-Zip `-mx1`) | "Send to > Compressed folder" | not checked | not checked | yes, smaller archives | — |
| Batch rename | yes: `{name}{ext}{n}{n:03}{date}`, preview panel (0.2.0) | — (PowerToys PowerRename, not automated here) | not checked | not checked | — | — |
| Hidden-items toggle | yes: Ctrl+H (0.2.0) | yes | not checked | not checked | — | — |
| Drag and drop in and out | yes: OLE shell drag source offering copy and move (0.4.0) + `WM_DROPFILES` drop; drop rules Shift move, Ctrl copy, else move on the same volume and copy across volumes; helper-tested, drag-out not clicked | yes (drag-out moves or copies by rule) | yes (layout editor, public) | not checked | — | drop target (public) |
| New submenu with file types | yes: folder, TXT, RTF, Markdown, bitmap, ZIP (0.2.0) | yes | not checked | not checked | — | — |
| Share / Open with | WinRT Share sheet for files; Open with `openas` (0.2.0; helper-tested, not clicked) | yes | not checked | not checked | — | — |
| Quick Access pin / unpin, cloud and network rows | pin/unpin in `pins.txt`; OneDrive/Proton Drive/Google Drive/Dropbox folders; connected or remembered WNet shares; Network click scans shares on a worker (at most six rows, may be slow on a dead network); Map network drive panel takes drive letter, share path and optional SMB user name and password (kept in memory, masked in status) and Disconnect; drive right-click Open / Format... / Disk Management (0.4.0; helper-tested, not clicked; SMB connect not run end to end) | broader; full network tree and credential prompt | network (not verified) | pins (not rechecked) | — | — |
| Versions, delete vault, backup jobs | yes (Phase 3 engines and panels) | no | — | — | — | — |
| Tags, workspaces, staging, photo view | no | no | yes (public) | no | — | — |
| Built-in file converter | **planned only (5F, not built)** | no | not documented | — | archives only | yes: 300+ formats, 18 categories, offline, optional FFmpeg and LibreOffice (public, MIT) |
| ARM64 | no | yes | yes | not checked | not checked | not checked |
| License | MIT | closed | AGPL-3.0 | MIT | LGPL / unRAR restriction | MIT |

Not in the matrix: Files 4.3 (not installed, not measured here), PowerToys PowerRename (installed; no CLI automation found, not measured), Everything (not installed here).

## 4. Where CoreDir does not beat the competition (honest gaps)

1. **Arke** (public numbers, different PC): folder-to-Recycle-Bin fast path (0.1 s vs CoreDir 10.785 s for 20,000 files via the Windows Recycle Bin), tags, workspaces, staging, photo view, layout editor, ARM64, and its published 100k-folder open and MFT index numbers. Not same-PC tested. CoreDir cannot claim to beat Arke in all measurable aspects.
2. **7-Zip 26.02** (same PC, measured): `-mx1` compresses the 200-file / 18.4 MB dataset faster (52.6 ms vs 63.9 ms wall) and 1.58× smaller (560,662 B vs 883,327 B); `-mx5` gives 516,282 B at 65.1 ms. 7-Zip extracts the same small ZIP 2× faster (102.1 ms vs 204.2 ms). 7-Zip also reads and creates far more archive formats. CoreDir only creates ZIP.
3. **File Explorer** (same PC, measured): cached ZIP open 2.75 ms vs CoreDir 7.38 ms (Explorer 2.68× faster). On 100,000-file open only the Explorer baseline exists (534.1 ms); CoreDir 0.4.0 has no new comparable number. CoreDir 0.4.0 closes several gaps (in-app Recycle Bin, Home/Recent, Libraries, Control Panel launcher, drive right-click Open / Format... / Disk Management, SMB credentials for mapped drives, drag-out copy or move) but still does **not fully replace File Explorer**: Group by is missing; other shell namespaces still open in Windows Explorer; there is no full network tree and no SMB credential prompt for UNC paths in the in-app address bar; partition creation/management is not built beyond the Windows dialogs. Explorer also has a broader network UI.
4. **Filee** (public): the built-in converter does not exist in CoreDir yet. It is added to the plan as 5F (`coredir-build-plan.md`) with a gate, 300+ format catalog and optional FFmpeg/LibreOffice engines; no converter code exists as of 0.3.0.
5. **Interactive verification**: New submenu, Share sheet, drag-out (including 0.4.0 copy or move), List/Tiles rendering, batch rename preview, Progress/Conflict/Settings panels, network scan, Map network drive, Alt+Enter, the 0.4.0 Recycle Bin/Home/Map network drive/Control Panel panels and the drive right-click menu were exercised through helper commands and unit/integration tests only; they were not clicked in the visible window. The SMB connect path was checked for input validation only (no SMB share on this PC), and the Format/Disk Management dialogs were not opened in tests. These are unverified UI items, not claimed wins.
6. **Network/cloud sidebar**: local OneDrive/Proton Drive/Google Drive/Dropbox folders and connected or remembered WNet shares; clicking Network scans `RESOURCE_CONTEXT` on a background worker only on click (at most six rows; not scanned at start-up; can be slow on a dead network); the 0.4.0 Map network drive panel accepts a drive letter, share path and optional SMB user name and password (`WNetAddConnection2W`, password kept in memory only, masked in `STATUS`) and can disconnect a mapped drive. Not run end to end (no SMB share on this PC); no full network tree; no SMB prompt for UNC paths in the address bar.

Sources: `bench-results/phase1e-baseline-explorer.csv`, `phase1e-baseline-rustyfiles.csv`, `phase2d-baseline-explorer.csv`, `phase2d-gate.txt`, `phase0-baseline.csv`, `d109-7zip-comparison.json`; `https://github.com/Koimsurai/Arke` and `https://github.com/Koimsurai/Arke/blob/main/docs/benchmarks.md`; `https://github.com/KnifeLemon/Filee`; Arke 0.14.1 release notes (December 2026).
