# CoreDir Phase 2C benchmark results

Generated 2026-12-31T09:58:43Z from `bench-results/phase2c-runs.csv`.

Test PC: Intel(R) Core(TM) i9-14900KF (24/32 threads), 32 GB RAM, Patriot P400L 2000GB + Micron_5400_MTFDDAV480TGA, Microsoft Windows 11 Home, 26300.10251 26H2, en-US

First run: 2026-12-31T09:58:07Z. Rows in CSV: 160.

Memory values follow the notes per metric: `private_ws_mb` is the private working set (Task Manager "Memory" column), sampled from outside the process. Median, min and max are over the runs of this CSV.

| Target | Version | Scenario | Metric | Unit | Median | Min | Max | Runs | Target limit | Status | File Explorer | rustyfiles |
|---|---|---|---|---|---:|---:|---:|---:|---|---|---|---|
| coredir | coredir 0.1.0 | preview-image | `helper_ws_mb` | MB | 4.402 | 4.398 | 4.414 | 5 | 0..120 MB | PASS | — | — |
| coredir | coredir 0.1.0 | preview-image | `image_ms` | ms | 24.15 | 22.94 | 52.38 | 5 | 0..100 ms | PASS | — | — |
| coredir | coredir 0.1.0 | preview-image | `image_ok` | bool | 1 | 1 | 1 | 5 | 1..1 bool | PASS | — | — |
| coredir | coredir 0.1.0 | preview-image | `image_warm_ms` | ms | 6.36 | 6.07 | 6.61 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | preview-formats | `format_ms` | ms | 43.56 | 41.95 | 82.29 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | preview-formats | `format_ok` | bool | 1 | 1 | 1 | 5 | 1..1 bool | PASS | — | — |
| coredir | coredir 0.1.0 | preview-formats | `formats` | formats | 6 | 6 | 6 | 5 | 6..6 formats | PASS | — | — |
| coredir | coredir 0.1.0 | preview-text | `big_text_ms` | ms | 17.71 | 16.96 | 26.91 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | preview-text | `text_helper_ms` | ms | 6.09 | 5.84 | 12.33 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | preview-text | `text_lines` | lines | 51 | 51 | 51 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | preview-text | `text_ms` | ms | 8.68 | 8.27 | 14.77 | 5 | 0..50 ms | PASS | — | — |
| coredir | coredir 0.1.0 | preview-text | `text_ok` | bool | 1 | 1 | 1 | 5 | 1..1 bool | PASS | — | — |
| coredir | coredir 0.1.0 | preview-video | `first_r` | r | 220 | 220 | 220 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | preview-video | `seek_b` | b | 220 | 220 | 220 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | preview-video | `seek_target_ms` | ms | 3000 | 3000 | 3000 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | preview-video | `video_first_ms` | ms | 74.28 | 72.09 | 110.11 | 5 | 0..200 ms | PASS | — | — |
| coredir | coredir 0.1.0 | preview-video | `video_ok` | bool | 1 | 1 | 1 | 5 | 1..1 bool | PASS | — | — |
| coredir | coredir 0.1.0 | preview-video | `video_seek_ms` | ms | 25.39 | 24.79 | 32.44 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | preview-pdf | `pdf_ms` | ms | 208.17 | 206.25 | 241 | 5 | 0..300 ms | PASS | — | — |
| coredir | coredir 0.1.0 | preview-pdf | `pdf_ok` | bool | 1 | 1 | 1 | 5 | 1..1 bool | PASS | — | — |
| coredir | coredir 0.1.0 | preview-pdf | `pdf_page_ms` | ms | 12.19 | 11.82 | 13.63 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | preview-pdf | `pdf_pages` | pages | 3 | 3 | 3 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | preview-cycles | `cycles` | cycles | 50 | 50 | 50 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | preview-cycles | `cycles_ok` | bool | 1 | 1 | 1 | 5 | 1..1 bool | PASS | — | — |
| coredir | coredir 0.1.0 | preview-cycles | `helper_pid_after` | pid | 33436 | 11752 | 34452 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | preview-cycles | `helper_pid_before` | pid | 16436 | 10176 | 37676 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | preview-cycles | `private_ws_mb` | MB | 19.957 | 19.824 | 19.992 | 5 | 0..35 MB | PASS | — | — |
| coredir | coredir 0.1.0 | preview-idle | `idle_closed` | bool | 1 | 1 | 1 | 5 | 1..1 bool | PASS | — | — |
| coredir | coredir 0.1.0 | preview-idle | `idle_ms` | ms | 60000 | 60000 | 60000 | 5 | 60000..60000 ms | PASS | — | — |
| coredir | coredir 0.1.0 | preview-idle | `idle_plain_ms` | ms | 1212.492 | 1208.851 | 1220.376 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | preview-idle | `idle_reset_exit_ms` | ms | 2511.105 | 2507.892 | 2515.18 | 5 |  |  | — | — |
| coredir | coredir 0.1.0 | preview-idle | `idle_reset_ok` | bool | 1 | 1 | 1 | 5 | 1..1 bool | PASS | — | — |

Comparison columns: File Explorer and rustyfiles medians from saved baseline CSVs in `bench-results`: phase0-baseline.csv, phase1e-baseline-explorer.csv, phase1e-baseline-rustyfiles.csv, phase2d-baseline-explorer.csv. `—` = not a time or memory metric.

## Comparison with File Explorer and rustyfiles

No timing or memory metrics in this CSV.

## Notes per metric

- **preview-image / `helper_ws_mb` (coredir):** coredir-preview.exe private working set (GetProcessMemoryInfo) with the 1920x1200 JPEG shown
- **preview-image / `image_ms` (coredir):** PREVIEW <photo.jpg> to painted reply, cold: first preview of the session starts coredir-preview.exe (helper start + WIC decode + surface copy + paint)
- **preview-image / `image_ok` (coredir):** 1 = ready image frame painted with the right source size, helper <= 120 MB, off works, STATUS agrees (cold 1920x1200 JPEG first frame ok and painted, warm switch ok, PREVIEW off ok, STATUS shows the preview)
- **preview-image / `image_warm_ms` (coredir):** same JPEG with the helper already running (decode + surface copy + paint)
- **preview-formats / `format_ms` (coredir):** slowest helper PREVIEW time of the 6 formats
- **preview-formats / `format_ok` (coredir):** 1 = all six formats ok and QUIT exits 0 (PNG, JPEG, WebP, GIF, BMP and AVIF decoded into the bench surface with the right quadrant colors; QUIT exit 0)
- **preview-formats / `formats` (coredir):** image formats with the right 4 quadrant colors (red TL, blue TR, green BL, white BR) drawn into a 480x360 bench surface
- **preview-text / `big_text_ms` (coredir):** PREVIEW <16 MB text file> to painted reply (ok, not gated)
- **preview-text / `text_helper_ms` (coredir):** decode + draw time inside the helper for the same text file
- **preview-text / `text_lines` (coredir):** lines drawn in the preview pane for the 180 KB UTF-8 sample (the visible ones)
- **preview-text / `text_ms` (coredir):** PREVIEW <180 KB UTF-8 text> to painted reply with the helper already running (decode + encoding detect + GDI text draw + surface copy + paint)
- **preview-text / `text_ok` (coredir):** 1 = encodings, first lines, 16 MB ok and 17 MB skipped all passed (UTF-8 ok, UTF-16 LE/BE and ANSI detected with the right first line, 16 MB text shown, 17 MB text skipped)
- **preview-video / `first_r` (coredir):** average red of the first frame (source pixels, 0-255)
- **preview-video / `seek_b` (coredir):** average blue of the seek frame (source pixels, 0-255)
- **preview-video / `seek_target_ms` (coredir):** seek target actually decoded (clamped to duration - 50 ms)
- **preview-video / `video_first_ms` (coredir):** PREVIEW <5 s MP4> to painted first frame (cold: starts coredir-preview.exe, Media Foundation open + first frame + surface copy + paint)
- **preview-video / `video_ok` (coredir):** 1 = first frame and seek frame painted with the right colors and changed pixels (first frame red and painted, automatic SEEK 3000 shows the blue seek frame below the first frame, pixels changed, pane repainted)
- **preview-video / `video_seek_ms` (coredir):** SEEK 3000 from the manager after the first frame to the painted seek-frame reply (MF seek + frame + surface copy + paint)
- **preview-pdf / `pdf_ms` (coredir):** PREVIEW <3-page PDF> to painted page 1 (cold: starts coredir-preview.exe, Windows.Data.Pdf open + render page 1 + WIC decode + surface copy + paint)
- **preview-pdf / `pdf_ok` (coredir):** 1 = page 1 <= 300 ms and all page steps show the right page color (page 1 red, next/prev/number/clamp stepping ok with green page 2 and blue page 3)
- **preview-pdf / `pdf_page_ms` (coredir):** worst PREVIEWPAGE step (render + WIC decode + surface copy + paint)
- **preview-pdf / `pdf_pages` (coredir):** pages reported for the generated PDF
- **preview-cycles / `cycles` (coredir):** open/close cycles of the preview pane on a small PNG (PREVIEW path + PREVIEW off)
- **preview-cycles / `cycles_ok` (coredir):** 1 = 201 MB skipped, 50 cycles, kill shows Preview failed with the manager alive, next preview starts a new helper (201 MB file skipped, 50 cycles ok, helper killed -> Preview failed with the manager alive, next preview started a new helper)
- **preview-cycles / `helper_pid_after` (coredir):** preview helper pid started by the next preview after the kill
- **preview-cycles / `helper_pid_before` (coredir):** preview helper pid before the kill
- **preview-cycles / `private_ws_mb` (coredir):** manager (coredir.exe) private working set (GetProcessMemoryInfo) after 50 open/close cycles with a 1920x1200 JPEG preview open
- **preview-idle / `idle_closed` (coredir):** 1 = QUIT exits 0 and --idle-ms 1200 closes the helper by itself (default idle_ms 60000, QUIT exit 0, --idle-ms 1200 closed after 1209 ms, timer reset by STATUS closed 2508 ms after the command)
- **preview-idle / `idle_ms` (coredir):** default idle timeout reported by helper STATUS (60,000 ms)
- **preview-idle / `idle_plain_ms` (coredir):** time from start to exit with --idle-ms 1200 and no command
- **preview-idle / `idle_reset_exit_ms` (coredir):** time from a STATUS command at 1.5 s to exit with --idle-ms 2500 (timer reset; without reset the helper would exit after ~1.0 s)
- **preview-idle / `idle_reset_ok` (coredir):** 1 = status/command resets the idle timer and the helper closes ~2.5 s after the last command
