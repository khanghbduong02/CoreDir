# Shell mode (Phase 4A, partial)

**Status: early version, not run on the test PC. Normal mode stays the default.** Shell mode hides the Explorer taskbar while it runs. Do not start it while you do important work on the desktop; `coredir-shell --stop` or the tray menu brings Explorer back.

## What is built

- `coredir-shell-host.exe`: a GDI taskbar window at the bottom of the primary screen (Start button, running-app buttons, clock, tray area). It hides the Explorer taskbar window (`Shell_TrayWnd`) while it runs and reserves the bottom edge with `SHAppBarMessage` (best effort).
- Start menu: an EDIT search box and a LISTBOX. Entries: `Open CoreDir`, `Return to Explorer`, and `.lnk` / `.url` / `.exe` files under the user and all-users Start Menu Programs folders. Text with 2 or more characters also searches the first `.cdix` name index in `%LOCALAPPDATA%\CoreDir\index` (or `%COREDIR_LOCAL_DIR%\index`). Enter opens the selected entry; Esc closes.
- Run box (Win+R): starts a program or URL. Win+E opens CoreDir. Win+D minimizes all windows.
- Tray icon: left-click opens CoreDir; right-click menu has `Open CoreDir` and `Return to Explorer`.
- `coredir-shell.exe --start | --stop | --status`: start the host with the watchdog, stop it and show the Explorer taskbar again, print whether the host is running.
- Watchdog (separate process, started by `--start`): every 500 ms checks the host process and pings its window (`SendMessageTimeoutW`, 1.5 s). A failed ping restarts the host. A second failure without a good ping in between restores Explorer, shows a notice and exits with code 3. The stop event is `Local\CoreDir.ShellStop`.
- Registry: the host and the control program write no registry keys. The installer adds `HKCU\Software\Microsoft\Windows\CurrentVersion\Run\CoreDirShell` only when it is run with `--shell-startup`. Nothing ever writes `HKLM` or `Winlogon\Shell`.

## How to start and stop

```powershell
# Start shell mode (taskbar replaced; Explorer taskbar hidden)
& "$env:LOCALAPPDATA\Programs\CoreDir\coredir-shell.exe" --start
# Check
& "$env:LOCALAPPDATA\Programs\CoreDir\coredir-shell.exe" --status
# Stop and show the Explorer taskbar again
& "$env:LOCALAPPDATA\Programs\CoreDir\coredir-shell.exe" --stop
```

The tray menu also has `Return to Explorer`. If the host crashes, the watchdog restarts it once; if it fails twice, the watchdog shows the Explorer taskbar again.

## Rollback

1. Run `coredir-shell --stop` (or use the tray menu).
2. If the Explorer taskbar is still missing, start `explorer.exe` (Task Manager or `Win+R` via the host's Run box).
3. Remove the startup entry: `reg delete HKCU\Software\Microsoft\Windows\CurrentVersion\Run /v CoreDirShell /f`, or uninstall CoreDir.
4. The installer also accepts `uninstall`, which stops shell mode first.

## Not built / not verified

- Desktop icons and wallpaper are not drawn; the normal desktop stays visible behind windows.
- Alt+Tab light, notification-area overflow and foreign tray icons, control-centre quick toggles (volume, network, power, Bluetooth), auto-hide taskbar, multi-monitor placement and per-monitor DPI are not built.
- Start menu search uses the name index only; the content index is not wired into it.
- Gate 4A is NOT passed: the 8-hour work test, kill-on-purpose restart in ≤ 2 s, double-kill Explorer restore on screen, RAM budgets (≤ 25 MB taskbar, ≤ 45 MB Start open, ≤ 15 MB desktop) and one-click return checked on screen were not measured. Shell mode was not started on the build PC.
- Unit tests cover clock text, Start link collection and filtering, and the watchdog state machine.
