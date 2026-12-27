//! Sessions Manager Host authority: live per-saved-session status rows.
//!
//! There is no saved-session batch connect here: every saved session is opened
//! individually through the normal saved-session open path, and each row
//! reports the real state of the runtime bound to an open tab.

use std::collections::HashMap;
use std::sync::Arc;

use crate::session_runtime::SessionSource;
use tempfile::tempdir;
use yshell_config::{
    AuthMethod as ConfigAuthMethod, AuthProfile, ConfigDocument, ConfigStore, FolderProfile,
    QuickConnectTarget,
};
use yshell_core::SessionState;
use yshell_secret::{FakeKeychain, Keychain};

use super::*;

fn status_map(projection: &AppProjection) -> HashMap<String, (String, String)> {
    projection
        .saved_session_status_rows
        .iter()
        .map(|row| {
            (
                row.session_id.clone(),
                (row.state_text.clone(), row.error_text.clone()),
            )
        })
        .collect()
}

fn session_bound_tab_count(runtime: &AppRuntime) -> usize {
    runtime
        .tabs
        .iter()
        .filter(|tab| tab.session_id().is_some())
        .count()
}

/// Runtime session key for the saved profile bound to an open tab.
fn tab_bound_session_key(runtime: &AppRuntime, profile_id: &str) -> String {
    runtime
        .sessions
        .iter()
        .find(|(key, session)| {
            matches!(
                &session.source,
                SessionSource::SavedSession { profile_id: current } if current == profile_id
            ) && runtime
                .tabs
                .iter()
                .any(|tab| tab.session_id() == Some(key.as_str()))
        })
        .map(|(key, _)| key.clone())
        .unwrap_or_else(|| panic!("expected a tab-bound runtime for {profile_id}"))
}

#[test]
fn sessions_manager_status_rows_are_idle_before_any_connect() {
    let temp = tempdir().expect("tempdir");
    let _store = saved_session_tree_store(temp.path());
    let runtime = AppRuntime::new_with_keychain(temp.path().to_path_buf(), None).expect("runtime");
    let projection = runtime.projection();

    assert_eq!(projection.saved_session_status_rows.len(), 3);
    assert_eq!(projection.saved_session_count, 3);
    let statuses = status_map(&projection);
    // Every saved session is reported idle; hydrated-but-unopened runtimes are
    // not counted as open or connected.
    for id in ["saved-one", "saved-prod-db", "saved-prod-cache"] {
        assert_eq!(
            statuses.get(id).map(|(state, _)| state.as_str()),
            Some("idle"),
            "saved session {id} must start idle"
        );
        assert!(statuses.get(id).is_some_and(|(_, error)| error.is_empty()));
    }
    assert_eq!(session_bound_tab_count(&runtime), 0);
}

#[test]
fn saved_session_status_rows_follow_the_open_tabs_real_state() {
    let temp = tempdir().expect("tempdir");
    let _store = saved_session_tree_store(temp.path());
    let mut runtime =
        AppRuntime::new_with_keychain(temp.path().to_path_buf(), None).expect("runtime");

    let _ = runtime
        .open_saved_session("saved-one")
        .expect("open saved-one");
    let one_key = tab_bound_session_key(&runtime, "saved-one");
    assert_eq!(session_bound_tab_count(&runtime), 1);

    // The rows always mirror the bound runtime's real state; other saved
    // sessions stay idle.
    {
        let session = runtime.sessions.get_mut(&one_key).expect("runtime session");
        session.state = SessionState::Connected;
        session.connection_in_flight = false;
        session.connection_error.clear();
    }
    let connected = runtime.projection();
    let statuses = status_map(&connected);
    assert_eq!(statuses["saved-one"].0, "connected");
    assert!(statuses["saved-one"].1.is_empty());
    assert_eq!(statuses["saved-prod-cache"].0, "idle");

    {
        let session = runtime.sessions.get_mut(&one_key).expect("runtime session");
        session.state = SessionState::Failed;
        session.connection_error = "TCP connection refused".to_owned();
        session.connection_in_flight = false;
    }
    let failed = runtime.projection();
    assert_eq!(status_map(&failed)["saved-one"].0, "failed");
    assert_eq!(status_map(&failed)["saved-one"].1, "TCP connection refused");

    {
        let session = runtime.sessions.get_mut(&one_key).expect("runtime session");
        session.state = SessionState::Connecting;
        session.connection_in_flight = true;
        session.connection_error.clear();
    }
    assert_eq!(
        status_map(&runtime.projection())["saved-one"].0,
        "connecting"
    );

    {
        let session = runtime.sessions.get_mut(&one_key).expect("runtime session");
        session.state = SessionState::Disconnected;
        session.connection_in_flight = false;
    }
    assert_eq!(
        status_map(&runtime.projection())["saved-one"].0,
        "disconnected"
    );
}

#[test]
fn saved_session_status_row_reports_needs_auth_at_the_interactive_password_prompt() {
    let temp = tempdir().expect("tempdir");
    let store = ConfigStore::new(temp.path());
    let keychain: Arc<dyn Keychain> = Arc::new(FakeKeychain::new("master"));
    let mut document = ConfigDocument::default();
    document.auth_profiles.insert(
        "auth-password".to_owned(),
        AuthProfile {
            id: "auth-password".to_owned(),
            name: "Password".to_owned(),
            method: ConfigAuthMethod::Password {
                secret_key: "fake://yshell/missing-password".to_owned(),
            },
        },
    );
    let mut folder = FolderProfile::new("saved-sessions", "Saved Sessions");
    let mut needs_auth = QuickConnectTarget {
        username: Some("ops".to_owned()),
        host: "auth.example.test".to_owned(),
        port: 22,
    }
    .into_session_profile("saved-needs-auth");
    needs_auth.name = "Needs Auth".to_owned();
    needs_auth.auth_profile_id = Some("auth-password".to_owned());
    folder.sessions.push(needs_auth);
    document.folders.push(folder);
    store.save_all(&document).expect("save config");

    let mut runtime =
        AppRuntime::new_with_keychain(temp.path().to_path_buf(), Some(keychain)).expect("runtime");
    // Individual open stops at the interactive password prompt: the row
    // reports needs-auth with the real prompt still present.
    let _ = runtime
        .open_saved_session("saved-needs-auth")
        .expect("prompt path returns a projection");
    assert!(runtime.pending_password_prompt.is_some());
    let before = runtime.projection();
    let statuses = status_map(&before);
    assert_eq!(statuses["saved-needs-auth"].0, "needs-auth");
    assert!(
        statuses["saved-needs-auth"]
            .1
            .contains("interactive authentication"),
        "error: {}",
        statuses["saved-needs-auth"].1
    );
    assert!(
        runtime.pending_password_prompt.is_some(),
        "a real interactive prompt must not be silently dropped"
    );
}
