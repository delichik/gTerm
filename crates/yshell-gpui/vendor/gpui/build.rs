#![allow(clippy::disallowed_methods, reason = "build scripts are exempt")]

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo::rustc-check-cfg=cfg(gles)");

    // Leak detection does bookkeeping on every entity handle, so `test-support`
    // does not enable it: that feature must stay cheap enough to compile into
    // every build. CI sets `GPUI_LEAK_DETECTION`; the `leak-detection` feature
    // turns it on explicitly.
    println!("cargo::rustc-check-cfg=cfg(gpui_leak_detection)");
    println!("cargo::rerun-if-env-changed=GPUI_LEAK_DETECTION");
    let requested_by_environment =
        std::env::var_os("GPUI_LEAK_DETECTION").is_some_and(|value| !value.is_empty());
    if requested_by_environment || std::env::var_os("CARGO_FEATURE_LEAK_DETECTION").is_some() {
        println!("cargo::rustc-cfg=gpui_leak_detection");
    }

    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();

    // Hot reloading is limited to debug builds so the feature can't ship in release binaries,
    // and to the platforms whose patch transport is implemented.
    println!("cargo::rustc-check-cfg=cfg(gpui_hot_reload)");
    if std::env::var_os("CARGO_FEATURE_HOT_RELOAD").is_some()
        && std::env::var_os("CARGO_CFG_DEBUG_ASSERTIONS").is_some()
        && matches!(target_os.as_str(), "macos" | "linux" | "windows" | "ios")
    {
        println!("cargo::rustc-cfg=gpui_hot_reload");
    }

    if target_os == "windows" {
        #[cfg(feature = "windows-manifest")]
        embed_resource();
    }
}

#[cfg(feature = "windows-manifest")]
fn embed_resource() {
    // Canonicalize so MSYS2 windres and its gcc preprocessor resolve the
    // resource paths regardless of the process working directory.
    let mut resource_dir = std::path::Path::new("resources/windows")
        .canonicalize()
        .expect("canonicalize gpui resource dir");
    if let Some(stripped) = resource_dir.to_str().and_then(|s| s.strip_prefix(r"\\?\")) {
        resource_dir = std::path::PathBuf::from(stripped);
    }
    let manifest = resource_dir.join("gpui.manifest.xml");
    let rc_file = resource_dir.join("gpui.rc");
    println!("cargo:rerun-if-changed={}", manifest.display());
    println!("cargo:rerun-if-changed={}", rc_file.display());
    // On Windows GNU toolchains the rustup `bin` directory ships its own
    // libgcc_s DLLs; when it precedes MSYS2's `ucrt64\bin` in PATH, the
    // windres-spawned gcc crashes during preprocessing. Move the directory
    // that actually contains gcc.exe to the front for this build script.
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("gnu") {
        if let Some(path) = std::env::var_os("PATH") {
            let mut entries: Vec<std::path::PathBuf> = std::env::split_paths(&path).collect();
            if let Some(index) = entries
                .iter()
                .position(|dir| dir.join("gcc.exe").is_file())
            {
                let gcc_dir = entries.remove(index);
                entries.insert(0, gcc_dir);
                let joined = std::env::join_paths(entries).expect("join PATH");
                // SAFETY: build scripts run single-threaded here, and this
                // touches only PATH for child processes started below.
                unsafe { std::env::set_var("PATH", joined) };
            }
        }
    }
    embed_resource::compile(rc_file, embed_resource::ParamsIncludeDirs([resource_dir.clone()]))
        .manifest_required()
        .unwrap();
}
