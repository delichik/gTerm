//! Sessions Manager Host authority: Connect All batch, honest per-session
//! outcomes, live per-saved-session status rows, search-filter scoping and
//! folder-scoped batches.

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

const CONNECT_ALL_ALL_3_CONNECTED: &str = "Connect All (all saved sessions): 3 connected, 0 connecting, 0 failed, 0 needs authentication, 0 disconnected, 0 not connected of 3 saved session(s).";

#[test]
fn sessions_manager_status_rows_are_idle_before_any_connect() {
    let temp = tempdir().expect("tempdir");
    let _store = saved_session_tree_store(temp.path());
    let runtime = AppRuntime::new_with_keychain(temp.path().to_path_buf(), None).expect("runtime");
    let projection = runtime.projection();

    assert_eq!(projection.saved_session_status_rows.len(), 3);
    assert_eq!(projection.saved_session_count, 3);
    assert_eq!(projection.connect_all_sequence, 0);
    assert!(projection.connect_all_summary_text.is_empty());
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
    assert!(!runtime.saved_session_is_open_in_tab("saved-one"));
}

#[test]
fn connect_all_opens_every_saved_session_and_reports_counts() {
    let temp = tempdir().expect("tempdir");
    let _store = saved_session_tree_store(temp.path());
    let mut runtime =
        AppRuntime::new_with_keychain(temp.path().to_path_buf(), None).expect("runtime");

    let projection = runtime
        .connect_all_saved_sessions()
        .expect("connect all saved sessions");

    assert_eq!(session_bound_tab_count(&runtime), 3);
    assert_eq!(projection.connect_all_sequence, 1);
    assert_eq!(
        projection.connect_all_summary_text, CONNECT_ALL_ALL_3_CONNECTED,
        "summary must be derived from the settled connected rows"
    );
    assert!(projection.status_text.contains("Connect All"));
    // Sync test path connects immediately; the real async path would be
    // "connecting" until the connect job completes.
    let statuses = status_map(&projection);
    for id in ["saved-one", "saved-prod-db", "saved-prod-cache"] {
        assert_eq!(
            statuses.get(id).map(|(state, _)| state.as_str()),
            Some("connected"),
            "saved session {id} should be connected, got {:?}",
            statuses.get(id)
        );
    }
    // Every session got its own tab with its name.
    let titles: Vec<String> = runtime
        .tabs
        .iter()
        .filter(|tab| tab.session_id().is_some())
        .map(|tab| runtime.tab_display_title(&tab.tab_id))
        .collect();
    for name in ["One", "Prod DB", "Cache"] {
        assert!(
            titles.iter().any(|title| title.contains(name)),
            "expected a tab for {name}, got {titles:?}"
        );
    }

    // A second Connect All must not duplicate tabs for already-open sessions.
    let again = runtime
        .connect_all_saved_sessions()
        .expect("second connect all");
    assert_eq!(session_bound_tab_count(&runtime), 3);
    assert_eq!(again.connect_all_sequence, 2);
    // Already-open connected tabs are counted as connected (never a frozen
    // "already open" bucket).
    assert_eq!(again.connect_all_summary_text, CONNECT_ALL_ALL_3_CONNECTED);
}

#[test]
fn connect_all_respects_the_saved_session_search_filter() {
    let temp = tempdir().expect("tempdir");
    let _store = saved_session_tree_store(temp.path());
    let mut runtime =
        AppRuntime::new_with_keychain(temp.path().to_path_buf(), None).expect("runtime");

    let searched = runtime.update_session_search("db.example");
    assert_eq!(searched.session_search_text, "db.example");
    let projection = runtime
        .connect_all_saved_sessions()
        .expect("connect filtered saved sessions");

    assert_eq!(session_bound_tab_count(&runtime), 1);
    assert!(
        projection
            .connect_all_summary_text
            .contains("saved sessions matching `db.example`"),
        "summary: {}",
        projection.connect_all_summary_text
    );
    assert_eq!(
        projection.connect_all_summary_text,
        "Connect All (saved sessions matching `db.example`): 1 connected, 0 connecting, 0 failed, 0 needs authentication, 0 disconnected, 0 not connected of 1 saved session(s)."
    );
    let statuses = status_map(&projection);
    assert_eq!(statuses["saved-prod-db"].0, "connected");
    assert_eq!(statuses["saved-one"].0, "idle");
    assert_eq!(statuses["saved-prod-cache"].0, "idle");

    // Clearing the search widens the next batch; the open session is skipped.
    let _ = runtime.update_session_search("");
    let all = runtime
        .connect_all_saved_sessions()
        .expect("connect all after clearing search");
    assert_eq!(session_bound_tab_count(&runtime), 3);
    assert_eq!(all.connect_all_summary_text, CONNECT_ALL_ALL_3_CONNECTED);

    // An unmatched search yields an honest error, not a fake success.
    let _ = runtime.update_session_search("nothing-matches-this");
    let error = runtime
        .connect_all_saved_sessions()
        .expect_err("no matching saved sessions");
    assert!(error.message.contains("no saved sessions match"));
    assert_eq!(session_bound_tab_count(&runtime), 3);
}

#[test]
fn connect_all_reports_per_session_failures_and_does_not_abort_the_batch() {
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
    document.auth_profiles.insert(
        "auth-key-broken".to_owned(),
        AuthProfile {
            id: "auth-key-broken".to_owned(),
            name: "Broken Key".to_owned(),
            method: ConfigAuthMethod::PrivateKey {
                key_id: None,
                path: String::new(),
                passphrase_secret_key: None,
            },
        },
    );
    let mut folder = FolderProfile::new("saved-sessions", "Saved Sessions");
    folder.sessions.push(
        QuickConnectTarget {
            username: Some("ops".to_owned()),
            host: "ok.example.test".to_owned(),
            port: 22,
        }
        .into_session_profile("saved-ok"),
    );
    let mut broken = QuickConnectTarget {
        username: Some("ops".to_owned()),
        host: "broken.example.test".to_owned(),
        port: 22,
    }
    .into_session_profile("saved-broken");
    broken.name = "Broken".to_owned();
    broken.auth_profile_id = Some("auth-key-broken".to_owned());
    folder.sessions.push(broken);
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
    let projection = runtime
        .connect_all_saved_sessions()
        .expect("batch must not fail as a whole");
    assert_eq!(projection.connect_all_sequence, 1);

    // The healthy session still connected.
    assert_eq!(session_bound_tab_count(&runtime), 1);
    assert!(projection.active_tab_id.is_empty() || projection.tab_count >= 1);
    let statuses = status_map(&projection);
    assert_eq!(
        statuses["saved-ok"].0, "connected",
        "{:?}",
        statuses["saved-ok"]
    );

    // Broken config: honest per-session failure error preserved.
    assert_eq!(statuses["saved-broken"].0, "failed");
    assert!(
        statuses["saved-broken"].1.contains("private key auth"),
        "error: {}",
        statuses["saved-broken"].1
    );

    // Password-required saved session: honestly reported as needs-auth (not
    // "failed" and not healthy), with no prompt left behind.
    assert_eq!(statuses["saved-needs-auth"].0, "needs-auth");
    assert!(
        statuses["saved-needs-auth"]
            .1
            .contains("requires interactive authentication"),
        "error: {}",
        statuses["saved-needs-auth"].1
    );
    assert!(runtime.pending_password_prompt.is_none());
    assert!(!projection.password_prompt_visible);

    // Summary names every failure, and the status line carries it too.
    assert_eq!(
        projection.connect_all_summary_text,
        "Connect All (all saved sessions): 1 connected, 0 connecting, 1 failed, 1 needs authentication, 0 disconnected, 0 not connected of 3 saved session(s). Failed: Broken (private key auth has neither a managed key nor a legacy key path); Needs Auth (requires interactive authentication)."
    );
    assert!(projection.connect_all_summary_text.contains("Broken ("));
    assert!(projection
        .connect_all_summary_text
        .contains("Needs Auth (requires interactive authentication)"));
    assert!(projection.status_text.contains("Failed:"));
    assert_eq!(projection.connect_all_summary_text, projection.status_text);

    // Projection derives per-session state live from the runtime, not from the
    // batch snapshot only: the row list is stable across a fresh projection.
    let fresh = runtime.projection();
    assert_eq!(
        status_map(&fresh),
        statuses,
        "status rows must come from live runtime state"
    );
}

#[test]
fn connect_saved_folder_sessions_is_folder_scoped() {
    let temp = tempdir().expect("tempdir");
    let _store = saved_session_tree_store(temp.path());
    let mut runtime =
        AppRuntime::new_with_keychain(temp.path().to_path_buf(), None).expect("runtime");

    let projection = runtime
        .connect_saved_folder_sessions("folder-prod")
        .expect("connect folder sessions");
    assert_eq!(projection.connect_all_sequence, 1);
    assert_eq!(session_bound_tab_count(&runtime), 2);
    assert_eq!(
        projection.connect_all_summary_text,
        "Connect All (saved sessions in folder `Prod`): 2 connected, 0 connecting, 0 failed, 0 needs authentication, 0 disconnected, 0 not connected of 2 saved session(s)."
    );
    let statuses = status_map(&projection);
    assert_eq!(statuses["saved-prod-db"].0, "connected");
    assert_eq!(statuses["saved-prod-cache"].0, "connected");
    assert_eq!(statuses["saved-one"].0, "idle");

    // The root folder covers every saved session; the two already-open ones
    // are skipped without duplicating tabs.
    let root = runtime
        .connect_saved_folder_sessions(SAVED_SESSIONS_FOLDER_ID)
        .expect("connect root folder sessions");
    assert_eq!(root.connect_all_sequence, 2);
    assert_eq!(session_bound_tab_count(&runtime), 3);
    assert_eq!(
        root.connect_all_summary_text,
        "Connect All (saved sessions in folder `Saved Sessions`): 3 connected, 0 connecting, 0 failed, 0 needs authentication, 0 disconnected, 0 not connected of 3 saved session(s)."
    );

    let missing = runtime
        .connect_saved_folder_sessions("folder-missing")
        .expect_err("missing folder");
    assert!(missing.message.contains("was not found"));
}

/// BUG-D1: the Connect All summary is derived on every projection from the
/// live status rows, so async `TCP refused` / disconnect transitions reconcile
/// without another batch call — and an in-flight target is counted as
/// `connecting`, never as failed or "already open".
#[test]
fn connect_all_summary_reconciles_as_rows_settle_to_failed_disconnected_or_connecting() {
    let temp = tempdir().expect("tempdir");
    let _store = saved_session_tree_store(temp.path());
    let mut runtime =
        AppRuntime::new_with_keychain(temp.path().to_path_buf(), None).expect("runtime");

    let initial = runtime.connect_all_saved_sessions().expect("connect all");
    assert_eq!(
        initial.connect_all_summary_text,
        CONNECT_ALL_ALL_3_CONNECTED
    );

    // Settle: one target fails (e.g. TCP refused), one disconnects.
    let one_key = tab_bound_session_key(&runtime, "saved-one");
    {
        let session = runtime.sessions.get_mut(&one_key).expect("runtime session");
        session.state = SessionState::Failed;
        session.connection_error = "TCP connection refused".to_owned();
        session.connection_in_flight = false;
    }
    let cache_key = tab_bound_session_key(&runtime, "saved-prod-cache");
    runtime
        .sessions
        .get_mut(&cache_key)
        .expect("runtime session")
        .state = SessionState::Disconnected;

    let settled = runtime.projection();
    let statuses = status_map(&settled);
    assert_eq!(statuses["saved-one"].0, "failed");
    assert_eq!(statuses["saved-one"].1, "TCP connection refused");
    assert_eq!(statuses["saved-prod-cache"].0, "disconnected");
    assert_eq!(statuses["saved-prod-db"].0, "connected");
    assert_eq!(
        settled.connect_all_summary_text,
        "Connect All (all saved sessions): 1 connected, 0 connecting, 1 failed, 0 needs authentication, 1 disconnected, 0 not connected of 3 saved session(s). Failed: One (TCP connection refused)."
    );
    assert!(!settled.connect_all_summary_text.contains("already open"));
    assert!(!settled.connect_all_summary_text.contains("0 failed"));

    // While a reconnect job is in flight the same target is counted as
    // connecting (not failed / not "already open").
    {
        let session = runtime.sessions.get_mut(&one_key).expect("runtime session");
        session.state = SessionState::Connecting;
        session.connection_in_flight = true;
        session.connection_error.clear();
    }
    let connecting = runtime.projection();
    assert_eq!(status_map(&connecting)["saved-one"].0, "connecting");
    assert_eq!(
        connecting.connect_all_summary_text,
        "Connect All (all saved sessions): 1 connected, 1 connecting, 0 failed, 0 needs authentication, 1 disconnected, 0 not connected of 3 saved session(s)."
    );

    // ... and it settles to failed again with the real error.
    {
        let session = runtime.sessions.get_mut(&one_key).expect("runtime session");
        session.state = SessionState::Failed;
        session.connection_in_flight = false;
        session.connection_error = "TCP connection refused (retry)".to_owned();
    }
    let failed_again = runtime.projection();
    assert_eq!(
        failed_again.connect_all_summary_text,
        "Connect All (all saved sessions): 1 connected, 0 connecting, 1 failed, 0 needs authentication, 1 disconnected, 0 not connected of 3 saved session(s). Failed: One (TCP connection refused (retry))."
    );
}

/// BUG-D1: an already-open failed / disconnected tab must be counted under its
/// real state rather than as a healthy "already open" target, and the batch
/// must neither duplicate its tab nor report `0 failed`.
#[test]
fn connect_all_summary_does_not_count_already_open_failed_disconnected_tabs_as_healthy() {
    let temp = tempdir().expect("tempdir");
    let _store = saved_session_tree_store(temp.path());
    let mut runtime =
        AppRuntime::new_with_keychain(temp.path().to_path_buf(), None).expect("runtime");

    // Existing open tabs: saved-one failed, saved-prod-cache disconnected.
    let _ = runtime
        .open_saved_session("saved-one")
        .expect("open saved-one");
    let one_key = tab_bound_session_key(&runtime, "saved-one");
    {
        let session = runtime.sessions.get_mut(&one_key).expect("runtime session");
        session.state = SessionState::Failed;
        session.connection_error = "existing failure".to_owned();
        session.connection_in_flight = false;
    }
    let _ = runtime
        .open_saved_session_in_new_tab("saved-prod-cache")
        .expect("open saved-prod-cache");
    let cache_key = tab_bound_session_key(&runtime, "saved-prod-cache");
    runtime
        .sessions
        .get_mut(&cache_key)
        .expect("runtime session")
        .state = SessionState::Disconnected;

    let before = runtime.projection();
    assert_eq!(status_map(&before)["saved-one"].0, "failed");
    assert_eq!(status_map(&before)["saved-prod-cache"].0, "disconnected");
    assert!(before.connect_all_summary_text.is_empty());

    let batch = runtime.connect_all_saved_sessions().expect("connect all");
    let statuses = status_map(&batch);
    assert_eq!(statuses["saved-one"].0, "failed");
    assert_eq!(statuses["saved-one"].1, "existing failure");
    assert_eq!(statuses["saved-prod-cache"].0, "disconnected");
    assert_eq!(statuses["saved-prod-db"].0, "connected");
    assert_eq!(
        session_bound_tab_count(&runtime),
        3,
        "already-open tabs must not be duplicated"
    );
    assert_eq!(
        batch.connect_all_summary_text,
        "Connect All (all saved sessions): 1 connected, 0 connecting, 1 failed, 0 needs authentication, 1 disconnected, 0 not connected of 3 saved session(s). Failed: One (existing failure)."
    );
    assert!(!batch.connect_all_summary_text.contains("already open"));
    assert!(!batch.connect_all_summary_text.contains("0 failed"));
}

/// BUG-D1 (folder Connect All): an already-open failed tab inside the folder is
/// not reported as healthy "already open"; the other folder session connects.
#[test]
fn folder_connect_all_summary_counts_existing_failed_tab_as_failed() {
    let temp = tempdir().expect("tempdir");
    let _store = saved_session_tree_store(temp.path());
    let mut runtime =
        AppRuntime::new_with_keychain(temp.path().to_path_buf(), None).expect("runtime");

    let _ = runtime
        .open_saved_session("saved-prod-db")
        .expect("open saved-prod-db");
    let db_key = tab_bound_session_key(&runtime, "saved-prod-db");
    {
        let session = runtime.sessions.get_mut(&db_key).expect("runtime session");
        session.state = SessionState::Failed;
        session.connection_error = "bad1: TCP refused".to_owned();
        session.connection_in_flight = false;
    }

    let batch = runtime
        .connect_saved_folder_sessions("folder-prod")
        .expect("folder connect all");
    let statuses = status_map(&batch);
    assert_eq!(statuses["saved-prod-db"].0, "failed");
    assert_eq!(statuses["saved-prod-db"].1, "bad1: TCP refused");
    assert_eq!(statuses["saved-prod-cache"].0, "connected");
    assert_eq!(session_bound_tab_count(&runtime), 2);
    assert_eq!(
        batch.connect_all_summary_text,
        "Connect All (saved sessions in folder `Prod`): 1 connected, 0 connecting, 1 failed, 0 needs authentication, 0 disconnected, 0 not connected of 2 saved session(s). Failed: Prod DB (bad1: TCP refused)."
    );
    assert!(!batch.connect_all_summary_text.contains("already open"));
    assert!(!batch.connect_all_summary_text.contains("0 failed"));
}

/// BUG-D1: a saved session waiting at the interactive password prompt is
/// counted as `needs authentication` (not failed, not connected) and named in
/// the summary; its prompt state stays real and is not silently dropped.
#[test]
fn connect_all_summary_reports_needs_auth_rows_and_names() {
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
    // Individual connect stops at the interactive password prompt: the row
    // reports needs-auth with real prompt state.
    let _ = runtime
        .open_saved_session("saved-needs-auth")
        .expect("prompt path returns a projection");
    assert!(runtime.pending_password_prompt.is_some());
    let before = runtime.projection();
    assert_eq!(status_map(&before)["saved-needs-auth"].0, "needs-auth");

    let batch = runtime.connect_all_saved_sessions().expect("connect all");
    let statuses = status_map(&batch);
    assert_eq!(statuses["saved-needs-auth"].0, "needs-auth");
    assert!(
        statuses["saved-needs-auth"]
            .1
            .contains("interactive authentication"),
        "error: {}",
        statuses["saved-needs-auth"].1
    );
    assert_eq!(
        batch.connect_all_summary_text,
        "Connect All (all saved sessions): 0 connected, 0 connecting, 0 failed, 1 needs authentication, 0 disconnected, 0 not connected of 1 saved session(s). Failed: Needs Auth (interactive authentication required)."
    );
    assert!(!batch.connect_all_summary_text.contains("already open"));
    // `needs-auth` is its own honest bucket (not a failed row): the summary
    // reports `0 failed, 1 needs authentication` and names the session.
    assert!(batch
        .connect_all_summary_text
        .contains("0 failed, 1 needs authentication"));
    assert!(
        runtime.pending_password_prompt.is_some(),
        "a pre-existing interactive prompt is real auth state and must not be silently dropped"
    );
}
