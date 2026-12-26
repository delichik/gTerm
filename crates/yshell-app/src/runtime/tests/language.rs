//! Interface language preference (Stage B / B5).
//!
//! Host authority: `ui_language()` / `set_ui_language([language])` normalize and
//! persist the preference (`system` / `zh-CN` / `en-US`); the projection exposes
//! it as `settings_language_text`. The GPUI Shell only emits `set_ui_language`
//! and switches its catalog when the echoed projection arrives.

use tempfile::tempdir;
use yshell_config::ConfigStore;

use super::*;

#[test]
fn ui_language_defaults_to_system_and_is_projected() {
    let temp = tempdir().expect("tempdir");
    let runtime = AppRuntime::new_with_keychain(temp.path().to_path_buf(), None).expect("runtime");
    assert_eq!(runtime.ui_language(), "system");
    assert_eq!(runtime.projection().settings_language_text, "system");
}

#[test]
fn set_ui_language_normalizes_and_persists_for_reopen() {
    let temp = tempdir().expect("tempdir");
    let mut runtime =
        AppRuntime::new_with_keychain(temp.path().to_path_buf(), None).expect("runtime");

    // Host normalizer: zh variants -> zh-CN, en variants -> en-US, everything
    // else (including empty) -> system. The echoed projection matches.
    for (requested, normalized) in [
        ("zh", "zh-CN"),
        ("zh-CN", "zh-CN"),
        (" ZH-hans ", "zh-CN"),
        ("en", "en-US"),
        ("en-US", "en-US"),
        (" EN-us ", "en-US"),
        ("system", "system"),
        ("", "system"),
        ("fr-FR", "system"),
    ] {
        let projection = runtime
            .set_ui_language(requested)
            .expect("set_ui_language succeeds");
        assert_eq!(runtime.ui_language(), normalized, "request {requested:?}");
        assert_eq!(
            projection.settings_language_text, normalized,
            "projection after {requested:?}"
        );
        let stored = ConfigStore::new(temp.path())
            .load_or_recover()
            .expect("reload config")
            .document
            .ui
            .language;
        assert_eq!(stored, normalized, "persisted value after {requested:?}");
    }

    // Persisted `en-US` survives dropping the runtime and reopening the same
    // config directory (the GPUI Shell's reopen path).
    runtime.set_ui_language("en-US").expect("persist en-US");
    drop(runtime);
    let mut reopened =
        AppRuntime::new_with_keychain(temp.path().to_path_buf(), None).expect("reopen");
    assert_eq!(reopened.ui_language(), "en-US");
    assert_eq!(reopened.projection().settings_language_text, "en-US");

    // A subsequent switch to zh-CN also persists across reopen.
    reopened.set_ui_language("zh-CN").expect("persist zh-CN");
    drop(reopened);
    let reopened_zh =
        AppRuntime::new_with_keychain(temp.path().to_path_buf(), None).expect("reopen zh-CN");
    assert_eq!(reopened_zh.ui_language(), "zh-CN");
    assert_eq!(reopened_zh.projection().settings_language_text, "zh-CN");
}

#[test]
fn set_ui_language_is_a_no_op_for_other_projection_state() {
    let temp = tempdir().expect("tempdir");
    let mut runtime =
        AppRuntime::new_with_keychain(temp.path().to_path_buf(), None).expect("runtime");
    let before = runtime.projection();
    let after = runtime.set_ui_language("en-US").expect("set language");
    // The language preference is the only projection field this setter moves;
    // no tabs/sessions/status version is invented by the Shell request.
    assert_eq!(after.settings_language_text, "en-US");
    assert_eq!(after.tabs.len(), before.tabs.len());
    assert_eq!(after.saved_session_count, before.saved_session_count);
    assert_eq!(after.status_text, before.status_text);
    assert_eq!(after.status_kind, before.status_kind);
}
