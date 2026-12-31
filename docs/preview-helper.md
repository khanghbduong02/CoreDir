# Preview helper (`coredir-preview.exe`)

Phase 2C. The manager (`coredir.exe`) never decodes files. A separate helper process has the decoders; the manager shows the picture in a preview pane at the right edge of the window (Space toggles, Esc closes).

## Process model

- One helper serves all previews of a window. The manager starts it the first time a preview opens (on demand), sends commands on the helper's stdin (one line each), and reads one JSON line per command on stdout. The helper is a GUI-subsystem program (`CREATE_NO_WINDOW`), located next to the manager (`coredir-preview.exe`).
- The helper closes itself after **60,000 ms** without a command (`--idle-ms N` changes it; the idle timer restarts on every command), when stdin closes, or on `QUIT`; it exits with code 0 in all three cases.
- A normal idle exit keeps the last picture in the manager (the pixels are already in manager memory). A helper exit with a non-zero code or while a command is waiting shows **`Preview failed`** in the pane and the manager stays alive; the next preview starts a new helper. `WM_DESTROY` sends `QUIT` and kills the helper if it does not exit.
- The manager samples the helper's memory as its own metric: the 1920×1200 JPEG preview runs with a helper private working set of **4.41 MB** (4.406 MB median; ≤ 120 MB gate).

## Shared surface

The manager creates one file mapping per pane size: `Local\CoreDirPreview.<pid>.<tag>` (64-byte header + pixels), and tells the helper `SURFACE <name> <w> <h> <scale>`. The helper maps it by name, draws into its own 32-bit top-down DIB canvas, and on each finished picture copies the pixels and the header to the mapping (release fence) before it writes the reply line.

| Offset | Size | Field |
|---:|---:|---|
| 0 | 4 | magic `CDPV` |
| 4 | 4 | version (1) |
| 8 | 4 | width in pixels |
| 12 | 4 | height in pixels |
| 16 | 4 | kind: 0 none, 1 text, 2 image, 3 video, 4 pdf |
| 20 | 4 | sequence number |
| 24 | 40 | reserved (zero) |
| 64 | w·h·4 | pixels: top-down BGRA, alpha 255 |

The manager copies the pixel area out of the mapping right after the `ok` reply (`Surface::read_frame`), so the helper can reuse the mapping for the next picture. `SURFACE` again with the same size only resets the canvas; a new size sends a new mapping. The surface size is the pane content area in physical pixels (DIP × DPI; 719×1218 px for the 1600×1000 DIP bench window at 120% DPI).

## Protocol (`--stdio`)

Commands (case-insensitive):

| Command | Effect |
|---|---|
| `SURFACE <name> <w> <h> <scale>` | attach the mapping; clears the canvas, drops any open PDF/video |
| `THEME light\|dark` | canvas background and text/line colors (`THEME_DARK`: bg `#202020`, text `#F2F2F2`, line `#3A3A3A`; `THEME_LIGHT`: bg `#FFFFFF`, text `#1A1A1A`, line `#E0E0E0`) |
| `PREVIEW <path>` | draw the first view of a file (text, image, video first frame, PDF page 1; skipped/unsupported otherwise) |
| `PAGE next\|prev\|<n>` | draw another page of the open PDF (`next`/`prev` clamp; a number outside `1..pages` is an error) |
| `SEEK <ms>` | video: draw the first frame (top half), a 2 px separator, and the frame at `ms` (bottom half) |
| `STATUS` | idle timeout, pid, surface flag, preview count |
| `QUIT` | exit 0 |
| `--help` | usage text |

Every reply is one JSON line with the same fields: `ok`, `kind` (`text|image|video|pdf|skipped|unsupported|error|surface|theme|status|quit`), `state` (`ready|skipped|unsupported|error|ok`), `error`, `reason`, `ms` (helper time of the command), `width`/`height` (surface), `src_width`/`src_height` (source picture), `ar`/`ag`/`ab` (average R, G, B of the picture pixels, 0–255), `sar`/`sag`/`sab` (the seek frame), `page`, `pages`, `encoding`, `lines`, `first_line`, `duration_ms`, `target_ms`, `idle_ms`, `pid`, `surface`, `previews`. Unknown fields are ignored by the manager.

## Decoding

- **Images** (`image.rs`): Windows Imaging Component (`CLSID_WICImagingFactory2`, `CreateDecoderFromFilename`, `CreateBitmapScaler` with `WICBitmapInterpolationModeFant`, format convert to `GUID_WICPixelFormat32bppBGRA`). Formats: JPEG, PNG, WebP, GIF (first frame), BMP, AVIF, TIFF, ICO, HEIC/HEIF (what the installed WIC codecs decode). The picture is fitted (aspect kept, small pictures scaled up) and centered on the themed background.
- **Text and code** (`text.rs`): files up to **16 MB**; encoding detection: UTF-8 BOM, UTF-16 LE/BE BOM, UTF-16 without BOM heuristic (NUL byte pattern), valid UTF-8, else ANSI (Windows-1252). Extension list: txt, md, markdown, rs, toml, json, csv, log, xml, yaml, yml, ini, cfg, conf, c, h, cc, cpp, hpp, cs, py, js, ts, tsx, jsx, html, htm, css, scss, sh, bat, cmd, ps1, sql, gitignore, editorconfig, nfo, srt, diff, patch, tex. First lines are drawn with Consolas (13 pt × scale, `DrawTextW` single line with ellipsis, tabs as 4 spaces, ≤ 2000 characters per line); `lines` = lines drawn into the pane (the visible ones), `first_line` = first non-empty line (≤ 120 characters).
- **Video** (`video.rs`): Media Foundation source reader (`MFCreateSourceReaderFromURL`, `MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING`, output `MFVideoFormat_RGB32`). `PREVIEW` decodes the first frame only (`ReadSample` until the first video sample; lock via `IMF2DBuffer::Lock2D`, fallback to `IMFMediaBuffer::Lock` with the media-type stride). `SEEK ms` seeks with `SetCurrentPosition` on the media source and keeps the first frame whose timestamp is at or after the target (the reader delivers from the keyframe before the target), clamped to `duration − 50 ms`; `target_ms` reports the clamped time. No further frame is decoded after the requested one; the preview never plays. The surface shows the first frame over the seek frame for comparison.
- **PDF** (`pdf.rs`): WinRT `Windows.Data.Pdf` (`PdfDocument::LoadFromStreamAsync` on an in-memory stream of the file, `PdfPage::RenderWithOptionsToStreamAsync` into an `InMemoryRandomAccessStream`, bytes read with `DataReader`, PNG decoded with WIC from memory). The page is fitted and centered; `page` is 1-based, `pages` is the page count.

## Limits

- Files over **200 MB** are skipped before the helper is asked (the manager shows `Preview skipped: file is larger than 200 MB`; the helper also refuses such files itself with kind `skipped`).
- Text files over **16 MB** are skipped by the helper (`Preview skipped: text file is larger than 16 MB`).
- Folders and unknown extensions show a message instead of a picture (`No preview for folders`, `No preview for this file type`); missing files show `Preview failed: ...`.
- Surface sizes are clamped to 16–4096 px by the manager (the helper accepts up to 8192).

## Manager side (`apps/coredir/src/preview.rs`, `app.rs`, `coredir-ui`)

- **Pane**: overlay at the right edge; width = 36 % of the window clamped to 260–620 DIP, at least 260 DIP stay for the list; title band 26 DIP (`Preview — <file name>`, right: page `Page 1 of 3`, `1920 × 1200`, encoding). Content = the picture or a centered message. Layout helpers: `layout::preview_rect`, `layout::preview_content_rect`, `layout::PREVIEW_TITLE_H`.
- **Scene**: `SceneInput.preview: Option<PreviewView>`; the picture is an `Item` with `item.image` → `Scene::images` (`SceneImage { key, width, height, bgra }`); `Scene::preview_painted` is set when the picture item was built.
- **Renderers**: Direct2D caches one `ID2D1Bitmap` per image key (`CreateBitmap` from premultiplied BGRA, `DrawBitmap` with linear interpolation); GDI caches one top-down DIB per key (`CreateDIBSection` + `AlphaBlend`). Both drop bitmaps whose key is not in the current scene, so at most the current picture (plus the previous one for one frame) is held.
- **State**: `PreviewState` (open, path, kind, state `none|loading|ready|skipped|unsupported|error`, message, title, info, frame `Arc<Vec<u8>>`, frame size, source size, page/pages, encoding, lines, first_line, duration, averages, seek state, `frame_ok`, `painted`, helper pid). `frame_ok` = at least 0.1 % of 20,000 sampled pixels (and ≥ 2 samples) differ from the canvas background pixel. `seek_diff_ok` = at least 1 % of sampled pixels differ by more than 24 between the first and seek frames.
- **Commands**: `PREVIEW [on|off|toggle|<path>]` and `PREVIEWPAGE next|prev|<n>` (helper protocol); reply `{"event":"metric","kind":"preview","mode":...,"ok":...,"ms":...,"message":..., ...state fields}`; `STATUS` includes `"preview":{...}` with the same state fields (`seek_state`, `seek_ms`, `seek_target_ms`, `seek_diff_ok`, `helper_pid`, `helper_idle_ms`, `opens`, ...). `ms` = command write to painted reply.
- **Keys**: Space toggles the pane for the focused row (`PREVIEW on/toggle` in the helper preview the focused row; toggle closes when open); Esc closes the preview before clearing the selection or closing the search; PageUp/PageDown (and a mouse click in the pane) step PDF pages while a PDF with more than one page is shown (clamped; click wraps to page 1 after the last page). Opening a folder or new search results closes the preview.
- **Resize and theme**: at the start of each paint the app compares the pane content pixel size and theme name with the helper surface; a change sends `SURFACE` again (new mapping when the size changed) and re-opens the same file (a PDF keeps its page, a video repeats the seek). A failed surface or `PREVIEW` send on this path drops the helper, clears the reply queue and shows `Preview failed` (D-091). F7 in the interactive window switches the theme between light and dark (D-093): the tokens are installed in the window, the GDI renderer and the Direct2D renderer, the explicit `theme` is saved in `settings.toml`, and an open preview is redrawn in the new theme by this same path (same helper and surface, no new helper; a PDF keeps its page). Since D-094 the window colours cross-fade for 200 ms with bezier easing (`ease::ease_out_settle`) while the preview surface (drawn by the helper with its own theme colours) switches to the target theme at the start of the fade; the pane is still redrawn by the same path.
- **Wake-up**: the helper's stdout reader thread posts `WM_APP_PREVIEW` (WM_APP + 12; search uses WM_APP + 11) for every line and at end of file. Tags in a queue map each line to the command that caused it (`THEME`, `SURFACE`, `PREVIEW`, `PAGE`, `SEEK`). A reply line only completes the waiting helper command when the matching `PREVIEW`/`PAGE` reply was applied (or the helper died). Each `PREVIEW`/`PAGE`/`SEEK` tag carries the preview epoch (incremented on every close, new open or message): a reply from an older epoch is ignored, so a late line cannot repaint a closed or replaced pane (D-091).
- **Paint rule**: a preview is painted before its reply line is written; `painted` in the reply is true only when the scene contained the picture item and the backend rendered the frame.

## Bench (`tools/bench/src/phase2c.rs`, `bench-results/phase2c-runs.csv`)

Fixtures: `tools/bench/samples/` (made with ffmpeg 6.1.1): `photo.jpg` (testsrc2 1920×1200), `small.png`/`small.jpg`/`small.webp`/`small.bmp`/`small.gif`/`small.avif` (160×120 four quadrants: red top-left, blue top-right, green bottom-left, white bottom-right), `clip.mp4` (320×240, 10 fps, 5 s H.264, red 0–2.5 s, blue 2.5–5 s, keyframes every 1 s, faststart). Text files, the 3-page PDF (red/green/blue pages) and the 201 MB file (created with `set_len`) are written under `target/bench-preview/`. File Explorer and rustyfiles: not measured (no baseline for these scenarios).

| Scenario | Runner | What it checks | Gate |
|---|---|---|---|
| `preview-image` | app | cold `PREVIEW photo.jpg` (starts the helper); warm switch after `PREVIEW off`; helper private working set; `STATUS` agrees | `image_ms` ≤ 100, `helper_ws_mb` ≤ 120, `image_ok` 1 |
| `preview-formats` | helper direct, bench surface 480×360 | PNG, JPEG, WebP, GIF, BMP, AVIF: reply, source size, header kind 2, 4 quadrant colors, QUIT exit 0 | `formats` 6, `format_ok` 1 |
| `preview-text` | app | warm helper: UTF-8 180 KB (`text_ms`), UTF-16 LE/BE and ANSI encoding + first line, 16 MB text ok, 17 MB text skipped, `lines`/`first_line` | `text_ms` ≤ 50, `text_ok` 1 |
| `preview-video` | app | `PREVIEW clip.mp4` first frame (red average, duration 5000 ms); automatic `SEEK 3000` polled through `STATUS`: target 3000, blue average, `seek_diff_ok`, second frame painted | `video_first_ms` ≤ 200, `video_ok` 1 |
| `preview-pdf` | app | `PREVIEW pages.pdf` page 1 red; `PREVIEWPAGE next|3|prev|next|next|1|prev|9`: page numbers and colors (green page 2, blue page 3), clamp at both ends | `pdf_ms` ≤ 300, `pdf_ok` 1 |
| `preview-cycles` | app | 201 MB file skipped by the manager; 50 × `PREVIEW small.png` + `PREVIEW off`; manager private working set with `photo.jpg` open; helper killed with `TerminateProcess` → `state` error, `error` contains `Preview failed`, manager alive; next preview starts a new helper pid; off | `private_ws_mb` ≤ 35, `cycles_ok` 1 |
| `preview-idle` | helper direct | default `idle_ms` 60,000; `QUIT` exit 0; `--idle-ms 1200` closes by itself; `--idle-ms 2500` with `STATUS` at 1.5 s closes about 2.5 s after that command | `idle_ms` 60000, `idle_closed` 1, `idle_reset_ok` 1 |

Timing definitions: `ms` is the reply time from command write to painted reply (helper decode/draw + surface copy + manager paint). `preview-image`, `preview-video` and `preview-pdf` use the first preview of a fresh app session, so the value includes starting `coredir-preview.exe` (cold). The text gate (50 ms) is measured with the helper already running (warm switch); `text_helper_ms` reports decode + draw inside the helper, `big_text_ms` the 16 MB file (not gated).

## Recorded numbers (5 runs, 30 December 2026, rebuilt binary with UI polish and logo, D-094)

Source: `bench-results/phase2c-runs.csv` (160 rows, 32 metrics; first run 2026-12-30T05:40:05Z), `phase2c-core.md`, `phase2c-gate.txt`. Release binaries `coredir.exe` 2,106,368 bytes (rebuilt 30 December 2026 05:39 UTC with the UI polish, logo and audit fixes, D-094), `coredir-preview.exe` 490,496 bytes, `coredir-bench.exe` 1,582,080 bytes (helper and bench unchanged since D-091); normal shell, Defender on, same test PC. This record replaces the D-093 record (first run 2026-12-30T01:48:24Z, `coredir.exe` 1,776,128 bytes); the D-093 figures stay in `docs/decisions.md` D-093 and the 2C report history.

| Metric | Median | Min–max | Target | Gate |
|---|---:|---:|---:|---|
| `preview-image/image_ms` (cold) | **23.24 ms** | 22.31–29.44 | ≤ 100 ms | **PASS** |
| `preview-image/image_warm_ms` | 6.01 ms | 5.84–6.12 | — | — |
| `preview-image/helper_ws_mb` | **4.406 MB** | 4.398–4.414 | ≤ 120 MB | **PASS** |
| `preview-formats/formats` / `format_ok` | 6 / 1 | — | 6 / 1 every run | PASS (5/5) |
| `preview-formats/format_ms` (slowest of 6) | 71.34 ms | 37.84–103.05 | — | — |
| `preview-text/text_ms` (warm) | **8.41 ms** | 8.30–12.08 | ≤ 50 ms | **PASS** |
| `preview-text/text_helper_ms` | 6.06 ms | 5.90–9.59 | — | — |
| `preview-text/big_text_ms` (16 MB text) | 17.99 ms | 17.50–21.33 | — | — |
| `preview-text/text_ok` | 1 | — | 1 every run | PASS (5/5) |
| `preview-video/video_first_ms` (cold) | **69.90 ms** | 68.86–75.26 | ≤ 200 ms | **PASS** |
| `preview-video/video_seek_ms` (`SEEK 3000`) | 25.03 ms | 24.43–25.88 | — | — |
| `preview-video/seek_target_ms` / `first_r` / `seek_b` | 3000 / 220 / 220 | — | — | — |
| `preview-video/video_ok` | 1 | — | 1 every run | PASS (5/5) |
| `preview-pdf/pdf_ms` (cold) | **209.17 ms** | 208.13–221.76 | ≤ 300 ms | **PASS** |
| `preview-pdf/pdf_page_ms` (worst page step) | 11.74 ms | 11.57–15.81 | — | — |
| `preview-pdf/pdf_ok` | 1 | — | 1 every run | PASS (5/5) |
| `preview-cycles/private_ws_mb` (after 50 cycles) | **19.79 MB** | 19.781–19.965 | ≤ 35 MB | **PASS** |
| `preview-cycles/cycles` / `cycles_ok` | 50 / 1 | — | cycles_ok 1 every run | PASS (5/5) |
| `preview-idle/idle_ms` / `idle_closed` / `idle_reset_ok` | 60000 / 1 / 1 | — | 60000 / 1 / 1 every run | PASS (5/5) |
| `preview-idle/idle_plain_ms` / `idle_reset_exit_ms` | 1215.2 / 2509.8 ms | 1210.7–1221.9 / 2503.1–2517.2 | — | — |

Gate output (`coredir-bench gate --phase 2c --csv bench-results/phase2c-runs.csv` → exit 0):

```
Phase 2C gate (from bench-results/phase2c-runs.csv)
  preview picture (1920x1200 JPEG) <= 100 ms: median 23.24 ms (cold; 6.0 ms warm, helper 4.4063 MB, image ok 1, 5 runs) -> PASS
  preview formats PNG/JPEG/WebP/GIF/BMP/AVIF: 6 formats ok (slowest 71.3 ms, format ok 1, 5 runs) -> PASS
  preview text <= 50 ms (helper already running): median 8.41 ms (6.1 ms in helper, text ok 1, 5 runs) -> PASS
  preview video first frame + 3 s seek <= 200 ms: median 69.90 ms (25.0 ms seek, video ok 1, 5 runs) -> PASS
  preview PDF first page <= 300 ms: median 209.17 ms (11.7 ms worst page step, pdf ok 1, 5 runs) -> PASS
  manager RAM over 50 preview open/close cycles <= 35 MB: median 19.79 MB private working set (cycles ok 1, 5 runs) -> PASS
  preview helper idle: 60000 ms default (1215.2 ms plain close, idle closed 1, timer reset 1, 5 runs) -> PASS
PHASE 2C GATE: PASS
  Comparison with saved baselines: File Explorer and rustyfiles not measured for these scenarios
```

All five runs of the D-094 record were within the limits: `video_first_ms` runs 74.26, 69.90, 68.86, 75.26 and 69.65 ms; no run was above a limit. Run 1 was a little slower on `image_ms` 29.44 ms, `text_ms` 12.08 ms (`text_helper_ms` 9.59 ms) and `pdf_ms` 221.76 ms; run 3 had the slowest `format_ms` 103.05 ms (not gated).

Gate conditions: the plan limits are unchanged. `gate --phase 2c` checks the timing limits and `helper_ws_mb` on the median of at least 5 runs and requires every boolean metric (`image_ok`, `format_ok`, `formats`, `text_ok`, `video_ok`, `pdf_ok`, `cycles_ok`, `idle_closed`, `idle_reset_ok`) and `idle_ms` = 60,000 to hold in **every** run; one failing run fails its check and makes the line say `FAIL` and the gate `STOP` (D-091), and a missing required metric is an error (exit 2). File Explorer and rustyfiles have no baseline for these scenarios and are shown as `not measured`.

## On-screen check (29 December 2026, D-092)

The real interactive window was checked on a 5-item folder (`clip.mp4`, `notes.txt` 180 KB UTF-8 text, `pages.pdf` 3 pages, `photo.jpg` 1920×1200, `small.png`) with an isolated profile (`COREDIR_LOCAL_DIR`, `theme = "light"`, `helper = false`), window 1398 × 939 px (client 1100 × 720 DIP at 120 % DPI), in Direct2D (default) and GDI (`COREDIR_UI_GDI=1`), through window captures of the computer tool. The session's foreground window is the Windows lock screen (`LockApp`), so there is no desktop-level capture and no foreground input: keys and clicks were posted to the window (`WM_KEYDOWN` / `WM_LBUTTONDOWN`), and the resize used the title-bar Maximize and Restore buttons (a border drag needs the foreground and was not possible).

Seen in the Direct2D window:

- **Space**: on `notes.txt`, the pane showed `Preview — notes.txt`, info `utf-8`, 36 monospace lines (`line 0001` … `line 0036`, each clipped with `...`) on a light background; Space again closed the pane. On `photo.jpg`: `Preview — photo.jpg`, info `1920 × 1200`, the testsrc2 picture fitted to the pane width, centred, white margins above and below.
- **PDF page keys and click**: `pages.pdf` opened on the red `Page 1` (`Page 1 of 3`); PageDown → green `Page 2` (`Page 2 of 3`); PageDown → blue `Page 3` (`Page 3 of 3`); PageDown again stayed on page 3; PageUp → green page 2; a click in the pane → blue page 3; a second click wrapped to red page 1. The list selection stayed on `pages.pdf` during page steps.
- **Esc**: closed the pane; the selection stayed on `pages.pdf`.
- **Resize while open**: with page 2 shown, the title-bar Maximize button made the window 2560 × 1440; the pane widened to the 620 DIP clamp and the PDF was drawn larger, still green `Page 2 of 3`. Restore brought the window back to 1398 × 939; the pane was drawn at the old size, still `Page 2 of 3`.
- **Killed helper**: `taskkill /F` on `coredir-preview.exe` (pid 30152, page 2 open) showed the centred message `Preview failed`; the title stayed `Preview — pages.pdf`, the page info was cleared, and the manager stayed alive. In that session the window capture went stale after the kill (locked session); the manager kept processing input (the selection moved, Space closed the preview) and closed cleanly through the title-bar Close button, with the helper gone.
- **Next preview after a kill**: fresh Direct2D session, `notes.txt` open, helper pid 31536 killed → `Preview failed`; Space (close) + Space (open) → `Loading preview...`, then the text preview again with new helper pid 32096.
- **GDI fallback** (status bar `GDI 120% DPI`): `photo.jpg` showed the testsrc2 picture and `pages.pdf` the red page 1; helper pid 13756 killed → `Preview failed`; Space (close) + Space (open) → the photo again with new helper pid 29104. The shared surface `Local\CoreDirPreview.31392.1` (494 × 868, kind 2) showed the picture on white: 152,646 of 428,792 pixels were not pure white, average colour RGB 209 / 211 / 209. Closing the window ended the manager and the helper.

**Pane geometry seen**: the overlay covers the right part of the address row (the `Search` box is not visible while the pane is open), the `Type`/`Size`/`Modified` columns of the list, the vertical scrollbar and the right side of the status bar (row count and backend text); file names and the selection stay visible.

**Theme change while open**: at that time the interactive window had no theme control (no F7 yet; the settings window is not built; `THEME`/`SET` are `--stdio` helper commands; the theme comes from `settings.toml` at start or follows Windows when `theme = "system"`), so a theme change while a preview is open could not be triggered on screen; F7 and the on-screen dark-theme check are in the D-093 section below. It was checked in the app's `--stdio` window instead (same manager and pane code; window off-screen, 1600 × 1000 DIP, Direct2D, light profile; surface `Local\CoreDirPreview.<app pid>.1`, 719 × 1218, kind 2):

| Step | `renderer_theme` | Preview | Surface corner (B, G, R) | `seq` | Samples different from the background |
|---|---|---|---|---:|---:|
| `PREVIEW photo.jpg` (reply 15.04 ms) | light | ready, image | 255, 255, 255 (white) | 2 | 80,708 / 218,936 |
| `THEME dark` + `STATUS` | dark | ready, image, painted true, frame_ok true | 32, 32, 32 (`#202020`) | 3 | 80,708 / 218,936 |
| `THEME light` + `STATUS` | light | ready, image, painted true, frame_ok true | 255, 255, 255 (white) | 4 | 80,708 / 218,936 |

The picture pixels stayed the same while the pane background followed the theme. This is not an on-screen check.

## On-screen check: dark theme and F7 theme switch (30 December 2026, D-093)

F7 in the interactive window switches the theme between light and dark (`VK_F7_KEY`, `toggled_theme`, `App::toggle_theme`): the app installs the new tokens in the window, the GDI renderer and the Direct2D renderer, saves the explicit `theme = "light"` or `"dark"` in `settings.toml`, and an open preview is redrawn in the new theme by the `preview_check_resize` path (same helper, same surface, no new helper process; a PDF keeps its page). The same lock-screen session limits apply as in the D-092 check: window captures only, keys and clicks posted to the window (`WM_KEYDOWN` / `WM_LBUTTONDOWN`).

Seen in the Direct2D window (isolated profile, `theme = "light"` at the start, window 1398 × 939 px, 120 % DPI):

- **F7 without a preview**: the whole window changed from the light tokens to the dark tokens (`#202020` list background, light text, dark sidebar, header and status bar, `#264F78` selection); `settings.toml` changed to `theme = "dark"`.
- **Text preview in the dark theme**: Space on `notes.txt` → pane `Preview — notes.txt`, info `utf-8`, 36 light monospace lines (`line 0001` … `line 0036`, each clipped with `...`) on the dark pane background.
- **Switch while the text preview is open**: F7 → window and pane light together (white pane, dark text); F7 again → dark. The helper pid did not change (same helper and surface; no new helper started). Space closed the pane.
- **PDF in the dark theme**: `pages.pdf` → red `Page 1` (`Page 1 of 3`); PageDown → green `Page 2` (`Page 2 of 3`) on the dark pane; F7 → light window and pane, still `Page 2 of 3` green; F7 → dark; a click in the pane → blue `Page 3` (`Page 3 of 3`); Esc closed the pane and kept the selection on `pages.pdf`.
- **Photo in the dark theme**: Space on `photo.jpg` → `Preview — photo.jpg`, info `1920 × 1200`, the testsrc2 picture fitted to the pane width, centred on the dark background; F7 with the photo open → light window and pane, same picture; F7 → dark again.

Seen in the GDI fallback window (`COREDIR_UI_GDI=1`, isolated profile `theme = "dark"`, status bar `GDI 120% DPI`):

- The window started dark from the profile; Space on `notes.txt` → dark pane with `Preview — notes.txt`, `utf-8`, 36 light monospace lines.
- F7 with the preview open → light window and pane (dark text); F7 → dark again; `settings.toml` stayed `theme = "dark"` after the last press. Closing the window ended the manager and the helper.

Not checked on screen: a border-drag resize (the lock screen holds the foreground) and the video frames.

## On-screen check: UI polish, logo and theme cross-fade (30 December 2026, D-094)

On the rebuilt binary (`coredir.exe` 2,106,368 bytes, UI polish, logo and audit fixes, D-094), same lock-screen limits (window captures only, keys and clicks posted), 120 % DPI, isolated temp profile and a 7-item folder (`Projects`, `Photos`, `Archive` folders, `notes.txt`, `report.pdf`, `budget.xlsx`, `setup.exe`):

- **Direct2D, dark profile**: the window starts dark with the logo tile in the title bar (blue rounded tile, white folder) and a dark DWM title bar; the active tab is a rounded pill with an accent underline; the search box has a rounded outline. A click on the `Type` header sorted by type and showed a rounded hover pill on the header. F7: a captured mid-fade frame showed the window colours halfway between light and dark; the settled frame was the light window with a light title bar and `settings.toml` `theme = "light"`. A click on `+` opened a second tab (active white rounded pill + accent underline, first tab plain). A sidebar click on `Pictures` navigated there and showed a hover pill on the row; a second launch forwarded back to the folder (exit 0). A click on `notes.txt` showed the rounded blue selection; Space opened `Preview — notes.txt` (3 lines) in the light theme; F7 with the preview open showed a mid-fade frame (the preview surface already dark) and then the settled dark window and pane; Space closed the pane.
- **GDI fallback** (`COREDIR_UI_GDI=1`, dark profile, status bar `GDI 120% DPI`): logo and dark title bar, rounded tab and search box; Space on `notes.txt` → dark preview; F7 → mid-fade frame, then the light window and pane; Down arrow moved the selection to `report.pdf` and showed the rounded grey hover pill on the unselected `notes.txt` row; the window closed cleanly (helper stopped).

Not seen on screen: the logo in Explorer, Alt+Tab or the taskbar (title bar only); hover on `+`, close `×`, breadcrumbs or grid cells (unit-tested); a border-drag resize and the video frames (unchanged gaps); the `WM_SETTINGCHANGE` cross-fade (unit-tested through `theme_fade_step` only).

## Not done or not seen

- **Still not seen on screen**: a border-drag resize (only Maximize/Restore) and the video first frame / seek frame (bench only). The theme switch in the interactive window (F7) and the pane in the dark theme, including switches while a preview is open, were checked on screen on 30 December 2026 (D-093), and again on the rebuilt binary with UI polish and logo (D-094: 200 ms bezier cross-fade, mid-fade frames captured, the preview surface was already dark in the captured mid-fade frame). The logo was seen on screen in the window title bar only, not in Explorer, Alt+Tab or the taskbar.
- **Key and mouse input**: Space, Esc, PageUp/PageDown, F7 and the click in the pane were posted to the window (`WM_KEYDOWN` / `WM_LBUTTONDOWN`) through the computer tool, not sent as foreground input (the lock screen holds the foreground in this session). The helper commands `PREVIEW on|toggle` are still not covered by a bench run (Space uses the same focused-row path).
- **Resize, theme and late replies**: resize was checked on screen with Maximize/Restore, and the theme switch on screen with F7 (D-093; cross-fade D-094). The epoch guard for late replies (D-091) is still checked by unit-level code review only (no test closes the pane while a helper command is in flight). A window capture can lag or freeze in the locked session (it went stale once after a helper kill; the manager kept processing input and fresh sessions captured the same sequence).
- **Pane geometry**: the pane is an overlay at the right edge; it covers the scrollbar and the rightmost part of the list while open, in dual-pane mode (F8) it covers most of the right pane, and the mouse wheel over the pane still scrolls the list under it (only clicks are consumed).
- **Video frame orientation was not checked**: the test clip frames are uniform colors, so a vertically flipped frame would pass the color-average checks (`first_r`, `seek_b`, `seek_diff_ok`); the quadrant check covers image orientation only.
- **Text preview** draws the lines that fit the pane (no scrolling); **GIF** shows the first frame only; **video** never plays (first frame + seek frame only); **PDF** has no zoom or text selection; **HEIC/HEIF/TIFF/ICO** are accepted by extension through WIC but were not tested; **AVIF** was tested through the installed AV1 Video Extension.
- Helper crash detection relies on the child process exit code and stdout EOF; a helper that hangs (no reply) is not detected by the manager (the bench's helper-session timeout only fails the run).
