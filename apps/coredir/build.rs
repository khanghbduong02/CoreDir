//! Build script: compile the app icon resource (`resources/coredir.rc`) with
//! GNU windres and link it into coredir.exe, so Explorer, the taskbar and the
//! title bar show the CoreDir logo. If windres is not on PATH the build still
//! succeeds and the window falls back to the default icon.

use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=resources/coredir.rc");
    println!("cargo:rerun-if-changed=resources/coredir.ico");
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let out = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR"));
    let res = manifest.join("resources");
    let obj = out.join("coredir-icon.o");
    let arch = std::env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();
    let target = match arch.as_str() {
        "x86_64" => Some("pe-x86-64"),
        "x86" => Some("pe-i386"),
        "aarch64" => Some("pe-aarch64"),
        _ => None,
    };
    let Some(target) = target else {
        println!("cargo:warning=no windres target for architecture {arch}; coredir.exe has no embedded icon");
        return;
    };
    let status = Command::new("windres")
        .arg("--input")
        .arg(res.join("coredir.rc"))
        .arg("--output")
        .arg(&obj)
        .arg("--output-format=coff")
        .arg(format!("--target={target}"))
        .arg("--include-dir")
        .arg(&res)
        .status();
    match status {
        Ok(s) if s.success() && obj.exists() => {
            println!("cargo:rustc-link-arg-bins={}", obj.display());
        }
        Ok(s) => {
            println!("cargo:warning=windres exited with {s}; coredir.exe has no embedded icon");
        }
        Err(e) => {
            println!("cargo:warning=windres not found ({e}); coredir.exe has no embedded icon");
        }
    }
}
