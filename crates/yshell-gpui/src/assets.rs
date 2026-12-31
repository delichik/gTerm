//! Embedded asset source for the GPUI main shell.
//!
//! GPUI 0.3.0 ships no design system and an empty `AssetSource` by default;
//! `svg().path("icons/…")` only paints when the application was built with
//! `application().with_assets(Assets)` (see `main.rs`). Everything the shell
//! needs is compiled into the binary with `include_bytes!`, so the executable
//! keeps working when it is launched outside the repository checkout.
//!
//! ## Asset paths
//!
//! Icons live under the logical `icons/` directory as `icons/<name>.svg`.
//! The canonical names are the 52 files in `ui/icons/svg/` (see [`ICONS`]).
//! The helpers in [`crate::view::icons`] always spell the full path; a plain
//! `svg().path("icons/terminal.svg")` also works as long as the app registered
//! [`Assets`].
//!
//! All icons are 20×20 monochrome line art (`stroke="#ffffff"` or a single
//! white fill). GPUI renders `<svg>` elements as an **alpha mask** and paints
//! them with the element's `.text_color(...)`, so the white ink is tinted to
//! whatever theme token the caller passes — no per-theme icon files needed.
//! Keep future icons to a single opaque ink colour (any colour) and `fill="none"`
//! strokes; the source colour is ignored, only alpha is used.

#![allow(dead_code)] // design foundation: helpers are wired into the shell incrementally

use std::borrow::Cow;

use gpui::{AssetSource, Result, SharedString};

/// Unit asset source for the embedded shell icons; register it once with
/// `application().with_assets(assets::Assets)`.
#[derive(Clone, Copy, Debug, Default)]
pub struct Assets;

/// Logical directory holding every embedded icon.
pub const ICON_DIR: &str = "icons";

/// Invisible placeholder icon; used when a caller asks for a name that is not
/// in the embedded table so a typo renders nothing instead of crashing.
pub const FALLBACK_ICON: &str = "blank";

macro_rules! icon_table {
    ($($name:literal),* $(,)?) => {
        &[$((
            $name,
            concat!("icons/", $name, ".svg"),
            include_bytes!(concat!("../../../ui/icons/svg/", $name, ".svg")),
        )),*]
    };
}

/// `(name, asset path, embedded bytes)` for every icon in `ui/icons/svg/`.
///
/// Kept as a single compile-time table: adding an icon is one new entry here
/// (and the matching SVG in `ui/icons/svg/`). [`Assets::load`] and
/// [`Assets::list`] both read this table, so the index can never drift from the
/// bytes that are actually served.
const ICONS: &[(&str, &str, &[u8])] = icon_table![
    "blank",
    "check",
    "chevron-down",
    "chevron-left",
    "chevron-right",
    "clear",
    "close",
    "code",
    "connect",
    "copy",
    "download",
    "edit",
    "eye",
    "file",
    "folder",
    "globe",
    "home",
    "info",
    "link",
    "minus",
    "more",
    "paste",
    "pause",
    "play",
    "plus",
    "power",
    "refresh",
    "search",
    "session-backup",
    "session-bastion",
    "session-cloud",
    "session-container",
    "session-database",
    "session-firewall",
    "session-mail",
    "session-monitor",
    "session-network",
    "session-proxy",
    "session-server",
    "session-storage",
    "session-vpn",
    "session-web",
    "session-workstation",
    "settings",
    "shield",
    "sparkle",
    "sync",
    "terminal",
    "trash",
    "up",
    "upload",
    "warning",
];

/// All embedded icon names, in table order (alphabetical).
pub fn icon_names() -> impl Iterator<Item = &'static str> {
    ICONS.iter().map(|(name, _, _)| *name)
}

/// Canonical asset path (`icons/<name>.svg`) for an embedded icon, or `None`
/// when `name` is not part of the bundle.
pub fn icon_asset_path(name: &str) -> Option<SharedString> {
    ICONS
        .iter()
        .find(|(icon_name, _, _)| *icon_name == name)
        .map(|(_, path, _)| SharedString::from(*path))
}

/// Embedded SVG bytes for `name`, or `None` when unknown.
pub fn icon_bytes(name: &str) -> Option<&'static [u8]> {
    ICONS
        .iter()
        .find(|(icon_name, _, _)| *icon_name == name)
        .map(|(_, _, bytes)| *bytes)
}

/// Normalise an incoming asset path: tolerate a leading `/`, `./` or a
/// trailing `/`, so `"icons/terminal.svg"`, `"/icons/terminal.svg"` and
/// `"./icons/terminal.svg"` all resolve to the same embedded file.
fn normalize(path: &str) -> &str {
    let path = path.trim_start_matches('/');
    let path = path.strip_prefix("./").unwrap_or(path);
    path.trim_end_matches('/')
}

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        let path = normalize(path);
        Ok(ICONS
            .iter()
            .find(|(_, asset_path, _)| *asset_path == path)
            .map(|(_, _, bytes)| Cow::Borrowed(*bytes)))
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let path = normalize(path);
        // `""` / `"."` is the root, `"icons"` the only populated directory.
        // Unknown directories return an empty listing rather than an error, so
        // optional probing (e.g. GPUI's bundled-font lookup) stays harmless.
        if path.is_empty() || path == "." || path == ICON_DIR {
            return Ok(ICONS
                .iter()
                .map(|(_, asset_path, _)| SharedString::from(*asset_path))
                .collect());
        }
        Ok(Vec::new())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;
    use std::path::PathBuf;

    /// The shell-v2 contract: these icons must always be available.
    const REQUIRED_FOR_SHELL_V2: &[&str] = &[
        "terminal",
        "folder",
        "close",
        "plus",
        "refresh",
        "settings",
        "search",
        "more",
        "chevron-down",
        "chevron-right",
        "play",
        "pause",
        "connect",
        "copy",
        "paste",
        "edit",
        "trash",
        "warning",
        "sync",
        "check",
        "clear",
        "minus",
    ];

    fn svg_dir() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../ui/icons/svg")
    }

    #[test]
    fn embedded_table_covers_every_shell_v2_icon() {
        let names: BTreeSet<&str> = icon_names().collect();
        for required in REQUIRED_FOR_SHELL_V2 {
            assert!(
                names.contains(required),
                "missing embedded icon: {required}"
            );
        }
        assert_eq!(names.len(), ICONS.len(), "icon names must be unique");
        assert_eq!(ICONS.len(), 52, "ui/icons/svg currently ships 52 icons");
    }

    #[test]
    fn embedded_table_matches_the_svg_sources_on_disk() {
        let dir = svg_dir();
        let on_disk: BTreeSet<String> = std::fs::read_dir(&dir)
            .expect("ui/icons/svg must exist in the checkout")
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|name| name.ends_with(".svg"))
            .collect();
        let embedded: BTreeSet<String> = ICONS
            .iter()
            .map(|(_, path, _)| {
                path.strip_prefix("icons/")
                    .expect("asset path is icons/<name>.svg")
                    .to_owned()
            })
            .collect();
        assert_eq!(
            embedded, on_disk,
            "assets.rs must embed every SVG under ui/icons/svg and nothing else"
        );

        for (name, path, bytes) in ICONS {
            assert_eq!(*path, format!("icons/{name}.svg"));
            let disk = std::fs::read(dir.join(format!("{name}.svg"))).expect("icon readable");
            assert_eq!(*bytes, disk.as_slice(), "{name}.svg embed is stale");
            let text = String::from_utf8_lossy(bytes);
            assert!(text.contains("<svg"), "{name}.svg is not SVG");
            assert!(
                text.contains("viewBox=\"0 0 20 20\""),
                "{name}.svg should keep the shared 20x20 viewBox"
            );
            assert!(
                !text.contains("<text"),
                "{name}.svg must stay path-only so it renders without fonts"
            );
        }
    }

    #[test]
    fn load_serves_icons_only_through_the_icons_directory() {
        let assets = Assets;
        let expected = std::fs::read(svg_dir().join("terminal.svg")).unwrap();
        for path in [
            "icons/terminal.svg",
            "/icons/terminal.svg",
            "./icons/terminal.svg",
        ] {
            let loaded = assets.load(path).unwrap().expect("known icon resolves");
            assert_eq!(loaded.as_ref(), expected.as_slice(), "path: {path}");
        }
        // Unknown names, other directories and bare names must not resolve.
        for path in [
            "icons/nope.svg",
            "terminal.svg",
            "fonts/ibm-plex-sans/IBMPlexSans-Regular.ttf",
            "README.md",
            "",
        ] {
            assert!(assets.load(path).unwrap().is_none(), "path: {path}");
        }
    }

    #[test]
    fn list_reports_root_and_icons_directory_and_is_empty_elsewhere() {
        let assets = Assets;
        let expected: Vec<String> = ICONS
            .iter()
            .map(|(_, path, _)| (*path).to_owned())
            .collect();
        for path in ["", ".", "icons", "icons/", "/icons", "./icons"] {
            let listed: Vec<String> = assets
                .list(path)
                .unwrap()
                .into_iter()
                .map(|entry| entry.to_string())
                .collect();
            assert_eq!(listed, expected, "list({path:?})");
        }
        for entry in assets.list("icons").unwrap() {
            assert!(
                assets.load(entry.as_ref()).unwrap().is_some(),
                "listed asset must be loadable: {entry}"
            );
        }
        assert!(assets.list("fonts").unwrap().is_empty());
        assert!(assets.list("icons/missing").unwrap().is_empty());
    }

    #[test]
    fn icon_helpers_agree_with_the_embedded_table() {
        for name in icon_names() {
            let path = icon_asset_path(name).expect("known icon has a path");
            assert_eq!(path.as_ref(), format!("icons/{name}.svg"));
            assert!(icon_bytes(name).is_some());
        }
        assert!(icon_asset_path("no-such-icon").is_none());
        assert!(icon_bytes("no-such-icon").is_none());
        assert!(icon_asset_path(FALLBACK_ICON).is_some());
    }
}
