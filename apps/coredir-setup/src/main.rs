//! CoreDir per-user installer, packer and uninstaller.
//!
//! `pack` appends a DEFLATE-compressed payload to a copy of this program:
//!
//! ```text
//! [stub exe][deflated archive][u64 compressed_len][8 byte magic "CDPAY101"]
//! ```
//!
//! The archive is a list of `[u16 name_len][name][u64 size][bytes]` entries
//! ended by a zero name length. `install` extracts the payload into
//! `%LOCALAPPDATA%\Programs\CoreDir` (or `--dir`) and, unless `--no-registry`,
//! writes the per-user uninstall key under HKCU. Nothing is written to HKLM
//! and no admin rights are needed. `uninstall` stops shell mode, removes the
//! HKCU keys and the installed files, and keeps user data unless the user
//! asks twice (or `--delete-data` is passed).

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

use windows::core::{PCWSTR, Interface};
use windows::Win32::Foundation::{CloseHandle, HWND};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, IPersistFile, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED,
};
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteTreeW, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW,
    RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE, KEY_WRITE,
    REG_OPTION_NON_VOLATILE, REG_SZ,
};
use windows::Win32::System::Threading::{OpenProcess, WaitForSingleObject};
use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
use windows::Win32::UI::WindowsAndMessaging::{
    MessageBoxW, IDYES, MB_DEFBUTTON1, MB_DEFBUTTON2, MB_ICONERROR, MB_ICONINFORMATION,
    MB_ICONQUESTION, MB_ICONWARNING, MB_OK, MB_YESNO, MESSAGEBOX_STYLE, SW_HIDE, ShowWindow,
};

const MAGIC: &[u8; 8] = b"CDPAY101";
const MAX_ARCHIVE_BYTES: u64 = 160 * 1024 * 1024;
const UNINSTALL_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\CoreDir";
const RUN_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const RUN_VALUE: &str = "CoreDirShell";
const CONTEXT_KEY: &str = "Software\\Classes\\Directory\\shell\\CoreDir";

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Lowercase path with backslash separators and no `\\?\` prefix, for
/// comparing paths that arrive with `/` or `\`.
fn norm_path(p: &Path) -> String {
    let s = p.to_string_lossy().replace('/', "\\").to_lowercase();
    s.strip_prefix("\\\\?\\").unwrap_or(&s).to_string()
}

fn default_install_dir() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("Programs")
        .join("CoreDir")
}

/// Start Menu folder of the current user.
fn default_shortcut_dir() -> Option<PathBuf> {
    std::env::var_os("APPDATA")
        .map(|p| PathBuf::from(p).join("Microsoft\\Windows\\Start Menu\\Programs"))
}

/// Create `<dir>\CoreDir.lnk` that starts `exe` (Start Menu shortcut).
fn create_shortcut(dir: &Path, exe: &Path) -> Result<PathBuf, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("create {}: {e}", dir.display()))?;
    let lnk = dir.join("CoreDir.lnk");
    let exe_abs = if exe.is_absolute() {
        exe.to_path_buf()
    } else {
        std::env::current_dir().map_err(|e| format!("current folder: {e}"))?.join(exe)
    };
    let exe_s = exe_abs.to_string_lossy().into_owned();
    let work_s = exe_abs.parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
    let lnk_s = lnk.to_string_lossy().into_owned();
    let exe_w = wide(&exe_s);
    let work_w = wide(&work_s);
    let desc_w = wide("CoreDir file manager");
    let lnk_w = wide(&lnk_s);
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)
            .map_err(|e| format!("create shortcut: {e}"))?;
        link.SetPath(PCWSTR(exe_w.as_ptr())).map_err(|e| format!("shortcut path: {e}"))?;
        let _ = link.SetWorkingDirectory(PCWSTR(work_w.as_ptr()));
        let _ = link.SetDescription(PCWSTR(desc_w.as_ptr()));
        let _ = link.SetIconLocation(PCWSTR(exe_w.as_ptr()), 0);
        let pf: IPersistFile = link.cast().map_err(|e| format!("shortcut save: {e}"))?;
        pf.Save(PCWSTR(lnk_w.as_ptr()), true).map_err(|e| format!("shortcut save: {e}"))?;
    }
    Ok(lnk)
}

/// Remove `<dir>\CoreDir.lnk` when it exists.
fn remove_shortcut(dir: &Path) {
    let lnk = dir.join("CoreDir.lnk");
    match std::fs::remove_file(&lnk) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => eprintln!("warning: could not remove {}: {e}", lnk.display()),
    }
}

fn user_data_dirs() -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Some(l) = std::env::var_os("LOCALAPPDATA") {
        out.push(PathBuf::from(l).join("CoreDir"));
    }
    if let Some(a) = std::env::var_os("APPDATA") {
        out.push(PathBuf::from(a).join("CoreDir"));
    }
    out
}

// ---------------------------------------------------------------------------
// Payload archive
// ---------------------------------------------------------------------------

/// A safe install file name: no folders, no drive letters, no `..`.
fn safe_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 96
        && name != "."
        && name != ".."
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
        && !name.starts_with('.')
}

fn encode_archive(files: &[(String, Vec<u8>)]) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    for (name, data) in files {
        if !safe_name(name) {
            return Err(format!("bad payload name: {name}"));
        }
        let nb = name.as_bytes();
        out.extend_from_slice(&(nb.len() as u16).to_le_bytes());
        out.extend_from_slice(nb);
        out.extend_from_slice(&(data.len() as u64).to_le_bytes());
        out.extend_from_slice(data);
    }
    out.extend_from_slice(&0u16.to_le_bytes());
    Ok(out)
}

fn decode_archive(buf: &[u8]) -> Result<Vec<(String, Vec<u8>)>, String> {
    let mut out = Vec::new();
    let mut pos = 0usize;
    loop {
        if pos + 2 > buf.len() {
            return Err("payload archive is cut short".into());
        }
        let nlen = u16::from_le_bytes([buf[pos], buf[pos + 1]]) as usize;
        pos += 2;
        if nlen == 0 {
            break;
        }
        if nlen > 96 || pos + nlen + 8 > buf.len() {
            return Err("payload name is invalid".into());
        }
        let name = std::str::from_utf8(&buf[pos..pos + nlen])
            .map_err(|_| "payload name is not UTF-8".to_string())?
            .to_string();
        pos += nlen;
        if !safe_name(&name) {
            return Err(format!("bad payload name: {name}"));
        }
        let size = u64::from_le_bytes(buf[pos..pos + 8].try_into().unwrap()) as usize;
        pos += 8;
        if size > buf.len() - pos {
            return Err("payload entry is cut short".into());
        }
        out.push((name, buf[pos..pos + size].to_vec()));
        pos += size;
    }
    if pos != buf.len() {
        return Err("payload has extra bytes".into());
    }
    Ok(out)
}

fn inflate_payload(compressed: &[u8]) -> Result<Vec<(String, Vec<u8>)>, String> {
    let mut raw = Vec::new();
    let mut dec = flate2::read::DeflateDecoder::new(compressed).take(MAX_ARCHIVE_BYTES + 1);
    dec.read_to_end(&mut raw)
        .map_err(|e| format!("cannot unpack payload: {e}"))?;
    if raw.len() as u64 > MAX_ARCHIVE_BYTES {
        return Err("payload is too large".into());
    }
    decode_archive(&raw)
}

/// Split an exe into (stub, compressed payload) when it has a payload.
fn split_payload(exe: &[u8]) -> Result<Option<(&[u8], &[u8])>, String> {
    if exe.len() < 16 || &exe[exe.len() - 8..] != MAGIC {
        return Ok(None);
    }
    let clen = u64::from_le_bytes(exe[exe.len() - 16..exe.len() - 8].try_into().unwrap()) as usize;
    if clen == 0 || clen > exe.len() - 16 {
        return Err("payload length is invalid".into());
    }
    let start = exe.len() - 16 - clen;
    Ok(Some((&exe[..start], &exe[start..exe.len() - 16])))
}

fn read_payload_file(path: &Path) -> Result<Vec<(String, Vec<u8>)>, String> {
    let exe = std::fs::read(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    let Some((_, comp)) = split_payload(&exe)? else {
        return Err(format!("{} has no CoreDir payload", path.display()));
    };
    inflate_payload(comp)
}

// ---------------------------------------------------------------------------
// Registry (HKCU only)
// ---------------------------------------------------------------------------

fn reg_set_str(subkey: &str, value: Option<&str>, data: &str) -> Result<(), String> {
    unsafe {
        let key = wide(subkey);
        let mut hkey = HKEY::default();
        let err = RegCreateKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(key.as_ptr()),
            0,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_WRITE,
            None,
            &mut hkey,
            None,
        );
        if err.0 != 0 {
            return Err(format!("RegCreateKeyExW failed ({})", err.0));
        }
        let vname = value.map(wide);
        let data_w = wide(data);
        let err = RegSetValueExW(
            hkey,
            match &vname {
                Some(v) => PCWSTR(v.as_ptr()),
                None => PCWSTR::null(),
            },
            0,
            REG_SZ,
            Some(std::slice::from_raw_parts(
                data_w.as_ptr() as *const u8,
                data_w.len() * 2,
            )),
        );
        let _ = RegCloseKey(hkey);
        if err.0 != 0 {
            return Err(format!("RegSetValueExW failed ({})", err.0));
        }
        Ok(())
    }
}

fn reg_get_str(subkey: &str, value: &str) -> Option<String> {
    unsafe {
        let key = wide(subkey);
        let mut hkey = HKEY::default();
        let err = RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(key.as_ptr()), 0, KEY_READ, &mut hkey);
        if err.0 != 0 {
            return None;
        }
        let vname = wide(value);
        let mut ty = Default::default();
        let mut size = 0u32;
        let err = RegQueryValueExW(
            hkey,
            PCWSTR(vname.as_ptr()),
            None,
            Some(&mut ty),
            None,
            Some(&mut size),
        );
        if err.0 != 0 || size == 0 || size > 8192 {
            let _ = RegCloseKey(hkey);
            return None;
        }
        let mut buf = vec![0u8; size as usize];
        let err = RegQueryValueExW(
            hkey,
            PCWSTR(vname.as_ptr()),
            None,
            Some(&mut ty),
            Some(buf.as_mut_ptr()),
            Some(&mut size),
        );
        let _ = RegCloseKey(hkey);
        if err.0 != 0 {
            return None;
        }
        buf.truncate(size as usize);
        let words: Vec<u16> = buf
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        let s = String::from_utf16_lossy(&words);
        Some(s.trim_end_matches('\0').to_string())
    }
}

fn reg_delete_tree(subkey: &str) {
    unsafe {
        let key = wide(subkey);
        let err = RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR(key.as_ptr()));
        // ERROR_FILE_NOT_FOUND (2) means it was not there: fine.
        if err.0 != 0 && err.0 != 2 {
            eprintln!("warning: could not remove HKCU\\{subkey} ({})", err.0);
        }
    }
}

fn reg_delete_run_value() {
    unsafe {
        let key = wide(RUN_KEY);
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(key.as_ptr()), 0, KEY_SET_VALUE, &mut hkey).0
            == 0
        {
            let v = wide(RUN_VALUE);
            let _ = RegDeleteValueW(hkey, PCWSTR(v.as_ptr()));
            let _ = RegCloseKey(hkey);
        }
    }
}

// ---------------------------------------------------------------------------
// Commands
// ---------------------------------------------------------------------------

fn pack(args: &[String]) -> Result<(), String> {
    let mut stub = None;
    let mut out = None;
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--stub" => {
                i += 1;
                stub = args.get(i).cloned();
            }
            "--out" => {
                i += 1;
                out = args.get(i).cloned();
            }
            "--file" => {
                i += 1;
                let spec = args.get(i).ok_or("--file needs name=path")?;
                let (name, path) = spec.split_once('=').ok_or("--file needs name=path")?;
                if !safe_name(name) {
                    return Err(format!("bad payload name: {name}"));
                }
                if files.iter().any(|(n, _)| n == name) {
                    return Err(format!("duplicate payload name: {name}"));
                }
                let data = std::fs::read(path).map_err(|e| format!("read {path}: {e}"))?;
                files.push((name.to_string(), data));
            }
            other => return Err(format!("unknown pack option: {other}")),
        }
        i += 1;
    }
    let stub_path = stub.ok_or("pack needs --stub <exe>")?;
    let out_path = out.ok_or("pack needs --out <exe>")?;
    let stub_bytes = std::fs::read(&stub_path).map_err(|e| format!("read stub: {e}"))?;
    let stub_only = match split_payload(&stub_bytes)? {
        Some((s, _)) => s.to_vec(),
        None => stub_bytes,
    };
    let archive = encode_archive(&files)?;
    let mut enc = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::best());
    enc.write_all(&archive).map_err(|e| format!("deflate: {e}"))?;
    let comp = enc.finish().map_err(|e| format!("deflate: {e}"))?;
    let mut result = stub_only;
    result.extend_from_slice(&comp);
    result.extend_from_slice(&(comp.len() as u64).to_le_bytes());
    result.extend_from_slice(MAGIC);
    if let Some(parent) = Path::new(&out_path).parent() {
        if !parent.as_os_str().is_empty() {
            let _ = std::fs::create_dir_all(parent);
        }
    }
    std::fs::write(&out_path, &result).map_err(|e| format!("write {out_path}: {e}"))?;
    println!(
        "packed {} file(s): archive {} B, compressed {} B, installer {} B -> {}",
        files.len(),
        archive.len(),
        comp.len(),
        result.len(),
        out_path
    );
    Ok(())
}

struct InstallOpts {
    dir: PathBuf,
    no_registry: bool,
    shell_startup: bool,
    context_menu: bool,
    shortcut_dir: Option<PathBuf>,
    make_shortcut: bool,
}

fn install_from(source: &Path, o: &InstallOpts) -> Result<usize, String> {
    let dir = &o.dir;
    let files = read_payload_file(source)?;
    std::fs::create_dir_all(dir).map_err(|e| format!("create {}: {e}", dir.display()))?;
    for (name, data) in &files {
        let dst = dir.join(name);
        let tmp = dir.join(format!("{name}.coredir-part"));
        std::fs::write(&tmp, data).map_err(|e| format!("write {}: {e}", tmp.display()))?;
        // An update replaces a running app: its helpers may need a moment to
        // let go of the old exe, so retry the replace for up to 10 seconds.
        let mut replaced = false;
        let mut last_err = String::new();
        for attempt in 0..100 {
            if dst.exists() {
                if let Err(e) = std::fs::remove_file(&dst) {
                    last_err = format!("replace {}: {e}", dst.display());
                    std::thread::sleep(std::time::Duration::from_millis(100));
                    continue;
                }
            }
            match std::fs::rename(&tmp, &dst) {
                Ok(()) => {
                    replaced = true;
                    break;
                }
                Err(e) => {
                    last_err = format!("rename {}: {e}", dst.display());
                    if attempt < 99 {
                        std::thread::sleep(std::time::Duration::from_millis(100));
                    }
                }
            }
        }
        if !replaced {
            let _ = std::fs::remove_file(&tmp);
            return Err(last_err);
        }
    }
    let dir_s = dir.to_string_lossy().into_owned();
    let exe_s = dir.join("coredir.exe").to_string_lossy().into_owned();
    if !o.no_registry {
        reg_set_str(UNINSTALL_KEY, None, "CoreDir")?;
        reg_set_str(UNINSTALL_KEY, Some("DisplayVersion"), env!("CARGO_PKG_VERSION"))?;
        reg_set_str(UNINSTALL_KEY, Some("Publisher"), "CoreDir")?;
        reg_set_str(UNINSTALL_KEY, Some("InstallLocation"), &dir_s)?;
        reg_set_str(UNINSTALL_KEY, Some("DisplayIcon"), &format!("\"{exe_s}\",0"))?;
        reg_set_str(
            UNINSTALL_KEY,
            Some("UninstallString"),
            &format!("\"{}\" uninstall", dir.join("coredir-setup.exe").to_string_lossy()),
        )?;
        if o.shell_startup {
            let host = dir.join("coredir-shell.exe").to_string_lossy().into_owned();
            reg_set_str(RUN_KEY, Some(RUN_VALUE), &format!("\"{host}\" --start"))?;
        }
        if o.context_menu {
            reg_set_str(CONTEXT_KEY, None, "Open folder with CoreDir")?;
            reg_set_str(CONTEXT_KEY, Some("Icon"), &format!("\"{exe_s}\",0"))?;
            reg_set_str(&format!("{CONTEXT_KEY}\\command"), None, &format!("\"{exe_s}\" \"%1\""))?;
        }
    }
    if o.make_shortcut {
        let sc_dir = o.shortcut_dir.clone().or_else(default_shortcut_dir);
        match sc_dir {
            Some(d) => match create_shortcut(&d, &dir.join("coredir.exe")) {
                Ok(lnk) => println!("shortcut: {}", lnk.display()),
                Err(e) => eprintln!("warning: the Start Menu shortcut was not made: {e}"),
            },
            None => eprintln!("warning: no Start Menu folder found; no shortcut was made"),
        }
    }
    println!("installed {} file(s) into {}", files.len(), dir.display());
    Ok(files.len())
}

/// Wait for another process to exit (used by an update: the running app
/// closes itself, then the new files replace the old ones).
fn wait_for_pid(pid: u32, timeout_ms: u32) {
    unsafe {
        if let Ok(h) = OpenProcess(windows::Win32::System::Threading::PROCESS_SYNCHRONIZE, false, pid) {
            let _ = WaitForSingleObject(h, timeout_ms);
            let _ = CloseHandle(h);
        }
    }
}

fn install(args: &[String]) -> Result<(), String> {
    let mut dir: Option<PathBuf> = None;
    let mut no_registry = false;
    let mut shell_startup = false;
    let mut context_menu = false;
    let mut from: Option<PathBuf> = None;
    let mut shortcut_dir: Option<PathBuf> = None;
    let mut wait_pid: Option<u32> = None;
    let mut launch = false;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--dir" => {
                i += 1;
                dir = args.get(i).map(PathBuf::from);
            }
            "--no-registry" => no_registry = true,
            "--shell-startup" => shell_startup = true,
            "--context-menu" => context_menu = true,
            "--shortcut-dir" => {
                i += 1;
                shortcut_dir = args.get(i).map(PathBuf::from);
            }
            "--from" => {
                i += 1;
                from = args.get(i).map(PathBuf::from);
            }
            "--wait-pid" => {
                i += 1;
                wait_pid = args.get(i).and_then(|s| s.parse().ok());
                if wait_pid.is_none() {
                    return Err("--wait-pid needs a process id".into());
                }
            }
            "--launch" => launch = true,
            other => return Err(format!("unknown install option: {other}")),
        }
        i += 1;
    }
    let source = match from {
        Some(p) => p,
        None => std::env::current_exe().map_err(|e| format!("current exe: {e}"))?,
    };
    if let Some(pid) = wait_pid {
        wait_for_pid(pid, 30_000);
    }
    // `--no-registry` keeps the install self-contained: only an explicit
    // `--shortcut-dir` writes a shortcut then.
    let make_shortcut = !no_registry || shortcut_dir.is_some();
    let opts = InstallOpts {
        dir: dir.unwrap_or_else(default_install_dir),
        no_registry,
        shell_startup,
        context_menu,
        shortcut_dir,
        make_shortcut,
    };
    install_from(&source, &opts)?;
    if launch {
        // Update handoff: start the new version after its files are in place.
        let exe = opts.dir.join("coredir.exe");
        if exe.exists() {
            let mut c = Command::new(&exe);
            c.current_dir(&opts.dir);
            c.spawn().map_err(|e| format!("start {}: {e}", exe.display()))?;
        }
    }
    Ok(())
}

fn stop_shell_in(dir: &Path) {
    let shell = dir.join("coredir-shell.exe");
    if shell.exists() {
        let _ = Command::new(&shell).arg("--stop").output();
    }
}

fn remove_tree_contents(dir: &Path) -> Vec<String> {
    let mut warnings = Vec::new();
    let Ok(rd) = std::fs::read_dir(dir) else { return warnings };
    for e in rd.flatten() {
        let p = e.path();
        let res = if p.is_dir() {
            std::fs::remove_dir_all(&p)
        } else {
            std::fs::remove_file(&p)
        };
        if let Err(err) = res {
            warnings.push(format!("could not remove {}: {err}", p.display()));
        }
    }
    let mut removed = false;
    let mut last_err = String::new();
    for _ in 0..12 {
        match std::fs::remove_dir(dir) {
            Ok(()) => {
                removed = true;
                break;
            }
            Err(err) => {
                last_err = err.to_string();
                if !dir.exists() {
                    removed = true;
                    break;
                }
                // A just-exited process or the caller's working folder can
                // hold the directory for a moment: wait and try again.
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
        }
    }
    if !removed && dir.exists() {
        warnings.push(format!("could not remove folder {}: {last_err}", dir.display()));
    }
    warnings
}

fn remove_data(override_dir: Option<&Path>) {
    match override_dir {
        Some(d) => {
            for w in remove_tree_contents(d) {
                eprintln!("warning: {w}");
            }
        }
        None => {
            for d in user_data_dirs() {
                if d.exists() {
                    for w in remove_tree_contents(&d) {
                        eprintln!("warning: {w}");
                    }
                }
            }
        }
    }
}

fn self_delete_later(exe: &Path) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let _ = Command::new("cmd.exe")
            .args([
                "/C",
                "ping",
                "-n",
                "2",
                "127.0.0.1",
                ">nul",
                "&",
                "del",
                "/f",
                "/q",
                &exe.to_string_lossy(),
            ])
            .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
            .spawn();
    }
}

fn ask_keep_data() -> bool {
    unsafe {
        let text = wide("Keep your CoreDir user data (settings, history, versions, Delete Vault)?");
        let cap = wide("Uninstall CoreDir");
        MessageBoxW(
            HWND::default(),
            PCWSTR(text.as_ptr()),
            PCWSTR(cap.as_ptr()),
            MB_YESNO | MB_DEFBUTTON1,
        ) == IDYES
    }
}

fn ask_delete_data() -> bool {
    unsafe {
        let text = wide("Delete all CoreDir user data too? This cannot be undone.");
        let cap = wide("Uninstall CoreDir");
        MessageBoxW(
            HWND::default(),
            PCWSTR(text.as_ptr()),
            PCWSTR(cap.as_ptr()),
            MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2,
        ) == IDYES
    }
}

fn finish_uninstall(dir: &Path, delete_data: bool, data_dir: Option<&Path>) -> Result<(), String> {
    let warnings = remove_tree_contents(dir);
    if delete_data {
        remove_data(data_dir);
    }
    for w in &warnings {
        eprintln!("warning: {w}");
    }
    if warnings.is_empty() {
        println!("uninstalled CoreDir from {}", dir.display());
    } else {
        println!("uninstall finished with {} warning(s)", warnings.len());
    }
    Ok(())
}

fn uninstall(args: &[String]) -> Result<(), String> {
    let mut dir: Option<PathBuf> = None;
    let mut no_registry = false;
    let mut delete_data = false;
    let mut yes = false;
    let mut data_dir: Option<PathBuf> = None;
    let mut shortcut_dir: Option<PathBuf> = None;
    let mut finish = false;
    let mut wait_pid: Option<u32> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--dir" => {
                i += 1;
                dir = args.get(i).map(PathBuf::from);
            }
            "--no-registry" => no_registry = true,
            "--delete-data" => delete_data = true,
            "--yes" => yes = true,
            "--data-dir" => {
                i += 1;
                data_dir = args.get(i).map(PathBuf::from);
            }
            "--shortcut-dir" => {
                i += 1;
                shortcut_dir = args.get(i).map(PathBuf::from);
            }
            "--finish" => finish = true,
            "--wait-pid" => {
                i += 1;
                wait_pid = args.get(i).and_then(|s| s.parse().ok());
            }
            other => return Err(format!("unknown uninstall option: {other}")),
        }
        i += 1;
    }
    let me = std::env::current_exe().map_err(|e| format!("current exe: {e}"))?;
    if finish {
        // Leave the caller's folder so the install folder is not held open as
        // the working directory of this copy.
        let _ = std::env::set_current_dir(std::env::temp_dir());
        if let Some(pid) = wait_pid {
            unsafe {
                if let Ok(h) = OpenProcess(
                    windows::Win32::System::Threading::PROCESS_SYNCHRONIZE,
                    false,
                    pid,
                ) {
                    let _ = WaitForSingleObject(h, 10_000);
                    let _ = CloseHandle(h);
                }
            }
        }
        let dir = dir.ok_or("--finish needs --dir")?;
        finish_uninstall(&dir, delete_data, data_dir.as_deref())?;
        self_delete_later(&me);
        return Ok(());
    }

    let dir = match dir {
        Some(d) => d,
        None if no_registry => default_install_dir(),
        None => reg_get_str(UNINSTALL_KEY, "InstallLocation")
            .map(PathBuf::from)
            .unwrap_or_else(default_install_dir),
    };
    stop_shell_in(&dir);
    if !no_registry {
        reg_delete_run_value();
        reg_delete_tree(UNINSTALL_KEY);
        reg_delete_tree(CONTEXT_KEY);
    }
    if !no_registry || shortcut_dir.is_some() {
        if let Some(sd) = shortcut_dir.clone().or_else(default_shortcut_dir) {
            remove_shortcut(&sd);
        }
    }
    if !yes {
        let keep = ask_keep_data();
        if !keep {
            delete_data = ask_delete_data();
        }
    }
    // Running from the install folder: hand off to a copy in TEMP so the
    // install folder (this exe included) can be removed.
    if norm_path(&me).starts_with(&(norm_path(&dir) + "\\")) && me.parent().map(|p| norm_path(p)) == Some(norm_path(&dir)) {
        let tmp = std::env::temp_dir().join(format!("coredir-setup-remove-{}.exe", std::process::id()));
        std::fs::copy(&me, &tmp).map_err(|e| format!("copy uninstaller: {e}"))?;
        let mut c = Command::new(&tmp);
        c.arg("uninstall").arg("--finish").arg("--dir").arg(&dir);
        c.arg("--wait-pid").arg(std::process::id().to_string());
        if delete_data {
            c.arg("--delete-data");
        }
        if let Some(d) = &data_dir {
            c.arg("--data-dir").arg(d);
        }
        c.spawn().map_err(|e| format!("start uninstall copy: {e}"))?;
        println!("uninstalling CoreDir; the install folder is removed in a moment");
        return Ok(());
    }
    finish_uninstall(&dir, delete_data, data_dir.as_deref())
}

fn ask(text: &str, caption: &str, style: MESSAGEBOX_STYLE) -> bool {
    let t = wide(text);
    let c = wide(caption);
    unsafe {
        MessageBoxW(HWND::default(), PCWSTR(t.as_ptr()), PCWSTR(c.as_ptr()), style) == IDYES
    }
}

fn show_info(text: &str, caption: &str, style: MESSAGEBOX_STYLE) {
    let t = wide(text);
    let c = wide(caption);
    unsafe {
        let _ = MessageBoxW(HWND::default(), PCWSTR(t.as_ptr()), PCWSTR(c.as_ptr()), style);
    }
}

/// Hide the console window when this program owns it (double-click launch).
fn hide_own_console() {
    unsafe {
        use windows::Win32::System::Console::{GetConsoleProcessList, GetConsoleWindow};
        let mut list = [0u32; 2];
        if GetConsoleProcessList(&mut list) == 1 {
            let hwnd = GetConsoleWindow();
            if !hwnd.0.is_null() {
                let _ = ShowWindow(hwnd, SW_HIDE);
            }
        }
    }
}

/// Double-click install: a small message-box wizard that uses the same steps
/// as `install` (default folder, HKCU uninstall entry, Start Menu shortcut,
/// optional folder right-click entry). Shell mode startup is not offered.
fn wizard() -> Result<(), String> {
    hide_own_console();
    let cap = "CoreDir Setup";
    let dir = default_install_dir();
    if !ask(
        &format!(
            "Install CoreDir for this user?\n\nCoreDir will be installed in:\n{}\n\nNo administrator rights are needed. An uninstaller entry is added to Windows Settings > Apps.",
            dir.display()
        ),
        cap,
        MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON1,
    ) {
        return Ok(());
    }
    let context_menu = ask(
        "Add \"Open folder with CoreDir\" to the right-click menu of folders?",
        cap,
        MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON1,
    );
    let me = std::env::current_exe().map_err(|e| format!("current exe: {e}"))?;
    let opts = InstallOpts {
        dir: dir.clone(),
        no_registry: false,
        shell_startup: false,
        context_menu,
        shortcut_dir: None,
        make_shortcut: true,
    };
    match install_from(&me, &opts) {
        Ok(_) => {
            let sc = default_shortcut_dir().map(|d| d.join("CoreDir.lnk"));
            let sc_line = match &sc {
                Some(p) if p.exists() => "Start menu shortcut: CoreDir\n\n".to_string(),
                _ => String::new(),
            };
            show_info(
                &format!(
                    "CoreDir is installed.\n\n{sc_line}Start it from the Start menu or from:\n{}\n\nTo remove CoreDir later, use Settings > Apps > CoreDir.",
                    dir.join("coredir.exe").display()
                ),
                cap,
                MB_OK | MB_ICONINFORMATION,
            );
            Ok(())
        }
        Err(e) => {
            show_info(&format!("CoreDir could not be installed.\n\n{e}"), cap, MB_OK | MB_ICONERROR);
            Err(e)
        }
    }
}

fn info(path: &Path) -> Result<(), String> {
    let files = read_payload_file(path)?;
    println!("{}: {} file(s)", path.display(), files.len());
    let mut total = 0usize;
    for (name, data) in &files {
        println!("  {name:28} {:>10} B", data.len());
        total += data.len();
    }
    println!("  total raw {total} B");
    Ok(())
}

fn usage() {
    println!(
        "coredir-setup — CoreDir per-user installer, packer and uninstaller\n\
         Usage:\n\
         \x20 coredir-setup pack --stub <setup.exe> --out <CoreDirSetup.exe> --file name=path ...\n\
         \x20 coredir-setup install [--dir <folder>] [--from <setup.exe>] [--no-registry]\n\
         \x20                     [--shell-startup] [--context-menu] [--shortcut-dir <folder>]\n\
         \x20                     [--wait-pid <pid>] [--launch]\n\
         \x20 coredir-setup uninstall [--dir <folder>] [--yes] [--delete-data] [--data-dir <folder>]\n\
         \x20                     [--no-registry] [--shortcut-dir <folder>]\n\
         \x20 coredir-setup info [<setup.exe>]\n\
         \x20 coredir-setup                  (no arguments) opens the install wizard\n\
         No admin rights are needed. The registry is used only under HKEY_CURRENT_USER\n\
         (uninstall entry, optional shell startup and folder menu) and not at all with\n\
         --no-registry. A Start Menu shortcut is made by the wizard and by a normal\n\
         install; --shortcut-dir redirects it. User data is kept unless the user\n\
         asks to delete it. --wait-pid waits for that process to exit before the\n\
         files are replaced (in-app updates), --launch starts <dir>\\coredir.exe\n\
         after the install."
    );
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let res = match args.first().map(|s| s.as_str()) {
        Some("pack") => pack(&args[1..]),
        Some("install") => install(&args[1..]),
        Some("uninstall") => uninstall(&args[1..]),
        Some("info") => {
            let p = args
                .get(1)
                .map(PathBuf::from)
                .or_else(|| std::env::current_exe().ok())
                .unwrap_or_default();
            info(&p)
        }
        None => wizard(),
        Some("--help") | Some("-h") => {
            usage();
            Ok(())
        }
        Some(other) => Err(format!("unknown command: {other}")),
    };
    if let Err(e) = res {
        eprintln!("error: {e}");
        // An in-app update starts the setup without a console: show failures.
        // Usage errors (a bad option value) stay on stderr and never open a
        // modal box, so scripted callers and tests see the exit code at once.
        let update_mode = args.first().map(|s| s.as_str()) == Some("install")
            && args.iter().any(|a| a == "--wait-pid" || a == "--launch");
        let usage_error = e.starts_with("--wait-pid") || e.starts_with("unknown install option") || e.contains("needs a value");
        if update_mode && !usage_error {
            show_info(
                &format!("CoreDir could not be updated: {e}"),
                "CoreDir update",
                MB_OK | MB_ICONERROR,
            );
        }
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn archive_roundtrip_and_name_rules() {
        let files = vec![
            ("coredir.exe".to_string(), vec![1u8, 2, 3]),
            ("coredir-shell.exe".to_string(), vec![]),
        ];
        let raw = encode_archive(&files).unwrap();
        let back = decode_archive(&raw).unwrap();
        assert_eq!(back, files);
        assert!(!safe_name("../evil.exe"));
        assert!(!safe_name("sub\\x.exe"));
        assert!(!safe_name("a/b"));
        assert!(!safe_name("C:x.exe"));
        assert!(safe_name("coredir-contentd.exe"));
        let mut bad = encode_archive(&[("ok.exe".into(), vec![1])]).unwrap();
        // Corrupt the name of the first entry to a path.
        bad[2] = b'.';
        bad[3] = b'.';
        assert!(decode_archive(&bad).is_err());
    }

    #[test]
    fn payload_trailer_roundtrip() {
        let raw = encode_archive(&[("x.exe".into(), vec![9u8; 1000])]).unwrap();
        let mut enc = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::best());
        enc.write_all(&raw).unwrap();
        let comp = enc.finish().unwrap();
        let mut exe = b"MZstub".to_vec();
        exe.extend_from_slice(&comp);
        exe.extend_from_slice(&(comp.len() as u64).to_le_bytes());
        exe.extend_from_slice(MAGIC);
        let (stub, c) = split_payload(&exe).unwrap().unwrap();
        assert_eq!(stub, b"MZstub");
        let files = inflate_payload(c).unwrap();
        assert_eq!(files[0].0, "x.exe");
        assert_eq!(files[0].1.len(), 1000);
    }
}
