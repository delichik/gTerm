//! Connect/disconnect state transitions and real-SSH failure paths.

use tempfile::tempdir;

use super::*;

fn notice_count(text: &str, line: &str) -> usize {
    text.lines().filter(|candidate| *candidate == line).count()
}

fn assert_single_success_notice(text: &str, target: &str) {
    let connecting = format!("Connecting to {target}...");
    let established = "Connection established.";
    let hint = "To escape to local shell, press 'Ctrl+Alt+]'.";
    assert_eq!(notice_count(text, &connecting), 1, "{text}");
    assert_eq!(notice_count(text, established), 1, "{text}");
    assert_eq!(notice_count(text, hint), 1, "{text}");
    let connecting_at = text.find(&connecting).expect("connecting line");
    let established_at = text.find(established).expect("established line");
    let hint_at = text.find(hint).expect("escape hint line");
    let remote_at = text.find("Test shell established").expect("remote banner");
    assert!(connecting_at < established_at, "{text}");
    assert!(established_at < hint_at, "{text}");
    assert!(hint_at < remote_at, "{text}");
    assert!(
        !text.contains(&format!("Connecting to alice@{target}")),
        "no username prefix in the notice: {text}"
    );
}

#[test]
fn quick_connect_shows_local_connecting_and_established_notices_once_before_remote_output() {
    let temp = tempdir().expect("tempdir");
    let mut runtime = AppRuntime::new(temp.path().to_path_buf()).expect("runtime");
    runtime
        .handle_quick_connect("alice@10.0.0.8:2222")
        .expect("quick connect");
    let session_key = runtime.active_session_key().expect("active session");
    let text = runtime.sessions[&session_key].visible_text();
    assert_single_success_notice(&text, "10.0.0.8:2222");
}

#[test]
fn saved_session_connect_shows_local_notices_once_before_remote_output() {
    use yshell_config::{ConfigDocument, ConfigStore, FolderProfile, QuickConnectTarget};

    let temp = tempdir().expect("tempdir");
    let store = ConfigStore::new(temp.path());
    let mut document = ConfigDocument::default();
    let mut folder = FolderProfile::new("saved-sessions", "Saved Sessions");
    let profile = QuickConnectTarget {
        username: Some("ops".to_owned()),
        host: "10.0.0.12".to_owned(),
        port: 2200,
    }
    .into_session_profile("saved-notice");
    folder.sessions.push(profile);
    document.folders.push(folder);
    store.save_all(&document).expect("save config");

    let mut runtime = AppRuntime::new(temp.path().to_path_buf()).expect("runtime");
    let _ = runtime
        .open_saved_session("saved-notice")
        .expect("open saved session");
    let session_key = runtime.active_session_key().expect("active session");
    let text = runtime.sessions[&session_key].visible_text();
    assert_single_success_notice(&text, "10.0.0.12:2200");
}

#[test]
fn saved_session_connection_inherits_folder_defaults() {
    use yshell_config::{
        AuthMethod, AuthProfile, ConfigDocument, ConfigStore, Encoding, FolderProfile,
        SessionExplicitPages, SessionProfile, SshAuthenticationProfile, SshConnectionProfile,
    };

    let temp = tempdir().expect("tempdir");
    let store = ConfigStore::new(temp.path());
    let mut document = ConfigDocument::default();
    let mut folder = FolderProfile::new("ops", "Ops");
    folder.ssh_connection = Some(SshConnectionProfile {
        host: "inherited.example".to_owned(),
        port: 2222,
        encoding: Encoding::default(),
    });
    folder.ssh_authentication = Some(SshAuthenticationProfile {
        username: Some("alice".to_owned()),
        auth: Some(AuthProfile {
            id: "auth-inherited".to_owned(),
            name: "Inherited agent".to_owned(),
            method: AuthMethod::Agent,
        }),
        auth_profile_id: None,
        algorithms: None,
    });
    let mut profile = SessionProfile::new("saved-inherit", "Inherit", "raw-ignored.example");
    profile.port = 1;
    profile.username = Some("raw-user".to_owned());
    profile.explicit_pages = Some(SessionExplicitPages {
        connection: false,
        authentication: false,
    });
    folder.sessions.push(profile);
    document.folders.push(folder);
    store.save_all(&document).expect("save config");

    let mut runtime = AppRuntime::new(temp.path().to_path_buf()).expect("runtime");
    let _ = runtime
        .open_saved_session("saved-inherit")
        .expect("open inheriting saved session");
    let session_key = runtime.active_session_key().expect("active session");
    let session = &runtime.sessions[&session_key];
    assert_eq!(session.ssh_config.host, "inherited.example");
    assert_eq!(session.ssh_config.port, 2222);
    assert_eq!(session.ssh_config.username(), "alice");
    let text = session.visible_text();
    assert!(
        text.contains("Connecting to inherited.example:2222..."),
        "{text}"
    );
}

#[test]
fn duplicate_and_reconnect_show_notices_once_for_each_new_attempt() {
    let temp = tempdir().expect("tempdir");
    let mut runtime = AppRuntime::new(temp.path().to_path_buf()).expect("runtime");
    runtime
        .handle_quick_connect("bob@10.0.0.9:22")
        .expect("quick connect");
    let first_key = runtime.active_session_key().expect("first session");
    let first_tab = runtime.active_tab_id.clone().expect("first tab");
    assert_single_success_notice(&runtime.sessions[&first_key].visible_text(), "10.0.0.9:22");

    // From an online tab: duplicate opens a new tab/new runtime, which shows
    // its own notices once; the online tab is untouched.
    let _ = runtime
        .duplicate_tab(&first_tab)
        .expect("duplicate online tab");
    let duplicate_key = runtime.active_session_key().expect("duplicate session");
    assert_ne!(duplicate_key, first_key);
    assert_single_success_notice(
        &runtime.sessions[&duplicate_key].visible_text(),
        "10.0.0.9:22",
    );
    assert_single_success_notice(&runtime.sessions[&first_key].visible_text(), "10.0.0.9:22");

    // Reconnect on a live tab opens a fresh page instead of replacing it.
    let tabs_before = runtime.tabs.len();
    let _ = runtime
        .reconnect_active_session()
        .expect("reconnect live tab");
    assert_eq!(runtime.tabs.len(), tabs_before + 1);
    let online_key = runtime.active_session_key().expect("reconnect new session");
    assert_ne!(online_key, duplicate_key);
    assert_single_success_notice(&runtime.sessions[&online_key].visible_text(), "10.0.0.9:22");
    assert_single_success_notice(
        &runtime.sessions[&duplicate_key].visible_text(),
        "10.0.0.9:22",
    );

    // Disconnect falls back to a local shell carrying the old screen (one set
    // of notices). Reconnect in the same tab is a new attempt and adds one
    // more Connecting/established/hint set after the old screen.
    runtime
        .disconnect_active_session()
        .expect("disconnect to fallback local shell");
    let fallback_key = runtime.active_session_key().expect("fallback session");
    assert!(runtime.sessions[&fallback_key].is_local());
    let reconnected = runtime
        .reconnect_active_session()
        .expect("reconnect fallback tab");
    let reconnected_key = runtime.active_session_key().expect("reconnected session");
    assert!(!runtime.sessions[&reconnected_key].is_local());
    let text = runtime.sessions[&reconnected_key].visible_text();
    let connecting = "Connecting to 10.0.0.9:22...";
    let established = "Connection established.";
    let hint = "To escape to local shell, press 'Ctrl+Alt+]'.";
    assert_eq!(notice_count(&text, connecting), 2, "{text}");
    assert_eq!(notice_count(&text, established), 2, "{text}");
    assert_eq!(notice_count(&text, hint), 2, "{text}");
    assert!(reconnected
        .terminal_body_text
        .contains("Connection established."));
}

#[test]
fn disconnect_and_reconnect_update_runtime_state() {
    let temp = tempdir().expect("tempdir");
    let mut runtime = AppRuntime::new(temp.path().to_path_buf()).expect("runtime");
    runtime
        .handle_quick_connect("alice@example.com:2200")
        .expect("quick connect");

    let disconnected = runtime
        .disconnect_active_session()
        .expect("disconnect active session");
    // Disconnect falls back to a fresh local shell in the same tab: the active
    // runtime is connected to that shell, while the tab honestly reports a
    // dropped remote connection.
    assert_eq!(disconnected.tab_state_text, "connected");
    let active_row = disconnected
        .tabs
        .iter()
        .find(|row| row.active)
        .expect("active tab");
    assert!(active_row.local_shell_fallback);
    assert_eq!(active_row.connection_badge, "disconnected");
    assert!(!active_row.connected);

    let reconnected = runtime
        .reconnect_active_session()
        .expect("reconnect active session");
    assert_eq!(reconnected.tab_state_text, "connected");
    assert!(reconnected
        .terminal_body_text
        .contains("Test shell established"));
}

#[test]
fn connect_job_messages_mark_the_ui_dirty() {
    use crate::connect_jobs::{ConnectJobMessage, ConnectJobOutcome};
    use yshell_ssh::{SshError, SshErrorKind};

    let temp = tempdir().expect("tempdir");
    let mut runtime = AppRuntime::new(temp.path().to_path_buf()).expect("runtime");
    runtime
        .handle_quick_connect("alice@example.com:2200")
        .expect("quick connect");
    let session_key = runtime.active_session_key().expect("active session");
    // Quick connect returns a projection directly; clear whatever dirty state
    // it left so the assertions below only observe connect-job updates.
    let _ = runtime.take_ui_dirty();

    runtime.apply_connect_job_message(ConnectJobMessage::Progress {
        session_key: session_key.clone(),
        stage: "handshake".to_owned(),
    });
    assert!(
        runtime.take_ui_dirty(),
        "a progress update from the Host supervisor must repaint the Shell overlay"
    );

    runtime.apply_connect_job_message(ConnectJobMessage::Finished {
        session_key,
        password_retry: false,
        is_reconnect: false,
        outcome: ConnectJobOutcome::Failed {
            error: SshError::new(SshErrorKind::Handshake, "handshake failed"),
        },
    });
    assert!(
        runtime.take_ui_dirty(),
        "a failed connect must repaint the Shell so the overlay leaves the spinner"
    );
}

#[test]
fn real_ssh_marks_failed_when_non_ssh_target_rejects_handshake() {
    let (port, accept_handle) = start_tcp_probe_target();
    let temp = tempdir().expect("tempdir");
    let mut runtime = AppRuntime::new(temp.path().to_path_buf()).expect("runtime");
    runtime.force_real_ssh_in_tests = true;

    let projection = runtime
        .handle_quick_connect(&format!("alice@127.0.0.1:{port}"))
        .expect("quick connect");
    accept_handle.join().expect("accept thread");

    // First-connect failure leaves a fallback local shell in the new tab
    // instead of a dead failed tab; the tab honestly reports disconnected.
    assert_eq!(projection.tab_state_text, "connected");
    let active_row = projection
        .tabs
        .iter()
        .find(|row| row.active)
        .expect("active tab");
    assert!(active_row.local_shell_fallback);
    assert_eq!(active_row.connection_badge, "disconnected");
    assert!(projection.status_text.contains("Could not connect"));
    assert!(!projection
        .terminal_body_text
        .contains("Shell runtime failed"));
    // Failure keeps the local Connecting line (visible in the fallback local
    // shell) but never writes the success notice or escape hint.
    let fallback_key = runtime.active_session_key().expect("fallback session");
    let fallback_text = runtime.sessions[&fallback_key].visible_text();
    assert!(
        fallback_text
            .lines()
            .any(|line| line == format!("Connecting to 127.0.0.1:{port}...")),
        "{fallback_text}"
    );
    assert!(
        !fallback_text.contains("Connection established."),
        "{fallback_text}"
    );
    // First-connect failure still explains why the tab fell back to a local
    // shell; it must never silently drop the reason.
    assert!(
        fallback_text.contains("CONNECTION FAILED"),
        "{fallback_text}"
    );
    assert!(!fallback_text.contains("Ctrl+Alt+]"), "{fallback_text}");
}

#[test]
fn desktop_startup_projection_is_ready_without_backend_labels() {
    let temp = tempdir().expect("tempdir");
    let mut runtime = AppRuntime::new(temp.path().to_path_buf()).expect("runtime");

    let projection = runtime.prepare_desktop_startup_projection();

    assert!(projection.status_text.contains("Saved sessions discovered"));
    assert!(!projection.status_text.contains("fake"));
    assert!(!projection.status_text.contains("native-ssh"));
    assert_eq!(projection.sftp_listing_kind_text, "connect-real");
    assert_eq!(projection.sftp_session_status_kind_text, "disconnected");
}

/// N4: auth window updates in place on retry failure (keeps typed values).
#[test]
fn failed_auth_retry_updates_the_prompt_in_place_and_keeps_typed_values() {
    use yshell_ssh::{AuthMethods, AuthProblemKind, SshError, SshErrorKind};

    use crate::runtime::connection::AuthPromptContext;

    fn context(session_key: &str) -> AuthPromptContext {
        AuthPromptContext {
            session_key: session_key.to_owned(),
            profile_id: None,
            host: "example.test".to_owned(),
            port: 22,
            username: "alice".to_owned(),
        }
    }

    let temp = tempdir().expect("tempdir");
    let mut runtime = AppRuntime::new(temp.path().to_path_buf()).expect("runtime");

    let error = SshError::new(SshErrorKind::Authentication, "denied").with_auth_context(
        Some(AuthMethods::parse("password,publickey").expect("methods")),
        AuthProblemKind::InvalidCredentials,
    );
    assert!(runtime.apply_auth_prompt_from_error(context("session-1"), &error));
    runtime.update_auth_prompt_password("hunter2");
    runtime.toggle_auth_prompt_remember_password(true);

    let retry = SshError::new(SshErrorKind::Authentication, "denied again").with_auth_context(
        Some(AuthMethods::parse("password").expect("methods")),
        AuthProblemKind::InvalidCredentials,
    );
    assert!(runtime.apply_auth_prompt_from_error(context("session-1"), &retry));

    let prompt = runtime
        .pending_auth_prompt
        .as_ref()
        .expect("pending prompt");
    assert_eq!(prompt.password_text, "hunter2");
    assert!(prompt.remember_password);
    assert_eq!(prompt.attempts, 2);
    assert!(prompt.method_allowed(AuthPromptMethod::Password));
    assert!(!prompt.method_allowed(AuthPromptMethod::PublicKey));

    assert!(runtime.apply_auth_prompt_from_error(context("session-2"), &retry));
    let prompt = runtime
        .pending_auth_prompt
        .as_ref()
        .expect("pending prompt");
    assert!(prompt.password_text.is_empty());
    assert_eq!(prompt.attempts, 1);
}

#[derive(Debug)]
struct StubShellSession {
    connected: bool,
    disconnect_reason: Option<String>,
    output: std::collections::VecDeque<Vec<u8>>,
}

impl StubShellSession {
    fn new(connected: bool, disconnect_reason: Option<String>) -> Self {
        Self {
            connected,
            disconnect_reason,
            output: std::collections::VecDeque::new(),
        }
    }

    fn with_output(
        connected: bool,
        disconnect_reason: Option<String>,
        chunks: Vec<Vec<u8>>,
    ) -> Self {
        Self {
            connected,
            disconnect_reason,
            output: chunks.into(),
        }
    }
}

impl yshell_ssh::ShellSession for StubShellSession {
    fn is_connected(&self) -> bool {
        self.connected
    }

    fn poll_output(&mut self) -> yshell_ssh::SshResult<Vec<u8>> {
        Ok(self.output.pop_front().unwrap_or_default())
    }

    fn write_input(&mut self, _bytes: &[u8]) -> yshell_ssh::SshResult<()> {
        Ok(())
    }

    fn resize_pty(&mut self, _size: yshell_ssh::PtySize) -> yshell_ssh::SshResult<()> {
        Ok(())
    }

    fn disconnect(&mut self) -> yshell_ssh::SshResult<()> {
        self.connected = false;
        Ok(())
    }

    fn disconnect_reason(&self) -> Option<String> {
        self.disconnect_reason.clone()
    }
}

#[test]
fn mark_session_worker_exited_surfaces_reason_and_marks_ui_dirty() {
    let temp = tempdir().expect("tempdir");
    let mut runtime = AppRuntime::new(temp.path().to_path_buf()).expect("runtime");
    runtime
        .handle_quick_connect("alice@example.com:2200")
        .expect("quick connect");
    let session_key = runtime.active_session_key().expect("active session");
    let reason =
        "Io: failed while reading SSH stdout: transport read ([Session(-43)] transport read)";
    runtime
        .sessions
        .get_mut(&session_key)
        .expect("session")
        .attach_shell_session(Box::new(StubShellSession::new(
            false,
            Some(reason.to_owned()),
        )));
    let _ = runtime.take_ui_dirty();

    runtime.mark_session_worker_exited(&session_key);

    assert!(
        runtime.take_ui_dirty(),
        "unexpected worker exit must mark UI dirty so the Host tick repaints"
    );
    // The dead remote runtime is replaced by a fallback local shell in the
    // same tab; the disconnect reason is written once into the terminal.
    assert!(!runtime.sessions.contains_key(&session_key));
    let fallback_key = runtime.active_session_key().expect("fallback local shell");
    assert!(runtime.sessions[&fallback_key].is_local());
    let projection = runtime.projection();
    assert!(!projection.connection_overlay_failed);
    assert!(
        projection
            .tabs
            .iter()
            .find(|row| row.active)
            .expect("active tab")
            .local_shell_fallback
    );
    assert!(projection
        .terminal_body_text
        .contains("DISCONNECTED FROM alice@example.com:2200"));
    assert!(projection.terminal_body_text.contains(reason));

    // Clean EOF already marked Disconnected without an error reason must not be
    // overwritten into Failed when the worker process reaps afterwards.
    runtime
        .handle_quick_connect("bob@example.com:2200")
        .expect("quick connect clean");
    let clean_key = runtime.active_session_key().expect("clean session");
    runtime
        .sessions
        .get_mut(&clean_key)
        .expect("clean session")
        .set_state(yshell_core::SessionState::Disconnected);
    runtime
        .sessions
        .get_mut(&clean_key)
        .expect("clean session")
        .attach_shell_session(Box::new(StubShellSession::new(false, None)));
    runtime.mark_session_worker_exited(&clean_key);
    // A clean exit of a remote terminal also returns the tab to a local shell;
    // the dead remote runtime key no longer exists.
    assert!(!runtime.sessions.contains_key(&clean_key));
    let fallback_key = runtime.active_session_key().expect("clean fallback");
    assert!(runtime.sessions[&fallback_key].is_local());
    let fallback_tab = runtime
        .tabs
        .iter()
        .find(|tab| tab.session_id() == Some(fallback_key.as_str()))
        .expect("fallback tab");
    assert!(fallback_tab.local_shell_fallback);
}

#[test]
fn mark_session_worker_exited_preserves_clean_exit_and_final_output_before_poll() {
    let temp = tempdir().expect("tempdir");
    let mut runtime = AppRuntime::new(temp.path().to_path_buf()).expect("runtime");
    runtime
        .handle_quick_connect("alice@example.com:2200")
        .expect("quick connect");
    let session_key = runtime.active_session_key().expect("active session");
    runtime
        .sessions
        .get_mut(&session_key)
        .expect("session")
        .attach_shell_session(Box::new(StubShellSession::with_output(
            false,
            None,
            vec![b"logout\r\n".to_vec()],
        )));
    let _ = runtime.take_ui_dirty();

    runtime.mark_session_worker_exited(&session_key);

    assert!(
        runtime.take_ui_dirty(),
        "clean worker exit before tick poll must mark UI dirty"
    );
    // The remote runtime is replaced by a fallback local shell in the same tab;
    // the final output before the exit is preserved on the kept screen and the
    // old remote key is gone.
    assert!(!runtime.sessions.contains_key(&session_key));
    let fallback_key = runtime.active_session_key().expect("fallback local shell");
    let fallback = runtime
        .sessions
        .get(&fallback_key)
        .expect("fallback session");
    assert!(fallback.is_local());
    assert_eq!(fallback.state, yshell_core::SessionState::Connected);
    assert!(fallback.visible_text().contains("logout"));
    assert_eq!(
        fallback.connection_error, "",
        "the fallback shell has no failed remote error"
    );
    let fallback_tab = runtime
        .tabs
        .iter()
        .find(|tab| tab.session_id() == Some(fallback_key.as_str()))
        .expect("fallback tab");
    assert!(fallback_tab.local_shell_fallback);
}

#[test]
fn poll_session_output_distinguishes_worker_failure_from_clean_eof() {
    let temp = tempdir().expect("tempdir");
    let mut runtime = AppRuntime::new(temp.path().to_path_buf()).expect("runtime");

    runtime
        .handle_quick_connect("alice@example.com:2200")
        .expect("quick connect failed");
    let failed_key = runtime.active_session_key().expect("failed session");
    runtime
        .sessions
        .get_mut(&failed_key)
        .expect("session")
        .attach_shell_session(Box::new(StubShellSession::new(
            false,
            Some("Io: transport read".to_owned()),
        )));
    runtime
        .poll_session_output(&failed_key)
        .expect("poll failed session");
    // Remote terminal dropped with an error: the old runtime is replaced by a
    // fallback local shell in the same tab (no dead tab remains).
    assert!(!runtime.sessions.contains_key(&failed_key));
    let fallback_key = runtime.active_session_key().expect("fallback local shell");
    let fallback = runtime
        .sessions
        .get(&fallback_key)
        .expect("fallback session");
    assert!(fallback.is_local());
    assert_eq!(fallback.state, yshell_core::SessionState::Connected);
    let fallback_tab = runtime
        .tabs
        .iter()
        .find(|tab| tab.session_id() == Some(fallback_key.as_str()))
        .expect("fallback tab");
    assert!(fallback_tab.local_shell_fallback);
    assert_eq!(runtime.projection().tab_state_text, "connected");

    runtime
        .handle_quick_connect("bob@example.com:2200")
        .expect("quick connect clean");
    let clean_key = runtime.active_session_key().expect("clean session");
    runtime
        .sessions
        .get_mut(&clean_key)
        .expect("session")
        .attach_shell_session(Box::new(StubShellSession::new(false, None)));
    runtime
        .poll_session_output(&clean_key)
        .expect("poll clean session");
    // Clean EOF of a remote terminal also falls back to a local shell; the
    // dead shell handle belongs to the removed runtime.
    assert!(!runtime.sessions.contains_key(&clean_key));
    let fallback_key = runtime.active_session_key().expect("clean fallback");
    let fallback = runtime
        .sessions
        .get(&fallback_key)
        .expect("fallback session");
    assert!(fallback.is_local());
    let reconnected = runtime
        .reconnect_active_session()
        .expect("reconnect after clean EOF");
    assert_eq!(reconnected.tab_state_text, "connected");
    let active_row = reconnected
        .tabs
        .iter()
        .find(|row| row.active)
        .expect("active tab");
    assert!(!active_row.local_shell_fallback);
}
