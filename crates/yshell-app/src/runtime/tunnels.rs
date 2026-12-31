//! Real SSH port-forwarding lifecycle for the Tunnels dock panel.
//!
//! The forwarders themselves live in the SessionWorker (`yshell_ssh::TunnelManager`
//! over the live SSH session). This module is the Host authority for what the
//! user sees and can do:
//!
//! * each connected session carries a [`TunnelController`]: either the
//!   SessionWorker IPC handle (out-of-process terminal sessions) or an
//!   in-process forwarder handle (SFTP-only tabs and `YSHELL_INPROCESS_SSH`
//!   debug connections, which have a live Host-side `SshTransport` but no
//!   SessionWorker). Both run the same real `TunnelManager` engine and report
//!   real lifecycle events; rows stay `Idle` only when neither is available;
//! * `start_tunnel` / `stop_tunnel` send the real worker IPC commands and
//!   report the immediate result; rows stay `Starting` / `Active` only from
//!   worker status events, never from optimistic guesses;
//! * `tunnel_rows` projects the configured forwards of the active session with
//!   honest `can_start` / `can_stop` enablement and the real bound address or
//!   failure detail;
//! * disconnect / reconnect / tab close detach the session's tunnel controller
//!   and ask the worker to stop every running forward (the worker releases its
//!   listeners; a worker exit releases them too).
//!
//! Configured forwards with `auto_start` ("On connect") are started
//! automatically after every successful attach, and tunnels the user started
//! manually are resumed after a reconnect (same tab, new connection). A
//! disconnect / tab close clears that intent. Only a session with no live
//! forwarder (for example the synchronous test shell) reports
//! `tunnel-unavailable`.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use yshell_core::SessionState;
use yshell_ssh::{ForwardingKind, TunnelConfig};

use crate::host::session_ipc::{InProcessTunnelHandle, WorkerTunnelHandle};

use super::ssh_config::tunnel_config_summary;
use super::*;

/// One dock Tunnels-panel row (wire `tunnel_rows`, Slint `TunnelRow` mirror,
/// GPUI `view::TunnelRow` mirror).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TunnelRowData {
    pub id: String,
    pub name_text: String,
    pub kind_id: String,
    pub kind_text: String,
    pub summary_text: String,
    /// `idle` / `starting` / `active` / `error`.
    pub status_id: String,
    /// English status word (`Idle` / `Starting` / `Active` / `Failed`); the
    /// Shell localizes it by `status_id`.
    pub status_text: String,
    pub can_start: bool,
    pub can_stop: bool,
    /// Raw technical detail for the row: the real bound `host:port` while the
    /// forwarder is listening/active, or the real error text for `error`.
    /// Empty for idle rows.
    pub detail_text: String,
}

impl Default for TunnelRowData {
    fn default() -> Self {
        Self {
            id: String::new(),
            name_text: String::new(),
            kind_id: String::new(),
            kind_text: String::new(),
            summary_text: String::new(),
            status_id: "idle".to_owned(),
            status_text: "Idle".to_owned(),
            can_start: false,
            can_stop: false,
            detail_text: String::new(),
        }
    }
}

fn tunnel_kind_id(kind: ForwardingKind) -> &'static str {
    match kind {
        ForwardingKind::Local => "local",
        ForwardingKind::Remote => "remote",
        ForwardingKind::Dynamic => "dynamic",
    }
}

fn tunnel_kind_display(kind: ForwardingKind) -> &'static str {
    match kind {
        ForwardingKind::Local => "Local",
        ForwardingKind::Remote => "Remote",
        ForwardingKind::Dynamic => "Dynamic",
    }
}

fn tunnel_endpoint_summary(config: &TunnelConfig) -> String {
    match config.kind {
        ForwardingKind::Dynamic => {
            format!("{}:{}", config.listen_host, config.listen_port)
        }
        ForwardingKind::Local | ForwardingKind::Remote => format!(
            "{}:{} → {}:{}",
            config.listen_host, config.listen_port, config.target_host, config.target_port
        ),
    }
}

/// Host-side lifecycle of one configured tunnel (mirrors the worker's real
/// status events; [`TunnelPhase::Idle`] is the only state not reported by the
/// worker and means "not started / stopped / unavailable").
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum TunnelPhase {
    #[default]
    Idle,
    Starting,
    Listening,
    Active,
    Failed,
}

/// Latest real status for one tunnel id.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct TunnelRunState {
    pub phase: TunnelPhase,
    pub bound_address: Option<String>,
    pub message: Option<String>,
}

impl TunnelRunState {
    fn is_running(&self) -> bool {
        matches!(
            self.phase,
            TunnelPhase::Starting | TunnelPhase::Listening | TunnelPhase::Active
        )
    }
}

/// Where a session's real forwards run: in the SessionWorker process or on a
/// dedicated in-process forwarder thread.
#[derive(Clone)]
pub(crate) enum TunnelController {
    Worker(WorkerTunnelHandle),
    InProcess(InProcessTunnelHandle),
}

impl std::fmt::Debug for TunnelController {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Worker(handle) => formatter.debug_tuple("Worker").field(handle).finish(),
            Self::InProcess(handle) => formatter.debug_tuple("InProcess").field(handle).finish(),
        }
    }
}

impl TunnelController {
    fn is_alive(&self) -> bool {
        match self {
            Self::Worker(handle) => handle.is_alive(),
            Self::InProcess(handle) => handle.is_alive(),
        }
    }

    fn start(&self, config: &TunnelConfig) -> Result<(), String> {
        match self {
            Self::Worker(handle) => handle.start(config),
            Self::InProcess(handle) => handle.start(config),
        }
    }

    fn stop(&self, tunnel_id: &str) -> Result<(), String> {
        match self {
            Self::Worker(handle) => handle.stop(tunnel_id),
            Self::InProcess(handle) => handle.stop(tunnel_id),
        }
    }
}

/// Tunnel controller + live statuses for one connected session.
#[derive(Debug)]
pub(crate) struct TunnelSessionState {
    /// Real forwarder control: worker IPC or the in-process forwarder thread.
    pub controller: TunnelController,
    /// Per configured tunnel id. Missing entries are `Idle`.
    pub states: HashMap<String, TunnelRunState>,
}

impl TunnelSessionState {
    fn new(controller: TunnelController) -> Self {
        Self {
            controller,
            states: HashMap::new(),
        }
    }

    fn state(&self, tunnel_id: &str) -> TunnelRunState {
        self.states.get(tunnel_id).cloned().unwrap_or_default()
    }

    fn set(&mut self, tunnel_id: &str, state: TunnelRunState) {
        self.states.insert(tunnel_id.to_owned(), state);
    }
}

impl AppRuntime {
    /// Registers the real tunnel controller for a freshly attached session.
    /// Replaces (and stops the forwards of) any previous controller for the
    /// same session key, then starts the configured "On connect" forwards and
    /// any forward that was running before a reconnect.
    pub(crate) fn attach_tunnel_session(
        &mut self,
        session_key: &str,
        controller: TunnelController,
    ) {
        // Replace a stale controller without clearing the saved reconnect
        // intent (`tunnel_resume`), which is consumed below.
        if let Some(old) = self.tunnel_sessions.remove(session_key) {
            for (tunnel_id, state) in &old.states {
                if state.is_running() {
                    let _ = old.controller.stop(tunnel_id);
                }
            }
        }
        let resume_ids = self.tunnel_resume.remove(session_key).unwrap_or_default();
        self.tunnel_sessions
            .insert(session_key.to_owned(), TunnelSessionState::new(controller));
        self.start_tunnels_after_attach(session_key, &resume_ids);
    }

    /// Starts every `auto_start` ("On connect") forward plus the tunnels that
    /// were running before a reconnect. Real `TunnelStart` commands only; rows
    /// enter `Starting` and advance on worker-reported status events.
    fn start_tunnels_after_attach(&mut self, session_key: &str, resume_ids: &[String]) {
        let Some(session) = self.sessions.get(session_key) else {
            return;
        };
        if session.state != SessionState::Connected {
            return;
        }
        let configs = session.ssh_config.tunnels.clone();
        let mut outcomes: Vec<(String, String, Result<(), String>)> = Vec::new();
        for config in configs {
            let auto = config.auto_start;
            let resumed = resume_ids.iter().any(|id| id == &config.id);
            if !auto && !resumed {
                continue;
            }
            let summary = tunnel_config_summary(&config);
            let Some(tunnel_session) = self.tunnel_sessions.get(session_key) else {
                break;
            };
            if tunnel_session.state(&config.id).is_running() {
                continue;
            }
            let result = tunnel_session.controller.start(&config);
            if result.is_ok() {
                if let Some(tunnel_session) = self.tunnel_sessions.get_mut(session_key) {
                    tunnel_session.set(
                        &config.id,
                        TunnelRunState {
                            phase: TunnelPhase::Starting,
                            bound_address: None,
                            message: None,
                        },
                    );
                }
            } else if let Some(tunnel_session) = self.tunnel_sessions.get_mut(session_key) {
                tunnel_session.set(
                    &config.id,
                    TunnelRunState {
                        phase: TunnelPhase::Failed,
                        bound_address: None,
                        message: result.as_ref().err().cloned(),
                    },
                );
            }
            outcomes.push((config.id.clone(), summary, result));
        }
        if let Some((_, summary, Ok(()))) = outcomes.iter().find(|(_, _, r)| r.is_ok()) {
            self.set_status_kind(
                "tunnel-starting",
                format!("Starting tunnel `{summary}`; waiting for the forwarder to listen."),
                summary.clone(),
                String::new(),
            );
        }
        if let Some((_, summary, Err(detail))) = outcomes.iter().find(|(_, _, r)| r.is_err()) {
            self.set_status_kind(
                "tunnel-start-failed",
                format!("Could not start tunnel `{summary}`: {detail}"),
                summary.clone(),
                detail.clone(),
            );
        }
        if !outcomes.is_empty() {
            self.mark_ui_dirty();
        }
    }

    /// Drops the tunnel controller when the session is disconnected, its tab
    /// is closed or rebound, best-effort asking the forwarder to stop every
    /// running forward first so listeners are released promptly. Clears the
    /// reconnect-resume intent: an explicit disconnect must not auto-restore
    /// tunnels on the next connect.
    pub(crate) fn detach_tunnel_session(&mut self, session_key: &str) {
        self.tunnel_resume.remove(session_key);
        if let Some(session) = self.tunnel_sessions.remove(session_key) {
            for (tunnel_id, state) in &session.states {
                if state.is_running() {
                    let _ = session.controller.stop(tunnel_id);
                }
            }
        }
    }

    /// Reconnect variant of [`Self::detach_tunnel_session`]: stops the old
    /// forwards but remembers which ones were running so the new connection
    /// can restore them. `auto_start` forwards are always started on attach;
    /// manually started ones are restored from this intent.
    pub(crate) fn detach_tunnel_session_for_reconnect(&mut self, session_key: &str) {
        if let Some(session) = self.tunnel_sessions.remove(session_key) {
            let mut resume = self.tunnel_resume.remove(session_key).unwrap_or_default();
            for (tunnel_id, state) in &session.states {
                if state.is_running() && !resume.contains(tunnel_id) {
                    resume.push(tunnel_id.clone());
                }
            }
            resume.sort();
            resume.dedup();
            if !resume.is_empty() {
                self.tunnel_resume.insert(session_key.to_owned(), resume);
            }
            for (tunnel_id, state) in &session.states {
                if state.is_running() {
                    let _ = session.controller.stop(tunnel_id);
                }
            }
        }
    }

    /// Applies one real worker tunnel status event (routed from
    /// `ConnectJobMessage::TunnelStatus` by the existing Host tick).
    pub(crate) fn apply_tunnel_worker_status(
        &mut self,
        session_key: &str,
        tunnel_id: &str,
        state: &str,
        bound_address: Option<String>,
        message: Option<String>,
    ) {
        let summary = self
            .sessions
            .get(session_key)
            .and_then(|session| {
                session
                    .ssh_config
                    .tunnels
                    .iter()
                    .find(|tunnel| tunnel.id == tunnel_id)
                    .map(tunnel_config_summary)
            })
            .unwrap_or_else(|| tunnel_id.to_owned());
        let Some(tunnel_session) = self.tunnel_sessions.get_mut(session_key) else {
            return;
        };
        let mut status: Option<(String, String, String, String)> = None;
        match state {
            "starting" => tunnel_session.set(
                tunnel_id,
                TunnelRunState {
                    phase: TunnelPhase::Starting,
                    bound_address,
                    message: None,
                },
            ),
            "listening" => {
                tunnel_session.set(
                    tunnel_id,
                    TunnelRunState {
                        phase: TunnelPhase::Listening,
                        bound_address,
                        message: None,
                    },
                );
                // The worker reported a real bound listener: replace the
                // "Starting ..." status bar text with the started status.
                status = Some((
                    "tunnel-started".to_owned(),
                    format!("Started tunnel `{summary}`."),
                    summary.clone(),
                    String::new(),
                ));
            }
            "active" => tunnel_session.set(
                tunnel_id,
                TunnelRunState {
                    phase: TunnelPhase::Active,
                    bound_address,
                    message: None,
                },
            ),
            "failed" => {
                let detail = message
                    .clone()
                    .filter(|detail| !detail.trim().is_empty())
                    .unwrap_or_else(|| "the forwarder reported a failure".to_owned());
                tunnel_session.set(
                    tunnel_id,
                    TunnelRunState {
                        phase: TunnelPhase::Failed,
                        bound_address: None,
                        message: Some(detail.clone()),
                    },
                );
                // A remote forward the SSH server refuses has no protocol
                // fallback (SSH only offers tcpip-forward for -R): surface a
                // dedicated, localized status instead of a generic failure.
                if detail.starts_with(yshell_ssh::REMOTE_FORWARD_REFUSED_PREFIX) {
                    let refused_detail = detail
                        .strip_prefix(yshell_ssh::REMOTE_FORWARD_REFUSED_PREFIX)
                        .map(|rest| rest.trim().trim_start_matches(':').trim().to_owned())
                        .unwrap_or_else(|| detail.clone());
                    status = Some((
                        "tunnel-remote-forward-refused".to_owned(),
                        format!(
                            "The SSH server refused the remote forward `{summary}`: {refused_detail} No fallback forward was attempted."
                        ),
                        summary.clone(),
                        refused_detail,
                    ));
                } else {
                    status = Some((
                        "tunnel-start-failed".to_owned(),
                        format!("Could not start tunnel `{summary}`: {detail}"),
                        summary.clone(),
                        detail,
                    ));
                }
            }
            "stopped" => {
                // Only a real stopped event turns a running row back to Idle.
                tunnel_session.set(
                    tunnel_id,
                    TunnelRunState {
                        phase: TunnelPhase::Idle,
                        bound_address: None,
                        message: None,
                    },
                );
                status = Some((
                    "tunnel-stopped".to_owned(),
                    format!("Stopped tunnel `{summary}`."),
                    summary.clone(),
                    String::new(),
                ));
            }
            // Unknown/future status ids are ignored: a row is never advanced
            // on a state the Host does not understand.
            _ => return,
        }
        // A failed or stopped manual start is no longer a reconnect intent;
        // `auto_start` forwards are still retried from config.
        let resume = if matches!(state, "failed" | "stopped") {
            self.tunnel_resume.get_mut(session_key)
        } else {
            None
        };
        if let Some(resume) = resume {
            resume.retain(|id| id != tunnel_id);
        }
        if let Some((kind, text, param_1, param_2)) = status {
            self.set_status_kind(&kind, text, param_1, param_2);
        }
        self.mark_ui_dirty();
    }

    /// Live tunnel rows for the dock Tunnels panel (active session config),
    /// reflecting only real worker-reported lifecycle states.
    pub(crate) fn tunnel_rows(&self) -> Vec<TunnelRowData> {
        let Some(session_key) = self.active_session_id.as_ref() else {
            return Vec::new();
        };
        let Some(session) = self.sessions.get(session_key) else {
            return Vec::new();
        };
        // A non-connected session cannot have live forwarders; the worker
        // exits with the shell, so report every row as Idle with no controls.
        let connected = session.state == SessionState::Connected;
        let controller = self
            .tunnel_sessions
            .get(session_key)
            .filter(|tunnel_session| tunnel_session.controller.is_alive() && connected);
        // Start is only enabled when a live worker controller exists for a
        // connected session; a disconnected / in-process session must not show
        // an enabled Start control.
        let can_start_enabled = controller.is_some();
        session
            .ssh_config
            .tunnels
            .iter()
            .map(|config| {
                let live = controller
                    .map(|tunnel_session| tunnel_session.state(&config.id))
                    .unwrap_or_default();
                tunnel_row_data(config, &live, can_start_enabled)
            })
            .collect()
    }

    /// Start one configured tunnel on the active, connected session.
    ///
    /// Sends the real `TunnelStart` worker command. The row enters `Starting`
    /// and only reaches `Active` when the worker reports a real bind / remote
    /// listen through `apply_tunnel_worker_status`.
    pub fn start_tunnel(&mut self, tunnel_id: &str) -> AppProjection {
        let Some(session_key) = self.active_session_id.clone() else {
            self.set_status_kind(
                "tunnel-no-active-session",
                "No active session to start a tunnel on.".to_owned(),
                String::new(),
                String::new(),
            );
            return self.projection();
        };
        let Some(session) = self.sessions.get(&session_key) else {
            self.set_status_kind(
                "tunnel-no-active-session",
                "No active session to start a tunnel on.".to_owned(),
                String::new(),
                String::new(),
            );
            return self.projection();
        };
        let Some(config) = session
            .ssh_config
            .tunnels
            .iter()
            .find(|tunnel| tunnel.id == tunnel_id)
            .cloned()
        else {
            self.set_status_kind(
                "tunnel-unknown",
                format!("Unknown tunnel `{tunnel_id}`."),
                tunnel_id.to_owned(),
                String::new(),
            );
            return self.projection();
        };
        let summary = tunnel_config_summary(&config);
        if session.state != SessionState::Connected {
            self.set_status_kind(
                "tunnel-connect-first",
                format!("Connect the session before starting tunnel `{summary}`."),
                summary,
                String::new(),
            );
            return self.projection();
        }
        let controller = self
            .tunnel_sessions
            .get(&session_key)
            .filter(|tunnel_session| tunnel_session.controller.is_alive())
            .map(|tunnel_session| {
                (
                    tunnel_session.controller.clone(),
                    tunnel_session.state(tunnel_id),
                )
            });
        let Some((controller, live)) = controller else {
            self.set_status_kind(
                "tunnel-unavailable",
                "No live SessionWorker connection for this session; SSH port forwarding is unavailable.".to_owned(),
                summary,
                String::new(),
            );
            return self.projection();
        };
        if live.is_running() {
            self.set_status_kind(
                "tunnel-already-running",
                format!("Tunnel `{summary}` is already running."),
                summary,
                String::new(),
            );
            return self.projection();
        }
        match controller.start(&config) {
            Ok(()) => {
                // Starting is a real in-flight state: the worker was asked to
                // bind/listen and will confirm through a status event.
                if let Some(tunnel_session) = self.tunnel_sessions.get_mut(&session_key) {
                    tunnel_session.set(
                        tunnel_id,
                        TunnelRunState {
                            phase: TunnelPhase::Starting,
                            bound_address: None,
                            message: None,
                        },
                    );
                }
                self.remember_tunnel_resume(&session_key, tunnel_id);
                self.set_status_kind(
                    "tunnel-starting",
                    format!("Starting tunnel `{summary}`; waiting for the forwarder to listen."),
                    summary,
                    String::new(),
                );
            }
            Err(detail) => {
                if let Some(tunnel_session) = self.tunnel_sessions.get_mut(&session_key) {
                    tunnel_session.set(
                        tunnel_id,
                        TunnelRunState {
                            phase: TunnelPhase::Failed,
                            bound_address: None,
                            message: Some(detail.clone()),
                        },
                    );
                }
                self.set_status_kind(
                    "tunnel-start-failed",
                    format!("Could not start tunnel `{summary}`: {detail}"),
                    summary,
                    detail,
                );
            }
        }
        self.mark_ui_dirty();
        self.projection()
    }

    /// Stop one running tunnel (releases its listener / remote bind in the
    /// worker; the row turns Idle when the worker confirms `stopped`).
    pub fn stop_tunnel(&mut self, tunnel_id: &str) -> AppProjection {
        let Some(session_key) = self.active_session_id.clone() else {
            self.set_status_kind(
                "tunnel-no-active-session",
                "No active session to stop a tunnel on.".to_owned(),
                String::new(),
                String::new(),
            );
            return self.projection();
        };
        let Some(session) = self.sessions.get(&session_key) else {
            self.set_status_kind(
                "tunnel-no-active-session",
                "No active session to stop a tunnel on.".to_owned(),
                String::new(),
                String::new(),
            );
            return self.projection();
        };
        let Some(config) = session
            .ssh_config
            .tunnels
            .iter()
            .find(|tunnel| tunnel.id == tunnel_id)
            .cloned()
        else {
            self.set_status_kind(
                "tunnel-unknown",
                format!("Unknown tunnel `{tunnel_id}`."),
                tunnel_id.to_owned(),
                String::new(),
            );
            return self.projection();
        };
        let summary = tunnel_config_summary(&config);
        let controller = self
            .tunnel_sessions
            .get(&session_key)
            .filter(|tunnel_session| tunnel_session.controller.is_alive())
            .map(|tunnel_session| {
                (
                    tunnel_session.controller.clone(),
                    tunnel_session.state(tunnel_id),
                )
            });
        let Some((controller, live)) = controller else {
            self.set_status_kind(
                "tunnel-not-running",
                format!("Tunnel `{summary}` is not running."),
                summary,
                String::new(),
            );
            return self.projection();
        };
        if !live.is_running() {
            // Failed / Idle rows have nothing live to stop; reset a failed row
            // to Idle so the next Start begins from a clean state.
            if let Some(tunnel_session) = self.tunnel_sessions.get_mut(&session_key) {
                tunnel_session.set(tunnel_id, TunnelRunState::default());
            }
            self.set_status_kind(
                "tunnel-not-running",
                format!("Tunnel `{summary}` is not running."),
                summary,
                String::new(),
            );
            self.mark_ui_dirty();
            return self.projection();
        }
        match controller.stop(tunnel_id) {
            Ok(()) => {
                self.forget_tunnel_resume(&session_key, tunnel_id);
                self.set_status_kind(
                    "tunnel-stopping",
                    format!("Stopping tunnel `{summary}` ..."),
                    summary,
                    String::new(),
                );
            }
            Err(detail) => {
                if let Some(tunnel_session) = self.tunnel_sessions.get_mut(&session_key) {
                    tunnel_session.set(
                        tunnel_id,
                        TunnelRunState {
                            phase: TunnelPhase::Failed,
                            bound_address: None,
                            message: Some(detail.clone()),
                        },
                    );
                }
                self.set_status_kind(
                    "tunnel-stop-failed",
                    format!("Could not stop tunnel `{summary}`: {detail}"),
                    summary,
                    detail,
                );
            }
        }
        self.mark_ui_dirty();
        self.projection()
    }

    /// Remembers a manually started tunnel so a reconnect on the same tab can
    /// restore it. Cleared by an explicit Stop / disconnect / tab close.
    fn remember_tunnel_resume(&mut self, session_key: &str, tunnel_id: &str) {
        let resume = self
            .tunnel_resume
            .entry(session_key.to_owned())
            .or_default();
        if !resume.iter().any(|id| id == tunnel_id) {
            resume.push(tunnel_id.to_owned());
        }
    }

    fn forget_tunnel_resume(&mut self, session_key: &str, tunnel_id: &str) {
        if let Some(resume) = self.tunnel_resume.get_mut(session_key) {
            resume.retain(|id| id != tunnel_id);
        }
        if self
            .tunnel_resume
            .get(session_key)
            .is_some_and(Vec::is_empty)
        {
            self.tunnel_resume.remove(session_key);
        }
    }
}

fn tunnel_row_data(
    config: &TunnelConfig,
    live: &TunnelRunState,
    can_start_enabled: bool,
) -> TunnelRowData {
    let kind_id = tunnel_kind_id(config.kind);
    let kind_text = tunnel_kind_display(config.kind);
    let (status_id, status_text, detail_text, can_start, can_stop) = match live.phase {
        TunnelPhase::Idle => ("idle", "Idle", String::new(), can_start_enabled, false),
        TunnelPhase::Starting => ("starting", "Starting", String::new(), false, true),
        TunnelPhase::Listening => (
            "active",
            "Active",
            live.bound_address.clone().unwrap_or_default(),
            false,
            true,
        ),
        TunnelPhase::Active => (
            "active",
            "Active",
            live.bound_address.clone().unwrap_or_default(),
            false,
            true,
        ),
        TunnelPhase::Failed => (
            "error",
            "Failed",
            live.message.clone().unwrap_or_default(),
            can_start_enabled,
            false,
        ),
    };
    TunnelRowData {
        id: config.id.clone(),
        name_text: format!("{kind_text} :{}", config.listen_port),
        kind_id: kind_id.to_owned(),
        kind_text: kind_text.to_owned(),
        summary_text: tunnel_endpoint_summary(config),
        status_id: status_id.to_owned(),
        status_text: status_text.to_owned(),
        can_start,
        can_stop,
        detail_text,
    }
}
