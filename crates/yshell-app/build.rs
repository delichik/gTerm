use std::process::Command;

fn main() {
    run();
}

fn run() {
    println!("cargo:rerun-if-changed=../../assets/icons");
    println!("cargo:rerun-if-changed=assets/open_source_licenses.txt");
    println!("cargo:rerun-if-env-changed=YSHELL_RELEASE_VERSION");
    println!("cargo:rerun-if-changed=../../.git/HEAD");
    println!("cargo:rerun-if-changed=../../.git/refs/heads");

    compress_open_source_licenses();

    let version = resolve_display_version();
    println!("cargo:rustc-env=YSHELL_VERSION={version}");
    embed_windows_version_info(&version);

    // Windows MSVC defaults the main thread to ~1MB; deeply recursive UI /
    // terminal layout can overflow it. Match the common 8MB Unix default as a
    // safety net.
    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        let target_env = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
        if target_env == "msvc" {
            println!("cargo:rustc-link-arg=/STACK:16777216");
        } else {
            // windows-gnu: the PE stack reserve comes from ld, not from a
            // rustc-emitted default; without this dev/GNU builds keep the 1 MB
            // default and the Host/GPUI main thread can overflow (the MSVC
            // release build already gets /STACK).
            println!("cargo:rustc-link-arg=-Wl,--stack,16777216");
        }
    }
}

/// Compress the ~4.5 MB open-source licenses text at build time into ~300 KB
/// of zlib data instead of raw text in `.rodata` (used by the About/license
/// view sources).
fn compress_open_source_licenses() {
    use std::io::Write;
    let manifest_dir = std::path::PathBuf::from(
        std::env::var_os("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"),
    );
    let out_dir = std::path::PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR"));
    let src_path = manifest_dir.join("assets/open_source_licenses.txt");
    let dst_path = out_dir.join("open_source_licenses.txt.zlib");

    let raw = std::fs::read(&src_path).expect("read assets/open_source_licenses.txt");
    let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::best());
    encoder
        .write_all(&raw)
        .expect("compress open_source_licenses.txt");
    let compressed = encoder
        .finish()
        .expect("finish compressing open_source_licenses.txt");
    std::fs::write(&dst_path, compressed).expect("write open_source_licenses.txt.zlib");
}

/// Same labeling as `xtask dist`: release env, else `0.0.0-dev.<short-sha>`,
/// else crate version. Keeps About / `--version` aligned with artifact names.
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
    let manifest = std::path::PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR")?);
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

/// Embed PE FileVersion / ProductVersion, a **role-specific FileDescription**,
/// and a **role-specific icon** so Windows Task Manager / Explorer can tell the
/// three role binaries apart.
/// Best-effort: skip quietly when the host has no `rc` / `windres`.
fn embed_windows_version_info(version: &str) {
    if std::env::var_os("CARGO_CFG_WINDOWS").is_none() {
        return;
    }
    let manifest_dir = std::env::var_os("CARGO_MANIFEST_DIR").map(std::path::PathBuf::from);
    let (major, minor, patch, build) = parse_pe_version_parts(version);
    // (binary, FileDescription, InternalName/OriginalFilename, icon relative path)
    let roles = [
        (
            "gterm",
            "gTerm Host (process supervisor)",
            "gterm.exe",
            "../../assets/icons/gterm.ico",
        ),
        (
            "gterm-session-worker",
            "gTerm Session Worker (SSH/PTY)",
            "gterm-session-worker.exe",
            "../../assets/icons/gterm-session-worker.ico",
        ),
        (
            "gterm-mcp-daemon",
            "gTerm MCP Daemon",
            "gterm-mcp-daemon.exe",
            "../../assets/icons/gterm-mcp-daemon.ico",
        ),
    ];
    for (binary, description, original_name, icon_rel) in roles {
        let mut resource = winresource::WindowsResource::new();
        resource.set("FileVersion", version);
        resource.set("ProductVersion", version);
        resource.set("ProductName", "gTerm");
        resource.set("FileDescription", description);
        resource.set("InternalName", original_name);
        resource.set("OriginalFilename", original_name);
        resource.set("LegalCopyright", "gTerm contributors");
        if let Some(dir) = &manifest_dir {
            let icon_path = dir.join(icon_rel);
            if icon_path.is_file() {
                if let Some(icon_str) = icon_path.to_str() {
                    resource.set_icon(icon_str);
                }
            }
        }
        resource.set_version_info(
            winresource::VersionInfo::FILEVERSION,
            pe_u64(major, minor, patch, build),
        );
        resource.set_version_info(
            winresource::VersionInfo::PRODUCTVERSION,
            pe_u64(major, minor, patch, build),
        );
        // `compile_for` attaches the resource only to that bin
        // (`cargo:rustc-link-arg-bin=<bin>=<res>`), so each role gets its own
        // description and icon instead of all four sharing one.
        if let Err(error) = resource.compile_for(binary) {
            println!("cargo:warning=skipping Windows version resource for {binary}: {error}");
        }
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
