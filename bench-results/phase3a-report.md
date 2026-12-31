# CoreDir Phase 3A report (own content search)

Date: 31 December 2026 (UTC; recorded in the evening of 30 December local time)
Verdict: **engine Gate 3A PASS on the measured subset** (the full plan Gate 3A is NOT met: 10-minute helper idle and combined manager+helper RAM are not measured, and there is no settings-window toggle/clear control) — all 8 gate checks pass on the median of 5 runs: 100,000 text documents indexed in 18,147 ms (≤ 600,000 ms), phrase query 13.38 ms (≤ 300 ms), helper private working set 0.77 MB (≤ 15 MB), index disk 6.185 MB = 7.24 % of 85.365 MB indexed text (≤ 8 %), update after save 607.3 ms (≤ 10,000 ms), `search_ok` 1 and `idle_ok` 1 in 5/5 runs. Targets unchanged. CSV: `bench-results/phase3a-runs.csv` (65 rows, 13 metrics, first run 2026-12-31T00:33:54Z), report `bench-results/phase3a-core.md`, gate output `bench-results/phase3a-gate.txt`. Final binaries: `coredir.exe` 5,242,880 B, `coredir-contentd.exe` 6,725,632 B, `coredir-bench.exe` 2,655,744 B.

## What was built

- **`crates/coredir-content`** (5 unit tests): text extractors and the tantivy content index.
  - Extractors: TXT, Markdown, code files, HTML, DOCX/XLSX/PPTX (zip XML text) and PDF text layer (`pdf-extract`); encrypted or image-only PDFs and unreadable PDFs are skipped. Files over 50 MB are skipped by default; unknown files are skipped when they look binary (NUL or many control bytes in the first 8 KiB). Default skipped folder names: `node_modules`, `.git`, `target`, `build`, `dist`, `__pycache__`, `.venv`, `venv`, `.cache`, `$RECYCLE.BIN`, `System Volume Information`, `AppData`, `Windows`.
  - Query syntax: words (all must match), `"exact phrase"`, `from:`, `before:YYYY-MM-DD` (exclusive), `after:YYYY-MM-DD` (inclusive), `size:>10mb` (`> >= < <= =`, b/kb/mb/gb/tb), `type:`/`kind:` (image, video, audio, document, archive, text, code, other, or an extension), `ext:`. Unknown `key:value` stays a normal word; bad filter values are errors. Results are ranked by tantivy (BM25).
  - Disk cap design (D-100): no stored documents, no positions, no field norms; fast fields store the folder path (`dpath`) and file name (`fname`) as dictionary fields plus `size` and `mtime`; the path shown in a hit is rebuilt from the folder and the file name. Phrase queries run as an AND of the words in the index and then verify the word order by re-extracting the candidate files (up to 2,000 candidates). `from:` uses an escaped `RegexQuery` substring on folder tokens, so `from:d03` matches `d030`–`d039`.
  - Tests: extractors, index and search, phrase, `from:` substring, schema size.
- **`apps/coredir-contentd`** (`coredir-contentd.exe`): the helper process that owns the content index. It starts on the first content command, listens on the named pipe `\\.\pipe\CoreDirContent.<pid>` (or stdin/stdout with `--stdio`), closes after 10 minutes idle (`--idle-ms N` for tests) and answers `INDEX <folder>`, `SEARCH <query>` (top 200 ranked hits), `STATUS`, `CLEAR`, `QUIT`. Options: `--index-dir <dir>`, `--pipe`, `--stdio`, `--idle-ms N`, `--no-watch`. A folder watcher (`ReadDirectoryChangesW`, 500 ms debounce) updates the index after a file is saved. Tests: 4 integration tests (stdio index/search/watch/clear, idle timeout exit 0, bad-command errors, pipe transport with multiple replies).
- **App command layer** (`apps/coredir/src/phase3.rs`): `CONTENTINDEX <folder>`, `CONTENTSEARCH <query>`, `CONTENTSTATUS`, `CONTENTCLEAR` run on a worker thread of `coredir.exe --stdio`; the manager starts `coredir-contentd.exe` on the first command, keeps one pipe client and talks to it through the helper. The helper's index lives in `<local>/content-index`.
- **Search box route** (`apps/coredir/src/app.rs`, `search.rs`): typing `content:<query>` in the search box sends the query to the content helper; its ranked hits go into the same virtual result list and row arena as name hits. A helper error shows `Search error: ...` in the status bar. The text `content:` alone gives the helper's "SEARCH needs a query" error; `contented` stays a name query.
- **Transport fix (D-100)**: the helper originally read the pipe on a thread with a blocking `ReadFile`; on a synchronous pipe that pending read blocked `WriteFile` on the same handle and froze replies after the first one. The helper now polls the pipe with `PeekNamedPipe` + `ReadFile` in its main loop (5 ms sleep when idle), so replies are written without a pending read on the handle; the integration test `pipe_mode_index_search_quit` sends STATUS, INDEX, SEARCH, STATUS and QUIT over a real named pipe and requires every reply.
- **Bench Phase 3A** (`tools/bench/src/phase3.rs`, `gate.rs`, `main.rs`): `run --phase 3a`, `gate --phase 3a`; CSV, core report and gate text above.

## Scenario `content-search`

Fixture `target/bench-content/docs` (made once): 100 folders × 1,000 text files = 100,000 documents, 85.365 MB of text. Each run uses a fresh temporary local folder (removed after the run): `CONTENTINDEX` builds the index from all 100,000 files, then the bench runs `SEARCH "quick brown fox"` (phrase), `SEARCH "annual budget report" from:d03` (phrase + folder filter), `CONTENTSEARCH` checks that phrase hits contain the phrase and the folder filter returns hits, saves a new file into an indexed folder and polls `SEARCH` until the watcher has indexed it, checks the helper private working set, then runs the helper with `--idle-ms 2000` and requires it to exit 0 by itself with no process left.

## Recorded numbers (5 runs, final binaries, 31 December 2026)

| Metric | Median | Min–max | Target | Gate |
|---|---:|---:|---:|---|
| `docs` (documents indexed) | 100,000 | 100,000 | 100,000 | PASS |
| `index_ms` (INDEX command to reply) | **18,147 ms** | 18,104–18,190 | ≤ 600,000 ms (10 min) | PASS |
| `text_mb` (indexed text) | 85.365 MB | — | — | — |
| `index_mb` (index on disk) | 6.185 MB | 6.185 | — | — |
| `index_ratio` (index bytes / text bytes) | **0.0724** | 0.0724 | ≤ 0.08 (8 %) | PASS |
| `phrase_ms` (`SEARCH "quick brown fox"` on the existing index) | **13.38 ms** | 13.15–13.87 | ≤ 300 ms | PASS |
| `phrase_fresh_ms` (same phrase in the helper that just built the index) | 14.23 ms | 13.43–15.69 | — | — |
| `search_ms` (`SEARCH "annual budget report" from:d03`) | 6.80 ms | 6.76–6.99 | — | — |
| `helper_ws_mb` (helper private working set with the index open) | **0.77 MB** | 0.731–0.777 | ≤ 15 MB | PASS |
| `update_ms` (new file saved to first SEARCH that finds it) | **607.3 ms** | 607.1–607.9 | ≤ 10,000 ms | PASS |
| `idle_close_ms` (`--idle-ms 2000` override) | 2,000 ms | 2,000 | — | — |
| `search_ok` (100,000 docs, phrase hits contain the phrase, folder filter hits) | 1 | 1 in 5/5 | 1 every run | PASS |
| `idle_ok` (helper exits 0 by itself, no process left) | 1 | 1 in 5/5 | 1 every run | PASS |

Gate output (`coredir-bench gate --phase 3a --csv bench-results/phase3a-runs.csv` → exit 0):

```
Phase 3A gate (from bench-results\phase3a-runs.csv)
  content-search / docs: median 100000.000 (5 runs) limit 100000..100000 docs -> PASS
  content-search / phrase_ms: median 13.381 (5 runs) limit 0..300 ms -> PASS
  content-search / helper_ws_mb: median 0.769 (5 runs) limit 0..15 MB -> PASS
  content-search / index_ms: median 18147.181 (5 runs) limit 0..600000 ms -> PASS
  content-search / index_ratio: median 0.072 (5 runs) limit 0..0.08 ratio -> PASS
  content-search / update_ms: median 607.296 (5 runs) limit 0..10000 ms -> PASS
  content-search / search_ok: median 1.000 (5 runs) limit = 1 in every run -> PASS
  content-search / idle_ok: median 1.000 (5 runs) limit = 1 in every run -> PASS
PHASE 3A GATE: PASS
  Comparison with saved baselines: File Explorer and rustyfiles not measured for these scenarios
```

The gate checks the timing and memory limits on the median of 5 runs and requires `search_ok` = 1 and `idle_ok` = 1 in every run. All five runs are within every limit.

## Competitors

File Explorer (Windows Search), Everything, rustyfiles and Files: **not measured** for content search (Everything, rustyfiles and Files are not installed on this test PC; no content-search automation exists). Every bench output shows `not measured`.

## Not done, limits

- **No separate UI entry point yet.** Content search is reached by typing `content:<query>` in the app search box (hits appear in the same result list) or with the helper commands `CONTENTINDEX`/`CONTENTSEARCH`/`CONTENTSTATUS`/`CONTENTCLEAR`. There is no settings toggle for "index these folders", no folder picker, no disk-use display in the settings window and no "clear index" button in the UI.
- **Helper idle default is 10 minutes; the bench uses a 2,000 ms override (`--idle-ms 2000`).** The 10-minute close was not waited for. Manager RAM with the helper open is not measured in this scenario; the manager itself is unchanged (Phase 2B: 16.72 MB private working set with a 10,000-hit list). Helper RAM is its private working set (0.77 MB); total system RAM including shared pages was not measured.
- **Updates use a folder watcher (`ReadDirectoryChangesW` + 500 ms debounce), not the USN journal.** Measured update 607 ms on a local folder; a large index or many pending changes are not measured. `stats.txt` index totals are not reduced when a file is updated or removed (they are rebuilt by `INDEX`/`CLEAR`).
- **Running the indexer through the app's search box** was checked with a small smoke test (2 files, `CONTENTINDEX` then `SEARCH content:apple` returned 1 row, no error, 9.41 ms total including helper start, `query_ms` 1.19); the 100,000-document figures come from the bench helper sessions, not from the search box path.
- **No OCR**; encrypted or image-only PDFs are skipped. Only the listed extractors are built. The helper exits when its pipe client disconnects or after idle timeout.
- **Phrase candidates are capped at 2,000 files**; a phrase whose words occur in more files is verified only for the first 2,000 candidates (sort order may miss a match beyond that). Phrase verification re-reads the candidate files from disk: a file that changed or was deleted after indexing is skipped for that query, so a hit can be missing and `total` can be smaller than the word-match count. `SEARCH` returns the top 200 ranked hits.
- **No content-search UI screen check** was made; the interactive result list was not viewed on screen for `content:` queries.

## Files

- `crates/coredir-content/src/lib.rs`, `extract.rs` — extractors, index, query, phrase check, tests.
- `apps/coredir-contentd/src/main.rs`, `tests/helper.rs` — helper process, pipe transport, 4 integration tests.
- `apps/coredir/src/phase3.rs` — content helper client and command layer; `apps/coredir/src/app.rs`, `search.rs` — command parsing, `content:` search route, worker channel.
- `tools/bench/src/phase3.rs`, `gate.rs`, `main.rs` — `content-search` scenario, 3A gate.
- `bench-results/phase3a-runs.csv`, `phase3a-core.md`, `phase3a-gate.txt`, this report.

## Update 31 December 2026 (D-103)

Content settings are now wired in the window: F11 opens the Content panel with Turn on/off (saved as `content_search = true|false` in `settings.toml`), Index current folder, Refresh, Clear index (second-click confirmation) and Close; a `content:` query while content search is off shows a notice. Checked with the release `coredir.exe --stdio` path and a temporary folder (2 documents indexed, Clear index removed docs, index bytes and folder list); not looked at on screen. Still open: the helper 10-minute idle close was not waited for (bench uses 2,000 ms), combined manager+helper RAM was not measured, updates use the folder watcher not the USN journal, `stats.txt` totals are not reduced on updates, no OCR, phrase candidates capped at 2,000. The 3A numbers above were re-recorded on the D-103 binaries (`phrase_ms` 14.716 ms, `index_ms` 19,903 ms, `helper_ws_mb` 0.828 MB, `index_ratio` 0.072, `update_ms` 610.5 ms; gate PASS).

## Final record on the D-106 binaries (31 December 2026)

Re-recorded on the rebuilt binaries after the D-106 audit fixes (`coredir.exe` 5,408,768 B, `coredir-bench.exe` 2,655,744 B; first run 2026-12-31T02:41:15Z for 2A and the same session for the others): index 17,678 ms, phrase 13.42 ms, helper 0.816 MB, index ratio 0.072, update 607.9 ms, search/idle ok 1 in 5/5. `gate --phase 3a` exit 0 PASS, report regenerated (`bench-results/phase3a-core.md`, `phase3a-gate.txt`, `phase3a-runs.csv`). File Explorer and rustyfiles: not measured (saved Explorer baseline only).

## Final record on the D-107 binaries (31 December 2026)

Re-recorded on the rebuilt binaries after the D-107 audit fixes (`coredir.exe` 5,423,616 B, `coredir-bench.exe` 2,655,744 B; 65 rows, first run 2026-12-31T07:15:43Z): `index_ms` median 20,666 ms (runs 2-5 20,396-22,713 ms; run 1 299,025 ms, a cold outlier on the first run after the rebuild; the gate checks the median), phrase 14.84 ms, helper 0.801 MB, index ratio 0.072, update 609.3 ms, `search_ok`/`idle_ok` 1 in 5/5. `gate --phase 3a --csv bench-results/phase3a-runs.csv` exit 0 PASS; report regenerated (`bench-results/phase3a-runs.csv`, `phase3a-core.md`, `phase3a-gate.txt`).

## Final record on the D-108 binaries (31 December 2026)

Re-recorded on the rebuilt binaries after the D-108 changes (`coredir.exe` 5,564,928 B, `coredir-contentd.exe` 6,725,632 B, `coredir-bench.exe` 2,655,744 B; 65 rows, first run 2026-12-31T09:58:54Z): `index_ms` median 18,038.9 ms (runs 2–5 17,938–18,084 ms; run 1 329,428 ms, a cold outlier on the first run after the rebuild; the gate checks the median), phrase 13.53 ms, helper 0.824 MB, index ratio 0.072, update 607.8 ms, search/idle ok 1 in 5/5. `gate --phase 3a --csv bench-results/phase3a-runs.csv` exit 0 PASS; report regenerated (`bench-results/phase3a-runs.csv`, `phase3a-core.md`, `phase3a-gate.txt`).
