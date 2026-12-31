# CoreDir — plan for a faster, lighter File Explorer replacement

Date: 23 December 2026

## 1. First, the hard truth

A file manager called **rustyfiles already exists** (rustyfiles.com, GitHub `gelenmedya/rustyfiles`, MIT license, version 1.3.x). Its own tests say:

- 100,000 files open in 101 ms while it runs in the background. File Explorer takes about 1.15 s.
- About 52 MB of private memory with 100,000 files listed. File Explorer is about 87 MB; Files is 278 MB.
- It lists 467 features in 30 areas, including its own copy engine, archive engine, preview, name index, LAN file send, and an experimental taskbar and Start replacement.

So a copy of it will not win. The plan must do two things at once:

1. **Beat its numbers** on the same PC (lower RAM, faster open, faster copy, faster search).
2. **Own the things it does not do well**, so people switch for a reason other than "a little faster".

Its weakest points, from its own feature list:

- **Content search is not its own.** It asks Windows Search to find words inside files. The name index is fast, but it skips Windows, AppData, caches and hard disks by default.
- **No file history or backup.** Undo covers the last action. Deleted files go to the normal Recycle Bin. There is no "get back the version from Tuesday".
- **No sync or backup jobs.** It can compare two panes, but it cannot run a scheduled mirror or backup.
- **The shell replacement is experimental.** Replacing Explorer's taskbar, Start and desktop is marked experimental and early.
- **No scripting or triggers.** It has an organizer with rules, but no "when a file lands here, do this" automation and no plug-in API.

### Name and license

The existing app is called **rustyfiles**. Our app is now called **CoreDir**, so the two names do not clash.

You have two clean paths:

- **Build a fork or add-ons.** The existing code is MIT. You may reuse it if you keep the license and credit. The best version of this is to send the new features back to the project.
- **Build CoreDir as its own app.** Write your own core under the CoreDir name. You can still use MIT crates such as `rarchive` with credit.

This plan assumes you write your own core under the CoreDir name. Use "CoreDir" in code, installer, tray, docs and the website. Use "rustyfiles" only when you compare with the existing app.

---

## 2. What we build

One small Rust program for Windows 11 (x64 and ARM64) that can replace File Explorer for daily work and runs safely next to it.

Four rules from day one:

1. **No WebView.** No Tauri, no Electron. The window is drawn with Win32 and Direct2D.
2. **The window never waits on the disk.** Listing, icons, thumbnails, search and every file action run on other threads.
3. **Every claim is measured on the same PC** with a built-in test tool, cold start and warm start, median of 5 runs.
4. **No data loss.** A crash or power cut must never leave a half-copied file that looks complete, or lose an undo entry.

---

## 3. Targets (the numbers that define success)

Measured on one PC: Windows 11, NVMe SSD, 32 GB RAM. Private memory is the Task Manager "Memory" column for the app's own process.

| Test | File Explorer | Existing rustyfiles (its own test) | **CoreDir target** |
|---|---|---|---|
| RAM, 100,000 files listed | ~87 MB | 52 MB | **≤ 35 MB** |
| RAM, one empty window | ~80 MB | ~32 MB | **≤ 22 MB** |
| Extra RAM for each new tab | — | ~3 MB | **≤ 2 MB** |
| Open 100,000 files, warm (app in background) | ~1.15 s | 101 ms | **≤ 70 ms** |
| Open 100,000 files, cold start (no process) | ~1.15 s | 237 ms | **≤ 160 ms** |
| Open an empty folder, cold | ~970 ms | 180 ms | **≤ 120 ms** |
| Search 5 million file names | seconds | milliseconds | **≤ 20 ms** |
| Content search, 100,000 documents | slow, needs Windows index | not its own | **≤ 300 ms per query** |
| Copy 10,000 small files (40 MB) | 17.0 s | 1.0 s | **≤ 0.8 s** |
| Copy one 4.3 GB file | 1.92 s | 1.53 s | **≤ 1.30 s** |
| Memory while idle, window closed (tray/index) | — | 0 | **0 (no process)** |
| CPU while idle | 0–2% | 0% | **0%** |
| Installer size | — | tens of MB | **≤ 8 MB** |

Hard rule: a check goes into the build that fails if RAM or open time goes above the budget. If we cannot hit 35 MB after Phase 0, we stop and change the design before writing features.

---

## 4. How we get lower RAM than existing rustyfiles

The existing app draws with GPUI (a GPU UI framework) and keeps a second CPU drawing path. That costs memory. To go under it:

**UI**
- Raw Win32 window plus Direct2D/DirectWrite, owner-drawn virtual list. Only visible rows are drawn. One text layout at a time.
- No GPU/CPU double renderer. If the GPU is busy, use a simple fallback (GDI) for the list only, not a full second engine.
- Fixed memory pools for UI state. No per-row objects.

**File list**
- One flat arena per pane: names, sizes, dates and flags packed in a few big buffers. Sorting keeps a list of 32-bit indexes, not copies of rows.
- Paths are built only for visible rows. The full path is never stored per item.
- Drop the list when a tab changes; keep only sort order and scroll position per tab.

**Index**
- The file-name index lives on disk and is read through a memory map (`memmap2`). We only touch the pages we need; we do not load it all.
- The same name is stored once (a name dictionary), as rustyfiles does. Add compression for the name table.
- The content index is a separate service that starts only when content search is used, and closes after 10 minutes idle.

**Caches with hard caps**
- Icons: 4 MB cap, LRU.
- Thumbnails: on disk, 1 MB in RAM.
- History, undo journal, tags: small files, loaded on demand.

**Budget per part (must add up under 35 MB with 100k files)**

| Part | Budget |
|---|---|
| Window, drawing, input | 8 MB |
| File list for 100k rows | 9 MB |
| Icons and thumbnails in RAM | 5 MB |
| Search index pages | 6 MB |
| Shell integration, drag and drop | 3 MB |
| Spare | 4 MB |

---

## 5. How we get faster

- **List:** open a folder with parallel directory reads (I/O completion ports). Read names and attributes only. Get sizes and dates for visible rows first, then fill in the rest in the background.
- **Start:** run as a small background helper so Win+E opens in about 70 ms. Cold start stays lean: no splash, no theme scan, lazy-load settings.
- **Search:** build the name index from the NTFS change journal (USN journal, no admin needed). For the first build, optionally read the NTFS file table directly with admin (1.3 million files in about 2.4 s in Rust tests). Use `ReadDirectoryChangesW` for live updates.
- **Copy:** own engine. Many small files at once, one big sequential stream for large files, direct unbuffered I/O for large files, verify option, pause and resume. `IoRing` gives only a few percent, so use it as a small part, not the main idea.
- **Delete:** batch move to Recycle Bin, the same trick that lets the existing app delete 20,000 files in 0.02 s where Explorer takes 2.3 s.
- **First screen:** draw the frame and sidebar before disk work starts.

---

## 6. The extra features (where we win)

These are ranked by value for the user and by how well they fit our low-RAM rule.

| # | Feature | What it does | Why the others do not have it | Target |
|---|---|---|---|---|
| 1 | **Own content search** | Indexes words inside PDF, Office, text, Markdown, code files. Filters: `from:`, `before:`, `size:`, `type:`. Works offline with no Windows Search service | Existing rustyfiles asks Windows Search for content, and Windows indexes only some folders | Phrase in 100k documents in ≤ 300 ms; index adds ≤ 15 MB RAM; disk use ≤ 8% of indexed text |
| 2 | **Local "ask" search** | One box: "the invoice from the plumber in March". It first uses normal keyword filters; optional small local model ranks results. Off by default, no cloud | No file manager does this well offline; most send data to a cloud | Answer list in ≤ 1 s for 100k documents, with the model loaded in a separate process that closes when done |
| 3 | **File history (Time Machine)** | Saves a version of a file every time it changes. Right-click › Versions. Restore any version in two clicks | Existing app has undo for the last action and a normal Recycle Bin, but no version history | Change saved and versioned in ≤ 50 ms for small files; uses block cloning on ReFS, so copies take no extra space |
| 4 | **Safety net for deletes** | A 30-day "Trash" vault for files deleted with Shift+Delete. Emptying the Recycle Bin still keeps a copy unless the user says no | Recycle Bin has no history after empty; undo only covers one action | Restore any deleted file without paying for third-party tools |
| 5 | **Sync and backup jobs** | One-way mirror, two-way sync, scheduled jobs, verify by hash, resume after sleep. Uses volume snapshots (VSS) so open files are included | Existing app compares panes by hand and can send files with Ferry, but has no jobs | 100 GB mirror with resume; report lists every copied or failed file |
| 6 | **Safe shell mode** | Replaces Win+E, taskbar, Start and desktop. A watchdog restarts the taskbar in ≤ 2 s, and one click returns to Explorer | Its shell mode is marked experimental and off by default | No Explorer process needed; crash recovery under 2 s; clean uninstall |
| 7 | **Automation triggers** | "When a file lands in Downloads and is a PDF over 5 MB, tag it and move it to Work". Rules can watch folders, react to changes, and run a small script or a program | Its organizer sorts on demand. There are no triggers and no plug-in API | Trigger fires within 1 s; rule editor shows a preview before applying |
| 8 | **Bulk tools** | Bulk edit photo dates (EXIF), bulk permissions, checksum manifest export, secure delete with an SSD warning (it cannot promise full erase on SSDs) | Existing app shows properties one item at a time | 10,000 files in one dialog, undo for date edits |
| 9 | **Plugin API** | Small stable interface (Rust and a simple text format) for columns, previews, context actions. A store with permissions shown before install | Add-ons exist in existing rustyfiles, mostly themes and its own tools | A sample plugin and docs; no plugin can raise base RAM above budget |

Do **not** build yet: a new cloud drive, a chat client, a photo editor, an antivirus, FTP servers. Each is a different product.

### Suggested version 1 scope

Build 1, 3, 4, 5 and 6. Add 2, 7, 8, 9 after version 1.0 proves the speed and RAM targets.

---

## 7. Phases

Each phase ends with a measurable gate. Do not start the next phase before the gate passes. Owner decision (26 December 2026, D-081): Gate 1E (file actions) is accepted as STOP with its targets unchanged (copy-large passes; copy-10k, delete-20k and undo-20k miss their timing targets). Work moves on to Phase 2; the machine gate stays STOP/FAIL, and the three timing gaps stay recorded in `bench-results/phase1-gate.md` and `docs/status.md`.

| Phase | Work | Gate (done when) | Rough size |
|---|---|---|---|
| **0. Proof** | Benchmark tool first. Measure Explorer, existing rustyfiles and Files on your PC. Build a throwaway prototype: raw Win32 + Direct2D list of 100,000 files from memory | List opens in ≤ 70 ms warm and ≤ 50 MB RAM with a plain list; then the 35 MB design is proven. If not, stop and change the plan | 1–2 weeks |
| **1. Everyday browser** | Tabs, dual pane, details/grid/columns views, sidebar, address bar, icons, context menu, drag and drop, rename, copy/move engine, Recycle Bin, undo journal, Win+E hook, settings | 100,000 files ≤ 70 ms warm, ≤ 160 ms cold; copy 10k small files ≤ 0.8 s; crash test leaves no bad undo entry | 6–8 weeks |
| **2. Search and preview** | USN-based name index, optional admin MFT build, live updates, filters (`ext:`, `kind:`, `size:`), space-bar preview for images, video first frame, text and PDF. Archive browsing (ZIP, 7z, RAR, tar) | Search 5M names ≤ 20 ms; preview first paint ≤ 100 ms for images, ≤ 200 ms for video | 5–7 weeks |
| **3. Differentiators** | Own content index, versions history, delete vault, sync/backup jobs | Phrase search 100k docs ≤ 300 ms with ≤ 15 MB extra RAM; restore a version in 2 clicks; 100 GB mirror finishes and verifies | 8–12 weeks |
| **4. Shell mode** | Taskbar, Start, desktop, hotkeys, tray, control centre. Watchdog and one-click rollback. Installer, uninstaller, signed build, auto-update | Start Windows without Explorer for 8 hours of normal work; kill the shell on purpose: it returns in ≤ 2 s; uninstall puts everything back | 8–10 weeks |
| **5. Extra features** | "Ask" search, automation triggers, bulk tools, plugin API, accessibility (screen readers), languages | Each feature has a number and a passing test in the speed test tool | 6–10 weeks |

A one-person project needs roughly a year for phases 0–4. Cut scope before you cut quality gates.

---

## 8. Tech stack

| Need | Choice | Why |
|---|---|---|
| Language | Rust, stable | Speed, no garbage collector, memory safety |
| Windows calls | `windows` crate (Win32) | Direct control of the window, shell, I/O and Recycle Bin |
| Drawing | Direct2D and DirectWrite, owner-drawn list | Low memory, sharp text, virtual rows |
| I/O | Thread pool with I/O completion ports; `IoRing` optional | No UI stalls, high copy speed |
| Index | Own on-disk index with `memmap2`, USN journal through `DeviceIoControl`, optional raw MFT read | Fast cold build, low RAM |
| Content search | `tantivy` (Rust search engine) in a separate helper process | Proven, fast, can be shut down to save RAM |
| Settings and tags | Small TOML/JSON files, or `redb` for tags and history | No server, portable mode easy |
| Archives | `rarchive` (MIT, by the rustyfiles author) with credit; `zip`, `sevenz-rust2`, `tar` | Fast RAR, less code |
| Preview | Image, PDF and video decoders in a separate `preview.exe` | A heavy file never raises the manager's RAM |
| Sync/backup | Volume snapshot service (VSS) calls, `std::fs` or `CopyFileEx` with block clone on ReFS | Snapshots of open files |
| Install and updates | Velopack or MSIX; signed executable (Azure Trusted Signing or similar) | Quiet updates, fewer SmartScreen warnings |
| Tests and speed | `cargo test`, `criterion`, built-in speed test window | Anyone can check our numbers on their PC |
| Profiling | Windows Performance Recorder, ETW, `heaptrack`-style allocation counting in debug builds | Find RAM and delay at the source |

Do not use: Tauri, Electron, .NET UI, a local web server for the interface.

---

## 9. Safety rules (data is more important than speed)

- Copy to a temporary name, then rename in one step. Never overwrite the original until the new file is complete.
- Verify option reads the copy back. A failed verify must be loud and must not delete the source.
- Keep an undo journal that survives a crash and a power cut. Write it before the action, not after.
- Deletions go to the Recycle Bin by default. The delete vault is opt-in per folder and shows its disk use.
- Shell mode has a watchdog in a separate process and a one-command rollback. It never changes files in `C:\Windows`.
- Never touch Defender, Windows Update, the login screen or BitLocker. Those stay Microsoft's.
- Uninstall restores Win+E, the taskbar, file dialogs and the desktop to Explorer.

---

## 10. How we prove "faster and less RAM"

- Build the speed test before the first feature. It runs: empty folder, 1,000, 10,000, 100,000 files, 2,000 photos, open warm, open cold, search 5M names, copy 10k small files, copy one large file, idle RAM.
- Run each test 5 times and use the median. Report private memory, CPU time and wall time.
- Run on the same PC and same files for Explorer, existing rustyfiles, Files and ours. Save results as CSV in the repo.
- Publish the table on the website with the date, PC specs and version numbers. Re-run it every release.

---

## 11. Risks

| Risk | Answer |
|---|---|
| Existing rustyfiles is fast and ships often (467 features, 1.3.x in December 2026) | Do not race on feature count. Win on content search, versions, backup, and safe shell mode, with a lower RAM number |
| 35 MB target is missed | Phase 0 prototype and hard budgets. Redesign the list before building features |
| Content index uses too much disk or RAM | Index text only, skip binaries and archives by default. Separate process. Close it after idle |
| Shell mode breaks after a Windows update | Watchdog, rollback, test on Windows Insider builds, keep normal mode as the default |
| "Secure delete" does not work on SSDs | Show a clear warning; do not promise full erase |
| Name confusion with the existing app | CoreDir is a different name. Say "CoreDir" in all user-facing text, and credit the existing app where its MIT code or crates are used |
| Scope too big for one person | Follow the gates. Version 1 is phases 0–1 plus search, versions, delete vault, backup jobs, shell mode |

---

## 12. Next seven days

1. Decide: fork/contribute to the existing MIT app, or write CoreDir as a new app. (I recommend a new app named CoreDir; reuse only MIT crates such as `rarchive`.)
2. Write the benchmark tool and record the baseline: Explorer, existing rustyfiles, Files on the user's PC.
3. Build the Phase 0 prototype: Win32 + Direct2D, 100,000 rows, virtual list. Measure RAM and open time. Do not add a feature until the numbers pass.
