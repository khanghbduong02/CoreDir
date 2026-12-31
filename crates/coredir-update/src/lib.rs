//! CoreDir auto-update engine.
//!
//! A plain JSON manifest names the newest version, its installer URL, the
//! installer SHA-256 and the release notes:
//!
//! ```json
//! { "version": "1.0.0", "url": "https://example.com/CoreDirSetup-x64.exe",
//!   "sha256": "…64 hex…", "notes": "…", "published": "2026-12-31" }
//! ```
//!
//! The state file keeps the last check time, the skipped version and the
//! downloaded installer. The engine checks at most once a day, offers newer
//! versions unless skipped, downloads to a `.part` file, checks SHA-256 and
//! renames it into place. The app wiring (check on start, install on exit,
//! release-notes window) is not done yet; `coredir-update` exposes the engine
//! for it and as a command-line tool.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// Seconds between automatic checks (one day).
pub const CHECK_INTERVAL_SECS: u64 = 86_400;
/// Limit for a manifest download (1 MiB).
pub const MANIFEST_MAX_BYTES: usize = 1024 * 1024;
/// Limit for an installer download (64 MiB).
pub const INSTALLER_MAX_BYTES: usize = 64 * 1024 * 1024;

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
pub struct Manifest {
    pub version: String,
    pub url: String,
    #[serde(default)]
    pub sha256: String,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub published: String,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct UpdateState {
    #[serde(default)]
    pub last_check_unix: u64,
    #[serde(default)]
    pub skipped_version: Option<String>,
    #[serde(default)]
    pub downloaded_version: Option<String>,
    #[serde(default)]
    pub downloaded_path: Option<String>,
    /// SHA-256 of the downloaded installer (checked again before an install).
    #[serde(default)]
    pub downloaded_sha256: Option<String>,
    #[serde(default)]
    pub notes: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CheckStatus {
    Available,
    UpToDate,
    Skipped,
    NotDue,
}

#[derive(Debug, Clone)]
pub struct CheckResult {
    pub status: CheckStatus,
    pub manifest: Manifest,
}

impl CheckResult {
    pub fn as_json(&self) -> String {
        let status = match self.status {
            CheckStatus::Available => "available",
            CheckStatus::UpToDate => "up-to-date",
            CheckStatus::Skipped => "skipped",
            CheckStatus::NotDue => "not-due",
        };
        serde_json::json!({
            "status": status,
            "version": self.manifest.version,
            "url": self.manifest.url,
            "notes": self.manifest.notes,
            "published": self.manifest.published,
        })
        .to_string()
    }
}

pub fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Compare dotted versions such as `1.10.0` and `1.9.3`. A trailing suffix
/// after `-` or `+` is ignored; missing parts count as 0.
pub fn cmp_version(a: &str, b: &str) -> std::cmp::Ordering {
    fn parts(v: &str) -> Vec<u64> {
        let core = v.trim().trim_start_matches('v');
        let core = core.split(['-', '+']).next().unwrap_or(core);
        core.split('.')
            .map(|p| {
                let digits: String = p.chars().take_while(|c| c.is_ascii_digit()).collect();
                digits.parse::<u64>().unwrap_or(0)
            })
            .collect()
    }
    let (pa, pb) = (parts(a), parts(b));
    for i in 0..pa.len().max(pb.len()) {
        let x = pa.get(i).copied().unwrap_or(0);
        let y = pb.get(i).copied().unwrap_or(0);
        if x != y {
            return x.cmp(&y);
        }
    }
    std::cmp::Ordering::Equal
}

pub fn parse_manifest(text: &str) -> Result<Manifest, String> {
    let m: Manifest = serde_json::from_str(text).map_err(|e| format!("bad manifest: {e}"))?;
    if m.version.trim().is_empty() {
        return Err("manifest has no version".into());
    }
    if m.url.trim().is_empty() {
        return Err("manifest has no url".into());
    }
    Ok(m)
}

/// Decide whether an automatic check is due.
pub fn check_due(now: u64, state: &UpdateState) -> bool {
    state.last_check_unix == 0 || now.saturating_sub(state.last_check_unix) >= CHECK_INTERVAL_SECS
}

/// Evaluate a manifest against the current version and the saved state.
/// `due` is false only when an automatic check is not yet due.
pub fn evaluate(
    manifest: &Manifest,
    current: &str,
    state: &UpdateState,
    due: bool,
) -> CheckResult {
    let status = if !due {
        CheckStatus::NotDue
    } else if cmp_version(&manifest.version, current) != std::cmp::Ordering::Greater {
        CheckStatus::UpToDate
    } else if state.skipped_version.as_deref() == Some(manifest.version.as_str()) {
        CheckStatus::Skipped
    } else {
        CheckStatus::Available
    };
    CheckResult { status, manifest: manifest.clone() }
}

pub fn load_state(path: &Path) -> UpdateState {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

pub fn save_state(path: &Path, state: &UpdateState) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(|e| format!("create {}: {e}", parent.display()))?;
        }
    }
    let text = serde_json::to_string_pretty(state).map_err(|e| format!("state json: {e}"))?;
    let tmp = path.with_extension("json.part");
    std::fs::write(&tmp, text).map_err(|e| format!("write {}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, path).map_err(|e| format!("rename state: {e}"))?;
    Ok(())
}

/// Record a completed check and return whether the version is newer.
pub fn mark_checked(state: &mut UpdateState, now: u64) {
    state.last_check_unix = now;
}

pub fn skip_version(state: &mut UpdateState, version: &str) {
    state.skipped_version = Some(version.to_string());
}

// ---------------------------------------------------------------------------
// SHA-256
// ---------------------------------------------------------------------------

const K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
    0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
    0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
    0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
    0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
    0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
    0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
    0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
    0xc67178f2,
];

pub fn sha256_hex(data: &[u8]) -> String {
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let mut msg = data.to_vec();
    let bit_len = (data.len() as u64).wrapping_mul(8);
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());
    for chunk in msg.chunks_exact(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let mut a = h;
        for i in 0..64 {
            let s1 = a[4].rotate_right(6) ^ a[4].rotate_right(11) ^ a[4].rotate_right(25);
            let ch = (a[4] & a[5]) ^ ((!a[4]) & a[6]);
            let t1 = a[7]
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a[0].rotate_right(2) ^ a[0].rotate_right(13) ^ a[0].rotate_right(22);
            let maj = (a[0] & a[1]) ^ (a[0] & a[2]) ^ (a[1] & a[2]);
            let t2 = s0.wrapping_add(maj);
            a[7] = a[6];
            a[6] = a[5];
            a[5] = a[4];
            a[4] = a[3].wrapping_add(t1);
            a[3] = a[2];
            a[2] = a[1];
            a[1] = a[0];
            a[0] = t1.wrapping_add(t2);
        }
        for i in 0..8 {
            h[i] = h[i].wrapping_add(a[i]);
        }
    }
    let mut s = String::new();
    for x in h {
        s.push_str(&format!("{x:08x}"));
    }
    s
}

// ---------------------------------------------------------------------------
// Fetch (file path or HTTP/HTTPS through WinHTTP)
// ---------------------------------------------------------------------------

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn http_get(url: &str, max_bytes: usize) -> Result<Vec<u8>, String> {
    use windows::core::PCWSTR;
    use windows::Win32::Networking::WinHttp::*;
    let (secure, rest) = if let Some(r) = url.strip_prefix("https://") {
        (true, r)
    } else if let Some(r) = url.strip_prefix("http://") {
        (false, r)
    } else {
        return Err(format!("not an http(s) URL: {url}"));
    };
    let (hostport, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    let (host, port) = match hostport.rsplit_once(':') {
        Some((h, p)) if p.chars().all(|c| c.is_ascii_digit()) && !p.is_empty() => {
            (h, p.parse::<u16>().unwrap_or(if secure { 443 } else { 80 }))
        }
        _ => (hostport, if secure { 443 } else { 80 }),
    };
    if host.is_empty() {
        return Err(format!("URL has no host: {url}"));
    }
    let agent = wide("CoreDir-Updater/1");
    let whost = wide(host);
    let wpath = wide(path);
    let verb = wide("GET");
    unsafe {
        let session = WinHttpOpen(
            PCWSTR(agent.as_ptr()),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        );
        if session.is_null() {
            return Err("WinHttpOpen failed".into());
        }
        let connect = WinHttpConnect(session, PCWSTR(whost.as_ptr()), port, 0);
        if connect.is_null() {
            let _ = WinHttpCloseHandle(session);
            return Err("WinHttpConnect failed".into());
        }
        let flags = if secure { WINHTTP_FLAG_SECURE } else { WINHTTP_OPEN_REQUEST_FLAGS(0) };
        let request = WinHttpOpenRequest(
            connect,
            PCWSTR(verb.as_ptr()),
            PCWSTR(wpath.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            flags,
        );
        if request.is_null() {
            let _ = WinHttpCloseHandle(connect);
            let _ = WinHttpCloseHandle(session);
            return Err("WinHttpOpenRequest failed".into());
        }
        let result = (|| -> Result<Vec<u8>, String> {
            WinHttpSendRequest(request, None, None, 0, 0, 0)
                .map_err(|e| format!("WinHttpSendRequest: {e}"))?;
            WinHttpReceiveResponse(request, std::ptr::null_mut())
                .map_err(|e| format!("WinHttpReceiveResponse: {e}"))?;
            let mut code: u32 = 0;
            let mut len: u32 = 4;
            let mut index: u32 = 0;
            let _ = WinHttpQueryHeaders(
                request,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                PCWSTR::null(),
                Some(&mut code as *mut u32 as *mut core::ffi::c_void),
                &mut len,
                &mut index,
            );
            if code != 200 {
                return Err(format!("HTTP status {code} for {url}"));
            }
            let mut out = Vec::new();
            let mut buf = vec![0u8; 64 * 1024];
            loop {
                let mut got: u32 = 0;
                WinHttpReadData(
                    request,
                    buf.as_mut_ptr() as *mut core::ffi::c_void,
                    buf.len() as u32,
                    &mut got,
                )
                .map_err(|e| format!("WinHttpReadData: {e}"))?;
                if got == 0 {
                    break;
                }
                out.extend_from_slice(&buf[..got as usize]);
                if out.len() > max_bytes {
                    return Err(format!("download is larger than {max_bytes} bytes"));
                }
            }
            Ok(out)
        })();
        let _ = WinHttpCloseHandle(request);
        let _ = WinHttpCloseHandle(connect);
        let _ = WinHttpCloseHandle(session);
        result
    }
}

/// Read a URL or a local file (relative to `base_dir` when given).
pub fn fetch(source: &str, base_dir: Option<&Path>, max_bytes: usize) -> Result<Vec<u8>, String> {
    if source.starts_with("http://") || source.starts_with("https://") {
        return http_get(source, max_bytes);
    }
    let p = Path::new(source);
    let full: PathBuf = if p.is_absolute() || base_dir.is_none() {
        p.to_path_buf()
    } else {
        base_dir.unwrap().join(p)
    };
    let md = std::fs::metadata(&full).map_err(|e| format!("read {}: {e}", full.display()))?;
    if md.len() as usize > max_bytes {
        return Err(format!("{} is larger than {max_bytes} bytes", full.display()));
    }
    std::fs::read(&full).map_err(|e| format!("read {}: {e}", full.display()))
}

/// Load a manifest from a URL, a file path or a path relative to `manifest`.
pub fn fetch_manifest(source: &str) -> Result<Manifest, String> {
    let bytes = fetch(source, None, MANIFEST_MAX_BYTES)?;
    let text = String::from_utf8(bytes).map_err(|_| "manifest is not UTF-8".to_string())?;
    parse_manifest(&text)
}

/// Download the installer into `dest_dir`, check its SHA-256 and return the
/// final path. The URL may be absolute or relative to `manifest_source`.
pub fn download_installer(
    manifest: &Manifest,
    manifest_source: &str,
    dest_dir: &Path,
) -> Result<PathBuf, String> {
    let base = Path::new(manifest_source).parent();
    let bytes = fetch(&manifest.url, base, INSTALLER_MAX_BYTES)?;
    if !manifest.sha256.trim().is_empty() {
        let got = sha256_hex(&bytes);
        if !got.eq_ignore_ascii_case(manifest.sha256.trim()) {
            return Err(format!(
                "installer SHA-256 mismatch: expected {}, got {}",
                manifest.sha256, got
            ));
        }
    }
    std::fs::create_dir_all(dest_dir).map_err(|e| format!("create {}: {e}", dest_dir.display()))?;
    let safe_ver: String = manifest
        .version
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '.' || c == '-' { c } else { '_' })
        .collect();
    let name = format!("CoreDirSetup-{safe_ver}.exe");
    let final_path = dest_dir.join(&name);
    let part = dest_dir.join(format!("{name}.part"));
    std::fs::write(&part, &bytes).map_err(|e| format!("write {}: {e}", part.display()))?;
    if final_path.exists() {
        let _ = std::fs::remove_file(&final_path);
    }
    std::fs::rename(&part, &final_path).map_err(|e| format!("rename installer: {e}"))?;
    Ok(final_path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_compare_numerically() {
        use std::cmp::Ordering::*;
        assert_eq!(cmp_version("1.10.0", "1.9.3"), Greater);
        assert_eq!(cmp_version("1.0.0", "1.0"), Equal);
        assert_eq!(cmp_version("2.0.0-beta", "1.9.9"), Greater);
        assert_eq!(cmp_version("1.0.0", "1.0.0"), Equal);
        assert_eq!(cmp_version("1.0.1", "1.0.0"), Greater);
        assert_eq!(cmp_version("0.9.9", "1.0.0"), Less);
    }

    #[test]
    fn manifest_and_state_flow() {
        let dir = std::env::temp_dir().join(format!(
            "coredir-update-test-{}-{}",
            std::process::id(),
            now_unix()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let state_path = dir.join("update-state.json");
        let m = parse_manifest(
            r#"{"version":"1.2.0","url":"https://example.com/CoreDirSetup.exe","sha256":"","notes":"Faster search"}"#,
        )
        .unwrap();
        assert_eq!(m.version, "1.2.0");
        let mut st = load_state(&state_path);
        assert!(check_due(1000, &st));
        // Automatic check not due right after a check.
        mark_checked(&mut st, 1000);
        let r = evaluate(&m, "1.0.0", &st, check_due(2000, &st));
        assert_eq!(r.status, CheckStatus::NotDue);
        // A day later it is due and the newer version is offered.
        let r = evaluate(&m, "1.0.0", &st, check_due(1000 + CHECK_INTERVAL_SECS, &st));
        assert_eq!(r.status, CheckStatus::Available);
        assert!(r.as_json().contains("\"available\""));
        // Same or newer current version: up to date.
        let r = evaluate(&m, "1.2.0", &st, true);
        assert_eq!(r.status, CheckStatus::UpToDate);
        // Skipping this version hides it.
        skip_version(&mut st, "1.2.0");
        let r = evaluate(&m, "1.0.0", &st, true);
        assert_eq!(r.status, CheckStatus::Skipped);
        save_state(&state_path, &st).unwrap();
        let back = load_state(&state_path);
        assert_eq!(back.skipped_version.as_deref(), Some("1.2.0"));
        assert_eq!(back.last_check_unix, 1000);
        // Bad manifests are rejected.
        assert!(parse_manifest(r#"{"url":"x"}"#).is_err());
        assert!(parse_manifest(r#"{"version":"1.0.0"}"#).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sha256_known_vectors() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn download_checks_hash_and_renames() {
        let dir = std::env::temp_dir().join(format!(
            "coredir-update-dl-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let payload = b"MZ fake installer bytes".to_vec();
        let file = dir.join("CoreDirSetup-x64.exe");
        std::fs::write(&file, &payload).unwrap();
        let manifest = Manifest {
            version: "1.0.0".into(),
            url: "CoreDirSetup-x64.exe".into(),
            sha256: sha256_hex(&payload),
            notes: String::new(),
            published: String::new(),
        };
        let manifest_path = dir.join("manifest.json");
        let dest = dir.join("downloads");
        let p = download_installer(&manifest, &manifest_path.to_string_lossy(), &dest).unwrap();
        assert_eq!(std::fs::read(&p).unwrap(), payload);
        assert!(p.ends_with("CoreDirSetup-1.0.0.exe"));
        let mut bad = manifest.clone();
        bad.sha256 = "00".repeat(32);
        assert!(download_installer(&bad, &manifest_path.to_string_lossy(), &dest).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
