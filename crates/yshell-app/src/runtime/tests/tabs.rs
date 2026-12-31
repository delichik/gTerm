//! Tab open/close/activate flows and the polling cursor.

use tempfile::tempdir;
use yshell_config::ConfigStore;
use yshell_core::SessionState;

use super::*;

#[test]
fn the_connection_badge_replaces_the_state_text_on_the_tab() {
    let temp = tempdir().expect("tempdir");
    let mut runtime = tab_runtime(temp.path(), 2);
    let tab_id = open_saved_tab(&mut runtime, "saved-0");

    let connected = runtime.projection();
    let tab = connected
        .tabs
        .iter()
        .find(|tab| tab.id == tab_id)
        .expect("tab");
    assert_eq!(tab.connection_badge, "connected");
    assert_eq!(tab.state_text, "connected");

    // 断开后：红叉角标，状态文字仍然是 "disconnected"（UI 侧有角标就不显示文字）。
    let session_id = runtime
        .tabs
        .iter()
        .find(|entry| entry.tab_id == tab_id)
        .and_then(|entry| entry.session_id())
        .expect("session id")
        .to_owned();
    runtime
        .disconnect_session_by_key(&session_id)
        .expect("disconnect");
    let disconnected = runtime.projection();
    let tab = disconnected
        .tabs
        .iter()
        .find(|tab| tab.id == tab_id)
        .expect("tab");
    assert_eq!(tab.connection_badge, "disconnected");
    assert_eq!(tab.state_text, "disconnected");
    assert!(!tab.connected);
}

#[test]
fn tabs_open_activate_and_project_in_display_order() {
    let temp = tempdir().expect("tempdir");
    let mut runtime = tab_runtime(temp.path(), 3);

    let first_tab = open_saved_tab(&mut runtime, "saved-0");
    let second_tab = open_saved_tab(&mut runtime, "saved-1");
    let projection = runtime.projection();

    assert_eq!(projection.tab_count, 2);
    assert_eq!(
        projection
            .tabs
            .iter()
            .map(|tab| tab.id.clone())
            .collect::<Vec<_>>(),
        vec![first_tab.clone(), second_tab.clone()]
    );
    assert_eq!(projection.active_tab_id, second_tab);
    assert_eq!(projection.tabs[0].title, "Session 0");
    assert_eq!(projection.tabs[1].title, "Session 1");
    assert!(projection.tabs.iter().all(|tab| tab.connected));
    assert_eq!(projection.tabs[0].state_text, "connected");
    // connected/disconnected/failed 由图标右下角的角标表达，标签上不再显示文字。
    assert_eq!(projection.tabs[0].connection_badge, "connected");
    assert!(!projection.tabs[0].active);
    assert!(projection.tabs[1].active);
    assert!(projection.has_active_session);
    assert_tab_invariants(&runtime);

    let activated = runtime.activate_tab(&first_tab).expect("activate tab");
    assert_eq!(activated.active_tab_id, first_tab);
    assert!(activated.tabs[0].active);
    assert!(!activated.tabs[1].active);
    assert_eq!(
        runtime.active_session_id.as_deref(),
        runtime.tabs[0].session_id()
    );
    assert_tab_invariants(&runtime);

    // §7 启用条件针对被右键的标签计算。
    let first_menu = runtime.prepare_tab_context_menu(&first_tab);
    assert!(first_menu.tab_menu_close_others_enabled);
    assert!(!first_menu.tab_menu_close_left_enabled);
    assert!(first_menu.tab_menu_close_right_enabled);
    assert!(first_menu.tab_menu_close_all_enabled);
    assert!(!first_menu.tab_menu_close_disconnected_enabled);
    let second_menu = runtime.prepare_tab_context_menu(&second_tab);
    assert!(second_menu.tab_menu_close_left_enabled);
    assert!(!second_menu.tab_menu_close_right_enabled);

    assert!(runtime.activate_tab("missing-tab").is_err());
    assert_eq!(runtime.prepare_tab_context_menu("missing-tab").tab_count, 2);
}

#[test]
fn duplicate_saved_session_opens_distinct_tabs_and_runtimes() {
    let temp = tempdir().expect("tempdir");
    let mut runtime = tab_runtime(temp.path(), 2);

    let first_tab = open_saved_tab(&mut runtime, "saved-0");
    let first_session = runtime.tabs[0]
        .session_id()
        .expect("terminal tab")
        .to_owned();
    let second_tab = open_saved_tab(&mut runtime, "saved-0");
    let second_session = runtime.tabs[1]
        .session_id()
        .expect("terminal tab")
        .to_owned();

    assert_ne!(first_tab, second_tab);
    assert_ne!(first_session, second_session);
    assert_eq!(runtime.tabs.len(), 2);
    assert!(runtime.sessions.contains_key(&first_session));
    assert!(runtime.sessions.contains_key(&second_session));
    assert!(runtime.sessions[&first_session].shell_session.is_some());
    assert!(runtime.sessions[&second_session].shell_session.is_some());
    assert_tab_invariants(&runtime);

    // 关闭其中一个标签只清理它自己的运行时。
    let confirmed = close_tab_confirmed(&mut runtime, &first_tab);
    assert_eq!(confirmed.tab_count, 1);
    assert_eq!(confirmed.active_tab_id, second_tab);
    assert!(!runtime.sessions.contains_key(&first_session));
    assert!(runtime.sessions.contains_key(&second_session));
    assert_tab_invariants(&runtime);
}

#[test]
fn reusing_a_tab_keeps_core_binding_on_the_replacement_session() {
    let temp = tempdir().expect("tempdir");
    let mut runtime = tab_runtime(temp.path(), 2);
    let tab_id = open_saved_tab(&mut runtime, "saved-0");
    let old_key = runtime
        .tabs
        .iter()
        .find(|tab| tab.tab_id == tab_id)
        .and_then(|tab| tab.session_id())
        .expect("old session")
        .to_owned();
    runtime
        .disconnect_session_by_key(&old_key)
        .expect("disconnect to fallback local shell");
    let fallback_key = runtime.active_session_key().expect("fallback local shell");
    let core_tab = |rt: &AppRuntime| {
        rt.dispatcher
            .manager()
            .tab(&yshell_core::TabId::new(tab_id.clone()))
            .expect("core tab")
            .session_id()
            .as_str()
            .to_owned()
    };
    assert_eq!(core_tab(&runtime), fallback_key);

    // Reusing the fallback tab for another session replaces the runtime in
    // place; the core tab entry must follow the replacement session (the old
    // runtime release must not delete the reborn tab).
    let projection = runtime.open_saved_session("saved-1").expect("open saved-1");
    assert_eq!(projection.tab_count, 1);
    let new_key = runtime.active_session_key().expect("new session");
    assert_ne!(new_key, fallback_key);
    assert_eq!(core_tab(&runtime), new_key);
    assert!(!runtime.sessions.contains_key(&fallback_key));
}

#[test]
fn binding_a_new_page_replaces_its_local_core_session_with_the_remote_one() {
    let temp = tempdir().expect("tempdir");
    let mut runtime = tab_runtime(temp.path(), 1);
    runtime.open_new_tab();
    let tab_id = runtime.active_tab_id.clone().expect("new page tab");
    let local_key = runtime.active_session_key().expect("new page local shell");
    assert!(runtime.sessions[&local_key].is_local());
    assert_eq!(
        runtime
            .dispatcher
            .manager()
            .tab(&yshell_core::TabId::new(tab_id.clone()))
            .expect("core new page tab")
            .session_id()
            .as_str(),
        local_key
    );

    let projection = runtime.open_saved_session("saved-0").expect("open saved");
    assert_eq!(projection.tab_count, 1);
    let remote_key = runtime.active_session_key().expect("remote session");
    assert_ne!(remote_key, local_key);
    assert!(!runtime.sessions[&remote_key].is_local());
    let tab = runtime
        .tabs
        .iter()
        .find(|tab| tab.tab_id == tab_id)
        .expect("tab");
    assert_eq!(tab.session_id(), Some(remote_key.as_str()));
    assert_eq!(tab.kind.mode_text(), "terminal");
    assert_eq!(
        runtime
            .dispatcher
            .manager()
            .tab(&yshell_core::TabId::new(tab_id))
            .expect("core tab")
            .session_id()
            .as_str(),
        remote_key
    );
}

#[test]
fn reconnect_validation_fails_before_creating_a_new_page() {
    let temp = tempdir().expect("tempdir");
    let mut runtime = tab_runtime(temp.path(), 2);
    let tab_id = open_saved_tab(&mut runtime, "saved-0");
    let original_key = runtime.active_session_key().expect("live session");
    let before = runtime.tabs.len();

    // A saved profile with an algorithm this build does not support must fail
    // validation before any fresh local-shell page is created.
    for folder in &mut runtime.config_document.folders {
        for session in &mut folder.sessions {
            if session.id == "saved-0" {
                session.algorithms = Some(yshell_ssh::SshAlgorithmPolicy {
                    kex: vec!["ancient-kex".to_owned()],
                    ..yshell_ssh::SshAlgorithmPolicy::default()
                });
            }
        }
    }
    let projection = runtime
        .reconnect_tab_session(&tab_id)
        .expect("reconnect with invalid algorithms");
    assert_eq!(runtime.tabs.len(), before, "no stray new page");
    assert_eq!(projection.status_kind, "session-reconnect-target-invalid");
    assert!(projection.status_text.contains("ancient-kex"));
    assert_eq!(runtime.active_tab_id.as_deref(), Some(tab_id.as_str()));
    assert!(runtime.sessions.contains_key(&original_key));

    // A deleted saved profile is also detected before any page is created.
    for folder in &mut runtime.config_document.folders {
        folder.sessions.retain(|session| session.id != "saved-0");
    }
    let projection = runtime
        .reconnect_tab_session(&tab_id)
        .expect("reconnect with missing profile");
    assert_eq!(runtime.tabs.len(), before, "no stray new page");
    assert_eq!(projection.status_kind, "session-reconnect-target-missing");
    assert_eq!(runtime.active_tab_id.as_deref(), Some(tab_id.as_str()));
    assert!(runtime.sessions.contains_key(&original_key));
}

#[test]
fn reconnecting_an_online_sftp_tab_opens_a_new_terminal_tab_and_keeps_sftp() {
    let temp = tempdir().expect("tempdir");
    let mut runtime = tab_runtime(temp.path(), 2);
    let sftp_tab = runtime
        .open_saved_session_sftp("saved-0")
        .expect("open sftp")
        .active_tab_id;
    let sftp_key = runtime.active_session_key().expect("sftp session");
    assert!(runtime.sessions[&sftp_key].is_sftp());
    let online = runtime.projection();
    assert!(
        online.connection_toolbar_disconnect_enabled,
        "online SFTP is a live remote connection"
    );
    assert!(online.connection_toolbar_reconnect_enabled);
    assert!(!online.connection_toolbar_encoding_enabled);
    assert_eq!(online.connection_toolbar_encoding_id, "utf-8");

    let projection = runtime
        .reconnect_tab_session(&sftp_tab)
        .expect("reconnect online sftp");
    assert_eq!(runtime.tabs.len(), 2, "online SFTP is never replaced");
    assert_ne!(projection.active_tab_id, sftp_tab);
    assert_eq!(projection.active_tab_mode_text, "terminal");
    let new_key = runtime.active_session_key().expect("reconnected terminal");
    let new_session = runtime.sessions.get(&new_key).expect("new session");
    assert!(!new_session.is_sftp());
    assert_eq!(new_session.state, SessionState::Connected);
    assert!(runtime.sessions.contains_key(&sftp_key));
    let old_tab = runtime
        .tabs
        .iter()
        .find(|tab| tab.tab_id == sftp_tab)
        .expect("original sftp tab");
    assert!(old_tab.is_sftp());
}

#[test]
fn reconnecting_a_disconnected_sftp_tab_reuses_it_as_a_terminal() {
    let temp = tempdir().expect("tempdir");
    let mut runtime = tab_runtime(temp.path(), 2);
    let sftp_tab = runtime
        .open_saved_session_sftp("saved-0")
        .expect("open sftp")
        .active_tab_id;
    let old_key = runtime.active_session_key().expect("sftp session");
    runtime
        .disconnect_session_by_key(&old_key)
        .expect("disconnect sftp");
    let disconnected = runtime.projection();
    assert_eq!(disconnected.active_tab_mode_text, "sftp");
    assert!(!disconnected.connection_toolbar_disconnect_enabled);
    assert!(disconnected.connection_toolbar_reconnect_enabled);
    assert!(!disconnected.connection_toolbar_encoding_enabled);
    assert!(!runtime.tabs[0].local_shell_fallback);
    assert_eq!(
        runtime.sessions[&old_key].state,
        SessionState::Disconnected,
        "SFTP that was connected honestly stays in its disconnected SFTP view"
    );

    let projection = runtime
        .reconnect_tab_session(&sftp_tab)
        .expect("reconnect disconnected sftp");
    assert_eq!(runtime.tabs.len(), 1);
    assert_eq!(projection.active_tab_id, sftp_tab);
    assert_eq!(projection.active_tab_mode_text, "terminal");
    let new_key = runtime.active_session_key().expect("reconnected terminal");
    assert_ne!(new_key, old_key);
    assert!(!runtime.sessions[&new_key].is_sftp());
    assert_eq!(runtime.sessions[&new_key].state, SessionState::Connected);
    assert!(!runtime.tabs[0].local_shell_fallback);
}

#[test]
fn first_sftp_failure_falls_back_to_a_local_shell_in_the_same_tab() {
    use yshell_core::CommandDispatcher as _;

    let temp = tempdir().expect("tempdir");
    let mut runtime = tab_runtime(temp.path(), 1);
    let profile = runtime
        .config_document
        .find_session("saved-0")
        .cloned()
        .expect("saved profile");
    let mut session = crate::session_runtime::SessionRuntime::from_profile(
        &profile,
        runtime.allocate_runtime_ordinal(),
    );
    session.set_view_mode(crate::session_runtime::SessionViewMode::Sftp);
    // Match the real activation state: a first SFTP attempt is connecting,
    // not an Idle inventory placeholder (attach_sftp_tab drops those).
    session.set_state(SessionState::Connecting);
    let tab_id = runtime.allocate_tab_id();
    session.retarget_tab_id(&tab_id);
    let key = session.session_id().clone();
    runtime
        .dispatcher
        .dispatch(yshell_core::SessionCommand::OpenSession {
            tab_id: yshell_core::TabId::new(tab_id.clone()),
            session_id: key.clone(),
        })
        .expect("core open");
    runtime.sessions.insert(key.as_str().to_owned(), session);
    runtime.attach_sftp_tab(&tab_id, key.as_str());
    assert!(runtime.tabs[0].is_sftp());
    assert!(!runtime.sessions[key.as_str()].was_ever_connected());

    let error = yshell_ssh::SshError::new(yshell_ssh::SshErrorKind::Handshake, "handshake failed");
    let _ = runtime
        .handle_runtime_shell_open_error(key.as_str(), &key, error)
        .expect("handle first sftp failure");
    assert!(!runtime.sessions.contains_key(key.as_str()));
    let fallback_key = runtime.active_session_key().expect("fallback local shell");
    assert!(runtime.sessions[&fallback_key].is_local());
    let tab = runtime
        .tabs
        .iter()
        .find(|tab| tab.tab_id == tab_id)
        .expect("same tab");
    assert_eq!(tab.session_id(), Some(fallback_key.as_str()));
    assert!(tab.local_shell_fallback);
    assert_eq!(tab.kind.mode_text(), "terminal");
    assert_eq!(
        runtime.tab_display_title(&tab_id),
        "Session 0",
        "the fallback keeps the original connection title, not the local shell name"
    );
    assert!(
        tab.retained_remote_target.is_some(),
        "the failed SFTP target is retained for reconnect"
    );
    let projection = runtime.projection();
    assert_eq!(projection.status_connection_state_text, "disconnected");
    assert!(
        projection
            .status_connection_target_text
            .contains("host0.example.test"),
        "the status target stays the remote target: {}",
        projection.status_connection_target_text
    );
    assert_eq!(
        runtime
            .dispatcher
            .manager()
            .tab(&yshell_core::TabId::new(tab_id))
            .expect("core tab")
            .session_id()
            .as_str(),
        fallback_key,
        "core keeps the replacement local session on the same tab"
    );
}

#[test]
fn connection_encoding_switch_rejects_local_and_sftp_and_updates_remote_target() {
    let temp = tempdir().expect("tempdir");
    let mut runtime = tab_runtime(temp.path(), 1);

    // A SFTP view is not a terminal: encoding must be rejected and unchanged.
    let sftp_tab = runtime
        .open_saved_session_sftp("saved-0")
        .expect("open sftp")
        .active_tab_id;
    let sftp_key = runtime.active_session_key().expect("sftp session");
    let rejected_sftp = runtime
        .set_active_connection_encoding("gbk")
        .expect("encoding rejected through projection");
    assert_eq!(rejected_sftp.status_kind, "connection-encoding-unavailable");
    assert_eq!(
        runtime.sessions[&sftp_key].encoding.id(),
        "utf-8",
        "SFTP must keep its configured encoding"
    );
    assert!(rejected_sftp.sftp_available);

    // A local shell has no code page conversion either.
    let local_projection = runtime.open_local_terminal();
    assert_ne!(local_projection.active_tab_id, sftp_tab);
    let local_key = runtime.active_session_key().expect("local session");
    assert!(runtime.sessions[&local_key].is_local());
    let rejected_local = runtime
        .set_active_connection_encoding("gbk")
        .expect("encoding rejected for local shell");
    assert_eq!(
        rejected_local.status_kind,
        "connection-encoding-unavailable"
    );
    assert_eq!(runtime.sessions[&local_key].encoding.id(), "utf-8");

    // A connected remote terminal accepts a known encoding and remembers it on
    // the retained target without rewriting the saved session configuration.
    let remote_projection = runtime.open_saved_session("saved-0").expect("open saved");
    let remote_key = runtime.active_session_key().expect("remote session");
    assert!(!runtime.sessions[&remote_key].is_local());
    let profile_before = runtime
        .config_document
        .find_session("saved-0")
        .expect("saved profile")
        .encoding;
    let changed = runtime
        .set_active_connection_encoding("gbk")
        .expect("encoding accepted for remote terminal");
    assert_eq!(changed.status_kind, "connection-encoding-changed");
    assert_eq!(runtime.sessions[&remote_key].encoding.id(), "gbk");
    let remote_tab = runtime
        .tabs
        .iter()
        .find(|tab| tab.session_id() == Some(remote_key.as_str()))
        .expect("remote tab");
    assert_eq!(
        remote_tab
            .retained_remote_target
            .as_ref()
            .map(|target| target.encoding.id()),
        Some("gbk")
    );
    assert_eq!(
        runtime
            .config_document
            .find_session("saved-0")
            .expect("saved profile")
            .encoding,
        profile_before,
        "toolbar encoding must not rewrite the saved session"
    );
    // Unknown ids are an explicit Host error, never a silent no-op.
    assert!(runtime
        .set_active_connection_encoding("not-an-encoding")
        .is_err());
    assert!(remote_projection.has_active_session);
}

fn install_password_profile(runtime: &mut AppRuntime) {
    runtime.config_document.auth_profiles.insert(
        "auth-password".to_owned(),
        yshell_config::AuthProfile {
            id: "auth-password".to_owned(),
            name: "Password".to_owned(),
            method: yshell_config::AuthMethod::Password {
                secret_key: "fake://yshell/missing".to_owned(),
            },
        },
    );
    let mut profile = yshell_config::QuickConnectTarget {
        username: Some("root".to_owned()),
        host: "password.example.test".to_owned(),
        port: 2200,
    }
    .into_session_profile("saved-password");
    profile.auth_profile_id = Some("auth-password".to_owned());
    let folder = runtime
        .config_document
        .folders
        .iter_mut()
        .find(|folder| folder.id == SAVED_SESSIONS_FOLDER_ID)
        .expect("saved sessions root");
    folder.sessions.push(profile);
}

fn fresh_remote_runtime(
    runtime: &mut AppRuntime,
    profile_id: &str,
) -> crate::session_runtime::SessionRuntime {
    let profile = runtime
        .config_document
        .find_session(profile_id)
        .cloned()
        .expect("saved profile");
    crate::session_runtime::SessionRuntime::from_profile(
        &profile,
        runtime.allocate_runtime_ordinal(),
    )
}

#[test]
fn pending_password_prompt_new_page_is_not_reusable_and_cancel_or_failure_keeps_later_connection() {
    let temp = tempdir().expect("tempdir");
    let mut runtime = tab_runtime(temp.path(), 3);
    install_password_profile(&mut runtime);

    // No tabs: opening the password session creates a New Page with its local
    // shell, then mounts the password prompt on that page.
    let prompted = runtime
        .open_saved_session("saved-password")
        .expect("password prompt");
    assert!(prompted.password_prompt_visible);
    let pending_tab = runtime.active_tab_id.clone().expect("pending tab");
    assert!(runtime
        .tabs
        .iter()
        .find(|tab| tab.tab_id == pending_tab)
        .expect("pending tab entry")
        .is_new_tab());
    assert_eq!(runtime.tabs.len(), 1);
    assert!(
        !runtime.tab_reusable_for_new_session(&pending_tab),
        "a New Page waiting for a password must not be reusable"
    );
    assert_eq!(runtime.reusable_active_tab_id(), None);
    // Any other connection action (saved session / MCP share this Host route)
    // must open a fresh page, not reuse this pending tab.
    let routed_projection = runtime
        .open_saved_session("saved-0")
        .expect("open another saved session while password prompt is pending");
    assert!(routed_projection.has_active_session);
    let routed = runtime.active_tab_id.clone().expect("routed tab");
    assert_ne!(routed, pending_tab);
    assert_eq!(runtime.tabs.len(), 2);
    assert!(
        runtime
            .tabs
            .iter()
            .find(|tab| tab.tab_id == pending_tab)
            .expect("pending tab still present")
            .is_new_tab(),
        "the pending New Page must stay untouched by another connection"
    );
    assert!(runtime.pending_password_prompt.is_some());

    // Simulate a later normal connection landing on the pending tab (this is
    // what a buggy reuse path would do): cancelling the stale password prompt
    // must not replace that healthy connection with a local shell.
    let healthy = fresh_remote_runtime(&mut runtime, "saved-1");
    let _ = runtime
        .activate_runtime_session_bound(healthy, Some(pending_tab.clone()))
        .expect("activate healthy saved-1");
    let healthy_key = runtime
        .tabs
        .iter()
        .find(|tab| tab.tab_id == pending_tab)
        .and_then(|tab| tab.session_id())
        .expect("healthy tab session")
        .to_owned();
    assert!(!runtime.sessions[&healthy_key].is_local());
    assert_eq!(
        runtime.sessions[&healthy_key].state,
        SessionState::Connected
    );
    assert!(runtime.pending_password_prompt.is_some());

    let cancelled = runtime.cancel_password_prompt();
    assert!(!cancelled.password_prompt_visible);
    assert!(runtime.pending_password_prompt.is_none());
    let tab = runtime
        .tabs
        .iter()
        .find(|tab| tab.tab_id == pending_tab)
        .expect("pending tab entry");
    assert_eq!(tab.session_id(), Some(healthy_key.as_str()));
    assert!(!tab.local_shell_fallback);
    assert!(runtime.sessions.contains_key(&healthy_key));
    assert!(!runtime.sessions[&healthy_key].is_local());
    assert_eq!(
        runtime.sessions[&healthy_key].state,
        SessionState::Connected
    );

    // Password failure path: prompt again on a fresh page, let a later healthy
    // connection replace that page, then make the prompted target disappear so
    // submit_password reports an error instead of connecting.
    let prompted_again = runtime
        .open_saved_session("saved-password")
        .expect("password prompt again");
    assert!(prompted_again.password_prompt_visible);
    let pending_tab_two = runtime.active_tab_id.clone().expect("pending tab two");
    assert!(runtime
        .tabs
        .iter()
        .find(|tab| tab.tab_id == pending_tab_two)
        .expect("pending tab two entry")
        .is_new_tab());
    let healthy_two = fresh_remote_runtime(&mut runtime, "saved-2");
    let _ = runtime
        .activate_runtime_session_bound(healthy_two, Some(pending_tab_two.clone()))
        .expect("activate healthy saved-2");
    let healthy_two_key = runtime
        .tabs
        .iter()
        .find(|tab| tab.tab_id == pending_tab_two)
        .and_then(|tab| tab.session_id())
        .expect("healthy two tab session")
        .to_owned();
    assert!(!runtime.sessions[&healthy_two_key].is_local());
    assert_eq!(
        runtime.sessions[&healthy_two_key].state,
        SessionState::Connected
    );
    for folder in &mut runtime.config_document.folders {
        folder
            .sessions
            .retain(|profile| profile.id != "saved-password");
    }
    let failed = runtime
        .submit_password("hunter2")
        .expect("password failure is reported through the projection");
    assert!(!failed.password_prompt_visible);
    assert!(runtime.pending_password_prompt.is_none());
    let tab = runtime
        .tabs
        .iter()
        .find(|tab| tab.tab_id == pending_tab_two)
        .expect("pending tab two entry");
    assert_eq!(tab.session_id(), Some(healthy_two_key.as_str()));
    assert!(!tab.local_shell_fallback);
    assert!(runtime.sessions.contains_key(&healthy_two_key));
    assert!(!runtime.sessions[&healthy_two_key].is_local());
    assert_eq!(
        runtime.sessions[&healthy_two_key].state,
        SessionState::Connected,
        "a failed password submit must not replace a later healthy connection"
    );
}

#[test]
fn pending_probe_host_key_prompt_marks_new_page_unusable_and_cancel_keeps_later_connection() {
    let temp = tempdir().expect("tempdir");
    let mut runtime = tab_runtime(temp.path(), 2);
    runtime.open_new_tab();
    let pending_tab = runtime.active_tab_id.clone().expect("new page tab");
    assert!(runtime.tabs[0].is_new_tab());
    let resume_password = PendingPasswordPrompt {
        profile_id: "saved-0".to_owned(),
        host: "host0.example.test".to_owned(),
        port: 22,
        username: "user".to_owned(),
        auth_method: PendingPasswordAuthMethod::Password,
        reuse_tab_id: Some(pending_tab.clone()),
        view_mode: crate::session_runtime::SessionViewMode::Terminal,
    };
    runtime.pending_host_key_prompt = Some(PendingHostKeyPrompt {
        session_key: "session-probe-pending".to_owned(),
        host: "host0.example.test".to_owned(),
        port: 22,
        username: "user".to_owned(),
        presented: yshell_ssh::HostKeyFingerprint {
            algorithm: "ssh-ed25519".to_owned(),
            fingerprint: "sha256:test".to_owned(),
        },
        expected: None,
        known_hosts_path: runtime.config_store.known_hosts_file(),
        resume_password: Some(resume_password),
    });
    assert!(
        !runtime.tab_reusable_for_new_session(&pending_tab),
        "a New Page waiting for a probe host-key confirmation must not be reusable"
    );
    assert_eq!(runtime.reusable_active_tab_id(), None);
    let routed_projection = runtime
        .open_saved_session("saved-1")
        .expect("open another saved session while host-key prompt is pending");
    assert!(routed_projection.has_active_session);
    let routed = runtime.active_tab_id.clone().expect("routed tab");
    assert_ne!(routed, pending_tab);
    assert_eq!(runtime.tabs.len(), 2);
    assert!(
        runtime
            .tabs
            .iter()
            .find(|tab| tab.tab_id == pending_tab)
            .expect("pending tab still present")
            .is_new_tab(),
        "the pending New Page must stay untouched by another connection"
    );
    assert!(runtime.pending_host_key_prompt.is_some());

    // A later healthy connection lands on the pending tab; cancelling the
    // stale probe host-key prompt must leave that connection untouched.
    let healthy = fresh_remote_runtime(&mut runtime, "saved-0");
    let _ = runtime
        .activate_runtime_session_bound(healthy, Some(pending_tab.clone()))
        .expect("activate healthy saved-0");
    let healthy_key = runtime
        .tabs
        .iter()
        .find(|tab| tab.tab_id == pending_tab)
        .and_then(|tab| tab.session_id())
        .expect("healthy tab session")
        .to_owned();
    assert!(!runtime.sessions[&healthy_key].is_local());
    assert_eq!(
        runtime.sessions[&healthy_key].state,
        SessionState::Connected
    );

    let cancelled = runtime.cancel_host_key_prompt();
    assert!(!cancelled.host_key_prompt_visible);
    assert!(runtime.pending_host_key_prompt.is_none());
    let tab = runtime
        .tabs
        .iter()
        .find(|tab| tab.tab_id == pending_tab)
        .expect("pending tab entry");
    assert_eq!(tab.session_id(), Some(healthy_key.as_str()));
    assert!(!tab.local_shell_fallback);
    assert!(runtime.sessions.contains_key(&healthy_key));
    assert!(!runtime.sessions[&healthy_key].is_local());
    assert_eq!(
        runtime.sessions[&healthy_key].state,
        SessionState::Connected
    );

    // The same probe prompt bound to a reused (non-NewTab) local-shell tab
    // must also block reuse until it is cancelled.
    let local_tab = runtime.open_local_terminal().active_tab_id;
    assert!(
        runtime.tab_reusable_for_new_session(&local_tab),
        "a plain local shell tab is normally reusable"
    );
    runtime.pending_host_key_prompt = Some(PendingHostKeyPrompt {
        session_key: "session-probe-pending-local".to_owned(),
        host: "host0.example.test".to_owned(),
        port: 22,
        username: "user".to_owned(),
        presented: yshell_ssh::HostKeyFingerprint {
            algorithm: "ssh-ed25519".to_owned(),
            fingerprint: "sha256:test-local".to_owned(),
        },
        expected: None,
        known_hosts_path: runtime.config_store.known_hosts_file(),
        resume_password: Some(PendingPasswordPrompt {
            profile_id: "saved-0".to_owned(),
            host: "host0.example.test".to_owned(),
            port: 22,
            username: "user".to_owned(),
            auth_method: PendingPasswordAuthMethod::Password,
            reuse_tab_id: Some(local_tab.clone()),
            view_mode: crate::session_runtime::SessionViewMode::Terminal,
        }),
    });
    assert!(
        !runtime.tab_reusable_for_new_session(&local_tab),
        "a reused local-shell tab waiting for probe host-key confirmation must not be reusable"
    );
    assert_eq!(runtime.reusable_active_tab_id(), None);
    let routed = runtime
        .connection_target_tab_for_new_connection()
        .expect("new connection target for reused local tab");
    assert_ne!(routed, local_tab);
    let _ = runtime.cancel_host_key_prompt();
    assert!(runtime.pending_host_key_prompt.is_none());
}

#[test]
fn first_sftp_failure_from_reused_local_shell_keeps_the_old_screen() {
    use yshell_core::CommandDispatcher as _;

    let temp = tempdir().expect("tempdir");
    let mut runtime = tab_runtime(temp.path(), 1);
    runtime.open_new_tab();
    let tab_id = runtime.active_tab_id.clone().expect("new page tab");
    runtime.dismiss_quick_connect();
    let local_key = runtime.active_session_key().expect("new page local shell");
    runtime
        .send_active_terminal_input("echo KEEP_OLD_SCREEN\n")
        .expect("local shell input");
    let mut seen = false;
    for _ in 0..600 {
        let _ = runtime.poll_all_terminal_outputs();
        if runtime.sessions[&local_key]
            .visible_text()
            .contains("KEEP_OLD_SCREEN")
        {
            seen = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(
        seen,
        "the local shell's old screen marker must be visible before the SFTP open"
    );
    assert!(runtime.tabs[0].is_new_tab());

    // Reuse this local-shell page for an SFTP view, exactly like the real
    // activation does before the first connection attempt: the old screen is
    // carried into the SFTP runtime's hidden grid.
    let profile = runtime
        .config_document
        .find_session("saved-0")
        .cloned()
        .expect("saved profile");
    let mut sftp_runtime = crate::session_runtime::SessionRuntime::from_profile(
        &profile,
        runtime.allocate_runtime_ordinal(),
    );
    sftp_runtime.set_view_mode(crate::session_runtime::SessionViewMode::Sftp);
    // Match the real activation state: a first SFTP attempt is connecting,
    // not an Idle inventory placeholder (attach_sftp_tab drops those).
    sftp_runtime.set_state(SessionState::Connecting);
    sftp_runtime.retarget_tab_id(&tab_id);
    runtime.adopt_reused_tab_terminal_screen(&mut sftp_runtime, Some(tab_id.as_str()));
    assert!(
        sftp_runtime.visible_text().contains("KEEP_OLD_SCREEN"),
        "activation carries the reused local shell's screen into the SFTP runtime"
    );
    let sftp_key = sftp_runtime.session_id().clone();
    runtime
        .dispatcher
        .dispatch(yshell_core::SessionCommand::OpenSession {
            tab_id: yshell_core::TabId::new(tab_id.clone()),
            session_id: sftp_key.clone(),
        })
        .expect("core open sftp");
    runtime
        .sessions
        .insert(sftp_key.as_str().to_owned(), sftp_runtime);
    runtime.bind_runtime_tab(&tab_id, sftp_key.as_str(), true);
    assert!(runtime.tabs[0].is_sftp());
    assert!(!runtime.sessions[sftp_key.as_str()].was_ever_connected());

    // First SFTP failure (never connected): the same tab falls back to a local
    // shell and must keep the carried old screen instead of starting blank.
    let error = yshell_ssh::SshError::new(yshell_ssh::SshErrorKind::Handshake, "handshake failed");
    let _ = runtime
        .handle_runtime_shell_open_error(sftp_key.as_str(), &sftp_key, error)
        .expect("handle first sftp failure");
    assert!(!runtime.sessions.contains_key(sftp_key.as_str()));
    let fallback_key = runtime.active_session_key().expect("fallback local shell");
    assert!(runtime.sessions[&fallback_key].is_local());
    let tab = runtime
        .tabs
        .iter()
        .find(|tab| tab.tab_id == tab_id)
        .expect("same tab");
    assert!(tab.local_shell_fallback);
    assert_eq!(tab.kind.mode_text(), "terminal");
    let text = runtime.sessions[&fallback_key].visible_text();
    assert!(
        text.contains("KEEP_OLD_SCREEN"),
        "first SFTP failure fallback must keep the old carried screen: {text}"
    );
    assert_eq!(runtime.tabs.len(), 1, "fallback stays in the same tab");
}

#[test]
fn closing_active_tab_selects_right_neighbor_then_left() {
    let temp = tempdir().expect("tempdir");
    let mut runtime = tab_runtime(temp.path(), 3);
    let first_tab = open_saved_tab(&mut runtime, "saved-0");
    let second_tab = open_saved_tab(&mut runtime, "saved-1");
    let third_tab = open_saved_tab(&mut runtime, "saved-2");

    // 关闭非活动标签：活动标签与显示顺序保持不变。
    let after_inactive = close_tab_confirmed(&mut runtime, &second_tab);
    assert_eq!(
        after_inactive
            .tabs
            .iter()
            .map(|tab| tab.id.clone())
            .collect::<Vec<_>>(),
        vec![first_tab.clone(), third_tab.clone()]
    );
    assert_eq!(after_inactive.active_tab_id, third_tab);

    // 关闭活动标签：优先右侧相邻。
    runtime.activate_tab(&first_tab).expect("activate first");
    let after_right = close_tab_confirmed(&mut runtime, &first_tab);
    assert_eq!(after_right.active_tab_id, third_tab);
    assert_eq!(after_right.tab_count, 1);

    // 没有右侧相邻时回退到左侧。
    let after_last = close_tab_confirmed(&mut runtime, &third_tab);
    assert_eq!(after_last.tab_count, 0);
    assert_eq!(after_last.active_tab_id, "");
    assert!(after_last.tabs.is_empty());
    // TAB-6：零标签不再强制显示 QC；覆盖层保持关闭（D1：空工作区）。
    assert!(!after_last.quick_connect_visible);
    assert!(!after_last.has_active_session);
    assert!(runtime.active_session_id.is_none());
    assert_tab_invariants(&runtime);
}

#[test]
fn close_request_requires_confirmation_and_cancel_keeps_tabs() {
    let temp = tempdir().expect("tempdir");
    let mut runtime = tab_runtime(temp.path(), 1);
    let tab_id = open_saved_tab(&mut runtime, "saved-0");

    let pending = runtime.request_close_tab(&tab_id).expect("request close");
    assert!(pending.close_tabs_confirm_visible);
    assert!(pending.close_tabs_confirm_single);
    assert_eq!(pending.close_tabs_confirm_name_text, "Session 0");
    assert_eq!(pending.close_tabs_confirm_count, 1);
    assert_eq!(pending.close_tabs_confirm_active_count, 1);
    assert_eq!(
        pending.tab_count, 1,
        "nothing is closed before confirmation"
    );

    let canceled = runtime.cancel_close_tabs();
    assert!(!canceled.close_tabs_confirm_visible);
    assert_eq!(canceled.tab_count, 1);
    assert!(runtime.pending_close_tabs.is_none());

    let confirmed = close_tab_confirmed(&mut runtime, &tab_id);
    assert_eq!(confirmed.tab_count, 0);
    // TAB-6：关闭最后一个标签不打开 QC；空工作区保持空态（D1）。
    assert!(!confirmed.quick_connect_visible);
    assert!(confirmed.status_text.contains("Closed tab"));
    assert!(runtime.request_close_tab("missing-tab").is_err());
}

#[test]
fn idle_tab_closes_without_confirmation() {
    let temp = tempdir().expect("tempdir");
    let mut runtime = tab_runtime(temp.path(), 0);

    let opened = runtime.handle_new_session();
    assert_eq!(opened.tab_count, 1);
    assert_eq!(opened.tabs[0].state_text, "idle");
    assert!(!opened.tabs[0].connected);
    assert!(opened.tab_has_disconnected);

    let closed = runtime
        .request_close_tab(&opened.tabs[0].id)
        .expect("close idle tab");
    assert!(!closed.close_tabs_confirm_visible);
    assert_eq!(closed.tab_count, 0);
    assert_eq!(closed.active_tab_id, "");
    // TAB-6：零标签 + 覆盖层关闭 = 空工作区（D1）。
    assert!(!closed.quick_connect_visible);
    assert!(!closed.has_active_session);
    assert_tab_invariants(&runtime);
}

#[test]
fn batch_close_scopes_build_target_sets_and_keep_order() {
    let temp = tempdir().expect("tempdir");
    let mut runtime = tab_runtime(temp.path(), 5);
    let mut tabs = Vec::new();
    for index in 0..5 {
        tabs.push(open_saved_tab(&mut runtime, &format!("saved-{index}")));
    }
    // 断开 B/D（非活动连接），用于验证 disconnected scope 与确认计数。
    for index in [1usize, 3] {
        let key = runtime.tabs[index]
            .session_id()
            .expect("terminal tab")
            .to_owned();
        runtime
            .sessions
            .get_mut(&key)
            .unwrap()
            .set_state(SessionState::Disconnected);
    }
    assert!(runtime.projection().tab_has_disconnected);

    // disconnected：目标集合 = B/D，无需确认直接关闭。
    let closed = runtime
        .request_close_tabs(CLOSE_SCOPE_DISCONNECTED)
        .expect("close disconnected tabs");
    assert!(!closed.close_tabs_confirm_visible);
    assert_eq!(
        closed
            .tabs
            .iter()
            .map(|tab| tab.id.clone())
            .collect::<Vec<_>>(),
        vec![tabs[0].clone(), tabs[2].clone(), tabs[4].clone()]
    );
    assert_eq!(closed.active_tab_id, tabs[4]);
    assert!(!closed.tab_has_disconnected);

    // 未知 scope / 未知引用标签报错。
    assert!(runtime.request_close_tabs("bogus").is_err());
    assert!(runtime.request_close_tabs("others:missing").is_err());

    // others:<C> = A/E 两个活动连接；left:<C> 为空；right:<A> = C/E。
    for (scope, expected_count) in [
        (format!("others:{}", tabs[2]), 2usize),
        (format!("right:{}", tabs[0]), 2usize),
        (format!("left:{}", tabs[2]), 1usize),
    ] {
        let pending = runtime.request_close_tabs(&scope).expect("scope");
        assert!(pending.close_tabs_confirm_visible);
        assert!(!pending.close_tabs_confirm_single);
        assert_eq!(
            pending.close_tabs_confirm_count,
            i32::try_from(expected_count).unwrap()
        );
        assert_eq!(
            pending.close_tabs_confirm_active_count,
            i32::try_from(expected_count).unwrap()
        );
        runtime.cancel_close_tabs();
    }

    // all 的目标集合为全部三个标签（右→左关闭顺序）。
    let pending_all = runtime.request_close_tabs(CLOSE_SCOPE_ALL).expect("all");
    assert_eq!(pending_all.close_tabs_confirm_count, 3);
    assert_eq!(pending_all.close_tabs_confirm_active_count, 3);
    let pending = runtime.pending_close_tabs.clone().expect("pending close");
    assert_eq!(
        pending.tab_ids,
        vec![tabs[4].clone(), tabs[2].clone(), tabs[0].clone()]
    );
    runtime.cancel_close_tabs();

    // 确认 right:<A>：按右→左关闭 C/E；活动 E 被关后回退到存活的左侧 A。
    let _ = runtime.request_close_tabs(&format!("right:{}", tabs[0]));
    let confirmed = runtime
        .confirm_close_tabs_with(false)
        .expect("confirm batch");
    assert_eq!(confirmed.tab_count, 1);
    assert_eq!(confirmed.active_tab_id, tabs[0]);
    assert_tab_invariants(&runtime);
}

#[test]
fn batch_close_skips_already_closed_tabs_in_stable_order() {
    let temp = tempdir().expect("tempdir");
    let mut runtime = tab_runtime(temp.path(), 4);
    let mut tabs = Vec::new();
    for index in 0..4 {
        tabs.push(open_saved_tab(&mut runtime, &format!("saved-{index}")));
    }

    let _ = runtime.request_close_tabs(CLOSE_SCOPE_ALL).expect("all");
    let pending = runtime.pending_close_tabs.clone().expect("pending close");
    assert_eq!(
        pending.tab_ids,
        vec![
            tabs[3].clone(),
            tabs[2].clone(),
            tabs[1].clone(),
            tabs[0].clone()
        ]
    );
    // 模拟一个目标标签已被其它路径关闭：确认时跳过，不 panic。
    runtime.close_tab_immediate(&tabs[2]);
    let confirmed = runtime
        .confirm_close_tabs_with(false)
        .expect("confirm batch");
    // Close All Tabs keeps the window open by opening one fresh New Tab when
    // the window empties (6fd7093); the three remaining targets were closed.
    assert_eq!(confirmed.tab_count, 1);
    assert!(runtime.tabs[0].is_new_tab(), "Close All reopens a New Tab");
    assert!(
        runtime.tabs[0].session_id().is_some() && confirmed.has_active_session,
        "the reopened New Tab must already run its local shell"
    );
    let reopened_key = runtime.tabs[0].session_id().expect("local shell key");
    assert!(runtime.sessions[reopened_key].is_local());
    assert!(
        !tabs.contains(&runtime.tabs[0].tab_id),
        "the reopened New Tab is not one of the closed targets"
    );
    // The reopened New Tab is a Quick Connect page, so the workspace shows it
    // instead of leaving an empty window behind.
    assert!(confirmed.quick_connect_visible);
    assert_eq!(confirmed.status_text, "Closed 3 tab(s).");
    assert_tab_invariants(&runtime);
}

#[test]
fn close_scopes_stay_inside_the_anchor_pane() {
    let temp = tempdir().expect("tempdir");
    let mut runtime = tab_runtime(temp.path(), 4);
    let tab0 = open_saved_tab(&mut runtime, "saved-0");
    let tab1 = open_saved_tab(&mut runtime, "saved-1");
    let tab2 = open_saved_tab(&mut runtime, "saved-2");
    let tab3 = open_saved_tab(&mut runtime, "saved-3");

    // 左叶 [tab0, tab1]，右叶 [tab3, tab2]。
    let split = runtime.place_tab_split(&tab3, 0, "right").expect("split");
    assert_eq!(split.workspace_split.leaves.len(), 2);
    let right_pane = u64::try_from(split.workspace_split.leaves[1].pane_id).expect("pane id");
    let moved = runtime
        .move_tab_to_pane(&tab2, right_pane)
        .expect("move tab to right pane");
    assert_eq!(moved.workspace_split.leaves.len(), 2);

    // 左叶的菜单只看左叶的两个标签。
    let left_menu = runtime.prepare_tab_context_menu(&tab0);
    assert!(left_menu.tab_menu_close_others_enabled);
    assert!(!left_menu.tab_menu_close_left_enabled);
    assert!(left_menu.tab_menu_close_right_enabled);
    assert!(left_menu.tab_menu_close_all_enabled);
    assert_eq!(
        runtime
            .close_scope_targets(CLOSE_SCOPE_ALL)
            .expect("left close all"),
        vec![tab0.clone(), tab1.clone()]
    );
    assert_eq!(
        runtime
            .close_scope_targets(&format!("others:{tab0}"))
            .expect("left close others"),
        vec![tab1.clone()]
    );

    // 右叶的菜单只看右叶的两个标签。
    let right_menu = runtime.prepare_tab_context_menu(&tab2);
    assert!(right_menu.tab_menu_close_left_enabled);
    assert!(!right_menu.tab_menu_close_right_enabled);
    assert!(right_menu.tab_menu_close_all_enabled);
    assert_eq!(
        runtime
            .close_scope_targets(CLOSE_SCOPE_ALL)
            .expect("right close all"),
        vec![tab3.clone(), tab2.clone()]
    );

    // 在左叶执行 Close All：右叶标签与连接必须保留。
    let _ = runtime.prepare_tab_context_menu(&tab0);
    let pending = runtime
        .request_close_tabs(CLOSE_SCOPE_ALL)
        .expect("close left pane");
    assert!(pending.close_tabs_confirm_visible);
    let closed = runtime
        .confirm_close_tabs_with(false)
        .expect("confirm left close");
    assert_eq!(
        closed
            .tabs
            .iter()
            .map(|tab| tab.id.clone())
            .collect::<Vec<_>>(),
        vec![tab2.clone(), tab3.clone()]
    );
    assert_tab_invariants(&runtime);
}

#[test]
fn disabled_close_confirmation_closes_active_tab_immediately() {
    let temp = tempdir().expect("tempdir");
    let mut runtime = tab_runtime(temp.path(), 1);
    let tab = open_saved_tab(&mut runtime, "saved-0");

    runtime
        .set_confirm_close_session(false)
        .expect("disable close confirmation");
    assert!(!runtime.confirm_close_session_enabled());

    let closed = runtime.request_close_tab(&tab).expect("close active tab");
    assert!(!closed.close_tabs_confirm_visible);
    assert_eq!(closed.tab_count, 0);

    let persisted = ConfigStore::new(temp.path())
        .load_or_recover()
        .expect("reload config")
        .document
        .ui
        .confirm_close_session;
    assert!(!persisted);
}

#[test]
fn disabled_batch_close_reports_disconnected_connections() {
    let temp = tempdir().expect("tempdir");
    let mut runtime = tab_runtime(temp.path(), 2);
    let _first = open_saved_tab(&mut runtime, "saved-0");
    let _second = open_saved_tab(&mut runtime, "saved-1");
    runtime
        .set_confirm_close_session(false)
        .expect("disable close confirmation");

    let closed = runtime
        .request_close_tabs(CLOSE_SCOPE_ALL)
        .expect("close all");
    assert!(!closed.close_tabs_confirm_visible);
    // Close All Tabs reopens a fresh New Tab instead of leaving an empty window.
    assert_eq!(closed.tab_count, 1);
    assert!(runtime.tabs[0].is_new_tab(), "Close All reopens a New Tab");
    assert!(
        runtime.tabs[0].session_id().is_some() && closed.has_active_session,
        "the reopened New Tab must already run its local shell"
    );
    assert!(
        closed
            .status_text
            .contains("2 active connection(s) were disconnected without confirmation"),
        "status must report the disconnected connections: {}",
        closed.status_text
    );
}

#[test]
fn dont_ask_again_disables_close_confirmation_and_persists() {
    let temp = tempdir().expect("tempdir");
    let mut runtime = tab_runtime(temp.path(), 2);
    let _first = open_saved_tab(&mut runtime, "saved-0");
    let _second = open_saved_tab(&mut runtime, "saved-1");

    let pending = runtime
        .request_close_tabs(CLOSE_SCOPE_ALL)
        .expect("close all");
    assert!(pending.close_tabs_confirm_visible);

    let confirmed = runtime
        .confirm_close_tabs_with(true)
        .expect("confirm with dont-ask-again");
    // Close All Tabs reopens a fresh New Tab instead of leaving an empty window.
    assert_eq!(confirmed.tab_count, 1);
    assert!(runtime.tabs[0].is_new_tab(), "Close All reopens a New Tab");
    assert!(
        runtime.tabs[0].session_id().is_some() && confirmed.has_active_session,
        "the reopened New Tab must already run its local shell"
    );
    assert!(!runtime.confirm_close_session_enabled());

    let persisted = ConfigStore::new(temp.path())
        .load_or_recover()
        .expect("reload config")
        .document
        .ui
        .confirm_close_session;
    assert!(!persisted);
}

#[test]
fn poll_all_prioritizes_active_tab_and_rotates_the_cursor() {
    let temp = tempdir().expect("tempdir");
    let mut runtime = tab_runtime(temp.path(), 10);
    for index in 0..10 {
        open_saved_tab(&mut runtime, &format!("saved-{index}"));
    }
    let session_keys: Vec<String> = runtime
        .tabs
        .iter()
        .filter_map(|tab| tab.session_id().map(str::to_owned))
        .collect();
    for (index, session_key) in session_keys.iter().enumerate() {
        queue_shell_output(&mut runtime, session_key, &format!("marker-{index}"));
    }

    let projection = runtime
        .poll_all_terminal_outputs()
        .expect("poll tick")
        .expect("active output must refresh the projection");
    assert_eq!(projection.tab_count, 10);
    // 活动标签（最后一个）在游标轮转之前就被消费。
    assert!(runtime.sessions[&session_keys[9]]
        .visible_text()
        .contains("marker-9"));
    // 单 tick 上限 8：1 个活动 + 前 7 个后台标签。
    for (index, session_key) in session_keys.iter().enumerate().take(7) {
        assert!(
            runtime.sessions[session_key]
                .visible_text()
                .contains(&format!("marker-{index}")),
            "session {index} should be polled in the first tick"
        );
    }
    for (index, session_key) in session_keys.iter().enumerate().skip(7).take(2) {
        assert!(
            !runtime.sessions[session_key]
                .visible_text()
                .contains(&format!("marker-{index}")),
            "session {index} must wait for the next tick"
        );
    }
    assert_eq!(runtime.terminal_poll_cursor, 7);

    // 第二个 tick 补完剩余会话；后台输出会累加未读并刷新标签条。
    let second = runtime
        .poll_all_terminal_outputs()
        .expect("second tick")
        .expect("background output marks the remaining tabs unread");
    assert!(second.tabs.iter().any(|tab| tab.unread > 0));
    for (index, session_key) in session_keys.iter().enumerate() {
        assert!(runtime.sessions[session_key]
            .visible_text()
            .contains(&format!("marker-{index}")));
    }
    assert_eq!(runtime.terminal_poll_cursor, 5);
}

#[test]
fn background_output_updates_grid_and_background_close_refreshes_tabs() {
    let temp = tempdir().expect("tempdir");
    let mut runtime = tab_runtime(temp.path(), 2);
    open_saved_tab(&mut runtime, "saved-0");
    open_saved_tab(&mut runtime, "saved-1");
    let background_session = runtime.tabs[0]
        .session_id()
        .expect("terminal tab")
        .to_owned();

    queue_shell_output(&mut runtime, &background_session, "bg-only");
    let background_projection = runtime
        .poll_all_terminal_outputs()
        .expect("background poll")
        .expect("background output marks the tab unread and refreshes the tab strip");
    assert_eq!(background_projection.tabs[0].unread, 1);
    assert!(runtime.sessions[&background_session]
        .visible_text()
        .contains("bg-only"));

    // Background shell closed: the remote terminal falls back to a local shell
    // in the same tab (old output kept, tab honestly reports disconnected);
    // the tab strip projection must refresh.
    runtime
        .sessions
        .get_mut(&background_session)
        .expect("background session")
        .shell_session
        .as_mut()
        .unwrap()
        .disconnect()
        .expect("disconnect background shell");
    let projection = runtime
        .poll_all_terminal_outputs()
        .expect("state poll")
        .expect("background state change must refresh the projection");
    assert_eq!(projection.tabs[0].state_text, "disconnected");
    assert!(projection.tabs[0].local_shell_fallback);
    assert_eq!(projection.tabs[0].connection_badge, "disconnected");
    assert!(!projection.tabs[0].connected);
    assert!(projection.tab_has_disconnected);
    // 活动标签不受影响。
    assert!(projection.tabs[1].connected);
    assert_eq!(projection.active_tab_id, runtime.tabs[1].tab_id);
}

#[test]
fn split_with_one_session_opens_sibling_tab() {
    let temp = tempdir().expect("tempdir");
    let mut runtime = tab_runtime(temp.path(), 1);
    let first_tab = open_saved_tab(&mut runtime, "saved-0");
    assert_eq!(runtime.tabs.len(), 1);

    let projection = runtime
        .split_workspace("right")
        .expect("split should open a sibling session");
    assert_eq!(runtime.tabs.len(), 2);
    assert!(projection.workspace_split.active);
    assert_eq!(projection.workspace_split.pane_count, 2);
    assert!(!projection.workspace_split.pane0_empty);
    assert!(!projection.workspace_split.pane1_empty);
    assert_eq!(projection.workspace_split.pane0_tab_id, first_tab);
    assert_ne!(projection.workspace_split.pane1_tab_id, first_tab);
    assert_eq!(
        projection.workspace_split.pane1_tab_id,
        projection.active_tab_id
    );
    assert_eq!(projection.workspace_split.pane0_tabs.len(), 1);
    assert_eq!(projection.workspace_split.pane1_tabs.len(), 1);
    assert_eq!(projection.workspace_split.pane0_tabs[0].id, first_tab);
    assert_tab_invariants(&runtime);
}

#[test]
fn split_with_two_sessions_reuses_existing_neighbor() {
    let temp = tempdir().expect("tempdir");
    let mut runtime = tab_runtime(temp.path(), 2);
    let first_tab = open_saved_tab(&mut runtime, "saved-0");
    let second_tab = open_saved_tab(&mut runtime, "saved-1");
    assert_eq!(runtime.tabs.len(), 2);

    let projection = runtime.split_workspace("down").expect("split");
    assert_eq!(runtime.tabs.len(), 2, "must not open a third tab");
    assert!(projection.workspace_split.active);
    assert_eq!(projection.workspace_split.pane0_tab_id, first_tab);
    assert_eq!(projection.workspace_split.pane1_tab_id, second_tab);
    assert_tab_invariants(&runtime);
}

#[test]
fn duplicate_tab_opens_sibling_session() {
    let temp = tempdir().expect("tempdir");
    let mut runtime = tab_runtime(temp.path(), 1);
    let first_tab = open_saved_tab(&mut runtime, "saved-0");
    let first_session = runtime.tabs[0]
        .session_id()
        .expect("terminal tab")
        .to_owned();

    let projection = runtime.duplicate_tab(&first_tab).expect("duplicate");
    assert_eq!(runtime.tabs.len(), 2);
    assert_ne!(projection.active_tab_id, first_tab);
    let second_session = runtime.tabs[1]
        .session_id()
        .expect("duplicated tab")
        .to_owned();
    assert_ne!(first_session, second_session);
    assert_tab_invariants(&runtime);
}

#[test]
fn rename_tab_updates_title_without_changing_tab_count() {
    // 原型：Rename Tab → 原地改名；Rust 只改 custom_title，不重连/复制。
    let temp = tempdir().expect("tempdir");
    let mut runtime = tab_runtime(temp.path(), 1);
    let tab_id = open_saved_tab(&mut runtime, "saved-0");
    let before = runtime.tabs.len();

    let projection = runtime.rename_tab(&tab_id, "renamed-lab").expect("rename");
    assert_eq!(runtime.tabs.len(), before);
    assert_eq!(projection.active_tab_id, tab_id);
    assert_eq!(runtime.tab_display_title(&tab_id), "renamed-lab");
    assert_tab_invariants(&runtime);
}

#[test]
fn opening_a_saved_session_reuses_a_disconnected_tab() {
    let temp = tempdir().expect("tempdir");
    let mut runtime = tab_runtime(temp.path(), 2);
    let tab_id = open_saved_tab(&mut runtime, "saved-0");
    let old_session = runtime.tabs[0]
        .session_id()
        .expect("terminal tab")
        .to_owned();
    runtime
        .send_active_terminal_input("echo keep-screen-across-sessions\n")
        .expect("send input");
    let marker = "test-shell received input: echo keep-screen-across-sessions";
    let before = runtime
        .sessions
        .get(&old_session)
        .expect("old session")
        .visible_lines()
        .join("\n");
    assert!(before.contains(marker), "{before}");
    runtime
        .disconnect_session_by_key(&old_session)
        .expect("disconnect");
    // Disconnect now falls back to a local shell in the same tab (the old
    // remote runtime is recycled). Simulate a stale cwd report on the fallback
    // runtime: it must not leak into the next remote session.
    let fallback_session = runtime.active_session_key().expect("fallback local shell");
    assert!(runtime.sessions[&fallback_session].is_local());
    runtime
        .sessions
        .get_mut(&fallback_session)
        .expect("fallback session still present")
        .terminal_grid
        .set_reported_cwd(Some("/old/saved-0".to_owned()));

    // 活动标签已断开：连接已保存会话时直接占用它（不新开标签）。
    let projection = runtime.open_saved_session("saved-1").expect("open saved");
    assert_eq!(runtime.tabs.len(), 1);
    assert_eq!(projection.active_tab_id, tab_id);
    let new_session = runtime.tabs[0]
        .session_id()
        .expect("terminal tab")
        .to_owned();
    assert_ne!(new_session, old_session);
    // 旧会话被彻底回收。
    assert!(!runtime.sessions.contains_key(&old_session));
    // 旧屏幕随标签保留，新会话的输出接在旧画面之后。
    let after = runtime
        .sessions
        .get(&new_session)
        .expect("new session")
        .visible_lines()
        .join("\n");
    assert!(
        after.contains(marker),
        "reused tab must keep the old screen: {after}"
    );
    assert!(
        after.contains("host1.example.test"),
        "new shell output must render on the kept screen: {after}"
    );
    assert!(
        after.find(marker) < after.find("host1.example.test"),
        "new shell output must continue after the kept screen: {after}"
    );
    assert!(
        runtime.sessions[&new_session].reported_cwd().is_none(),
        "the old shell-reported cwd must not leak into the new session"
    );
    let pty = runtime.sessions[&new_session].current_pty_size();
    let grid = &runtime.sessions[&new_session].terminal_grid;
    assert_eq!(
        (grid.columns, grid.rows),
        (pty.columns, pty.rows),
        "the carried grid must match the new runtime's seeded PTY size"
    );
    assert!(
        projection
            .terminal_visible_lines
            .join("\n")
            .contains(marker),
        "the kept screen must be visible in the projection"
    );
    assert_tab_invariants(&runtime);
}

#[test]
fn quick_connect_reusing_a_disconnected_tab_keeps_its_screen() {
    let temp = tempdir().expect("tempdir");
    let mut runtime = tab_runtime(temp.path(), 2);
    let tab_id = open_saved_tab(&mut runtime, "saved-0");
    runtime
        .send_active_terminal_input("echo keep-screen-on-quick-connect\n")
        .expect("send input");
    let marker = "test-shell received input: echo keep-screen-on-quick-connect";
    let old_session = runtime.tabs[0]
        .session_id()
        .expect("terminal tab")
        .to_owned();
    runtime
        .disconnect_session_by_key(&old_session)
        .expect("disconnect");
    assert!(runtime
        .projection()
        .terminal_visible_lines
        .join("\n")
        .contains(marker));

    // Quick Connect 复用已断开的标签：换的是会话，不是这块屏幕。
    let projection = runtime
        .handle_quick_connect("bob@example.com:2222")
        .expect("quick connect");
    assert_eq!(
        runtime.tabs.len(),
        1,
        "the disconnected tab is reused in place"
    );
    assert_eq!(projection.active_tab_id, tab_id);
    let new_session = runtime.tabs[0]
        .session_id()
        .expect("terminal tab")
        .to_owned();
    assert_ne!(new_session, old_session);
    assert!(!runtime.sessions.contains_key(&old_session));
    let after = projection.terminal_visible_lines.join("\n");
    assert!(after.contains(marker), "old screen must be kept: {after}");
    // The old screen above already contains the previous connection's local
    // notices; the reused tab's new attempt must append its own Connecting
    // line once, with established/hint ahead of its new remote output.
    let connecting = "Connecting to example.com:2222...";
    let established = "Connection established.";
    let hint = "To escape to local shell, press 'Ctrl+Alt+]'.";
    let new_banner = "Connecting to example.com:2222 as bob";
    assert_eq!(
        after.lines().filter(|line| *line == connecting).count(),
        1,
        "new connection must show its Connecting line once: {after}"
    );
    let old_at = after.find(marker).expect("old marker");
    let connecting_at = after.find(connecting).expect("new Connecting line");
    assert!(
        old_at < connecting_at,
        "new connection notices must follow the kept old screen: {after}"
    );
    let new_tail = &after[connecting_at..];
    assert_eq!(
        new_tail.lines().filter(|line| *line == established).count(),
        1,
        "new connection must show established once: {after}"
    );
    assert_eq!(
        new_tail.lines().filter(|line| *line == hint).count(),
        1,
        "new connection must show the escape hint once: {after}"
    );
    let established_at = new_tail.find(established).expect("new established line");
    let hint_at = new_tail.find(hint).expect("new escape hint");
    let banner_at = new_tail.find(new_banner).expect("new shell output");
    assert!(
        established_at < hint_at && hint_at < banner_at,
        "new established/hint must precede new shell output: {after}"
    );
    assert!(
        after.contains(new_banner),
        "the new Quick Connect shell must write onto the kept screen: {after}"
    );
    assert_tab_invariants(&runtime);
}

#[test]
fn opening_a_saved_session_in_new_tab_starts_blank() {
    let temp = tempdir().expect("tempdir");
    let mut runtime = tab_runtime(temp.path(), 2);
    let first_tab = open_saved_tab(&mut runtime, "saved-0");
    let first_session = runtime.tabs[0]
        .session_id()
        .expect("terminal tab")
        .to_owned();
    runtime
        .send_active_terminal_input("echo only-in-the-first-tab\n")
        .expect("send input");
    let marker = "test-shell received input: echo only-in-the-first-tab";
    assert!(runtime.sessions[&first_session]
        .visible_lines()
        .join("\n")
        .contains(marker));

    // 明确要求新标签：既不复用旧标签，也不能把旧标签的屏幕复制过来。
    let projection = runtime
        .open_saved_session_in_new_tab("saved-1")
        .expect("open saved in new tab");
    assert_eq!(runtime.tabs.len(), 2);
    assert_ne!(projection.active_tab_id, first_tab);
    let new_session = runtime.tabs[1]
        .session_id()
        .expect("new terminal tab")
        .to_owned();
    let fresh = runtime.sessions[&new_session].visible_lines().join("\n");
    assert!(
        !fresh.contains(marker),
        "a brand-new tab must not inherit another tab's screen: {fresh}"
    );
    // 原标签的会话与屏幕不受影响。
    assert!(runtime.sessions.contains_key(&first_session));
    assert!(runtime.sessions[&first_session]
        .visible_lines()
        .join("\n")
        .contains(marker));
    assert_tab_invariants(&runtime);
}

#[test]
fn converting_a_new_tab_keeps_it_blank_instead_of_copying_another_tabs_screen() {
    let temp = tempdir().expect("tempdir");
    let mut runtime = tab_runtime(temp.path(), 2);
    let old_tab = open_saved_tab(&mut runtime, "saved-0");
    let old_session = runtime.tabs[0]
        .session_id()
        .expect("terminal tab")
        .to_owned();
    runtime
        .send_active_terminal_input("echo not-for-the-new-tab\n")
        .expect("send input");
    let marker = "test-shell received input: echo not-for-the-new-tab";
    assert!(runtime.sessions[&old_session]
        .visible_lines()
        .join("\n")
        .contains(marker));
    let new_tab = runtime.open_new_tab().active_tab_id.clone();
    assert_ne!(new_tab, old_tab);

    // 活动标签是 New Tab：就地转换，不能拿旁边旧标签的屏幕。
    let projection = runtime.open_saved_session("saved-1").expect("open saved");
    assert_eq!(runtime.tabs.len(), 2, "the New Tab is converted in place");
    assert_eq!(projection.active_tab_id, new_tab);
    let fresh = projection.terminal_visible_lines.join("\n");
    assert!(
        !fresh.contains(marker),
        "a New Tab had no screen to keep: {fresh}"
    );
    assert!(fresh.contains("host1.example.test"));
    // 旧标签仍是旧会话，画面还在。
    assert!(runtime.sessions.contains_key(&old_session));
    assert!(runtime.sessions[&old_session]
        .visible_lines()
        .join("\n")
        .contains(marker));
    assert_tab_invariants(&runtime);
}

#[test]
fn closing_a_disconnected_tab_does_not_carry_its_screen_to_the_next_tab() {
    let temp = tempdir().expect("tempdir");
    let mut runtime = tab_runtime(temp.path(), 2);
    let closed_tab = open_saved_tab(&mut runtime, "saved-0");
    let old_session = runtime.tabs[0]
        .session_id()
        .expect("terminal tab")
        .to_owned();
    runtime
        .send_active_terminal_input("echo should-not-reappear\n")
        .expect("send input");
    let marker = "test-shell received input: echo should-not-reappear";
    assert!(runtime.sessions[&old_session]
        .visible_lines()
        .join("\n")
        .contains(marker));
    runtime
        .disconnect_session_by_key(&old_session)
        .expect("disconnect");

    // 已断开的标签关闭时不弹确认：直接释放会话；屏幕不能留给别的标签。
    runtime
        .request_close_tab(&closed_tab)
        .expect("close disconnected tab");
    assert!(runtime.tabs.is_empty());
    assert!(!runtime.sessions.contains_key(&old_session));

    let projection = runtime.open_saved_session("saved-1").expect("open saved");
    assert_eq!(runtime.tabs.len(), 1);
    let fresh = projection.terminal_visible_lines.join("\n");
    assert!(
        !fresh.contains(marker),
        "a closed tab's screen must not leak into the next tab: {fresh}"
    );
    assert!(fresh.contains("host1.example.test"));
    assert_tab_invariants(&runtime);
}

#[test]
fn opening_an_sftp_session_in_a_disconnected_terminal_tab_keeps_the_hidden_snapshot() {
    let temp = tempdir().expect("tempdir");
    let mut runtime = tab_runtime(temp.path(), 2);
    let tab_id = open_saved_tab(&mut runtime, "saved-0");
    let old_session = runtime.tabs[0]
        .session_id()
        .expect("terminal tab")
        .to_owned();
    runtime
        .send_active_terminal_input("echo hidden-after-sftp\n")
        .expect("send input");
    let marker = "test-shell received input: echo hidden-after-sftp";
    assert!(runtime.sessions[&old_session]
        .visible_lines()
        .join("\n")
        .contains(marker));
    runtime
        .disconnect_session_by_key(&old_session)
        .expect("disconnect");

    // 旧标签原本是 Terminal：换绑成 SFTP 时旧屏幕仍保存在新 runtime 的
    // grid 上，只是 SFTP 页面不显示终端；绑定流程不能因此崩或丢失快照。
    let projection = runtime
        .open_saved_session_sftp("saved-1")
        .expect("open saved sftp");
    assert_eq!(runtime.tabs.len(), 1);
    assert_eq!(projection.active_tab_id, tab_id);
    assert!(runtime.tabs[0].is_sftp());
    let new_session = runtime.tabs[0].session_id().expect("sftp tab").to_owned();
    assert_ne!(new_session, old_session);
    assert!(!runtime.sessions.contains_key(&old_session));
    let new_runtime = runtime.sessions.get(&new_session).expect("new runtime");
    assert!(new_runtime.is_sftp());
    assert!(
        new_runtime.visible_lines().join("\n").contains(marker),
        "the old Terminal screen must stay on the new runtime's grid"
    );
    assert_tab_invariants(&runtime);
}

#[test]
fn reusing_a_disconnected_sftp_tab_for_a_terminal_session_starts_blank() {
    let temp = tempdir().expect("tempdir");
    let mut runtime = tab_runtime(temp.path(), 2);
    let tab_id = open_saved_tab(&mut runtime, "saved-0");
    let old_session = runtime.tabs[0]
        .session_id()
        .expect("terminal tab")
        .to_owned();
    runtime
        .send_active_terminal_input("echo hidden-behind-sftp\n")
        .expect("send input");
    let marker = "test-shell received input: echo hidden-behind-sftp";
    // 先切成 SFTP：Terminal → SFTP 结束终端，但旧 grid 还留在 runtime 里。
    runtime
        .switch_tab_to_sftp(&tab_id)
        .expect("switch tab to sftp");
    assert!(runtime.tabs[0].is_sftp());
    runtime
        .disconnect_session_by_key(&old_session)
        .expect("disconnect");
    assert!(runtime.sessions[&old_session]
        .visible_lines()
        .join("\n")
        .contains(marker));

    // 旧标签是 SFTP：用户看到的不是终端，复用它开新的终端会话应保持空白，
    // 不能把切换前隐藏的旧 grid 带过来。
    let projection = runtime.open_saved_session("saved-1").expect("open saved");
    assert_eq!(runtime.tabs.len(), 1);
    assert_eq!(projection.active_tab_id, tab_id);
    assert!(!runtime.tabs[0].is_sftp(), "the tab now hosts a terminal");
    let new_session = runtime.tabs[0]
        .session_id()
        .expect("terminal tab")
        .to_owned();
    assert_ne!(new_session, old_session);
    assert!(!runtime.sessions.contains_key(&old_session));
    let fresh = projection.terminal_visible_lines.join("\n");
    assert!(
        !fresh.contains(marker),
        "an old SFTP tab had no visible terminal screen to keep: {fresh}"
    );
    assert!(fresh.contains("host1.example.test"));
    assert_tab_invariants(&runtime);
}

#[test]
fn opening_a_saved_session_keeps_a_live_tab_and_opens_another() {
    let temp = tempdir().expect("tempdir");
    let mut runtime = tab_runtime(temp.path(), 2);
    let tab_id = open_saved_tab(&mut runtime, "saved-0");

    // 活动标签还连着：新会话另开标签，不动它。
    let projection = runtime.open_saved_session("saved-1").expect("open saved");
    assert_eq!(runtime.tabs.len(), 2);
    assert_ne!(projection.active_tab_id, tab_id);
    assert_eq!(projection.tabs[0].id, tab_id);
    assert_tab_invariants(&runtime);
}

#[test]
fn opening_a_saved_session_reuses_the_quick_connect_page_unless_new_tab_is_requested() {
    let temp = tempdir().expect("tempdir");
    let mut runtime = tab_runtime(temp.path(), 2);
    // b81ef1b：普通打开会就地复用活动的 New Tab / 快速连接页，避免每次连接
    // 都多出一个空闲标签（与 Quick Connect 提交一致）。
    let quick_connect_tab = runtime.open_new_tab().active_tab_id.clone();
    let projection = runtime.open_saved_session("saved-0").expect("open saved");
    assert_eq!(
        runtime.tabs.len(),
        1,
        "the quick connect page is converted in place"
    );
    assert_eq!(projection.active_tab_id, quick_connect_tab);
    assert!(
        runtime.tabs[0].session_id().is_some() && !runtime.tabs[0].is_new_tab(),
        "the reused tab now hosts the saved session"
    );
    assert_tab_invariants(&runtime);

    // 会话树的 “Open in New Tab” 走单独入口：始终新开标签，保留快速连接页
    // （sessions.rs 的 open_saved_session_in_new_tab）。
    let kept_quick_connect_tab = runtime.open_new_tab().active_tab_id.clone();
    let projection = runtime
        .open_saved_session_in_new_tab("saved-1")
        .expect("open saved in new tab");
    assert_eq!(
        runtime.tabs.len(),
        3,
        "Open in New Tab adds a tab and keeps the quick connect page"
    );
    assert!(runtime
        .tabs
        .iter()
        .any(|tab| tab.tab_id == kept_quick_connect_tab && tab.is_new_tab()));
    assert_ne!(projection.active_tab_id, kept_quick_connect_tab);
    assert_tab_invariants(&runtime);
}

#[test]
fn place_tab_split_creates_two_pane_layout() {
    let temp = tempdir().expect("tempdir");
    let mut runtime = tab_runtime(temp.path(), 2);
    let first_tab = open_saved_tab(&mut runtime, "saved-0");
    let second_tab = open_saved_tab(&mut runtime, "saved-1");

    let projection = runtime
        .place_tab_split(&second_tab, 0, "right")
        .expect("drag split");
    assert!(projection.workspace_split.active);
    assert_eq!(projection.workspace_split.orientation_text, "horizontal");
    assert_eq!(projection.workspace_split.pane1_tab_id, second_tab);
    assert_eq!(projection.workspace_split.pane0_tab_id, first_tab);
    assert!(!projection.workspace_split.pane0_quick_connect);
    assert!(!projection.workspace_split.pane1_quick_connect);
    assert_eq!(projection.workspace_split.leaves.len(), 2);

    let pane0_id = projection.workspace_split.leaves[0].pane_id as u64;
    let moved = runtime
        .move_tab_to_pane(&second_tab, pane0_id)
        .expect("move to pane0");
    // 另一叶变空 → 自动取消分屏。
    assert!(!moved.workspace_split.active);
    assert_tab_invariants(&runtime);
}

#[test]
fn place_tab_split_up_puts_dragged_in_pane0() {
    let temp = tempdir().expect("tempdir");
    let mut runtime = tab_runtime(temp.path(), 2);
    let first_tab = open_saved_tab(&mut runtime, "saved-0");
    let second_tab = open_saved_tab(&mut runtime, "saved-1");

    let projection = runtime
        .place_tab_split(&second_tab, 0, "up")
        .expect("drag split up");
    assert!(projection.workspace_split.active);
    assert_eq!(projection.workspace_split.orientation_text, "vertical");
    assert_eq!(projection.workspace_split.pane0_tab_id, second_tab);
    assert_eq!(projection.workspace_split.pane1_tab_id, first_tab);
    assert_eq!(projection.workspace_split.focused_pane, 1);
    assert_tab_invariants(&runtime);
}

#[test]
fn place_tab_split_left_puts_dragged_in_pane0() {
    let temp = tempdir().expect("tempdir");
    let mut runtime = tab_runtime(temp.path(), 2);
    let first_tab = open_saved_tab(&mut runtime, "saved-0");
    let second_tab = open_saved_tab(&mut runtime, "saved-1");

    let projection = runtime
        .place_tab_split(&second_tab, 0, "left")
        .expect("drag split left");
    assert_eq!(projection.workspace_split.orientation_text, "horizontal");
    assert_eq!(projection.workspace_split.pane0_tab_id, second_tab);
    assert_eq!(projection.workspace_split.pane1_tab_id, first_tab);
    assert_tab_invariants(&runtime);
}

#[test]
fn place_tab_split_when_already_split_nests_third_leaf() {
    let temp = tempdir().expect("tempdir");
    let mut runtime = tab_runtime(temp.path(), 3);
    let first_tab = open_saved_tab(&mut runtime, "saved-0");
    let second_tab = open_saved_tab(&mut runtime, "saved-1");
    let third_tab = open_saved_tab(&mut runtime, "saved-2");
    runtime
        .place_tab_split(&second_tab, 0, "right")
        .expect("initial split");

    let target = runtime
        .projection()
        .workspace_split
        .leaves
        .iter()
        .find(|leaf| leaf.tabs.iter().any(|tab| tab.id == first_tab))
        .map(|leaf| leaf.pane_id as u64)
        .expect("first leaf");
    let projection = runtime
        .place_tab_split(&third_tab, target, "up")
        .expect("nested split");
    assert_eq!(projection.workspace_split.pane_count, 3);
    assert_eq!(projection.workspace_split.leaves.len(), 3);
    assert!(projection.workspace_split.can_split);
    assert_tab_invariants(&runtime);
}

#[test]
fn place_tab_split_size_suffix_sets_pane0_ratio() {
    let temp = tempdir().expect("tempdir");
    let mut runtime = tab_runtime(temp.path(), 2);
    let _first_tab = open_saved_tab(&mut runtime, "saved-0");
    let second_tab = open_saved_tab(&mut runtime, "saved-1");

    let small = runtime
        .place_tab_split(&second_tab, 0, "up:small")
        .expect("up:small");
    assert!((small.workspace_split.ratio - 0.25).abs() < 1e-3);
    assert_eq!(small.workspace_split.pane0_tab_id, second_tab);
    assert_eq!(small.workspace_split.leaves.len(), 2);
    assert_tab_invariants(&runtime);
}

#[test]
fn saved_session_opens_directly_as_an_sftp_tab() {
    let temp = tempdir().expect("tempdir");
    let mut runtime = tab_runtime(temp.path(), 1);
    let projection = runtime
        .open_saved_session_sftp("saved-0")
        .expect("open sftp");

    assert_eq!(projection.tab_count, 1);
    assert_eq!(projection.active_tab_mode_text, "sftp");
    assert_eq!(projection.tabs[0].title, "Session 0");
    assert_eq!(projection.tabs[0].mode_text, "sftp");
    assert!(projection.sftp_available);
    assert_eq!(runtime.sessions.len(), 1);
    assert!(runtime.sessions.values().next().expect("runtime").is_sftp());
    assert_tab_invariants(&runtime);
}

#[test]
fn terminal_and_sftp_modes_convert_in_place() {
    let temp = tempdir().expect("tempdir");
    let mut runtime = tab_runtime(temp.path(), 1);
    let tab_id = open_saved_tab(&mut runtime, "saved-0");
    let session_key = runtime.tabs[0].session_id().expect("session").to_owned();
    assert_eq!(runtime.projection().active_tab_mode_text, "terminal");

    let to_sftp = runtime.switch_tab_to_sftp(&tab_id).expect("switch to sftp");
    assert_eq!(to_sftp.active_tab_id, tab_id);
    assert_eq!(to_sftp.active_tab_mode_text, "sftp");
    assert!(to_sftp.sftp_available);
    assert!(runtime.sessions[&session_key].is_sftp());
    assert!(runtime.sessions[&session_key].shell_session.is_none());
    assert_eq!(runtime.sessions.len(), 1);

    let to_terminal = runtime
        .switch_tab_to_terminal(&tab_id)
        .expect("switch to terminal");
    assert_eq!(to_terminal.active_tab_id, tab_id);
    assert_eq!(to_terminal.active_tab_mode_text, "terminal");
    assert!(!runtime.sessions[&session_key].is_sftp());
    assert_tab_invariants(&runtime);
}

#[test]
fn switching_a_carried_screen_runtime_back_to_terminal_keeps_the_old_screen_once() {
    let temp = tempdir().expect("tempdir");
    let mut runtime = tab_runtime(temp.path(), 2);
    let tab_id = open_saved_tab(&mut runtime, "saved-0");
    let old_session = runtime.tabs[0]
        .session_id()
        .expect("terminal tab")
        .to_owned();
    runtime
        .send_active_terminal_input("echo keep-after-sftp\n")
        .expect("send input");
    let marker = "test-shell received input: echo keep-after-sftp";
    assert!(runtime.sessions[&old_session]
        .visible_text()
        .contains(marker));
    runtime
        .disconnect_session_by_key(&old_session)
        .expect("disconnect");

    // 旧 Terminal 标签换绑成 SFTP：旧屏幕承接进新 runtime（SFTP 页面不显示）。
    let projection = runtime
        .open_saved_session_sftp("saved-1")
        .expect("open saved sftp");
    assert_eq!(projection.active_tab_id, tab_id);
    assert!(runtime.tabs[0].is_sftp());
    let new_session = runtime.tabs[0].session_id().expect("sftp tab").to_owned();
    assert!(runtime.sessions[&new_session].is_sftp());
    assert!(runtime.sessions[&new_session]
        .visible_text()
        .contains(marker));

    // 第一次切回 Terminal：承接的旧屏幕不能被清掉。
    let to_terminal = runtime
        .switch_tab_to_terminal(&tab_id)
        .expect("switch to terminal");
    assert_eq!(to_terminal.active_tab_id, tab_id);
    assert!(!runtime.tabs[0].is_sftp());
    let kept = runtime.sessions[&new_session].visible_text();
    assert!(
        kept.contains(marker),
        "the carried screen must survive SFTP -> Terminal: {kept}"
    );

    // 再次 SFTP -> Terminal 回到既有语义：普通模式切换清屏（新终端屏幕）。
    runtime
        .switch_tab_to_sftp(&tab_id)
        .expect("switch to sftp again");
    let to_terminal_again = runtime
        .switch_tab_to_terminal(&tab_id)
        .expect("switch to terminal again");
    assert_eq!(to_terminal_again.active_tab_id, tab_id);
    let fresh = runtime.sessions[&new_session].visible_text();
    assert!(
        !fresh.contains(marker),
        "the carried-screen exception is one-shot: {fresh}"
    );
    assert_tab_invariants(&runtime);
}

#[test]
fn closing_the_last_tab_requests_window_close() {
    let temp = tempdir().expect("tempdir");
    let mut runtime = AppRuntime::new(temp.path().to_path_buf()).expect("runtime");
    runtime.open_new_tab();
    let tab_id = runtime.active_tab_id.clone().expect("tab");
    runtime.close_tab_immediate(&tab_id);
    assert_eq!(runtime.take_requested_window_close(), Some(0));
}

#[test]
fn last_tab_close_is_projected_as_window_close_request() {
    let temp = tempdir().expect("tempdir");
    let mut runtime = tab_runtime(temp.path(), 2);
    runtime
        .set_confirm_close_session(false)
        .expect("disable close confirmation");
    let first = open_saved_tab(&mut runtime, "saved-0");
    let second = open_saved_tab(&mut runtime, "saved-1");
    runtime.register_window(1);

    // Startup / non-empty workspace: nothing requests a window close.
    assert!(!runtime.projection_for_window(0).window_close_requested);
    assert!(!runtime.projection_for_window(1).window_close_requested);

    // Closing a non-last tab does not request closing the window.
    let after_first = runtime.request_close_tab(&first).expect("close first");
    assert_eq!(after_first.tab_count, 1);
    assert!(!after_first.window_close_requested);
    assert!(!runtime.projection_for_window(0).window_close_requested);

    // The last tab of a window sets the per-window request; other windows are
    // not affected.
    let after_last = runtime.request_close_tab(&second).expect("close last");
    assert_eq!(after_last.tab_count, 0);
    assert!(after_last.window_close_requested);
    assert!(runtime.projection_for_window(0).window_close_requested);
    assert!(!runtime.projection_for_window(1).window_close_requested);
    assert_eq!(runtime.take_requested_window_close(), Some(0));
}

#[test]
fn confirmed_single_close_of_last_tab_projects_window_close_request() {
    let temp = tempdir().expect("tempdir");
    let mut runtime = tab_runtime(temp.path(), 1);
    let tab = open_saved_tab(&mut runtime, "saved-0");

    let pending = runtime.request_close_tab(&tab).expect("request close");
    assert!(pending.close_tabs_confirm_visible);
    assert!(!pending.window_close_requested, "nothing closed yet");

    let confirmed = runtime
        .confirm_close_tabs_with(false)
        .expect("confirm close");
    assert_eq!(confirmed.tab_count, 0);
    assert!(confirmed.window_close_requested);
    assert!(!confirmed.close_tabs_confirm_visible);
}

#[test]
fn close_all_tabs_reopens_new_page_without_window_close_request() {
    let temp = tempdir().expect("tempdir");
    let mut runtime = tab_runtime(temp.path(), 2);
    let _first = open_saved_tab(&mut runtime, "saved-0");
    let _second = open_saved_tab(&mut runtime, "saved-1");

    // Confirmed Close All: active connections are confirmed first, then the
    // window stays open with one fresh New Tab page running a local shell.
    let pending = runtime
        .request_close_tabs(CLOSE_SCOPE_ALL)
        .expect("close all");
    assert!(pending.close_tabs_confirm_visible);
    let confirmed = runtime
        .confirm_close_tabs_with(false)
        .expect("confirm close all");
    assert_eq!(confirmed.tab_count, 1);
    assert!(runtime.tabs[0].is_new_tab());
    assert!(runtime.tabs[0].session_id().is_some() && confirmed.has_active_session);
    let local_key = runtime.tabs[0].session_id().expect("local shell key");
    assert!(runtime.sessions[local_key].is_local());
    assert!(
        !confirmed.window_close_requested,
        "Close All is the one exception: it never requests window close"
    );
    assert!(!runtime.projection_for_window(0).window_close_requested);
    assert_eq!(runtime.take_requested_window_close(), None);
    assert_tab_invariants(&runtime);
}

#[test]
fn close_all_tabs_without_confirmation_also_reopens_and_clears_request() {
    let temp = tempdir().expect("tempdir");
    let mut runtime = tab_runtime(temp.path(), 2);
    let _first = open_saved_tab(&mut runtime, "saved-0");
    let _second = open_saved_tab(&mut runtime, "saved-1");
    runtime
        .set_confirm_close_session(false)
        .expect("disable close confirmation");

    let closed = runtime
        .request_close_tabs(CLOSE_SCOPE_ALL)
        .expect("close all");
    assert_eq!(closed.tab_count, 1);
    assert!(runtime.tabs[0].is_new_tab());
    assert!(runtime.tabs[0].session_id().is_some() && closed.has_active_session);
    assert!(!closed.window_close_requested);
    assert_eq!(runtime.take_requested_window_close(), None);
    assert_tab_invariants(&runtime);
}

#[test]
fn non_all_batch_scope_emptying_window_requests_close_without_new_page() {
    let temp = tempdir().expect("tempdir");
    let mut runtime = tab_runtime(temp.path(), 2);
    let first = open_saved_tab(&mut runtime, "saved-0");
    let second = open_saved_tab(&mut runtime, "saved-1");
    for index in 0..2 {
        let key = runtime.tabs[index]
            .session_id()
            .expect("terminal tab")
            .to_owned();
        runtime
            .sessions
            .get_mut(&key)
            .unwrap()
            .set_state(SessionState::Disconnected);
    }
    assert!(!runtime.projection_for_window(0).window_close_requested);

    // Disconnected scope closes every disconnected tab. If that empties the
    // window it follows the last-tab close rule: request window close, no new
    // page (Close All is the only exception).
    let closed = runtime
        .request_close_tabs(CLOSE_SCOPE_DISCONNECTED)
        .expect("close disconnected");
    assert_eq!(closed.tab_count, 0);
    assert!(closed.tabs.is_empty());
    assert!(closed.window_close_requested);
    assert!(!closed.quick_connect_visible);
    let _ = (first, second);
    assert_tab_invariants(&runtime);
}

#[test]
fn initial_empty_workspace_never_requests_window_close() {
    let temp = tempdir().expect("tempdir");
    let runtime = tab_runtime(temp.path(), 0);
    let projection = runtime.projection_for_window(0);
    assert_eq!(projection.tab_count, 0);
    assert!(!projection.window_close_requested);
    assert!(runtime.requested_window_close.is_none());
}

#[test]
fn cancelling_window_close_or_opening_a_tab_clears_the_close_request() {
    let temp = tempdir().expect("tempdir");
    let mut runtime = tab_runtime(temp.path(), 1);
    let tab = open_saved_tab(&mut runtime, "saved-0");
    runtime
        .set_confirm_close_session(false)
        .expect("disable close confirmation");
    let closed = runtime.request_close_tab(&tab).expect("close last");
    assert!(closed.window_close_requested);

    // Cancel of the window-close prompt (Host `cancel_close_window` calls
    // `set_window_close_pending(false)`) clears the request so a later
    // projection cannot re-trigger the close path.
    runtime.set_window_close_pending(0, true);
    runtime.set_window_close_pending(0, false);
    assert!(!runtime.projection_for_window(0).window_close_requested);

    // Re-opening a tab in the window clears any stale request.
    let tab = open_saved_tab(&mut runtime, "saved-0");
    let closed = runtime.request_close_tab(&tab).expect("close last again");
    assert!(closed.window_close_requested);
    let reopened = runtime.open_new_tab();
    assert!(reopened.tab_count >= 1);
    assert!(!reopened.window_close_requested);
    assert_eq!(runtime.take_requested_window_close(), None);
}

#[test]
fn split_can_show_two_sftp_tabs_with_independent_local_state() {
    let temp = tempdir().expect("tempdir");
    let mut runtime = tab_runtime(temp.path(), 2);
    let first_tab = runtime
        .open_saved_session_sftp("saved-0")
        .expect("first sftp");
    let first_tab_id = first_tab.active_tab_id.clone();
    let second_tab = runtime
        .open_saved_session_sftp("saved-1")
        .expect("second sftp");
    let second_tab_id = second_tab.active_tab_id.clone();

    let split = runtime
        .place_tab_split(&second_tab_id, 0, "right")
        .expect("split");
    assert!(split.workspace_split.active);
    assert_eq!(split.workspace_split.leaves.len(), 2);
    assert!(split
        .workspace_split
        .leaves
        .iter()
        .all(|leaf| leaf.mode_text == "sftp"));
    assert!(split
        .workspace_split
        .leaves
        .iter()
        .all(|leaf| leaf.sftp.connected));

    // Each SFTP tab keeps its own local directory.
    let dir_a = temp.path().join("local-a");
    let dir_b = temp.path().join("local-b");
    std::fs::create_dir_all(&dir_a).expect("dir a");
    std::fs::create_dir_all(&dir_b).expect("dir b");
    let first_pane = split
        .workspace_split
        .leaves
        .iter()
        .find(|leaf| leaf.tab_id == first_tab_id)
        .expect("first leaf")
        .pane_id;
    let second_pane = split
        .workspace_split
        .leaves
        .iter()
        .find(|leaf| leaf.tab_id == second_tab_id)
        .expect("second leaf")
        .pane_id;

    runtime.focus_split_pane(first_pane).expect("focus first");
    runtime.open_local_path(&dir_a.display().to_string());
    runtime.focus_split_pane(second_pane).expect("focus second");
    runtime.open_local_path(&dir_b.display().to_string());

    let projection = runtime.projection();
    let first_leaf = projection
        .workspace_split
        .leaves
        .iter()
        .find(|leaf| leaf.tab_id == first_tab_id)
        .expect("first leaf");
    let second_leaf = projection
        .workspace_split
        .leaves
        .iter()
        .find(|leaf| leaf.tab_id == second_tab_id)
        .expect("second leaf");
    assert_eq!(first_leaf.sftp.local_path_text, dir_a.display().to_string());
    assert_eq!(
        second_leaf.sftp.local_path_text,
        dir_b.display().to_string()
    );
    assert_tab_invariants(&runtime);
}

#[test]
fn move_last_tab_out_of_pane_auto_unsplits() {
    let temp = tempdir().expect("tempdir");
    let mut runtime = tab_runtime(temp.path(), 2);
    let _first_tab = open_saved_tab(&mut runtime, "saved-0");
    let second_tab = open_saved_tab(&mut runtime, "saved-1");
    let split = runtime
        .place_tab_split(&second_tab, 0, "right")
        .expect("split");
    let pane0 = split.workspace_split.leaves[0].pane_id as u64;
    let after = runtime
        .move_tab_to_pane(&second_tab, pane0)
        .expect("move last tab");
    assert!(!after.workspace_split.active);
    assert_tab_invariants(&runtime);
}

/// Stage F（Q7）：3 个分屏叶各自捕获自己的真实终端快照。
///
/// 三叶分别属于不同 session、各自写入不同 marker；`capture_pane_terminal_snapshot`
/// 必须按 pane id 返回该叶自己 session 的网格（互不共用），叶投影的
/// `terminal_frame_id` 必须等于该叶 session 的 frame；只给第一叶追加输出时，
/// 只有第一叶的 frame 前进，其余两叶的 frame/文本保持不变。
#[test]
fn three_split_leaves_capture_three_own_terminal_snapshots() {
    use crate::host::shell_ipc::capture_pane_terminal_snapshot;
    let temp = tempdir().expect("tempdir");
    let mut runtime = tab_runtime(temp.path(), 3);
    let first_tab = open_saved_tab(&mut runtime, "saved-0");
    let second_tab = open_saved_tab(&mut runtime, "saved-1");
    let third_tab = open_saved_tab(&mut runtime, "saved-2");
    runtime
        .place_tab_split(&second_tab, 0, "right")
        .expect("initial split");
    let target = runtime
        .projection()
        .workspace_split
        .leaves
        .iter()
        .find(|leaf| leaf.tabs.iter().any(|tab| tab.id == first_tab))
        .map(|leaf| leaf.pane_id as u64)
        .expect("first leaf");
    let projection = runtime
        .place_tab_split(&third_tab, target, "up")
        .expect("nested split");
    assert_eq!(projection.workspace_split.leaves.len(), 3);
    assert_eq!(projection.workspace_split.pane_count, 3);

    let markers = ["LEAF-ALPHA-7Q", "LEAF-BRAVO-7Q", "LEAF-CHARLIE-7Q"];
    let mut expected: Vec<(u64, String, &'static str)> = Vec::new();
    for (index, leaf) in projection.workspace_split.leaves.iter().enumerate() {
        let tab = runtime
            .tabs
            .iter()
            .find(|tab| tab.tab_id == leaf.tab_id)
            .unwrap_or_else(|| panic!("leaf {} active tab `{}` exists", leaf.pane_id, leaf.tab_id));
        assert_eq!(tab.kind.mode_text(), "terminal");
        let session = tab.session_id().expect("terminal leaf session").to_owned();
        expected.push((
            u64::try_from(leaf.pane_id).expect("pane id"),
            session,
            markers[index],
        ));
    }
    assert_eq!(
        expected
            .iter()
            .map(|(_, session, _)| session.clone())
            .collect::<std::collections::BTreeSet<_>>()
            .len(),
        3,
        "three leaves must belong to three distinct sessions"
    );

    for (_, session, marker) in &expected {
        queue_shell_output(&mut runtime, session, marker);
    }
    runtime
        .poll_all_terminal_outputs()
        .expect("poll output")
        .expect("output marks projection dirty");
    let projection = runtime.projection();
    assert_eq!(projection.workspace_split.leaves.len(), 3);

    let mut first_frames: Vec<u64> = Vec::new();
    for (index, (pane_id, session, marker)) in expected.iter().enumerate() {
        let leaf = projection
            .workspace_split
            .leaves
            .iter()
            .find(|leaf| u64::try_from(leaf.pane_id).ok() == Some(*pane_id))
            .expect("leaf in projection");
        let snapshot = capture_pane_terminal_snapshot(&runtime, 0, *pane_id)
            .unwrap_or_else(|| panic!("leaf {pane_id} must capture a real snapshot"));
        assert_eq!(&snapshot.session_key, session);
        assert_eq!(
            snapshot.frame_id, leaf.terminal_frame_id,
            "leaf {pane_id} projection terminal_frame_id must be its own session frame"
        );
        let text: String = snapshot
            .cells
            .iter()
            .map(|cell| cell.grapheme.as_str())
            .collect();
        assert!(
            text.contains(marker),
            "leaf {pane_id} snapshot must carry its own marker {marker}; got {text:?}"
        );
        for (other_index, (_, _, other_marker)) in expected.iter().enumerate() {
            if other_index != index {
                assert!(
                    !text.contains(other_marker),
                    "leaf {pane_id} snapshot must not contain another leaf's marker {other_marker}"
                );
            }
        }
        first_frames.push(snapshot.frame_id);
    }
    assert!(
        capture_pane_terminal_snapshot(&runtime, 0, 9_999).is_none(),
        "an unknown pane id has no snapshot"
    );

    // Only leaf 0 receives more output: its frame advances and shows the new
    // text, while leaves 1 and 2 keep their own frame and markers.
    let mut alpha_frame = first_frames[0];
    for _ in 0..8 {
        queue_shell_output(&mut runtime, &expected[0].1, "ALPHA-EXTRA");
        runtime
            .poll_all_terminal_outputs()
            .expect("poll alpha output");
        let snapshot =
            capture_pane_terminal_snapshot(&runtime, 0, expected[0].0).expect("alpha snapshot");
        alpha_frame = snapshot.frame_id;
        if alpha_frame != first_frames[1] && alpha_frame != first_frames[2] {
            break;
        }
    }
    assert_ne!(
        alpha_frame, first_frames[0],
        "output on leaf 0 must advance its own frame"
    );
    assert_ne!(
        alpha_frame, first_frames[1],
        "leaf 0's frame must be distinct from leaf 1's unchanged frame"
    );
    assert_ne!(
        alpha_frame, first_frames[2],
        "leaf 0's frame must be distinct from leaf 2's unchanged frame"
    );
    let alpha = capture_pane_terminal_snapshot(&runtime, 0, expected[0].0).expect("alpha snapshot");
    let alpha_text: String = alpha
        .cells
        .iter()
        .map(|cell| cell.grapheme.as_str())
        .collect();
    assert!(alpha_text.contains("ALPHA-EXTRA"));
    for (pane_id, session, marker) in &expected[1..] {
        let snapshot = capture_pane_terminal_snapshot(&runtime, 0, *pane_id)
            .unwrap_or_else(|| panic!("leaf {pane_id} snapshot"));
        assert_eq!(&snapshot.session_key, session);
        let text: String = snapshot
            .cells
            .iter()
            .map(|cell| cell.grapheme.as_str())
            .collect();
        assert!(text.contains(marker));
        assert!(!text.contains("ALPHA-EXTRA"));
    }
    let projection = runtime.projection();
    for (pane_id, _, _) in &expected[1..] {
        let leaf = projection
            .workspace_split
            .leaves
            .iter()
            .find(|leaf| u64::try_from(leaf.pane_id).ok() == Some(*pane_id))
            .expect("leaf");
        let index = expected
            .iter()
            .position(|(pane, _, _)| pane == pane_id)
            .expect("leaf index");
        assert_eq!(
            leaf.terminal_frame_id, first_frames[index],
            "only leaf 0's frame may advance; leaf {pane_id} must keep its frame"
        );
    }
    assert_tab_invariants(&runtime);
}
