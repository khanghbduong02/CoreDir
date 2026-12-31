//! PC information collected once per bench run (CPU, RAM, OS, disk, versions)
//! through a small PowerShell script. The PC string goes into every CSV row.

use serde::Deserialize;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Deserialize, Clone, Debug, Default)]
pub struct SystemInfo {
    #[serde(default)]
    pub cpu: String,
    #[serde(default)]
    pub cores: u32,
    #[serde(default)]
    pub logical: u32,
    #[serde(default)]
    pub ram_gb: f64,
    #[serde(default)]
    pub os_name: String,
    #[serde(default)]
    pub os_build: String,
    #[serde(default)]
    pub disks: Vec<String>,
    #[serde(default)]
    pub explorer_version: String,
    #[serde(default)]
    pub locale: String,
    #[serde(default)]
    #[allow(dead_code)]
    pub powershell: String,
}

impl SystemInfo {
    /// Compact one-line PC description for CSV and reports.
    pub fn pc_string(&self) -> String {
        let disks = if self.disks.is_empty() {
            "disk ?".to_string()
        } else {
            self.disks.join(" + ")
        };
        format!(
            "{} ({}/{} threads), {:.0} GB RAM, {}, {}, {}, {}",
            self.cpu.trim(),
            self.cores,
            self.logical,
            self.ram_gb,
            disks,
            self.os_name.trim(),
            self.os_build.trim(),
            self.locale
        )
    }
}

/// Directory that holds the helper PowerShell scripts.
pub fn scripts_dir() -> PathBuf {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR")).join("scripts");
    if manifest.is_dir() {
        return manifest;
    }
    let rel = Path::new("tools/bench/scripts").to_path_buf();
    rel
}

pub fn run_powershell(script: &Path, args: &[String]) -> Result<String, String> {
    let mut cmd = Command::new("powershell.exe");
    cmd.args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File"])
        .arg(script)
        .args(args);
    let out = cmd.output().map_err(|e| format!("start powershell: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(format!(
            "powershell {} failed ({}): {}",
            script.display(),
            out.status,
            err.trim()
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

pub fn collect() -> Result<SystemInfo, String> {
    let script = scripts_dir().join("system-info.ps1");
    let text = run_powershell(&script, &[])?;
    let line = text.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("");
    serde_json::from_str::<SystemInfo>(line)
        .map_err(|e| format!("parse system-info JSON: {e}; output was: {line}"))
}
