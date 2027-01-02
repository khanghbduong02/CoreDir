#![windows_subsystem = "windows"]

//! CoreDir main GUI app.
//!
//! Modes:
//!   coredir.exe [<folder>]          interactive window; lists the folder (optional)
//!   coredir.exe --folder <folder>   same, explicit flag
//!   coredir.exe --stdio             bench helper: JSON lines on stdout, commands on stdin
//!   coredir.exe --bench [--folder <folder>]
//!                                   cold bench: one metric line after the frame
//!
//! The window shows a GDI first frame at once; Direct2D/DirectWrite are created
//! on a worker thread and take over for the next frame. Folder reads and sorts
//! run on an I/O completion port worker pool.

mod app;
mod extras;
mod instance;
mod phase3;
mod preview;
mod search;
mod share;
mod shellglue;
mod tools;
mod ui3;
mod update;

use app::{Mode, RunOptions};
use std::path::PathBuf;
use std::time::Instant;

struct Cli {
    mode: Mode,
    folder: Option<String>,
    help: bool,
    new_window: bool,
    helper: bool,
    idle_ms: Option<u64>,
}

fn print_usage() {
    println!(
        "CoreDir {} - fast, light file manager for Windows 11\n\
         \n\
         USAGE:\n\
           coredir.exe [<folder>]          open the window and list the folder\n\
           coredir.exe --folder <folder>   same, explicit flag\n\
           coredir.exe --stdio             bench helper: JSON lines, commands on stdin\n\
           coredir.exe --bench [--folder <folder>]\n\
                                           cold bench: one metric line after the frame\n\
           coredir.exe --help\n\
         \n\
         A second launch sends its folder to the running window and exits.\n\
         Settings: %APPDATA%\\CoreDir\\settings.toml (theme, folders_first)\n\
         Crash log: %LOCALAPPDATA%\\CoreDir\\crash.log\n\
         Helper commands: STATUS, OPEN <folder>, SCROLL <top>, SORT <name|size|date|type> [asc|desc],\n\
         FOLDERS <first|off>, RESIZE WxH, DISMISS, QUIT,\n\
         TAB <new|dup|close|next|prev|select N|move A B|rename [text]>,\n\
         PANE <toggle|on|off|left|right>, NAV <back|forward|up>, REFRESH,\n\
         SIDEBAR [on|off|toggle], ADDRESS, ADDRTYPE <text>,\n\
         INDEXSTATUS, INDEXREBUILD [<drive>],\n\
         PREVIEW [on|off|toggle|<path>], PREVIEWPAGE <next|prev|N>,\n\
         EXTRACT [all|sel] <dest>, EXTRACTALL, EXTRACTSEL, EXTRACTCANCEL, ARCHIVEPASS <pw>, OPENENTRY <name>\n\
         TERMINAL, COPYPATH, DUPLICATE, UPDATE [check|download|skip],\n\
         HIDDEN [on|off|toggle], NEW <folder|txt|rtf|md|bmp|zip>, BATCHRENAME <pattern>,\n\
         COMPRESS [sel|all], SHARE, OPENWITH, PIN, UNPIN, DROP <dest>|<src>..., DRAGDATA,\n\
         Phase 3 UI: PANEL <versions|jobs|vault|content|updates|close>, PANELCLICK <n>,\n\
         PANELFIELD <n>|<text>, SHIFTDELETE\n\
         Keys: Ctrl+T/W/D/F2/R/L, Ctrl+Tab, Ctrl+PgUp/PgDn (Shift = move tab),\n\
         Ctrl+1..9, F8 dual pane, F4 sidebar, F5 refresh, F6 view, F7 theme, Tab pane, Alt+Left/Right/Up,\n\
         Ctrl+Alt+T terminal, Ctrl+Shift+C copy path, Ctrl+Shift+D duplicate,\n\
         Ctrl+H hidden items, F6 cycles Details/List/Tiles/Grid/Columns,\n\
         Space preview, Esc close preview, PgUp/PgDn PDF page, F9 Versions, F10 Jobs, F11 Content settings,\n\
         F12 Updates,\n\
         Shift+Delete moves selected files to the Delete Vault (opt-in),\n\
         double-click tab = rename, drag tab = reorder",
        env!("CARGO_PKG_VERSION")
    );
}

fn parse_args<I: Iterator<Item = String>>(mut it: I) -> Result<Cli, String> {
    let mut cli = Cli { mode: Mode::Interactive, folder: None, help: false, new_window: false, helper: false, idle_ms: None };
    let mut bench = false;
    let mut stdio = false;
    while let Some(a) = it.next() {
        match a.as_str() {
            "--help" | "-h" => cli.help = true,
            "--bench" => bench = true,
            "--stdio" => stdio = true,
            "--new-window" => {
                cli.new_window = true;
                cli.helper = false;
            }
            "--helper" => {
                cli.helper = true;
                cli.mode = Mode::Bench;
            }
            "--idle-ms" => {
                let v = it.next().ok_or("--idle-ms needs a number")?;
                cli.idle_ms = Some(v.parse::<u64>().map_err(|_| format!("bad --idle-ms value: {v}"))?);
            }
            "--folder" => {
                let v = it.next().ok_or("--folder needs a path")?;
                set_folder(&mut cli, v)?;
            }
            other if other.starts_with("--") => return Err(format!("unknown argument: {other}")),
            other => set_folder(&mut cli, other.to_string())?,
        }
    }
    if bench && stdio {
        return Err("--bench and --stdio cannot be used together".into());
    }
    if cli.helper {
        return Ok(cli);
    }
    if bench {
        cli.mode = Mode::Bench;
    } else if stdio {
        cli.mode = Mode::Stdio;
    }
    Ok(cli)
}

fn set_folder(cli: &mut Cli, path: String) -> Result<(), String> {
    if cli.folder.is_some() {
        return Err("only one folder can be passed".into());
    }
    if path.is_empty() {
        return Err("folder path is empty".into());
    }
    cli.folder = Some(path);
    Ok(())
}

fn main() {
    let t_start = Instant::now();
    let tracing = std::env::var_os("COREDIR_UI_TRACE").is_some();
    let trace_file = std::env::var_os("COREDIR_UI_TRACE_FILE").map(PathBuf::from);
    let tracing = tracing || trace_file.is_some();
    let local_dir = std::env::var_os("COREDIR_LOCAL_DIR")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("LOCALAPPDATA").map(|p| PathBuf::from(p).join("CoreDir")));
    let roaming_dir = if std::env::var_os("COREDIR_LOCAL_DIR").is_some() {
        // Isolated profile for tests and bench helpers: never touch the user's settings.
        local_dir.as_ref().map(|d| d.join("profile"))
    } else {
        std::env::var_os("APPDATA").map(|p| PathBuf::from(p).join("CoreDir"))
    };

    // Panic hook first, so a panic anywhere after this point leaves crash.log.
    coredir_core::crash::install_panic_hook(local_dir.clone(), env!("CARGO_PKG_VERSION"));

    let cli = match parse_args(std::env::args().skip(1)) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("coredir: {e}\n");
            print_usage();
            std::process::exit(2);
        }
    };
    if cli.help {
        print_usage();
        return;
    }
    if cli.helper {
        // Warm helper: no window, one instance per session, exits when the
        // stop event is set (a window opened/closed) or after the idle time.
        let idle = cli.idle_ms.unwrap_or(30 * 60 * 1000);
        std::process::exit(shellglue::helper_main(idle));
    }

    let mut lock = None;
    if cli.mode == Mode::Interactive && !cli.new_window {
        match instance::acquire(instance::MAIN_MUTEX) {
            instance::Acquire::First(guard) => lock = Some(guard),
            instance::Acquire::AlreadyRunning => {
                if instance::forward_to_running(cli.folder.as_deref(), 2000) {
                    std::process::exit(0);
                }
                // The running window did not answer: start normally instead of
                // dropping the request.
            }
            instance::Acquire::Unavailable(e) => {
                eprintln!("coredir: single instance check skipped: {e}");
            }
        }
    }

    let code = app::run_window(RunOptions {
        mode: cli.mode,
        folder: cli.folder,
        t_start,
        tracing,
        trace_file,
        roaming_dir,
        local_dir,
    });
    drop(lock);
    std::process::exit(code);
}
