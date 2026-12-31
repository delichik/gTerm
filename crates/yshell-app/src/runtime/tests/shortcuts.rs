//! Keyboard shortcut overrides ([ui.keymap]) are Host-owned and projected.
//!
//! Defaults live in the GPUI keymap table (docs/design/shortcuts.md); the Host
//! persists only explicit user overrides/clears by stable binding id.

use tempfile::tempdir;
use yshell_config::ConfigStore;

use super::*;

#[test]
fn keymap_overrides_default_empty_and_project() {
    let temp = tempdir().expect("tempdir");
    let runtime = AppRuntime::new_with_keychain(temp.path().to_path_buf(), None).expect("runtime");
    assert!(runtime.config_document.ui.keymap.is_empty());
    assert!(runtime.projection().keymap_overrides.is_empty());
}

#[test]
fn set_keymap_binding_normalizes_persists_and_projects() {
    let temp = tempdir().expect("tempdir");
    let mut runtime =
        AppRuntime::new_with_keychain(temp.path().to_path_buf(), None).expect("runtime");

    let projection = runtime
        .set_keymap_binding("find.open@app", "Ctrl+Alt+F")
        .expect("set binding");
    assert_eq!(
        runtime.config_document.ui.keymap.get("find.open@app"),
        Some(&"ctrl-alt-f".to_owned())
    );
    assert_eq!(
        projection.keymap_overrides.get("find.open@app"),
        Some(&"ctrl-alt-f".to_owned())
    );

    // Explicit clear is persisted as the empty string, distinct from missing.
    let cleared = runtime
        .set_keymap_binding("find.open@window", "")
        .expect("clear binding");
    assert_eq!(
        cleared.keymap_overrides.get("find.open@window"),
        Some(&String::new())
    );
    assert_eq!(
        runtime.config_document.ui.keymap.get("find.open@window"),
        Some(&String::new())
    );

    // Overrides survive dropping the runtime and reopening the config dir.
    drop(runtime);
    let reopened = AppRuntime::new_with_keychain(temp.path().to_path_buf(), None).expect("reopen");
    assert_eq!(
        reopened.config_document.ui.keymap.get("find.open@app"),
        Some(&"ctrl-alt-f".to_owned())
    );
    assert_eq!(
        reopened.config_document.ui.keymap.get("find.open@window"),
        Some(&String::new())
    );

    // Same value is a no-op success and keeps the projected override.
    let mut reopened = reopened;
    let before = reopened.config_document.clone();
    let _ = reopened
        .set_keymap_binding("find.open@app", "ctrl-alt-f")
        .expect("idempotent set");
    assert_eq!(reopened.config_document.ui.keymap, before.ui.keymap);
}

#[test]
fn reset_removes_one_override_and_reset_all_clears_everything() {
    let temp = tempdir().expect("tempdir");
    let mut runtime =
        AppRuntime::new_with_keychain(temp.path().to_path_buf(), None).expect("runtime");
    runtime
        .set_keymap_binding("find.open@app", "ctrl-alt-f")
        .expect("set one");
    runtime
        .set_keymap_binding("session.save@app", "")
        .expect("clear another");

    let reset = runtime
        .reset_keymap_binding("find.open@app")
        .expect("reset one");
    assert!(!reset.keymap_overrides.contains_key("find.open@app"));
    assert_eq!(
        reset.keymap_overrides.get("session.save@app"),
        Some(&String::new()),
        "resetting one binding keeps other overrides"
    );

    // Resetting a missing id is a harmless no-op.
    let noop = runtime
        .reset_keymap_binding("find.open@app")
        .expect("reset missing");
    assert_eq!(noop.keymap_overrides, reset.keymap_overrides);

    let all = runtime.reset_keymap_bindings().expect("reset all");
    assert!(all.keymap_overrides.is_empty());
    assert!(runtime.config_document.ui.keymap.is_empty());

    // Persisted config reflects the reset after reopening.
    drop(runtime);
    let reopened = AppRuntime::new_with_keychain(temp.path().to_path_buf(), None).expect("reopen");
    assert!(reopened.config_document.ui.keymap.is_empty());
}

#[test]
fn invalid_keymap_ids_and_chords_are_rejected_without_persisting() {
    let temp = tempdir().expect("tempdir");
    let mut runtime =
        AppRuntime::new_with_keychain(temp.path().to_path_buf(), None).expect("runtime");

    for id in ["", "   ", "bad id", "with/slash", "with space", "x@y!z"] {
        assert!(
            runtime.set_keymap_binding(id, "ctrl-alt-f").is_err(),
            "invalid binding id {id:?} must be rejected"
        );
    }
    for chord in ["ctrl shift f", "ctrl+shift+β", "ctrl-alt-?", "ctrl-!"] {
        assert!(
            runtime.set_keymap_binding("find.open@app", chord).is_err(),
            "invalid chord {chord:?} must be rejected"
        );
    }
    assert!(runtime.config_document.ui.keymap.is_empty());

    // A + spelling from the UI is normalized to the canonical '-' spelling.
    runtime
        .set_keymap_binding("find.open@app", "Control+Shift+F")
        .expect("normalized chord");
    assert_eq!(
        runtime.config_document.ui.keymap.get("find.open@app"),
        Some(&"control-shift-f".to_owned()),
        "Host lowercases and normalizes separators; the Shell canonicalizes key names"
    );
    let stored = ConfigStore::new(temp.path())
        .load_or_recover()
        .expect("reload")
        .document
        .ui
        .keymap;
    assert_eq!(
        stored.get("find.open@app"),
        Some(&"control-shift-f".to_owned())
    );
}
