//! Host connection lifecycle for non-SSH transports (Telnet/serial), shared
//! new-connection routing helpers, reconnect by retained target and serial
//! control-line operations.
//!
//! SSH keeps its existing connect-job path in `connection.rs`; everything here
//! is transport-agnostic glue that never enters SSH auth/SFTP/tunnel paths.

use std::time::Duration;

use yshell_config::{
    Encoding, QuickConnectTarget, SerialFlowControl, SerialNewline, SerialParity, SerialProfile,
    SerialStopBits, SessionProfile, SessionType, TelnetLocalEcho,
};
use yshell_core::{CommandDispatcher, SessionCommand, SessionState};
use yshell_ssh::ShellSession;

use crate::connect_jobs::{ProtocolConnectJobSpec, ProtocolConnectOutcome, ProtocolConnectSpec};
use crate::error::{AppError, AppResult};
use crate::session_runtime::{
    serial_target_label, RetainedRemoteTarget, RetainedRemoteTargetKind, SessionRuntime,
    SessionSource, SessionViewMode, TransportKind,
};

use super::*;

fn transport_telnet_local_echo(echo: TelnetLocalEcho) -> yshell_transport::telnet::TelnetLocalEcho {
    match echo {
        TelnetLocalEcho::Auto => yshell_transport::telnet::TelnetLocalEcho::Auto,
        TelnetLocalEcho::ForceLocal => yshell_transport::telnet::TelnetLocalEcho::ForceLocal,
        TelnetLocalEcho::Disabled => yshell_transport::telnet::TelnetLocalEcho::Disabled,
    }
}

fn transport_serial_parity(parity: SerialParity) -> yshell_transport::serial::SerialParity {
    match parity {
        SerialParity::None => yshell_transport::serial::SerialParity::None,
        SerialParity::Odd => yshell_transport::serial::SerialParity::Odd,
        SerialParity::Even => yshell_transport::serial::SerialParity::Even,
        SerialParity::Mark => yshell_transport::serial::SerialParity::Mark,
        SerialParity::Space => yshell_transport::serial::SerialParity::Space,
    }
}

fn transport_serial_stop_bits(
    stop_bits: SerialStopBits,
) -> yshell_transport::serial::SerialStopBits {
    match stop_bits {
        SerialStopBits::One => yshell_transport::serial::SerialStopBits::One,
        SerialStopBits::Two => yshell_transport::serial::SerialStopBits::Two,
    }
}

fn transport_serial_flow_control(
    flow_control: SerialFlowControl,
) -> yshell_transport::serial::SerialFlowControl {
    match flow_control {
        SerialFlowControl::None => yshell_transport::serial::SerialFlowControl::None,
        SerialFlowControl::Software => yshell_transport::serial::SerialFlowControl::Software,
        SerialFlowControl::Hardware => yshell_transport::serial::SerialFlowControl::Hardware,
    }
}

fn transport_serial_newline(newline: SerialNewline) -> yshell_transport::serial::SerialNewline {
    match newline {
        SerialNewline::Cr => yshell_transport::serial::SerialNewline::Cr,
        SerialNewline::Lf => yshell_transport::serial::SerialNewline::Lf,
        SerialNewline::CrLf => yshell_transport::serial::SerialNewline::CrLf,
    }
}

/// Maps a saved/runtime serial profile onto the transport's serial config.
pub(crate) fn transport_serial_config(
    profile: &SerialProfile,
) -> yshell_transport::serial::SerialConfig {
    yshell_transport::serial::SerialConfig {
        port: profile.port.trim().to_owned(),
        baud_rate: profile.baud_rate,
        data_bits: profile.data_bits,
        parity: transport_serial_parity(profile.parity),
        stop_bits: transport_serial_stop_bits(profile.stop_bits),
        flow_control: transport_serial_flow_control(profile.flow_control),
        newline: transport_serial_newline(profile.newline),
        local_echo: profile.local_echo,
        dtr: profile.dtr,
        rts: profile.rts,
    }
}

impl AppRuntime {
    // ------------------------------------------------------------ Quick Connect starters

    /// Starts a manually entered SSH target (legacy Quick Connect input or the
    /// SSH form). Routed by the global rule: a reusable focused tab is replaced
    /// in place, otherwise a fresh new page (local shell first) is created.
    pub(crate) fn start_ssh_quick_connection(
        &mut self,
        target: QuickConnectTarget,
        encoding: Option<Encoding>,
        input: Option<&str>,
    ) -> AppResult<AppProjection> {
        let Some(tab_id) = self.connection_target_tab_for_new_connection() else {
            self.set_status_kind(
                "local-terminal-start-failed",
                "Could not start a local shell for the new tab.".to_owned(),
                String::new(),
                String::new(),
            );
            return Ok(self.projection());
        };
        let encoding = encoding.unwrap_or_default();
        if let Some(index) = self.tab_index(&tab_id) {
            self.tabs[index].quick_connect_overlay = false;
            self.tabs[index].quick_connect_error.clear();
            if let Some(input) = input {
                self.tabs[index].quick_connect_input = input.to_owned();
            }
        }
        // Keep the per-tab form draft in sync with the submitted target.
        self.quick_connect_draft_mut(&tab_id)
            .fill_ssh_from_target(&target, Some(encoding));
        let canonical = target.canonical();
        let mut runtime =
            SessionRuntime::from_quick_connect(target, self.allocate_runtime_ordinal());
        runtime.set_encoding(encoding);
        self.pending_quick_connect_targets
            .insert(runtime.session_id().as_str().to_owned(), canonical);
        let projection = self.activate_runtime_session_bound(runtime, Some(tab_id))?;
        // The in-memory test shell connects synchronously: record history now.
        // Asynchronous connects call `record_connect_success` on attach.
        let connected_key = self.active_session_id.clone().filter(|session_key| {
            self.sessions
                .get(session_key)
                .is_some_and(|runtime| runtime.state == SessionState::Connected)
        });
        if let Some(session_key) = connected_key {
            self.record_connect_success(&session_key);
        }
        Ok(projection)
    }

    /// Starts a manual Telnet connection from the Quick Connect Telnet form.
    pub(crate) fn start_manual_telnet(
        &mut self,
        host: String,
        port: u16,
        local_echo: TelnetLocalEcho,
        encoding: Encoding,
        draft: QuickConnectDraft,
    ) -> AppResult<AppProjection> {
        let Some(tab_id) = self.connection_target_tab_for_new_connection() else {
            self.set_status_kind(
                "local-terminal-start-failed",
                "Could not start a local shell for the new tab.".to_owned(),
                String::new(),
                String::new(),
            );
            return Ok(self.projection());
        };
        self.quick_connect_drafts.insert(tab_id.clone(), draft);
        let display_name = format!("{host}:{port}");
        let runtime = SessionRuntime::from_telnet(
            self.allocate_runtime_ordinal(),
            display_name,
            host,
            port,
            local_echo,
            encoding,
            SessionSource::Manual,
        );
        self.start_protocol_runtime(runtime, tab_id, false)
    }

    /// Starts a manual serial connection from the Quick Connect serial form.
    pub(crate) fn start_manual_serial(
        &mut self,
        profile: SerialProfile,
        encoding: Encoding,
        draft: QuickConnectDraft,
    ) -> AppResult<AppProjection> {
        let Some(tab_id) = self.connection_target_tab_for_new_connection() else {
            self.set_status_kind(
                "local-terminal-start-failed",
                "Could not start a local shell for the new tab.".to_owned(),
                String::new(),
                String::new(),
            );
            return Ok(self.projection());
        };
        self.quick_connect_drafts.insert(tab_id.clone(), draft);
        let display_name = serial_target_label(&profile);
        let runtime = SessionRuntime::from_serial(
            self.allocate_runtime_ordinal(),
            display_name,
            profile,
            encoding,
            SessionSource::Manual,
        );
        self.start_protocol_runtime(runtime, tab_id, false)
    }

    // ------------------------------------------------------------ Saved sessions

    /// Opens a saved session on `reuse_tab_id` (or a fresh page when `None`),
    /// routing Telnet/serial profiles to their transports and SSH profiles to
    /// the existing SSH path. Never used for SFTP views (callers use
    /// `SessionRuntime::set_view_mode(Sftp)` + `activate_runtime_session_bound`).
    pub(crate) fn activate_saved_profile(
        &mut self,
        profile: SessionProfile,
        reuse_tab_id: Option<String>,
    ) -> AppResult<AppProjection> {
        match profile.session_type {
            SessionType::Ssh => {
                let runtime =
                    SessionRuntime::from_profile(&profile, self.allocate_runtime_ordinal());
                self.selected_saved_session_id = Some(profile.id.clone());
                self.activate_runtime_session_bound(runtime, reuse_tab_id)
            }
            SessionType::Telnet => {
                let telnet = profile.effective_telnet();
                let runtime = SessionRuntime::from_telnet(
                    self.allocate_runtime_ordinal(),
                    profile.name.clone(),
                    profile.host.clone(),
                    profile.port,
                    telnet.local_echo,
                    profile.encoding,
                    SessionSource::SavedSession {
                        profile_id: profile.id.clone(),
                    },
                );
                self.selected_saved_session_id = Some(profile.id.clone());
                self.start_protocol_on_target(runtime, reuse_tab_id, false)
            }
            SessionType::Serial => {
                let serial = profile.effective_serial();
                let runtime = SessionRuntime::from_serial(
                    self.allocate_runtime_ordinal(),
                    profile.name.clone(),
                    serial,
                    profile.encoding,
                    SessionSource::SavedSession {
                        profile_id: profile.id.clone(),
                    },
                );
                self.selected_saved_session_id = Some(profile.id.clone());
                self.start_protocol_on_target(runtime, reuse_tab_id, false)
            }
            SessionType::Local => Ok(self.open_saved_local_profile(&profile, reuse_tab_id)),
        }
    }

    /// Binds a protocol runtime to `reuse_tab_id` when given, otherwise creates
    /// the routed target page (reusable focused tab or a fresh new page).
    pub(crate) fn start_protocol_on_target(
        &mut self,
        runtime: SessionRuntime,
        reuse_tab_id: Option<String>,
        is_reconnect: bool,
    ) -> AppResult<AppProjection> {
        let Some(tab_id) = reuse_tab_id.or_else(|| self.connection_target_tab_for_new_connection())
        else {
            self.set_status_kind(
                "local-terminal-start-failed",
                "Could not start a local shell for the new tab.".to_owned(),
                String::new(),
                String::new(),
            );
            return Ok(self.projection());
        };
        self.start_protocol_runtime(runtime, tab_id, is_reconnect)
    }

    /// Attaches a pending Telnet/serial runtime to `tab_id` (replacing its
    /// local shell / old runtime, keeping the old grid) and submits the
    /// background transport job. The connection result always lands in this
    /// tab, whatever the focused tab is when it arrives.
    pub(crate) fn start_protocol_runtime(
        &mut self,
        mut runtime: SessionRuntime,
        tab_id: String,
        is_reconnect: bool,
    ) -> AppResult<AppProjection> {
        // Reject serial parameters the transport cannot provide before the
        // tab is rebound or a job is submitted. Mark/Space parity is not
        // supported by the serial backend: report it explicitly and leave
        // the reusable target tab on a local shell.
        if runtime.transport_kind == TransportKind::Serial {
            if let Some(parity) =
                runtime
                    .serial_config
                    .as_ref()
                    .and_then(|profile| match profile.parity {
                        SerialParity::Mark => Some("Mark"),
                        SerialParity::Space => Some("Space"),
                        _ => None,
                    })
            {
                let message =
                    format!("Serial parity {parity} is not supported; choose None, Odd, or Even.");
                let old_session_key = self
                    .tab_index(&tab_id)
                    .and_then(|index| self.tabs[index].session_id().map(str::to_owned));
                if let Some(old_session_key) = old_session_key {
                    let _ = self.fallback_terminal_tab_after_failed_attempt(
                        &old_session_key,
                        Some(&message),
                    );
                }
                self.set_status_kind(
                    "serial-parity-unsupported",
                    message.clone(),
                    parity.to_owned(),
                    String::new(),
                );
                self.mark_ui_dirty();
                return Ok(self.projection());
            }
        }
        let session_id = runtime.session_id().clone();
        let session_key = session_id.as_str().to_owned();
        self.capture_runtime_appearance(&mut runtime);
        if let SessionSource::SavedSession { profile_id } = &runtime.source {
            self.selected_saved_session_id = Some(profile_id.clone());
        }
        runtime.retarget_tab_id(&tab_id);
        runtime.set_view_mode(SessionViewMode::Terminal);
        let open_events = self
            .dispatcher
            .dispatch(SessionCommand::OpenSession {
                tab_id: runtime.tab_id().clone(),
                session_id: session_id.clone(),
            })
            .map_err(AppError::from_error)?;
        Self::apply_session_events(&session_id, &mut runtime, open_events);
        let connecting_events = self
            .dispatcher
            .dispatch(SessionCommand::SetSessionState {
                session_id: session_id.clone(),
                state: SessionState::Connecting,
            })
            .map_err(AppError::from_error)?;
        Self::apply_session_events(&session_id, &mut runtime, connecting_events);
        self.seed_session_pty_from_viewport(&mut runtime);
        self.configure_runtime_logging(&mut runtime);
        self.configure_runtime_terminal_limits(&mut runtime);
        // Carry the previous screen (local shell prompt / old session output)
        // before the new transport's first bytes arrive; never clear.
        self.adopt_reused_tab_terminal_screen(&mut runtime, Some(&tab_id));
        // Local connecting notice belongs to the target tab's terminal screen,
        // after the carried old screen / local prompt and before transport
        // output. One line per attempt; failure keeps it without a success mark.
        runtime.begin_connection_notice();
        runtime.begin_connection_overlay("tcp");
        let host_text = runtime.connection_target_text();
        let logging_notice = runtime.take_logging_notice();
        let transport = match runtime.transport_kind {
            TransportKind::Telnet => {
                let local_echo = runtime
                    .telnet_config
                    .as_ref()
                    .map_or(TelnetLocalEcho::Auto, |telnet| telnet.local_echo);
                ProtocolConnectSpec::Telnet(yshell_transport::telnet::TelnetConfig {
                    host: runtime.ssh_config.host.clone(),
                    port: runtime.ssh_config.port,
                    local_echo: transport_telnet_local_echo(local_echo),
                    connect_timeout: Duration::from_secs(10),
                    ..yshell_transport::telnet::TelnetConfig::default()
                })
            }
            TransportKind::Serial => {
                let profile = runtime.serial_config.clone().unwrap_or_default();
                ProtocolConnectSpec::Serial(transport_serial_config(&profile))
            }
            _ => {
                return Err(AppError::new(
                    "protocol connect requires a Telnet or serial runtime",
                ));
            }
        };
        self.record_recent_session(&session_key);
        self.sessions.insert(session_key.clone(), runtime);
        self.attach_or_bind_runtime_tab(Some(&tab_id), &tab_id, &session_key, false);
        let _ = self.sync_sftp_lifecycle_for_session(&session_key, false);
        if let Some(notice) = logging_notice {
            self.fold_logging_notice_into_status(notice);
        }
        let spec = ProtocolConnectJobSpec {
            session_key: session_key.clone(),
            is_reconnect,
            transport,
        };
        let submitted = self
            .connect_jobs
            .as_mut()
            .map(|handle| handle.submit_protocol(spec))
            .unwrap_or(false);
        if !submitted {
            let message = "Could not start the background transport worker.".to_owned();
            if let Some(runtime) = self.sessions.get_mut(&session_key) {
                runtime.connection_in_flight = false;
                runtime.connection_stage = "failed".to_owned();
                runtime.connection_error = message.clone();
            }
            let _ = self.mark_session_failed_after_connect(&session_key);
            self.set_status_kind(
                "session-connect-failed",
                format!("Could not connect to {host_text}."),
                host_text,
                String::new(),
            );
            let _ = self.fallback_terminal_tab_after_failed_attempt(&session_key, Some(&message));
            self.mark_ui_dirty();
            return Ok(self.projection());
        }
        self.connect_job_started
            .insert(session_key, std::time::Instant::now());
        self.set_status_kind(
            "session-connecting",
            format!("Connecting to {host_text} ..."),
            host_text,
            String::new(),
        );
        self.mark_ui_dirty();
        Ok(self.projection())
    }

    /// Applies a Telnet/serial connect result on the supervisor tick. The
    /// result is bound to the original session/tab captured at submit time.
    pub(crate) fn apply_protocol_connect_outcome(
        &mut self,
        session_key: &str,
        is_reconnect: bool,
        outcome: ProtocolConnectOutcome,
    ) -> AppProjection {
        self.connect_job_started.remove(session_key);
        if let Some(handle) = self.connect_jobs.as_mut() {
            handle.forget(session_key);
        }
        if !self.sessions.contains_key(session_key) {
            // Tab/session was closed while connecting: drop the late shell.
            if let ProtocolConnectOutcome::Succeeded { mut shell } = outcome {
                let _ = shell.disconnect();
            }
            self.mark_ui_dirty();
            return self.projection();
        }
        match outcome {
            ProtocolConnectOutcome::Cancelled => {
                if let Some(runtime) = self.sessions.get_mut(session_key) {
                    runtime.connection_in_flight = false;
                    runtime.connection_error.clear();
                    runtime.connection_stage.clear();
                    runtime.log_runtime_event("Transport connect job was cancelled.");
                }
                let _ = self.mark_session_failed_after_connect(session_key);
                self.set_status_kind(
                    "session-connect-cancelled",
                    "Connection cancelled.".to_owned(),
                    String::new(),
                    String::new(),
                );
                let _ = self.fallback_terminal_tab_after_failed_attempt(session_key, None);
            }
            ProtocolConnectOutcome::Failed { message } => {
                let host_text = self
                    .sessions
                    .get(session_key)
                    .map(SessionRuntime::connection_target_text)
                    .unwrap_or_default();
                if let Some(runtime) = self.sessions.get_mut(session_key) {
                    runtime.connection_in_flight = false;
                    runtime.connection_stage = "failed".to_owned();
                    runtime.connection_error = message.clone();
                    runtime.log_runtime_event(&format!("Transport connect failed: {message}"));
                }
                let _ = self.mark_session_failed_after_connect(session_key);
                self.set_status_kind(
                    "session-connect-failed",
                    format!("Could not connect to {host_text}."),
                    host_text,
                    String::new(),
                );
                let _ =
                    self.fallback_terminal_tab_after_failed_attempt(session_key, Some(&message));
            }
            ProtocolConnectOutcome::Succeeded { mut shell } => {
                let shell_connected = shell.is_connected();
                if !shell_connected {
                    let reason = shell
                        .disconnect_reason()
                        .filter(|reason| !reason.trim().is_empty())
                        .unwrap_or_else(|| "connection closed".to_owned());
                    let host_text = self
                        .sessions
                        .get(session_key)
                        .map(SessionRuntime::connection_target_text)
                        .unwrap_or_default();
                    if let Some(runtime) = self.sessions.get_mut(session_key) {
                        runtime.connection_in_flight = false;
                        runtime.connection_stage = "failed".to_owned();
                        runtime.connection_error = reason.clone();
                        runtime.log_runtime_event(&format!(
                            "Transport reported a non-live shell: {reason}"
                        ));
                    }
                    let _ = shell.disconnect();
                    let _ = self.mark_session_failed_after_connect(session_key);
                    self.set_status_kind(
                        "session-connect-failed",
                        format!("Could not connect to {host_text}."),
                        host_text,
                        String::new(),
                    );
                    let _ =
                        self.fallback_terminal_tab_after_failed_attempt(session_key, Some(&reason));
                } else {
                    self.finish_protocol_attach(session_key, shell, is_reconnect);
                }
            }
        }
        self.mark_ui_dirty();
        self.projection()
    }

    fn finish_protocol_attach(
        &mut self,
        session_key: &str,
        shell: Box<dyn ShellSession>,
        is_reconnect: bool,
    ) {
        let Some(session_id) = self
            .sessions
            .get(session_key)
            .map(|runtime| runtime.session_id().clone())
        else {
            return;
        };
        let viewport = self.viewport_pty_size();
        let resize_result = {
            let Some(runtime) = self.sessions.get_mut(session_key) else {
                return;
            };
            runtime.clear_connection_overlay();
            runtime.attach_shell_session(shell);
            // The success notice is queued before resize_shell_pty drains the
            // first remote banner: poll_shell_output flushes it ahead of it.
            runtime.queue_connection_established_notice();
            let result = runtime.resize_shell_pty(viewport.columns, viewport.rows);
            if result.is_err() {
                runtime.discard_pending_connection_established_notice();
            }
            if result.is_ok() {
                runtime.clear_pty_force_resync();
                // Drain the first output (Telnet banner / serial welcome) now
                // that the PTY size is known.
                let _ = runtime.poll_shell_output();
            }
            result
        };
        if let Err(error) = resize_result {
            let message = error.to_string();
            if let Some(runtime) = self.sessions.get_mut(session_key) {
                runtime.connection_in_flight = false;
                runtime.connection_stage = "failed".to_owned();
                runtime.connection_error = message.clone();
            }
            let _ = self.mark_session_failed_after_connect(session_key);
            let _ = self.fallback_terminal_tab_after_failed_attempt(session_key, Some(&message));
            return;
        }
        let connected_events = self.dispatcher.dispatch(SessionCommand::SetSessionState {
            session_id: session_id.clone(),
            state: SessionState::Connected,
        });
        match connected_events {
            Ok(events) => {
                if let Some(runtime) = self.sessions.get_mut(session_key) {
                    Self::apply_session_events(&session_id, runtime, events);
                }
            }
            Err(error) => {
                tracing::warn!(
                    target: "yshell::runtime",
                    session = %session_key,
                    %error,
                    "transport connected but the session state update failed"
                );
                return;
            }
        }
        if self
            .pending_auth_prompt
            .as_ref()
            .is_some_and(|prompt| prompt.session_key == session_key)
        {
            self.pending_auth_prompt = None;
        }
        self.note_remote_connected(session_key);
        let host_text = self
            .sessions
            .get(session_key)
            .map(SessionRuntime::connection_target_text)
            .unwrap_or_default();
        let (kind, base_text) = if is_reconnect {
            (
                "session-reconnected",
                format!("Reconnected to {host_text}."),
            )
        } else {
            ("session-connected", format!("Connected to {host_text}."))
        };
        self.set_status_kind(kind, base_text, host_text, String::new());
        self.fold_logging_notice_from_session(session_key);
        self.record_connect_success(session_key);
    }

    // ------------------------------------------------------------ Reconnect

    /// Reconnects `tab_id` from its retained remote target.
    ///
    /// * the tab is reusable (fallback local shell / disconnected SFTP) → the
    ///   remembered target replaces the local shell in this tab (old grid kept);
    /// * otherwise (live connection, connecting, authenticating) → a new tab
    ///   (fresh local shell page) is opened and focused, the live tab untouched;
    /// * no retained target → disabled/no-op with a clear status message.
    pub(crate) fn reconnect_tab(&mut self, tab_id: &str) -> AppResult<AppProjection> {
        let Some(index) = self.tab_index(tab_id) else {
            return Err(AppError::new(format!("tab `{tab_id}` was not found")));
        };
        let Some(target) = self.tabs[index].retained_remote_target.clone() else {
            self.set_status_kind(
                "session-reconnect-unavailable",
                "This tab has no previous connection to reconnect.".to_owned(),
                String::new(),
                String::new(),
            );
            return Ok(self.projection());
        };
        let serial_override = self.tabs[index].retained_serial_profile.clone();
        // Validate the retained target before routing/creating a page: a
        // missing saved profile or an unsupported SSH allowlist must fail with
        // a clear status and leave the workspace untouched (never a stray new
        // local-shell page).
        if let RetainedRemoteTargetKind::SavedSession { profile_id } = &target.kind {
            let Some(profile) = self
                .config_document
                .resolve_session(profile_id)
                .map(|resolved| resolved.session)
            else {
                self.set_status_kind(
                    "session-reconnect-target-missing",
                    format!("The saved session `{profile_id}` no longer exists; cannot reconnect."),
                    profile_id.clone(),
                    String::new(),
                );
                return Ok(self.projection());
            };
            match profile.session_type {
                SessionType::Ssh => {
                    if let Err(error) = profile.effective_algorithms().validate_runtime() {
                        let message = format!(
                            "invalid SSH algorithm allowlist for saved session `{profile_id}`: {error}"
                        );
                        self.set_status_kind(
                            "session-reconnect-target-invalid",
                            message.clone(),
                            profile_id.clone(),
                            String::new(),
                        );
                        return Ok(self.projection());
                    }
                }
                SessionType::Serial => {
                    let serial = profile.effective_serial();
                    if let Err(error) = serial.validate() {
                        let message = format!(
                            "Invalid serial settings for saved session `{profile_id}`: {error}"
                        );
                        self.set_status_kind(
                            "session-reconnect-target-invalid",
                            message.clone(),
                            profile_id.clone(),
                            String::new(),
                        );
                        return Ok(self.projection());
                    }
                    if matches!(serial.parity, SerialParity::Mark | SerialParity::Space) {
                        let parity_label = if serial.parity == SerialParity::Mark {
                            "Mark"
                        } else {
                            "Space"
                        };
                        let message = format!(
                            "Serial parity {} is not supported for saved session `{profile_id}`; choose None, Odd, or Even.",
                            parity_label
                        );
                        self.set_status_kind(
                            "session-reconnect-target-invalid",
                            message.clone(),
                            profile_id.clone(),
                            String::new(),
                        );
                        return Ok(self.projection());
                    }
                }
                SessionType::Telnet | SessionType::Local => {}
            }
        }
        if let RetainedRemoteTargetKind::Provider {
            plugin_id,
            protocol,
            ..
        } = &target.kind
        {
            if let Err(message) = self.plugin_provider_check(plugin_id) {
                self.set_status_kind(
                    "session-reconnect-target-invalid",
                    format!("Plugin session cannot reconnect: {message}"),
                    plugin_id.clone(),
                    String::new(),
                );
                return Ok(self.projection());
            }
            if !yshell_plugin_wire::is_session_protocol(protocol) {
                self.set_status_kind(
                    "session-reconnect-target-invalid",
                    format!("Plugin session cannot reconnect: unsupported protocol `{protocol}`"),
                    plugin_id.clone(),
                    String::new(),
                );
                return Ok(self.projection());
            }
        }
        let (dest_tab, created_new_page) = if self.tab_reusable_for_new_session(tab_id) {
            (tab_id.to_owned(), false)
        } else {
            match self.connection_target_tab_for_new_connection() {
                Some(dest) => (dest, true),
                None => {
                    self.set_status_kind(
                        "local-terminal-start-failed",
                        "Could not start a local shell for the new tab.".to_owned(),
                        String::new(),
                        String::new(),
                    );
                    return Ok(self.projection());
                }
            }
        };
        if let Some(di) = self.tab_index(&dest_tab) {
            self.tabs[di].quick_connect_overlay = false;
            self.tabs[di].quick_connect_error.clear();
        }
        match self.reconnect_target_on_tab(target, dest_tab.clone(), serial_override) {
            Ok(projection) => Ok(projection),
            Err(error) => {
                // A target/secret/config validation can still fail after the
                // page was routed. Never leave the freshly created local-shell
                // page behind as an empty stray tab.
                if created_new_page
                    && self
                        .tab_index(&dest_tab)
                        .is_some_and(|index| self.tabs[index].is_new_tab())
                {
                    self.close_tab_immediate(&dest_tab);
                }
                Err(error)
            }
        }
    }

    fn reconnect_target_on_tab(
        &mut self,
        target: RetainedRemoteTarget,
        dest_tab: String,
        serial_override: Option<SerialProfile>,
    ) -> AppResult<AppProjection> {
        let encoding = target.encoding;
        match &target.kind {
            RetainedRemoteTargetKind::SavedSession { profile_id } => {
                let Some(profile) = self
                    .config_document
                    .resolve_session(profile_id)
                    .map(|resolved| resolved.session)
                else {
                    let message = format!(
                        "The saved session `{profile_id}` no longer exists; cannot reconnect."
                    );
                    self.set_status_kind(
                        "session-reconnect-target-missing",
                        message.clone(),
                        profile_id.clone(),
                        String::new(),
                    );
                    return Ok(self.projection());
                };
                // Stale profile/algorithm configuration is validated by the
                // connection paths; never silently fall back to other algorithms.
                match profile.session_type {
                    SessionType::Ssh => {
                        let mut runtime =
                            SessionRuntime::from_profile(&profile, self.allocate_runtime_ordinal());
                        // Toolbar encoding switch applies to reconnect without
                        // rewriting the saved session configuration.
                        runtime.set_encoding(encoding);
                        // Reconnect is a connection action: online/disconnected
                        // SFTP tabs reconnect into a normal terminal view and
                        // never re-enter the SFTP view mode.
                        self.selected_saved_session_id = Some(profile.id.clone());
                        self.activate_runtime_session_bound(runtime, Some(dest_tab))
                    }
                    SessionType::Telnet => {
                        let telnet = profile.effective_telnet();
                        let runtime = SessionRuntime::from_telnet(
                            self.allocate_runtime_ordinal(),
                            profile.name.clone(),
                            profile.host.clone(),
                            profile.port,
                            telnet.local_echo,
                            encoding,
                            SessionSource::SavedSession {
                                profile_id: profile.id.clone(),
                            },
                        );
                        self.selected_saved_session_id = Some(profile.id.clone());
                        self.start_protocol_on_target(runtime, Some(dest_tab), true)
                    }
                    SessionType::Serial => {
                        // Runtime-only serial overrides (DTR/RTS/HEX) win over
                        // the saved profile; reconnect never rewrites the file.
                        let serial = serial_override
                            .clone()
                            .unwrap_or_else(|| profile.effective_serial());
                        let runtime = SessionRuntime::from_serial(
                            self.allocate_runtime_ordinal(),
                            profile.name.clone(),
                            serial,
                            encoding,
                            SessionSource::SavedSession {
                                profile_id: profile.id.clone(),
                            },
                        );
                        self.selected_saved_session_id = Some(profile.id.clone());
                        self.start_protocol_on_target(runtime, Some(dest_tab), true)
                    }
                    SessionType::Local => Err(AppError::new(
                        "local terminal sessions have no remote connection to reconnect",
                    )),
                }
            }
            RetainedRemoteTargetKind::SshQuick {
                host,
                port,
                username,
            } => {
                let target = QuickConnectTarget {
                    username: username.clone(),
                    host: host.clone(),
                    port: *port,
                };
                let canonical = target.canonical();
                let mut runtime =
                    SessionRuntime::from_quick_connect(target, self.allocate_runtime_ordinal());
                runtime.set_encoding(encoding);
                self.pending_quick_connect_targets
                    .insert(runtime.session_id().as_str().to_owned(), canonical);
                self.activate_runtime_session_bound(runtime, Some(dest_tab))
            }
            RetainedRemoteTargetKind::Telnet {
                host,
                port,
                local_echo,
            } => {
                let runtime = SessionRuntime::from_telnet(
                    self.allocate_runtime_ordinal(),
                    format!("{host}:{port}"),
                    host.clone(),
                    *port,
                    *local_echo,
                    encoding,
                    SessionSource::Manual,
                );
                self.start_protocol_on_target(runtime, Some(dest_tab), true)
            }
            RetainedRemoteTargetKind::Serial { profile } => {
                let profile = serial_override.as_ref().unwrap_or(profile);
                let runtime = SessionRuntime::from_serial(
                    self.allocate_runtime_ordinal(),
                    serial_target_label(profile),
                    profile.clone(),
                    encoding,
                    SessionSource::Manual,
                );
                self.start_protocol_on_target(runtime, Some(dest_tab), true)
            }
            RetainedRemoteTargetKind::Provider {
                plugin_id,
                protocol,
                selection,
                display_title,
            } => self.reconnect_provider_target(
                plugin_id,
                protocol,
                selection,
                display_title,
                &dest_tab,
                encoding,
            ),
        }
    }

    // ------------------------------------------------------------ Serial operations

    fn active_serial_runtime_key(&mut self, operation: &str) -> Option<String> {
        let session_key = self.active_session_id.clone()?;
        let eligible = self.sessions.get(&session_key).is_some_and(|runtime| {
            runtime.transport_kind == TransportKind::Serial
                && runtime.state == SessionState::Connected
                && runtime.shell_session.is_some()
        });
        if eligible {
            Some(session_key)
        } else {
            self.set_status_kind(
                "serial-operation-unavailable",
                format!("{operation} requires a connected serial session."),
                String::new(),
                String::new(),
            );
            None
        }
    }

    fn finish_serial_operation(
        &mut self,
        session_key: &str,
        result: Result<(), String>,
        ok_message: String,
        ok_kind: &str,
    ) -> AppProjection {
        match result {
            Ok(()) => {
                if let Some(runtime) = self.sessions.get_mut(session_key) {
                    runtime.clear_serial_advanced_error();
                }
                if let Some(tab_id) = self
                    .tabs
                    .iter()
                    .find(|tab| tab.session_id() == Some(session_key))
                    .map(|tab| tab.tab_id.clone())
                {
                    self.refresh_retained_target_for_tab(&tab_id);
                }
                self.set_status_kind(ok_kind, ok_message, String::new(), String::new());
            }
            Err(message) => {
                if let Some(runtime) = self.sessions.get_mut(session_key) {
                    runtime.set_serial_advanced_error(message.clone());
                }
                self.set_status_kind(
                    "serial-operation-failed",
                    message.clone(),
                    message,
                    String::new(),
                );
            }
        }
        self.mark_ui_dirty();
        self.projection()
    }

    /// Records an inline serial advanced-operation error on the runtime and the
    /// status bar; never sends anything or writes to the terminal.
    fn fail_serial_advanced(
        &mut self,
        session_key: &str,
        message: String,
        kind: &str,
    ) -> AppProjection {
        if let Some(runtime) = self.sessions.get_mut(session_key) {
            runtime.set_serial_advanced_error(message.clone());
        }
        self.set_status_kind(kind, message.clone(), message, String::new());
        self.mark_ui_dirty();
        self.projection()
    }

    /// `serial_set_dtr([bool])`: asserts/clears the DTR line of the active
    /// connected serial session and remembers the value for reconnect/save.
    pub fn serial_set_dtr(&mut self, enabled: bool) -> AppProjection {
        let Some(session_key) = self.active_serial_runtime_key("DTR control") else {
            return self.projection();
        };
        let result = self
            .sessions
            .get_mut(&session_key)
            .and_then(|runtime| runtime.shell_session.as_mut())
            .map(|shell| shell.set_dtr(enabled).map_err(|error| error.to_string()));
        let result = match result {
            Some(result) => result,
            None => Err("No live serial session is attached.".to_owned()),
        };
        if result.is_ok() {
            if let Some(runtime) = self.sessions.get_mut(&session_key) {
                if let Some(profile) = runtime.serial_config.as_mut() {
                    profile.dtr = enabled;
                }
            }
        }
        self.finish_serial_operation(
            &session_key,
            result,
            format!("DTR {}.", if enabled { "enabled" } else { "disabled" }),
            "serial-dtr-updated",
        )
    }

    /// `serial_set_rts([bool])`.
    pub fn serial_set_rts(&mut self, enabled: bool) -> AppProjection {
        let Some(session_key) = self.active_serial_runtime_key("RTS control") else {
            return self.projection();
        };
        let result = self
            .sessions
            .get_mut(&session_key)
            .and_then(|runtime| runtime.shell_session.as_mut())
            .map(|shell| shell.set_rts(enabled).map_err(|error| error.to_string()));
        let result = match result {
            Some(result) => result,
            None => Err("No live serial session is attached.".to_owned()),
        };
        if result.is_ok() {
            if let Some(runtime) = self.sessions.get_mut(&session_key) {
                if let Some(profile) = runtime.serial_config.as_mut() {
                    profile.rts = enabled;
                }
            }
        }
        self.finish_serial_operation(
            &session_key,
            result,
            format!("RTS {}.", if enabled { "enabled" } else { "disabled" }),
            "serial-rts-updated",
        )
    }

    /// `serial_send_break([])`.
    pub fn serial_send_break(&mut self) -> AppProjection {
        let Some(session_key) = self.active_serial_runtime_key("Sending BREAK") else {
            return self.projection();
        };
        let result = self
            .sessions
            .get_mut(&session_key)
            .and_then(|runtime| runtime.shell_session.as_mut())
            .map(|shell| shell.send_break().map_err(|error| error.to_string()));
        let result = match result {
            Some(result) => result,
            None => Err("No live serial session is attached.".to_owned()),
        };
        // BREAK itself may block briefly in the transport. Drain any output
        // that arrived meanwhile BEFORE building the returned projection so
        // the new bytes are not lost from this response.
        if result.is_ok() {
            if let Some(runtime) = self.sessions.get_mut(&session_key) {
                let _ = runtime.poll_shell_output();
            }
        }
        self.finish_serial_operation(
            &session_key,
            result,
            "Sent BREAK to the serial device.".to_owned(),
            "serial-break-sent",
        )
    }

    /// `serial_hex_toggle([])`: toggles the serial HEX display preference.
    ///
    /// The raw RX/TX log is always recorded (bounded) while a serial session is
    /// live; the flag only decides whether the Shell shows the HEX block.
    pub fn serial_hex_toggle(&mut self) -> AppProjection {
        let Some(session_key) = self.active_serial_runtime_key("HEX display") else {
            return self.projection();
        };
        let enabled = self
            .sessions
            .get(&session_key)
            .is_some_and(SessionRuntime::serial_hex_display);
        if let Some(runtime) = self.sessions.get_mut(&session_key) {
            runtime.set_serial_hex_display(!enabled);
        }
        self.finish_serial_operation(
            &session_key,
            Ok(()),
            format!(
                "HEX display {}.",
                if enabled { "disabled" } else { "enabled" }
            ),
            "serial-hex-toggled",
        )
    }

    /// `serial_hex_clear([])`: clears only the bounded serial HEX log. The
    /// terminal view/scrollback is never touched.
    pub fn serial_hex_clear(&mut self) -> AppProjection {
        let Some(session_key) = self.active_serial_runtime_key("HEX clear") else {
            return self.projection();
        };
        if let Some(runtime) = self.sessions.get_mut(&session_key) {
            runtime.clear_serial_hex_log();
            runtime.clear_serial_advanced_error();
        }
        self.set_status_kind(
            "serial-hex-cleared",
            "Cleared the serial HEX log.".to_owned(),
            String::new(),
            String::new(),
        );
        self.mark_ui_dirty();
        self.projection()
    }

    /// `serial_set_hex_send_newline([id])`: updates the runtime newline choice
    /// (`cr` / `lf` / `crlf`) appended to HEX sends and keeps it on the retained
    /// serial target for reconnect/save. Unknown ids are an explicit error.
    pub fn serial_set_hex_send_newline(&mut self, id: &str) -> AppProjection {
        let Some(session_key) = self.active_serial_runtime_key("HEX send newline") else {
            return self.projection();
        };
        let Some(newline) = serial_hex_newline_from_id(id.trim()) else {
            let message = format!("Unknown HEX send newline `{id}` (expected cr, lf or crlf).");
            return self.fail_serial_advanced(&session_key, message, "serial-hex-newline-invalid");
        };
        if let Some(runtime) = self.sessions.get_mut(&session_key) {
            runtime.set_serial_hex_send_newline(newline);
        }
        self.finish_serial_operation(
            &session_key,
            Ok(()),
            format!(
                "HEX send newline set to {}.",
                serial_hex_newline_label(newline)
            ),
            "serial-hex-newline-updated",
        )
    }

    /// `serial_hex_send([text])`: parses hex bytes (`48 65`, `48:65`, `48,65`,
    /// `0x48 0x65`, or packed `4865`) and sends them to the active serial
    /// session as one raw write followed by the runtime `hex_send_newline`
    /// choice. CR/LF bytes in the input are sent unchanged: no terminal newline
    /// conversion or local echo. Invalid or empty input sends nothing and
    /// reports an inline error. The payload never enters the terminal parser,
    /// the character-set codec, or the terminal transcript log.
    pub fn serial_hex_send(&mut self, text: &str) -> AppProjection {
        let Some(session_key) = self.active_serial_runtime_key("HEX send") else {
            return self.projection();
        };
        let bytes = match parse_hex_bytes(text) {
            Ok(bytes) => bytes,
            Err(message) => {
                return self.fail_serial_advanced(&session_key, message, "serial-hex-send-invalid");
            }
        };
        let newline = self
            .sessions
            .get(&session_key)
            .map_or(SerialNewline::Cr, SessionRuntime::serial_hex_send_newline);
        let payload = serial_hex_payload(&bytes, newline);
        let result = self
            .sessions
            .get_mut(&session_key)
            .ok_or_else(|| "active serial session is missing".to_owned())
            .and_then(|runtime| {
                runtime
                    .write_serial_raw_bytes(&payload)
                    .map_err(|error| error.to_string())
            });
        self.finish_serial_operation(
            &session_key,
            result,
            format!("Sent {} hex byte(s).", bytes.len()),
            "serial-hex-sent",
        )
    }

    /// Projection inputs for the serial advanced strip of the focused tab.
    ///
    /// Returns `(visible, dtr, rts, hex_display, hex_text, newline_id, error)`.
    /// Only a connected serial terminal is visible; a local shell fallback, any
    /// other protocol and SFTP report the empty default state.
    pub(crate) fn serial_advanced_state(
        &self,
        tab_id: &str,
    ) -> (bool, bool, bool, bool, String, String, String) {
        let hidden = || {
            (
                false,
                false,
                false,
                false,
                String::new(),
                serial_hex_newline_id(SerialNewline::Cr).to_owned(),
                String::new(),
            )
        };
        let Some(index) = self.tab_index(tab_id) else {
            return hidden();
        };
        let Some(session_id) = self.tabs[index].session_id() else {
            return hidden();
        };
        let Some(runtime) = self.sessions.get(session_id) else {
            return hidden();
        };
        let visible = runtime.is_serial()
            && runtime.state == SessionState::Connected
            && runtime.shell_session.is_some()
            && runtime.view_mode == SessionViewMode::Terminal;
        if !visible {
            return hidden();
        }
        let serial = runtime.serial_config.as_ref();
        let hex_display = runtime.serial_hex_display();
        // Only ship the (up to ~24 KiB rendered) HEX log while the block is on.
        // The runtime keeps recording it meanwhile, so toggling on immediately
        // projects the retained bounded log.
        let hex_text = if hex_display {
            runtime.serial_hex_text()
        } else {
            String::new()
        };
        (
            true,
            serial.is_some_and(|profile| profile.dtr),
            serial.is_some_and(|profile| profile.rts),
            hex_display,
            hex_text,
            serial_hex_newline_id(runtime.serial_hex_send_newline()).to_owned(),
            runtime.serial_advanced_error().to_owned(),
        )
    }
}

/// Stable id for the HEX-send newline choice (`cr` / `lf` / `crlf`).
fn serial_hex_newline_id(newline: SerialNewline) -> &'static str {
    match newline {
        SerialNewline::Cr => "cr",
        SerialNewline::Lf => "lf",
        SerialNewline::CrLf => "crlf",
    }
}

/// Parses a stable HEX-send newline id; unknown ids return `None`.
fn serial_hex_newline_from_id(id: &str) -> Option<SerialNewline> {
    match id {
        "cr" => Some(SerialNewline::Cr),
        "lf" => Some(SerialNewline::Lf),
        "crlf" => Some(SerialNewline::CrLf),
        _ => None,
    }
}

fn serial_hex_newline_label(newline: SerialNewline) -> &'static str {
    match newline {
        SerialNewline::Cr => "CR",
        SerialNewline::Lf => "LF",
        SerialNewline::CrLf => "CRLF",
    }
}

fn serial_hex_newline_bytes(newline: SerialNewline) -> &'static [u8] {
    match newline {
        SerialNewline::Cr => b"\r",
        SerialNewline::Lf => b"\n",
        SerialNewline::CrLf => b"\r\n",
    }
}

/// Builds the one raw payload for a HEX send: the parsed bytes exactly as
/// entered plus the selected newline bytes. `ShellSession::write_raw_input`
/// receives it verbatim, so CR/LF bytes inside the input stay intact.
fn serial_hex_payload(bytes: &[u8], newline: SerialNewline) -> Vec<u8> {
    let suffix = serial_hex_newline_bytes(newline);
    let mut payload = Vec::with_capacity(bytes.len() + suffix.len());
    payload.extend_from_slice(bytes);
    payload.extend_from_slice(suffix);
    payload
}

/// Parses hex input such as `48 65 6c 6c 6f`, `0x48 0x65`, `48:65,6c` or
/// `48656c6c6f`. Spaces/newlines/commas/colons are byte separators; `0x` is an
/// optional prefix. Empty input, odd digit counts and non-hex characters are
/// explicit errors, and no partial bytes are returned.
fn parse_hex_bytes(text: &str) -> Result<Vec<u8>, String> {
    let chars: Vec<char> = text.chars().collect();
    let mut bytes = Vec::new();
    let mut high: Option<u8> = None;
    let mut index = 0usize;
    while index < chars.len() {
        let ch = chars[index];
        if ch.is_whitespace() || ch == ',' || ch == ':' {
            if high.is_some() {
                return Err(
                    "Hex input has an odd number of digits before a separator; bytes need two digits each."
                        .to_owned(),
                );
            }
            index += 1;
            continue;
        }
        if ch == '0'
            && index + 1 < chars.len()
            && (chars[index + 1] == 'x' || chars[index + 1] == 'X')
        {
            if high.is_some() {
                return Err(
                    "A `0x` prefix cannot start inside a byte; separate the bytes first."
                        .to_owned(),
                );
            }
            let first_digit = chars
                .get(index + 2)
                .copied()
                .filter(char::is_ascii_hexdigit);
            let second_digit = chars
                .get(index + 3)
                .copied()
                .filter(char::is_ascii_hexdigit);
            if first_digit.is_none() || second_digit.is_none() {
                return Err("A `0x` prefix must be followed by two hex digits.".to_owned());
            }
            index += 2;
            continue;
        }
        let Some(nibble) = ch.to_digit(16) else {
            return Err(format!(
                "Invalid hex character `{ch}` (use 0-9, A-F and spaces, commas or colons)."
            ));
        };
        match high.take() {
            Some(high_nibble) => bytes.push((high_nibble << 4) | nibble as u8),
            None => high = Some(nibble as u8),
        }
        index += 1;
    }
    if high.is_some() {
        return Err(
            "Hex input ends with a single digit; hex bytes need two digits each.".to_owned(),
        );
    }
    if bytes.is_empty() {
        return Err("Enter hex bytes to send (for example: 48 65 6C 6C 6F).".to_owned());
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};

    use yshell_ssh::{PtySize, SshError, SshErrorKind, SshResult};

    use super::*;

    #[test]
    fn hex_parser_accepts_common_formats() {
        assert_eq!(parse_hex_bytes("48 65 6c 6c 6f").expect("spaces"), b"Hello");
        assert_eq!(parse_hex_bytes("48,65").expect("commas"), b"He");
        assert_eq!(parse_hex_bytes("48:65:6C").expect("colons"), b"Hel");
        assert_eq!(parse_hex_bytes("0x48 0X65").expect("0x prefixes"), b"He");
        assert_eq!(
            parse_hex_bytes("0x48656c6c6f").expect("0x packed"),
            b"Hello"
        );
        assert_eq!(parse_hex_bytes("48\n65\t6c").expect("newlines"), b"Hel");
        assert_eq!(parse_hex_bytes("  48 65  ").expect("outer spaces"), b"He");
        assert_eq!(parse_hex_bytes("48656c6c6f").expect("packed"), b"Hello");
    }

    #[test]
    fn hex_parser_rejects_empty_odd_and_invalid_input_without_partial_bytes() {
        assert!(parse_hex_bytes("4").is_err());
        assert!(parse_hex_bytes("48 4").is_err());
        assert!(parse_hex_bytes("48 65 6").is_err());
        assert!(parse_hex_bytes("zz").is_err());
        assert!(parse_hex_bytes("48 65 zz").is_err());
        assert!(parse_hex_bytes("48;65").is_err());
        assert!(parse_hex_bytes("48-65").is_err());
        assert!(parse_hex_bytes("0x").is_err());
        assert!(parse_hex_bytes("0x4").is_err());
        assert!(parse_hex_bytes("48 0x4").is_err());
        assert!(parse_hex_bytes("").is_err());
        assert!(parse_hex_bytes("   ").is_err());
        assert!(parse_hex_bytes(" , : ").is_err());
        let odd = parse_hex_bytes("48 4").expect_err("odd digit");
        assert!(
            odd.contains("single digit") && odd.contains("two digits"),
            "message: {odd}"
        );
        let empty = parse_hex_bytes("").expect_err("empty input");
        assert!(empty.contains("Enter hex bytes"), "message: {empty}");
    }

    #[test]
    fn hex_newline_ids_map_to_stable_runtime_choices() {
        for (id, newline, label, bytes) in [
            ("cr", SerialNewline::Cr, "CR", &b"\r"[..]),
            ("lf", SerialNewline::Lf, "LF", &b"\n"[..]),
            ("crlf", SerialNewline::CrLf, "CRLF", &b"\r\n"[..]),
        ] {
            assert_eq!(serial_hex_newline_from_id(id), Some(newline));
            assert_eq!(serial_hex_newline_id(newline), id);
            assert_eq!(serial_hex_newline_label(newline), label);
            assert_eq!(serial_hex_newline_bytes(newline), bytes);
        }
        assert_eq!(serial_hex_newline_from_id(""), None);
        assert_eq!(serial_hex_newline_from_id("none"), None);
        assert_eq!(serial_hex_newline_from_id("CR"), None);
    }

    #[test]
    fn serial_advanced_state_is_hidden_without_a_connected_serial_tab() {
        let temp = tempfile::TempDir::new().expect("tempdir");
        let runtime =
            AppRuntime::new_with_keychain(temp.path().to_path_buf(), None).expect("runtime");
        let (visible, dtr, rts, hex_display, hex_text, newline_id, error) =
            runtime.serial_advanced_state("no-such-tab");
        assert!(!visible);
        assert!(!dtr);
        assert!(!rts);
        assert!(!hex_display);
        assert!(hex_text.is_empty());
        assert_eq!(newline_id, "cr");
        assert!(error.is_empty());
        let projection = runtime.projection();
        assert!(!projection.serial_advanced_visible);
        assert!(!projection.serial_dtr);
        assert!(!projection.serial_rts);
        assert!(!projection.serial_hex_display);
        assert!(projection.serial_hex_text.is_empty());
        assert_eq!(projection.serial_hex_send_newline_id, "cr");
        assert!(projection.serial_advanced_error_text.is_empty());
    }

    #[derive(Debug)]
    struct RawWriteRecordingShell {
        raw_writes: Arc<Mutex<Vec<Vec<u8>>>>,
        fail_raw: Arc<AtomicBool>,
        connected: bool,
    }

    impl ShellSession for RawWriteRecordingShell {
        fn is_connected(&self) -> bool {
            self.connected
        }

        fn poll_output(&mut self) -> SshResult<Vec<u8>> {
            Ok(Vec::new())
        }

        fn write_input(&mut self, _bytes: &[u8]) -> SshResult<()> {
            Ok(())
        }

        fn write_raw_input(&mut self, bytes: &[u8]) -> SshResult<()> {
            if self.fail_raw.load(Ordering::SeqCst) {
                self.connected = false;
                return Err(SshError::new(
                    SshErrorKind::Io,
                    "simulated raw write failure",
                ));
            }
            self.raw_writes
                .lock()
                .expect("raw writes lock")
                .push(bytes.to_vec());
            Ok(())
        }

        fn resize_pty(&mut self, _size: PtySize) -> SshResult<()> {
            Ok(())
        }

        fn disconnect(&mut self) -> SshResult<()> {
            self.connected = false;
            Ok(())
        }
    }

    #[test]
    fn hex_payload_keeps_cr_lf_and_appends_each_selected_newline_verbatim() {
        let parsed = parse_hex_bytes("0D 0A 0D 0A 0D").expect("CR/LF hex payload");
        for (newline, suffix) in [
            (SerialNewline::Cr, &b"\r"[..]),
            (SerialNewline::Lf, &b"\n"[..]),
            (SerialNewline::CrLf, &b"\r\n"[..]),
        ] {
            let mut expected = parsed.clone();
            expected.extend_from_slice(suffix);
            assert_eq!(serial_hex_payload(&parsed, newline), expected);
        }
    }

    #[test]
    fn serial_hex_send_raw_writes_exact_crlf_payload_once_and_reports_failures() {
        let temp = tempfile::TempDir::new().expect("tempdir");
        let mut runtime =
            AppRuntime::new_with_keychain(temp.path().to_path_buf(), None).expect("runtime");
        let raw_writes: Arc<Mutex<Vec<Vec<u8>>>> = Arc::new(Mutex::new(Vec::new()));
        let fail_raw = Arc::new(AtomicBool::new(false));
        let shell = RawWriteRecordingShell {
            raw_writes: raw_writes.clone(),
            fail_raw: fail_raw.clone(),
            connected: true,
        };
        let profile = SerialProfile {
            port: "COM_TEST".to_owned(),
            newline: SerialNewline::Cr,
            ..SerialProfile::default()
        };
        let mut session = SessionRuntime::from_serial(
            1,
            "COM_TEST 115200 8N1".to_owned(),
            profile,
            Encoding::Utf8,
            SessionSource::Manual,
        );
        session.attach_shell_session(Box::new(shell));
        session.set_state(SessionState::Connected);
        // The HEX-send newline choice is independent of the session newline.
        session.set_serial_hex_send_newline(SerialNewline::CrLf);
        let grid_before = session.visible_text();
        let key = session.session_id().as_str().to_owned();
        runtime.sessions.insert(key.clone(), session);
        runtime.active_session_id = Some(key.clone());

        let _ = runtime.serial_hex_send("0D 0A 41 0D");
        let expected = vec![0x0D, 0x0A, 0x41, 0x0D, 0x0D, 0x0A];
        {
            let recorded = raw_writes.lock().expect("raw writes lock");
            assert_eq!(
                recorded.as_slice(),
                &[expected],
                "one raw write with the exact payload"
            );
        }

        let session = runtime.sessions.get(&key).expect("serial session");
        assert_eq!(session.serial_hex_send_newline(), SerialNewline::CrLf);
        assert_eq!(session.serial_hex_text(), "TX 0D 0A 41 0D 0D 0A");
        assert!(session.serial_advanced_error().is_empty());
        assert_eq!(session.visible_text(), grid_before);
        assert!(session.terminal_dataflow_at(std::time::Instant::now()).0);

        // A transport raw-write failure becomes the inline Host error and does
        // not add another TX entry.
        fail_raw.store(true, Ordering::SeqCst);
        let _ = runtime.serial_hex_send("41");
        let session = runtime.sessions.get(&key).expect("serial session");
        assert!(
            session
                .serial_advanced_error()
                .contains("simulated raw write failure"),
            "error: {}",
            session.serial_advanced_error()
        );
        assert_eq!(session.serial_hex_text(), "TX 0D 0A 41 0D 0D 0A");
        assert_eq!(raw_writes.lock().expect("raw writes lock").len(), 1);
    }

    #[derive(Debug)]
    struct SerialControlTestShell {
        connected: bool,
    }

    impl ShellSession for SerialControlTestShell {
        fn is_connected(&self) -> bool {
            self.connected
        }

        fn poll_output(&mut self) -> SshResult<Vec<u8>> {
            Ok(Vec::new())
        }

        fn write_input(&mut self, _bytes: &[u8]) -> SshResult<()> {
            Ok(())
        }

        fn resize_pty(&mut self, _size: PtySize) -> SshResult<()> {
            Ok(())
        }

        fn disconnect(&mut self) -> SshResult<()> {
            self.connected = false;
            Ok(())
        }

        fn set_dtr(&mut self, _enabled: bool) -> SshResult<()> {
            Ok(())
        }

        fn set_rts(&mut self, _enabled: bool) -> SshResult<()> {
            Ok(())
        }
    }

    #[derive(Debug)]
    struct ProtocolBannerShell {
        connected: bool,
        output: std::collections::VecDeque<Vec<u8>>,
    }

    impl ShellSession for ProtocolBannerShell {
        fn is_connected(&self) -> bool {
            self.connected
        }

        fn poll_output(&mut self) -> SshResult<Vec<u8>> {
            Ok(self.output.pop_front().unwrap_or_default())
        }

        fn write_input(&mut self, _bytes: &[u8]) -> SshResult<()> {
            Ok(())
        }

        fn resize_pty(&mut self, _size: PtySize) -> SshResult<()> {
            Ok(())
        }

        fn disconnect(&mut self) -> SshResult<()> {
            self.connected = false;
            Ok(())
        }
    }

    #[test]
    fn protocol_connect_notice_is_shown_before_connect_and_established_before_banner() {
        let temp = tempfile::TempDir::new().expect("tempdir");
        let mut runtime =
            AppRuntime::new_with_keychain(temp.path().to_path_buf(), None).expect("runtime");
        runtime.open_new_tab();
        let tab_id = runtime.active_tab_id.clone().expect("initial local tab");
        let (handle, _rx) = crate::connect_jobs::start_connect_job_worker();
        runtime.connect_jobs = Some(handle);
        let profile = SerialProfile {
            port: "COM3".to_owned(),
            baud_rate: 115_200,
            data_bits: 8,
            parity: SerialParity::None,
            stop_bits: SerialStopBits::One,
            ..SerialProfile::default()
        };
        let session = SessionRuntime::from_serial(
            1,
            "COM3".to_owned(),
            profile,
            Encoding::Utf8,
            SessionSource::Manual,
        );
        let session_key = session.session_id().as_str().to_owned();
        let projection = runtime
            .start_protocol_runtime(session, tab_id, false)
            .expect("start serial connect");
        assert_eq!(projection.status_kind, "session-connecting");
        let text = runtime.sessions[&session_key].visible_text();
        let connecting = "Connecting to COM3 115200 8N1...";
        assert_eq!(
            text.lines().filter(|line| *line == connecting).count(),
            1,
            "{text}"
        );
        assert!(!text.contains("Connection established."), "{text}");

        let shell = ProtocolBannerShell {
            connected: true,
            output: std::collections::VecDeque::from(vec![b"device welcome banner\r\n".to_vec()]),
        };
        runtime.apply_protocol_connect_outcome(
            &session_key,
            false,
            ProtocolConnectOutcome::Succeeded {
                shell: Box::new(shell),
            },
        );
        let text = runtime.sessions[&session_key].visible_text();
        let established = "Connection established.";
        let hint = "To escape to local shell, press 'Ctrl+Alt+]'.";
        assert_eq!(
            text.lines().filter(|line| *line == connecting).count(),
            1,
            "{text}"
        );
        assert_eq!(
            text.lines().filter(|line| *line == established).count(),
            1,
            "{text}"
        );
        assert_eq!(
            text.lines().filter(|line| *line == hint).count(),
            1,
            "{text}"
        );
        let hint_at = text.find(hint).expect("escape hint");
        let banner_at = text.find("device welcome banner").expect("remote banner");
        assert!(hint_at < banner_at, "{text}");
    }

    #[test]
    fn reconnect_of_saved_serial_session_keeps_runtime_overrides_without_rewriting_profile() {
        let temp = tempfile::TempDir::new().expect("tempdir");
        let mut runtime =
            AppRuntime::new_with_keychain(temp.path().to_path_buf(), None).expect("runtime");
        let original = SerialProfile {
            port: "COM_TEST".to_owned(),
            dtr: true,
            rts: true,
            hex_display: false,
            hex_send_newline: SerialNewline::Cr,
            ..SerialProfile::default()
        };
        let profile =
            SessionProfile::new_serial("saved-serial", "Serial Console", original.clone());
        let mut folder =
            yshell_config::FolderProfile::new(SAVED_SESSIONS_FOLDER_ID, SAVED_SESSIONS_FOLDER_NAME);
        folder.sessions.push(profile);
        runtime.config_document.folders.push(folder);

        let mut session = SessionRuntime::from_serial(
            1,
            "Serial Console".to_owned(),
            original.clone(),
            Encoding::Utf8,
            SessionSource::SavedSession {
                profile_id: "saved-serial".to_owned(),
            },
        );
        session.attach_shell_session(Box::new(SerialControlTestShell { connected: true }));
        session.set_state(SessionState::Connected);
        let tab_id = runtime.allocate_tab_id();
        session.retarget_tab_id(&tab_id);
        let key = session.session_id().as_str().to_owned();
        runtime.sessions.insert(key.clone(), session);
        runtime.attach_tab(&tab_id, &key);
        runtime.active_tab_id = Some(tab_id.clone());
        runtime.active_session_id = Some(key.clone());

        // Runtime-only serial overrides (not persisted to the saved profile).
        assert_eq!(
            runtime.serial_set_dtr(false).status_kind,
            "serial-dtr-updated"
        );
        assert_eq!(
            runtime.serial_set_rts(false).status_kind,
            "serial-rts-updated"
        );
        assert_eq!(
            runtime.serial_hex_toggle().status_kind,
            "serial-hex-toggled"
        );
        assert_eq!(
            runtime.serial_set_hex_send_newline("lf").status_kind,
            "serial-hex-newline-updated"
        );
        let retained = runtime
            .tabs
            .iter()
            .find(|tab| tab.tab_id == tab_id)
            .and_then(|tab| tab.retained_serial_profile.as_ref())
            .expect("retained serial snapshot");
        assert!(!retained.dtr);
        assert!(!retained.rts);
        assert!(retained.hex_display);
        assert_eq!(retained.hex_send_newline, SerialNewline::Lf);
        assert_eq!(
            runtime
                .config_document
                .find_session("saved-serial")
                .expect("saved profile")
                .effective_serial(),
            original,
            "runtime changes must not rewrite the saved serial profile"
        );

        // Reconnect a disconnected (reusable) serial tab into a new serial
        // runtime: the retained runtime overrides win over the saved profile.
        runtime
            .sessions
            .get_mut(&key)
            .expect("old serial session")
            .set_state(SessionState::Disconnected);
        let (handle, _rx) = crate::connect_jobs::start_connect_job_worker();
        runtime.connect_jobs = Some(handle);
        let projection = runtime.reconnect_tab(&tab_id).expect("reconnect serial");
        assert_eq!(projection.status_kind, "session-connecting");
        assert_eq!(
            runtime.tabs.len(),
            1,
            "reconnect reuses the disconnected tab"
        );
        let new_key = runtime
            .active_session_id
            .clone()
            .expect("reconnected serial session");
        assert_ne!(new_key, key);
        let new_session = runtime.sessions.get(&new_key).expect("new serial session");
        assert_eq!(new_session.transport_kind, TransportKind::Serial);
        let notice = format!(
            "Connecting to {}...",
            new_session.connection_notice_target_text()
        );
        assert!(
            new_session
                .visible_text()
                .lines()
                .any(|line| line == notice),
            "a new reconnect attempt shows its own Connecting line once: {}",
            new_session.visible_text()
        );
        assert!(!new_session
            .visible_text()
            .contains("Connection established."));
        let serial = new_session.serial_config.as_ref().expect("serial config");
        assert!(!serial.dtr);
        assert!(!serial.rts);
        assert!(serial.hex_display);
        assert_eq!(serial.hex_send_newline, SerialNewline::Lf);
        assert!(new_session.serial_hex_display());
        assert_eq!(new_session.serial_hex_send_newline(), SerialNewline::Lf);
        assert_eq!(
            runtime
                .config_document
                .find_session("saved-serial")
                .expect("saved profile")
                .effective_serial(),
            original,
            "reconnect must not rewrite the saved serial profile either"
        );
    }
}
