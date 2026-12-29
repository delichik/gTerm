//! I18N-1 guard: every literal `set_status_kind("...")` kind used by the
//! runtime must be covered by the live GPUI status localization, or (for
//! legacy kinds) have a branch in the dormant `TextFormats.status-message`.
//!
//! D50: Slint is no longer compiled, shipped, or launched; `ui/text_formats.slint`
//! stays on disk as a legacy reference only. Kinds added after the GPUI-only
//! switch therefore intentionally have no Slint branch. They are listed
//! explicitly in [`GPUI_ONLY_STATUS_KINDS`], and the test verifies each entry is
//! still referenced by GPUI's localization source so the list cannot silently
//! rot. GPUI's own language/folder-editor tests assert their localized copy.
//!
//! Dynamic kind expressions (for example a kind passed through a helper
//! parameter) are deliberately skipped: this test only inspects the first
//! argument when it is a string literal, so it stays a cheap source-level
//! guard without rejecting valid dynamic strings.

use std::fs;
use std::path::PathBuf;

const STATUS_MESSAGE_FUNCTIONS: [&str; 7] = [
    "status-message-core",
    "status-message-tabs",
    "status-message-sftp",
    "status-message-transfer",
    "status-message-terminal",
    "status-message-sessions",
    "status-message-managers",
];

/// Producers that write an i18n status kind. The first argument is the kind in
/// every call site covered by this guard; dynamic expressions are skipped.
const STATUS_KIND_SETTERS: [&str; 7] = [
    "set_status_kind",
    "set_private_keys_status_kind",
    "set_private_keys_status_feedback",
    "set_host_keys_status_kind",
    "set_host_keys_status_feedback",
    "set_proxies_status_kind",
    "set_folder_editor_status",
];

/// Status kinds that intentionally have no `TextFormats.status-message` branch.
///
/// D50: these are GPUI-only statuses, localized by
/// `crates/yshell-gpui/src/view/language.rs` (`STATUS_TEMPLATES` /
/// `localize_status_special`) or `crates/yshell-gpui/src/view/folder_editor.rs`
/// (`folder_status_display`). GPUI language tests cover
/// `connection_and_serial_status_kinds_localize_and_map_parameters` and
/// `expanded_status_kinds_localize_zh_and_keep_host_english_verbatim`; the
/// folder-editor tests cover `status_display_localizes_every_folder_defaults_kind_and_falls_back`
/// and `new_folder_mode_labels_statuses_and_title_localize`.
const GPUI_ONLY_STATUS_KINDS: [&str; 30] = [
    "connection-encoding-changed",
    "connection-encoding-unavailable",
    "editor-plugin-key-selected",
    "editor-prefilled",
    "editor-serial-parity-unsupported",
    "folder-defaults-created",
    "quick-connect-serial-ports",
    "quick-connect-serial-ports-failed",
    "proxies-duplicate-plugin-managed",
    "proxies-edit-plugin-managed",
    "serial-hex-cleared",
    "serial-operation-failed",
    "serial-operation-unavailable",
    "serial-parity-unsupported",
    "session-local-disconnect-unavailable",
    "session-reconnect-target-invalid",
    "session-reconnect-target-missing",
    "session-reconnect-unavailable",
    "session-save-manual-unavailable",
    "settings-new-page-quick-connect-disabled",
    "settings-new-page-quick-connect-enabled",
    "terminal-input-unmappable",
    "mcp-consent-awaiting",
    "plugin-installing",
    "plugin-installed",
    "plugin-install-failed",
    "plugin-refreshing",
    "plugin-refreshed",
    "plugin-refresh-failed",
    "plugin-uninstalled",
];

fn crate_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn read_text_formats() -> String {
    let path = crate_root().join("../../ui/text_formats.slint");
    fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()))
}

/// GPUI sources that own the live status localization under D50.
fn gpui_status_localization_sources() -> Vec<(PathBuf, String)> {
    let view = crate_root().join("../yshell-gpui/src/view");
    ["language.rs", "folder_editor.rs"]
        .into_iter()
        .map(|name| {
            let path = view.join(name);
            let source = fs::read_to_string(&path)
                .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()));
            (path, source)
        })
        .collect()
}

/// Kinds compared against by the `status-message*` function family.
fn template_kinds(source: &str) -> Vec<String> {
    // A local Windows checkout may materialize `ui/text_formats.slint` with CRLF
    // line endings (core.autocrlf). Normalize first: the brace search below
    // looks for `\n    }\n`, so CRLF input would silently run the extracted
    // section to EOF and pick up helper functions after the entry point.
    let source = source.replace("\r\n", "\n");
    let source = source.as_str();
    let start = source
        .find("public pure function status-message-core(")
        .expect("status-message-core must exist");
    let end = source
        .find("public pure function status-message(")
        .expect("status-message entry point must exist");
    let mut section_end = source.len();
    // The entry point is the last function of the family; stop at its closing
    // brace (the next function after it is unrelated).
    if let Some(relative) = source[end..].find("\n    }\n") {
        section_end = end + relative + "\n    }\n".len();
    }
    let mut kinds = kind_branches(&source[start..section_end.min(source.len())]);
    // `settings-security-status` is the wave-2 Settings/Security template helper.
    // The `status-message` entry point links it in wave 4; until then its kinds
    // fall back to the English `status_text`, but they are already valid
    // templates and must not be duplicated into the family body.
    if let Some(helper_start) = source.find("public pure function settings-security-status(") {
        let helper_end = source[helper_start..]
            .find("\n    }\n")
            .map_or(source.len(), |relative| {
                helper_start + relative + "\n    }\n".len()
            });
        kinds.extend(kind_branches(&source[helper_start..helper_end]));
    }
    kinds
}

/// `if kind == "..."` comparisons inside one function section.
fn kind_branches(section: &str) -> Vec<String> {
    let mut kinds = Vec::new();
    for line in section.lines() {
        let line = line.trim();
        let Some(rest) = line.strip_prefix("if kind == \"") else {
            continue;
        };
        let Some(kind) = rest.split('"').next() else {
            continue;
        };
        kinds.push(kind.to_owned());
    }
    kinds
}

/// First-argument kind literals of every `set_status_kind(...)`-style call.
fn literal_status_kinds(source: &str) -> Vec<String> {
    let mut kinds = Vec::new();
    for setter in STATUS_KIND_SETTERS {
        let needle = format!("{setter}(");
        let mut rest = source;
        while let Some(index) = rest.find(&needle) {
            rest = &rest[index + needle.len()..];
            let trimmed = rest.trim_start();
            let Some(quoted) = trimmed.strip_prefix('"') else {
                // Dynamic expression: out of scope for this guard.
                continue;
            };
            let Some(kind) = quoted.split('"').next() else {
                continue;
            };
            if !kind.is_empty() {
                kinds.push(kind.to_owned());
            }
        }
    }
    kinds
}

fn runtime_sources() -> Vec<PathBuf> {
    let runtime = crate_root().join("src/runtime");
    let mut paths = Vec::new();
    for entry in fs::read_dir(&runtime)
        .unwrap_or_else(|error| panic!("cannot list {}: {error}", runtime.display()))
    {
        let entry = entry.expect("runtime entry");
        let path = entry.path();
        if path.extension().is_some_and(|extension| extension == "rs") {
            paths.push(path);
        }
    }
    paths.sort();
    assert!(!paths.is_empty(), "no runtime sources found");
    paths
}

/// Runtime sources plus the bootstrap host, which also writes status kinds.
fn status_source_files() -> Vec<PathBuf> {
    let mut paths = runtime_sources();
    paths.push(crate_root().join("src/bootstrap.rs"));
    paths
}

/// Direct `.status_text = ...` writes in the files this migration covers.
fn raw_status_text_writes(source: &str) -> Vec<String> {
    let mut hits = Vec::new();
    for (index, line) in source.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.starts_with("//") {
            continue;
        }
        let looks_like_write = (trimmed.starts_with("self.") || trimmed.starts_with("runtime."))
            && trimmed.contains("status_text =");
        if !looks_like_write {
            continue;
        }
        // The page helpers intentionally store the English fallback field.
        if trimmed.ends_with("status_text = text;") {
            continue;
        }
        hits.push(format!("line {}: {trimmed}", index + 1));
    }
    hits
}

#[test]
fn every_literal_status_kind_has_a_status_message_template() {
    let text_formats = read_text_formats();
    for function in STATUS_MESSAGE_FUNCTIONS {
        assert!(
            text_formats.contains(&format!("public pure function {function}(")),
            "TextFormats is missing the `{function}` group"
        );
    }

    let templates = template_kinds(&text_formats);
    assert!(
        templates.len() > 40,
        "expected the status-message templates to be extracted, got {} entries",
        templates.len()
    );

    // D50: the GPUI-only allowlist is only valid while GPUI actually references
    // each kind in its live localization sources.
    let gpui_sources = gpui_status_localization_sources();
    let mut stale_gpui_allowlist = Vec::new();
    for kind in GPUI_ONLY_STATUS_KINDS {
        let needle = format!("\"{kind}\"");
        if !gpui_sources
            .iter()
            .any(|(_, source)| source.contains(&needle))
        {
            stale_gpui_allowlist.push(kind);
        }
    }
    assert!(
        stale_gpui_allowlist.is_empty(),
        "GPUI_ONLY_STATUS_KINDS entries no longer referenced by GPUI localization \
         (remove them from the allowlist or update the GPUI source check):\n{}",
        stale_gpui_allowlist.join("\n")
    );

    let mut missing = Vec::new();
    for path in status_source_files() {
        let source = fs::read_to_string(&path)
            .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()));
        for kind in literal_status_kinds(&source) {
            // D50: GPUI-only kinds have no Slint branch by design; their
            // localization is guarded by the GPUI language/folder-editor tests.
            if GPUI_ONLY_STATUS_KINDS.contains(&kind.as_str()) {
                continue;
            }
            if !templates.iter().any(|template| template == &kind) {
                missing.push(format!("{}: {kind}", path.display()));
            }
        }
    }

    assert!(
        missing.is_empty(),
        "status kind producer(s) without a TextFormats.status-message branch \
         (legacy Slint) or a GPUI_ONLY_STATUS_KINDS entry (D50 GPUI-only):\n{}",
        missing.join("\n")
    );
}

#[test]
fn status_message_kind_branches_are_unique() {
    let mut kinds = template_kinds(&read_text_formats());
    let total = kinds.len();
    kinds.sort();
    kinds.dedup();
    assert_eq!(
        total,
        kinds.len(),
        "duplicate status-message kind branch(es) found"
    );
}

#[test]
fn scoped_producers_do_not_write_raw_status_text() {
    // I18N-1 scope: manager/page statuses and the bootstrap host. New producers
    // must go through `set_*_status_kind`/`set_status_kind`, carrying a kind.
    let scoped = [
        crate_root().join("src/runtime/auth.rs"),
        crate_root().join("src/runtime/proxies.rs"),
        crate_root().join("src/runtime/folder_editor.rs"),
        crate_root().join("src/bootstrap.rs"),
    ];
    let mut violations = Vec::new();
    for path in scoped {
        let source = fs::read_to_string(&path)
            .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()));
        for hit in raw_status_text_writes(&source) {
            violations.push(format!("{}: {hit}", path.display()));
        }
    }
    assert!(
        violations.is_empty(),
        "raw status_text writes remain (use a status kind + params):\n{}",
        violations.join("\n")
    );
}
