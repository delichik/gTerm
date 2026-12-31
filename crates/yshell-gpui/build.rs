//! Embed Windows version metadata and icons into `gterm-ui.exe`.
//!
//! Resource ID 1 is the UI executable's role icon (`gterm-ui.ico`, shown by
//! Explorer / Task Manager). GPUI's Windows platform loads resource ID 2 as
//! the runtime window/taskbar icon (`gterm.ico`, the main application icon).

use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=../../assets/icons/gterm-ui.ico");
    println!("cargo:rerun-if-changed=../../assets/icons/gterm.ico");
    println!("cargo:rerun-if-changed=../../.git/HEAD");
    println!("cargo:rerun-if-changed=../../.git/refs/heads");
    println!("cargo:rerun-if-env-changed=YSHELL_RELEASE_VERSION");

    let version = resolve_display_version();
    embed_windows_version_info(&version);

    // Match the Host's Windows stack reserve: the Shell does deeply recursive
    // UI / terminal layout work on the main thread, and MSVC defaults it to
    // ~1 MB (windows-gnu also gets the 1 MB default).
    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        let target_env = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
        if target_env == "msvc" {
            println!("cargo:rustc-link-arg=/STACK:16777216");
        } else {
            println!("cargo:rustc-link-arg=-Wl,--stack,16777216");
        }
    }
}

/// Same labeling as `xtask dist`: release env, else `0.0.0-dev.<short-sha>`,
/// else crate version. Keeps Explorer / Task Manager aligned with artifact
/// names.
fn resolve_display_version() -> String {
    if let Ok(version) = std::env::var("YSHELL_RELEASE_VERSION") {
        let trimmed = version.trim();
        if !trimmed.is_empty() {
            return trimmed.to_owned();
        }
    }
    if let Some(sha) = git_short_sha() {
        return format!("0.0.0-dev.{sha}");
    }
    std::env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "0.0.0".to_owned())
}

fn git_short_sha() -> Option<String> {
    let manifest = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR")?);
    let root = manifest.parent()?.parent()?;
    let output = Command::new("git")
        .args(["rev-parse", "--short", "HEAD"])
        .current_dir(root)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let sha = String::from_utf8(output.stdout).ok()?;
    let sha = sha.trim();
    if sha.is_empty() {
        None
    } else {
        Some(sha.to_owned())
    }
}

/// Embed PE FileVersion / ProductVersion, the UI executable description, the
/// UI role icon (resource ID 1) and the main gTerm window icon (resource ID 2).
fn embed_windows_version_info(version: &str) {
    if std::env::var_os("CARGO_CFG_WINDOWS").is_none() {
        return;
    }
    let manifest_dir =
        PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let ui_icon_path = manifest_dir.join("../../assets/icons/gterm-ui.ico");
    let ui_icon_str = ui_icon_path
        .to_str()
        .expect("assets/icons/gterm-ui.ico path must be valid UTF-8");
    assert!(
        ui_icon_path.is_file(),
        "missing {}: gterm-ui needs its UI role icon as resource ID 1",
        ui_icon_path.display()
    );
    let window_icon_path = manifest_dir.join("../../assets/icons/gterm.ico");
    let window_icon_str = window_icon_path
        .to_str()
        .expect("assets/icons/gterm.ico path must be valid UTF-8");
    assert!(
        window_icon_path.is_file(),
        "missing {}: gterm-ui needs the main icon as resource ID 2 for its windows/taskbar icon",
        window_icon_path.display()
    );

    let (major, minor, patch, build) = parse_pe_version_parts(version);
    let mut resource = winresource::WindowsResource::new();
    resource.set("FileVersion", version);
    resource.set("ProductVersion", version);
    resource.set("ProductName", "gTerm");
    resource.set("FileDescription", "gTerm UI");
    resource.set("InternalName", "gterm-ui.exe");
    resource.set("OriginalFilename", "gterm-ui.exe");
    resource.set("LegalCopyright", "gTerm contributors");
    resource.set_icon_with_id(ui_icon_str, "1");
    resource.set_icon_with_id(window_icon_str, "2");
    resource.set_version_info(
        winresource::VersionInfo::FILEVERSION,
        pe_u64(major, minor, patch, build),
    );
    resource.set_version_info(
        winresource::VersionInfo::PRODUCTVERSION,
        pe_u64(major, minor, patch, build),
    );
    // Attach only to the Shell binary (not to test harnesses built from this
    // package).
    if let Err(error) = resource.compile_for("gterm-ui") {
        panic!("failed to embed Windows resources into gterm-ui: {error}");
    }
}

fn parse_pe_version_parts(version: &str) -> (u16, u16, u16, u16) {
    let stripped = version.strip_prefix('v').unwrap_or(version);
    let numeric = stripped
        .split(|c: char| !c.is_ascii_digit() && c != '.')
        .next()
        .unwrap_or("");
    let mut parts = numeric
        .split('.')
        .filter_map(|part| part.parse::<u16>().ok());
    (
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
    )
}

fn pe_u64(major: u16, minor: u16, patch: u16, build: u16) -> u64 {
    ((u64::from(major)) << 48)
        | ((u64::from(minor)) << 32)
        | ((u64::from(patch)) << 16)
        | u64::from(build)
}
