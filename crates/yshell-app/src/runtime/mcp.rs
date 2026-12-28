//! MCP control lock, consent, and per-tab terminal I/O for the GUI bridge.

use std::fs;
use std::path::PathBuf;
use std::sync::mpsc;

use base64::Engine as _;
use yshell_config::McpListenMode;
use yshell_core::{CommandDispatcher, SessionCommand, SessionState};
use yshell_mcp::{
    mcp_host_config_snippet, ConnectedSessionInfo, IpcErrorBody, IpcRequest, IpcResponse,
    IpcResult, OutputMode, SavedSessionInfo, MCP_BOUNDARIES_TEXT, METHOD_CONNECT_SAVED,
    METHOD_DISCONNECT_SESSION, METHOD_DUPLICATE_SESSION, METHOD_GET_MCP_INFO, METHOD_GET_SESSION,
    METHOD_LIST_CONNECTED, METHOD_LIST_SAVED, METHOD_LIST_SESSIONS, METHOD_RELEASE_CONTROL,
    METHOD_REQUEST_CONTROL, METHOD_SESSION_INPUT, METHOD_SESSION_OUTPUT, METHOD_SESSION_SCREENSHOT,
    METHOD_SESSION_SCROLL, METHOD_SESSION_SEND_KEY, METHOD_SESSION_STATUS, METHOD_SFTP_DOWNLOAD,
    METHOD_SFTP_UPLOAD,
};
use yshell_sftp::{OverwritePolicy, TransferStatus, TreeTransferOptions};

use crate::error::{AppError, AppResult};
use crate::session_runtime::SessionRuntime;
use crate::sftp_jobs::SftpJobSpec;

use super::*;

/// Decision returned from the MCP consent dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum McpConsentDecision {
    Accept { dont_ask_again: bool },
    Reject,
}

/// Phase of the single global MCP control lock.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum McpControlPhase {
    #[default]
    Idle,
    AwaitingConsent {
        client_id: String,
    },
    Controlling {
        client_id: String,
    },
}

/// Reply channel for a pending `request_control`.
pub type McpControlReply = mpsc::Sender<Result<(), String>>;

/// Listener status for Settings / projection (owned by runtime; updated by WindowManager).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum McpListenerStatus {
    #[default]
    Disabled,
    Ready {
        port: u16,
    },
    Failed {
        message: String,
    },
}

/// In-memory MCP control state owned by [`AppRuntime`].
#[derive(Debug, Default)]
pub struct McpControlState {
    pub phase: McpControlPhase,
    /// Completes the blocked IPC worker waiting on `request_control`.
    pub(crate) pending_consent: Option<McpControlReply>,
}

impl McpControlState {
    #[must_use]
    pub fn is_controlling(&self) -> bool {
        matches!(self.phase, McpControlPhase::Controlling { .. })
    }

    #[must_use]
    pub fn consent_visible(&self) -> bool {
        matches!(self.phase, McpControlPhase::AwaitingConsent { .. })
    }

    #[must_use]
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn controlling_client_id(&self) -> Option<&str> {
        match &self.phase {
            McpControlPhase::Controlling { client_id }
            | McpControlPhase::AwaitingConsent { client_id } => Some(client_id.as_str()),
            McpControlPhase::Idle => None,
        }
    }
}

impl AppRuntime {
    #[must_use]
    pub fn mcp_enabled(&self) -> bool {
        self.config_document.ui.mcp_enabled
    }

    /// Persist MCP enable flag. WindowManager reconciles the listener on the next tick.
    pub fn set_mcp_enabled(&mut self, enabled: bool) -> AppResult<AppProjection> {
        if enabled {
            self.mcp_validate_listen_config()?;
        }
        if self.config_document.ui.mcp_enabled != enabled {
            self.config_document.ui.mcp_enabled = enabled;
            self.config_store
                .save(&self.config_document)
                .map_err(AppError::from_error)?;
        }
        if !enabled {
            // Drop control immediately when turning MCP off.
            if self.mcp.is_controlling() || self.mcp.consent_visible() {
                if let Some(sender) = self.mcp.pending_consent.take() {
                    let _ = sender.send(Err("MCP disabled in Settings".to_owned()));
                }
                self.mcp.phase = McpControlPhase::Idle;
            }
            self.mcp_listener_status = McpListenerStatus::Disabled;
            self.mcp_endpoint_token = None;
            self.set_status_kind(
                "settings-mcp-disabled",
                "MCP is off. AI hosts cannot connect until you enable it.".to_owned(),
                String::new(),
                String::new(),
            );
        } else {
            // Clear Failed so WindowManager will attempt bind again this cycle.
            self.mcp_listener_status = McpListenerStatus::Disabled;
            self.set_status_kind(
                "settings-mcp-enabled",
                "MCP enabled. Starting local endpoint…".to_owned(),
                String::new(),
                String::new(),
            );
        }
        self.ui_dirty = true;
        Ok(self.projection())
    }

    pub fn set_mcp_listener_status(&mut self, status: McpListenerStatus) {
        if self.mcp_listener_status != status {
            self.mcp_listener_status = status;
            self.ui_dirty = true;
        }
    }

    #[must_use]
    pub fn mcp_status_text(&self) -> String {
        if self.mcp.is_controlling() {
            return "Controlling — AI holds control (Exit in the status bar)".to_owned();
        }
        if self.mcp.consent_visible() {
            return "Waiting for approval…".to_owned();
        }
        match &self.mcp_listener_status {
            McpListenerStatus::Disabled => {
                if self.mcp_enabled() {
                    "Starting…".to_owned()
                } else {
                    "Disabled".to_owned()
                }
            }
            McpListenerStatus::Ready { port } => {
                let host = self.config_document.ui.mcp_listen.bind_host();
                format!("Ready — listening on {host}:{port}")
            }
            McpListenerStatus::Failed { message } => format!("Failed — {message}"),
        }
    }

    /// Stable projection id for the Settings → MCP status line.
    ///
    /// The user-facing sentence is rendered by
    /// `TextFormats.settings-mcp-status`; keep these ids in sync with
    /// `ui/text_formats.slint`. `mcp_status_text` stays as the English status
    /// used by the MCP `get_mcp_info` reply (agent-facing, not translated).
    #[must_use]
    pub fn mcp_status_kind(&self) -> &'static str {
        if self.mcp.is_controlling() {
            return "controlling";
        }
        if self.mcp.consent_visible() {
            return "awaiting-consent";
        }
        match &self.mcp_listener_status {
            McpListenerStatus::Disabled => {
                if self.mcp_enabled() {
                    "starting"
                } else {
                    "disabled"
                }
            }
            McpListenerStatus::Ready { .. } => "ready",
            McpListenerStatus::Failed { .. } => "failed",
        }
    }

    /// Detail for [`Self::mcp_status_kind`] (`host:port` / failure message).
    #[must_use]
    pub fn mcp_status_detail(&self) -> String {
        match &self.mcp_listener_status {
            McpListenerStatus::Ready { port } => {
                let host = self.config_document.ui.mcp_listen.bind_host();
                format!("{host}:{port}")
            }
            McpListenerStatus::Failed { message } => message.clone(),
            McpListenerStatus::Disabled => String::new(),
        }
    }

    /// Client-facing MCP Host config snippet for the endpoint configured in
    /// Settings. Mirrors the configured listen host (`127.0.0.1` Local /
    /// `0.0.0.0` LAN, exactly like [`Self::mcp_status_detail`]) and
    /// `mcp_port`; it only renders display/client configuration and never
    /// binds or changes the listener.
    #[must_use]
    pub fn mcp_host_config_text(&self) -> String {
        mcp_host_config_snippet(
            self.config_document.ui.mcp_listen.bind_host(),
            self.config_document.ui.mcp_port,
        )
    }

    #[must_use]
    pub fn mcp_control_state_label(&self) -> &'static str {
        match &self.mcp.phase {
            McpControlPhase::Idle => "idle",
            McpControlPhase::AwaitingConsent { .. } => "awaiting_consent",
            McpControlPhase::Controlling { .. } => "controlling",
        }
    }

    /// Settings / dialog preference: skip the MCP consent dialog.
    #[must_use]
    pub fn mcp_auto_approve_control_enabled(&self) -> bool {
        self.config_document.ui.mcp_auto_approve_control
    }

    pub fn set_mcp_auto_approve_control(&mut self, enabled: bool) -> AppResult<AppProjection> {
        if self.config_document.ui.mcp_auto_approve_control != enabled {
            self.config_document.ui.mcp_auto_approve_control = enabled;
            self.config_store
                .save(&self.config_document)
                .map_err(AppError::from_error)?;
        }
        if enabled {
            self.set_status_kind(
                "settings-mcp-auto-approve-enabled",
                "MCP control requests will be approved automatically.".to_owned(),
                String::new(),
                String::new(),
            );
        } else {
            self.set_status_kind(
                "settings-mcp-auto-approve-disabled",
                "MCP control requests will ask for confirmation.".to_owned(),
                String::new(),
                String::new(),
            );
        }
        Ok(self.projection())
    }

    /// Validate Port before enabling or (re)binding.
    ///
    /// API key is optional for both Local and LAN (recommended on LAN; see Settings hint).
    pub fn mcp_validate_listen_config(&self) -> AppResult<()> {
        let port = self.config_document.ui.mcp_port;
        if port == 0 {
            return Err(AppError::new("MCP port must be between 1 and 65535"));
        }
        Ok(())
    }

    /// Token published to `mcp-endpoint.json` / verified on IPC.
    ///
    /// Prefer the configured API key; when empty, reuse the current session token
    /// or mint a new one (not persisted until Generate). LAN without a key still
    /// works but is less safe on shared networks.
    #[must_use]
    pub fn mcp_resolve_endpoint_token(&self) -> String {
        let configured = self.config_document.ui.mcp_api_key.trim();
        if !configured.is_empty() {
            return configured.to_owned();
        }
        self.mcp_endpoint_token
            .clone()
            .unwrap_or_else(crate::mcp_server::new_endpoint_token)
    }

    pub fn set_mcp_port(&mut self, port: u16) -> AppResult<AppProjection> {
        if port == 0 {
            return Err(AppError::new("MCP port must be between 1 and 65535"));
        }
        if self.config_document.ui.mcp_port != port {
            self.config_document.ui.mcp_port = port;
            self.config_store
                .save(&self.config_document)
                .map_err(AppError::from_error)?;
            // Force listener reconcile (clear sticky Failed for the old bind).
            if self.mcp_enabled() {
                self.mcp_listener_status = McpListenerStatus::Disabled;
            }
            self.ui_dirty = true;
        }
        Ok(self.projection())
    }

    pub fn set_mcp_listen_mode(&mut self, mode: McpListenMode) -> AppResult<AppProjection> {
        if self.config_document.ui.mcp_listen != mode {
            self.config_document.ui.mcp_listen = mode;
            self.config_store
                .save(&self.config_document)
                .map_err(AppError::from_error)?;
            if self.mcp_enabled() {
                self.mcp_listener_status = McpListenerStatus::Disabled;
            }
            self.ui_dirty = true;
        }
        Ok(self.projection())
    }

    pub fn set_mcp_api_key(&mut self, key: &str) -> AppResult<AppProjection> {
        let key = key.trim().to_owned();
        if self.config_document.ui.mcp_api_key != key {
            self.config_document.ui.mcp_api_key = key;
            self.config_store
                .save(&self.config_document)
                .map_err(AppError::from_error)?;
            if self.mcp_enabled() {
                self.mcp_listener_status = McpListenerStatus::Disabled;
            }
            self.ui_dirty = true;
        }
        Ok(self.projection())
    }

    /// Mint a new API key, persist it, and return the projection.
    pub fn generate_mcp_api_key(&mut self) -> AppResult<AppProjection> {
        let key = format!(
            "ys_mcp_{}",
            crate::mcp_server::new_endpoint_token().trim_start_matches("tok-")
        );
        self.set_mcp_api_key(&key)
    }

    pub fn set_mcp_view_user_connections(&mut self, enabled: bool) -> AppResult<AppProjection> {
        let mut changed = false;
        if self.config_document.ui.mcp_view_user_connections != enabled {
            self.config_document.ui.mcp_view_user_connections = enabled;
            changed = true;
        }
        // Turning View off forces Control off (D34).
        if !enabled && self.config_document.ui.mcp_control_user_connections {
            self.config_document.ui.mcp_control_user_connections = false;
            changed = true;
        }
        if changed {
            self.config_store
                .save(&self.config_document)
                .map_err(AppError::from_error)?;
            self.ui_dirty = true;
        }
        Ok(self.projection())
    }

    pub fn set_mcp_control_user_connections(&mut self, enabled: bool) -> AppResult<AppProjection> {
        let mut changed = false;
        if self.config_document.ui.mcp_control_user_connections != enabled {
            self.config_document.ui.mcp_control_user_connections = enabled;
            changed = true;
        }
        // Control implies View.
        if enabled && !self.config_document.ui.mcp_view_user_connections {
            self.config_document.ui.mcp_view_user_connections = true;
            changed = true;
        }
        if changed {
            self.config_store
                .save(&self.config_document)
                .map_err(AppError::from_error)?;
            self.ui_dirty = true;
        }
        Ok(self.projection())
    }

    fn mcp_tab_is_ai_origin(&self, tab_id: &str) -> bool {
        self.tabs
            .iter()
            .find(|tab| tab.tab_id == tab_id)
            .is_some_and(|tab| tab.ai_origin)
    }

    fn mcp_allow_view_tab(&self, tab_id: &str) -> bool {
        self.mcp_tab_is_ai_origin(tab_id) || self.config_document.ui.mcp_view_user_connections
    }

    fn mcp_allow_control_tab(&self, tab_id: &str) -> Result<(), IpcErrorBody> {
        if self.mcp_tab_is_ai_origin(tab_id) || self.config_document.ui.mcp_control_user_connections
        {
            return Ok(());
        }
        Err(IpcErrorBody {
            code: "user_connection_denied".into(),
            message: "AI control of user-created connections is disabled in Settings → MCP".into(),
            state: None,
            blocker: None,
            tab_id: None,
        })
    }

    /// User clicked Exit on the "AI controlling" chip.
    pub fn exit_mcp_control(&mut self) -> AppProjection {
        if let McpControlPhase::AwaitingConsent { .. } = &self.mcp.phase {
            self.resolve_mcp_consent(McpConsentDecision::Reject);
            return self.projection();
        }
        if self.mcp.is_controlling() {
            self.mcp.phase = McpControlPhase::Idle;
            self.mcp.pending_consent = None;
            self.set_status_kind(
                "mcp-control-exited",
                "AI control ended. The agent must request control again.".to_owned(),
                String::new(),
                String::new(),
            );
            self.ui_dirty = true;
        }
        self.projection()
    }

    /// Complete a pending consent dialog (or reject a stale one).
    pub fn resolve_mcp_consent(&mut self, decision: McpConsentDecision) {
        let sender = self.mcp.pending_consent.take();
        match decision {
            McpConsentDecision::Accept { dont_ask_again } => {
                if dont_ask_again {
                    self.config_document.ui.mcp_auto_approve_control = true;
                    let _ = self.config_store.save(&self.config_document);
                }
                if let McpControlPhase::AwaitingConsent { client_id } = &self.mcp.phase {
                    let client_id = client_id.clone();
                    self.mcp.phase = McpControlPhase::Controlling { client_id };
                    if let Some(sender) = sender {
                        let _ = sender.send(Ok(()));
                    }
                    self.set_status_kind(
                        "mcp-control-granted",
                        "AI control is active. Exit anytime from the status bar.".to_owned(),
                        String::new(),
                        String::new(),
                    );
                } else if let Some(sender) = sender {
                    let _ = sender.send(Err("control request was cancelled".to_owned()));
                }
                self.ui_dirty = true;
            }
            McpConsentDecision::Reject => {
                // Reject only resolves the pending consent dialog. A late /
                // duplicate Reject (e.g. an Esc arriving after the same dialog
                // was already accepted) must never drop control that is
                // already held: only AwaitingConsent -> Idle is legal here.
                if matches!(self.mcp.phase, McpControlPhase::AwaitingConsent { .. }) {
                    self.mcp.phase = McpControlPhase::Idle;
                    if let Some(sender) = sender {
                        let _ = sender.send(Err("user denied AI control".to_owned()));
                    }
                    self.set_status_kind(
                        "mcp-control-denied",
                        "AI control request was denied.".to_owned(),
                        String::new(),
                        String::new(),
                    );
                    self.ui_dirty = true;
                } else if let Some(sender) = sender {
                    let _ = sender.send(Err("user denied AI control".to_owned()));
                }
            }
        }
    }

    /// Drop control when the MCP bridge for `client_id` disconnects.
    pub fn release_mcp_control_for_client(&mut self, client_id: &str) {
        match &self.mcp.phase {
            McpControlPhase::Controlling {
                client_id: holding, ..
            } if holding == client_id => {
                self.mcp.phase = McpControlPhase::Idle;
                self.ui_dirty = true;
            }
            McpControlPhase::AwaitingConsent {
                client_id: waiting, ..
            } if waiting == client_id => {
                self.resolve_mcp_consent(McpConsentDecision::Reject);
            }
            _ => {}
        }
    }

    /// Start `request_control` on the UI thread. Never blocks: either replies
    /// immediately on `reply` or stores it for [`Self::resolve_mcp_consent`].
    pub fn mcp_begin_request_control(&mut self, client_id: String, reply: McpControlReply) {
        if !self.mcp_enabled() {
            let _ = reply.send(Err("MCP is disabled in Settings → AI / MCP".to_owned()));
            return;
        }
        match &self.mcp.phase {
            McpControlPhase::Controlling {
                client_id: holding, ..
            } if holding == &client_id => {
                let _ = reply.send(Ok(()));
                return;
            }
            McpControlPhase::Controlling { .. } => {
                let _ = reply.send(Err("another client already holds AI control".to_owned()));
                return;
            }
            McpControlPhase::AwaitingConsent { client_id: waiting } if waiting != &client_id => {
                let _ = reply.send(Err(
                    "another control request is waiting for the user".to_owned()
                ));
                return;
            }
            _ => {}
        }

        if self.mcp_auto_approve_control_enabled() {
            self.mcp.phase = McpControlPhase::Controlling { client_id };
            self.ui_dirty = true;
            let _ = reply.send(Ok(()));
            return;
        }

        self.mcp.pending_consent = Some(reply);
        self.mcp.phase = McpControlPhase::AwaitingConsent { client_id };
        self.ui_dirty = true;
    }

    /// Dispatch one non-blocking IPC request on the UI thread.
    ///
    /// `request_control` must use [`Self::mcp_begin_request_control`] from the
    /// IPC worker instead — blocking here would freeze the consent dialog.
    pub fn handle_mcp_ipc(&mut self, request: IpcRequest) -> IpcResponse {
        if !self.verify_mcp_endpoint_token(&request.token) {
            return IpcResponse::err(request.id, "unauthorized", "invalid MCP endpoint token");
        }
        if !self.mcp_enabled() {
            return IpcResponse::err(
                request.id,
                "mcp_disabled",
                "MCP is disabled in Settings → AI / MCP",
            );
        }
        match request.method.as_str() {
            METHOD_GET_MCP_INFO => IpcResponse::ok(
                request.id,
                IpcResult::McpInfo {
                    enabled: true,
                    status: self.mcp_status_text(),
                    control: self.mcp_control_state_label().to_owned(),
                    boundaries: MCP_BOUNDARIES_TEXT.to_owned(),
                    host_config: self.mcp_host_config_text(),
                },
            ),
            METHOD_LIST_SAVED => match self.mcp_list_saved_sessions() {
                Ok(sessions) => IpcResponse::ok(request.id, IpcResult::SavedSessions { sessions }),
                Err(error) => IpcResponse::err(request.id, "error", error.to_string()),
            },
            METHOD_LIST_CONNECTED | METHOD_LIST_SESSIONS => IpcResponse::ok(
                request.id,
                IpcResult::ConnectedSessions {
                    sessions: self.mcp_list_connected_sessions(),
                },
            ),
            METHOD_GET_SESSION => self.mcp_get_session_ipc(request),
            METHOD_REQUEST_CONTROL => IpcResponse::err(
                request.id,
                "internal",
                "request_control must use the async consent path",
            ),
            METHOD_RELEASE_CONTROL => {
                if let Err(error) = self.mcp_require_control(&request.client_id) {
                    return IpcResponse::err(request.id, error.code, error.message);
                }
                self.mcp.phase = McpControlPhase::Idle;
                self.ui_dirty = true;
                IpcResponse::ok(request.id, IpcResult::Ok)
            }
            METHOD_SESSION_INPUT => self.mcp_session_input_ipc(request),
            METHOD_SESSION_OUTPUT => self.mcp_session_output_ipc(request),
            METHOD_SESSION_STATUS => self.mcp_session_status_ipc(request),
            METHOD_SESSION_SCROLL => self.mcp_session_scroll_ipc(request),
            METHOD_SESSION_SCREENSHOT => self.mcp_session_screenshot_ipc(request),
            METHOD_SESSION_SEND_KEY => self.mcp_session_send_key_ipc(request),
            METHOD_CONNECT_SAVED => self.mcp_connect_saved_ipc(request),
            METHOD_DISCONNECT_SESSION => self.mcp_disconnect_ipc(request),
            METHOD_DUPLICATE_SESSION => self.mcp_duplicate_ipc(request),
            METHOD_SFTP_UPLOAD => self.mcp_sftp_upload_ipc(request),
            METHOD_SFTP_DOWNLOAD => self.mcp_sftp_download_ipc(request),
            other => IpcResponse::err(
                request.id,
                "method_not_found",
                format!("unknown method `{other}`"),
            ),
        }
    }

    fn verify_mcp_endpoint_token(&self, token: &str) -> bool {
        self.mcp_endpoint_token
            .as_deref()
            .is_some_and(|expected| expected == token)
    }

    fn mcp_require_control(&self, client_id: &str) -> Result<(), IpcErrorBody> {
        match &self.mcp.phase {
            McpControlPhase::Controlling {
                client_id: holding, ..
            } if holding == client_id => Ok(()),
            McpControlPhase::Controlling { .. } => Err(IpcErrorBody {
                code: "control_held".into(),
                message: "another client holds AI control".into(),
                state: None,
                blocker: None,
                tab_id: None,
            }),
            _ => Err(IpcErrorBody {
                code: "control_required".into(),
                message: "call request_control and wait for user approval first".into(),
                state: None,
                blocker: None,
                tab_id: None,
            }),
        }
    }

    pub fn mcp_list_saved_sessions(&self) -> AppResult<Vec<SavedSessionInfo>> {
        let mut out = Vec::new();
        for session in self.saved_session_profiles() {
            let folder = find_session_folder_id(&self.config_document.folders, &session.id)
                .and_then(|folder_id| {
                    self.config_document
                        .folders
                        .iter()
                        .find_map(|folder| folder_name_by_id(folder, &folder_id))
                })
                .unwrap_or_default();
            let (host, port, username) = session_endpoint_parts(&session);
            out.push(SavedSessionInfo {
                id: session.id,
                name: session.name,
                host,
                port,
                username,
                folder,
            });
        }
        Ok(out)
    }

    pub fn mcp_list_connected_sessions(&self) -> Vec<ConnectedSessionInfo> {
        let mut out = Vec::new();
        for tab in &self.tabs {
            let Some(session_id) = tab.session_id() else {
                continue;
            };
            if !matches!(tab.kind, tabs::TabKind::Terminal { .. }) {
                continue;
            }
            if !self.mcp_allow_view_tab(&tab.tab_id) {
                continue;
            }
            if let Some(info) = self.mcp_connected_info_for_tab(&tab.tab_id) {
                out.push(info);
            } else {
                let _ = session_id;
            }
        }
        out
    }

    fn mcp_connected_info_for_tab(&self, tab_id: &str) -> Option<ConnectedSessionInfo> {
        let tab = self.tabs.iter().find(|t| t.tab_id == tab_id)?;
        let session_id = tab.session_id()?.to_owned();
        if !matches!(tab.kind, tabs::TabKind::Terminal { .. }) {
            return None;
        }
        let session = self.sessions.get(&session_id)?;
        let metrics = session.terminal_viewport_metrics();
        let modes = session.terminal_grid.modes();
        Some(ConnectedSessionInfo {
            tab_id: tab.tab_id.clone(),
            session_id: session_id.clone(),
            title: self.tab_display_title(&tab.tab_id),
            state: session_state_id(session.state).to_owned(),
            connected: session.state == SessionState::Connected,
            kind: tab.kind.mode_text().to_owned(),
            blocker: self.mcp_blocker_for_session(&session_id, session.state),
            columns: metrics.columns,
            rows: metrics.rows,
            cursor_column: session.terminal_grid.cursor_column,
            cursor_row: session.terminal_grid.cursor_row,
            cursor_visible: modes.cursor_visible,
            cursor_in_viewport: session.cursor_in_viewport(),
            top_line: metrics.top_absolute_row,
            viewport_offset: metrics.viewport_offset,
            scrollback_lines: session.terminal_grid.scrollback_len(),
            total_lines: session.terminal_grid.total_lines(),
            alternate_screen: modes.alternate_screen,
            application_cursor: modes.application_cursor,
        })
    }

    fn mcp_blocker_for_session(&self, session_key: &str, state: SessionState) -> String {
        if let Some(prompt) = &self.pending_host_key_prompt {
            if prompt.session_key == session_key {
                return "host_key".to_owned();
            }
        }
        if let Some(prompt) = &self.pending_password_prompt {
            if self.session_matches_password_prompt(session_key, prompt) {
                return "password".to_owned();
            }
        }
        match state {
            SessionState::Connecting => "connecting".to_owned(),
            SessionState::Disconnected => "disconnected".to_owned(),
            SessionState::Failed => "failed".to_owned(),
            SessionState::Idle => "idle".to_owned(),
            SessionState::Connected => "none".to_owned(),
        }
    }

    fn session_matches_password_prompt(
        &self,
        session_key: &str,
        prompt: &connection::PendingPasswordPrompt,
    ) -> bool {
        if let Some(reuse) = prompt.reuse_tab_id.as_deref() {
            if let Some(tab) = self.tabs.iter().find(|t| t.tab_id == reuse) {
                if tab.session_id() == Some(session_key) {
                    return true;
                }
            }
        }
        self.sessions.get(session_key).is_some_and(|session| {
            session.ssh_config.host == prompt.host
                && session.ssh_config.port == prompt.port
                && session.ssh_config.username() == prompt.username
        })
    }

    fn mcp_terminal_session_key(&self, tab_id: &str) -> Option<String> {
        let tab = self.tabs.iter().find(|t| t.tab_id == tab_id)?;
        if !matches!(tab.kind, tabs::TabKind::Terminal { .. }) {
            return None;
        }
        tab.session_id().map(str::to_owned)
    }

    /// Host-authoritative gate for MCP keyboard input: only a terminal tab
    /// whose runtime session is actually `Connected` and has no pending
    /// password/host-key blocker may receive simulated keys or typed text.
    /// A connected local shell is an ordinary terminal and stays usable; the
    /// SSH-only restriction belongs to the SFTP transfer tools below.
    fn mcp_require_connected_terminal(&self, tab_id: &str) -> Result<(), IpcErrorBody> {
        if tab_id.is_empty() {
            return Err(IpcErrorBody {
                code: "invalid_arguments".into(),
                message: "tab_id is required".into(),
                state: None,
                blocker: None,
                tab_id: None,
            });
        }
        let Some(tab) = self.tabs.iter().find(|tab| tab.tab_id == tab_id) else {
            return Err(IpcErrorBody {
                code: "not_found".into(),
                message: format!("terminal tab `{tab_id}` was not found"),
                state: None,
                blocker: None,
                tab_id: Some(tab_id.to_owned()),
            });
        };
        if !matches!(tab.kind, tabs::TabKind::Terminal { .. }) {
            return Err(IpcErrorBody {
                code: "not_found".into(),
                message: format!("terminal tab `{tab_id}` was not found"),
                state: None,
                blocker: None,
                tab_id: Some(tab_id.to_owned()),
            });
        }
        let Some(session_id) = tab.session_id() else {
            return Err(IpcErrorBody {
                code: "not_found".into(),
                message: format!("terminal tab `{tab_id}` has no runtime session"),
                state: None,
                blocker: None,
                tab_id: Some(tab_id.to_owned()),
            });
        };
        let Some(session) = self.sessions.get(session_id) else {
            return Err(IpcErrorBody {
                code: "not_found".into(),
                message: "runtime session is missing".into(),
                state: None,
                blocker: None,
                tab_id: Some(tab_id.to_owned()),
            });
        };
        let state = session_state_id(session.state).to_owned();
        let blocker = self.mcp_blocker_for_session(session_id, session.state);
        if session.state != SessionState::Connected || blocker != "none" {
            return Err(IpcErrorBody {
                code: "not_connected".into(),
                message: format!(
                    "tab `{tab_id}` is not connected (state={state}, blocker={blocker}); wait for the connection to complete before sending input or keys"
                ),
                state: Some(state),
                blocker: Some(blocker),
                tab_id: Some(tab_id.to_owned()),
            });
        }
        Ok(())
    }

    /// Effective SSH config for an already connected, non-provider SSH tab.
    fn mcp_ssh_sftp_config_for_tab(
        &self,
        tab_id: &str,
    ) -> Result<yshell_ssh::SshConnectionConfig, IpcErrorBody> {
        if tab_id.is_empty() {
            return Err(IpcErrorBody {
                code: "invalid_arguments".into(),
                message: "tab_id is required".into(),
                state: None,
                blocker: None,
                tab_id: None,
            });
        }
        let Some(tab) = self.tabs.iter().find(|tab| tab.tab_id == tab_id) else {
            return Err(IpcErrorBody {
                code: "not_found".into(),
                message: format!("terminal tab `{tab_id}` was not found"),
                state: None,
                blocker: None,
                tab_id: Some(tab_id.to_owned()),
            });
        };
        if !matches!(tab.kind, tabs::TabKind::Terminal { .. }) {
            return Err(IpcErrorBody {
                code: "unsupported_session".into(),
                message: format!(
                    "SFTP is only available for connected SSH terminal tabs; tab `{tab_id}` is not a terminal tab"
                ),
                state: None,
                blocker: None,
                tab_id: Some(tab_id.to_owned()),
            });
        }
        let Some(session_id) = tab.session_id() else {
            return Err(IpcErrorBody {
                code: "not_found".into(),
                message: format!("terminal tab `{tab_id}` has no runtime session"),
                state: None,
                blocker: None,
                tab_id: Some(tab_id.to_owned()),
            });
        };
        let Some(session) = self.sessions.get(session_id) else {
            return Err(IpcErrorBody {
                code: "not_found".into(),
                message: "runtime session is missing".into(),
                state: None,
                blocker: None,
                tab_id: Some(tab_id.to_owned()),
            });
        };
        let state = session_state_id(session.state).to_owned();
        let provider = matches!(
            &session.source,
            crate::session_runtime::SessionSource::Provider { .. }
        );
        if session.is_local()
            || session.transport_kind != crate::session_runtime::TransportKind::Ssh
            || provider
        {
            let blocker = if session.is_local() {
                "local".to_owned()
            } else if provider {
                "provider".to_owned()
            } else {
                session.transport_kind.id().to_owned()
            };
            return Err(IpcErrorBody {
                code: "unsupported_session".into(),
                message: format!(
                    "SFTP is only available for connected SSH sessions; tab `{tab_id}` is {blocker} (state={state})"
                ),
                state: Some(state),
                blocker: Some(blocker),
                tab_id: Some(tab_id.to_owned()),
            });
        }
        let blocker = self.mcp_blocker_for_session(session_id, session.state);
        if session.state != SessionState::Connected || blocker != "none" {
            return Err(IpcErrorBody {
                code: "not_connected".into(),
                message: format!(
                    "tab `{tab_id}` is not connected (state={state}, blocker={blocker}); wait for the SSH connection to complete before using SFTP"
                ),
                state: Some(state),
                blocker: Some(blocker),
                tab_id: Some(tab_id.to_owned()),
            });
        }
        Ok(self.effective_ssh_config(&session.ssh_config))
    }

    fn mcp_get_session_ipc(&mut self, request: IpcRequest) -> IpcResponse {
        let tab_id = request
            .params
            .get("tab_id")
            .and_then(|v| v.as_str())
            .unwrap_or_default();
        if !self.mcp_allow_view_tab(tab_id) {
            return IpcResponse::err(
                request.id,
                "user_connection_denied",
                "AI view of user-created connections is disabled in Settings → MCP",
            );
        }
        if let Some(session_key) = self.mcp_terminal_session_key(tab_id) {
            if let Some(session) = self.sessions.get_mut(&session_key) {
                let _ = session.poll_shell_output();
            }
        }
        match self.mcp_connected_info_for_tab(tab_id) {
            Some(session) => IpcResponse::ok(request.id, IpcResult::SessionInfo { session }),
            None => IpcResponse::err(
                request.id,
                "not_found",
                format!("terminal tab `{tab_id}` was not found"),
            ),
        }
    }

    fn mcp_session_status_ipc(&mut self, request: IpcRequest) -> IpcResponse {
        self.mcp_get_session_ipc(request)
    }

    fn mcp_session_scroll_ipc(&mut self, request: IpcRequest) -> IpcResponse {
        if let Err(error) = self.mcp_require_control(&request.client_id) {
            return IpcResponse::err(request.id, error.code, error.message);
        }
        let tab_id = request
            .params
            .get("tab_id")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_owned();
        if !self.mcp_allow_view_tab(&tab_id) {
            return IpcResponse::err(
                request.id,
                "user_connection_denied",
                "AI view of user-created connections is disabled in Settings → MCP",
            );
        }
        let Some(session_key) = self.mcp_terminal_session_key(&tab_id) else {
            return IpcResponse::err(
                request.id,
                "not_found",
                format!("terminal tab `{tab_id}` was not found"),
            );
        };
        let to_bottom = request
            .params
            .get("to_bottom")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let to_line = request.params.get("to_line").and_then(|v| v.as_u64());
        let delta = request.params.get("delta").and_then(|v| v.as_i64());

        let (changed, top_line, viewport_offset, scrollback_lines, total_lines, rows) = {
            let Some(session) = self.sessions.get_mut(&session_key) else {
                return IpcResponse::err(request.id, "not_found", "runtime session is missing");
            };
            let _ = session.poll_shell_output();
            let changed = if to_bottom {
                session.scroll_terminal_to_bottom()
            } else if let Some(line) = to_line {
                session.scroll_terminal_to_line(usize::try_from(line).unwrap_or(usize::MAX))
            } else if let Some(delta) = delta {
                let d = delta.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
                session.scroll_terminal(d)
            } else {
                false
            };
            let metrics = session.terminal_viewport_metrics();
            (
                changed,
                metrics.top_absolute_row,
                metrics.viewport_offset,
                session.terminal_grid.scrollback_len(),
                session.terminal_grid.total_lines(),
                metrics.rows,
            )
        };
        if changed {
            self.mark_ui_dirty();
        }
        IpcResponse::ok(
            request.id,
            IpcResult::SessionScroll {
                tab_id,
                top_line,
                viewport_offset,
                scrollback_lines,
                total_lines,
                rows,
            },
        )
    }

    fn mcp_session_screenshot_ipc(&mut self, request: IpcRequest) -> IpcResponse {
        if let Err(error) = self.mcp_require_control(&request.client_id) {
            return IpcResponse::err(request.id, error.code, error.message);
        }
        let tab_id = request
            .params
            .get("tab_id")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_owned();
        if !self.mcp_allow_view_tab(&tab_id) {
            return IpcResponse::err(
                request.id,
                "user_connection_denied",
                "AI view of user-created connections is disabled in Settings → MCP",
            );
        }
        let format = request
            .params
            .get("format")
            .and_then(|v| v.as_str())
            .unwrap_or("ansi");
        if !matches!(format, "ansi" | "png") {
            return IpcResponse::err(
                request.id,
                "invalid_format",
                format!("unsupported screenshot format `{format}`"),
            );
        }
        let Some(session_key) = self.mcp_terminal_session_key(&tab_id) else {
            return IpcResponse::err(
                request.id,
                "not_found",
                format!("terminal tab `{tab_id}` was not found"),
            );
        };
        if let Some(session) = self.sessions.get_mut(&session_key) {
            let _ = session.poll_shell_output();
        }

        let mut renderer = if format == "png" {
            Some(self.mcp_screenshot_renderer.take().unwrap_or_default())
        } else {
            None
        };

        let response = {
            let Some(session) = self.sessions.get(&session_key) else {
                if let Some(r) = renderer {
                    self.mcp_screenshot_renderer = Some(r);
                }
                return IpcResponse::err(request.id, "not_found", "runtime session is missing");
            };
            let modes = session.terminal_grid.modes();
            let columns = session.terminal_grid.columns;
            let rows = session.terminal_grid.rows;
            let cursor_column = session.terminal_grid.cursor_column;
            let cursor_row = session.terminal_grid.cursor_row;
            let cursor_visible = modes.cursor_visible;
            let alternate_screen = modes.alternate_screen;
            let Some(snapshot) = session.terminal_render_snapshot() else {
                if let Some(r) = renderer {
                    self.mcp_screenshot_renderer = Some(r);
                }
                return IpcResponse::err(
                    request.id,
                    "screenshot_failed",
                    "terminal viewport has zero dimensions",
                );
            };
            let cursor_in_viewport = snapshot.cursor.is_some();
            if format == "ansi" {
                let text = yshell_terminal::snapshot_to_ansi(&snapshot);
                IpcResponse::ok(
                    request.id,
                    IpcResult::SessionScreenshotText {
                        tab_id,
                        format: "ansi".to_owned(),
                        text,
                        columns,
                        rows,
                        cursor_column,
                        cursor_row,
                        cursor_visible,
                        cursor_in_viewport,
                        alternate_screen,
                    },
                )
            } else {
                let appearance = session.appearance();
                let r = renderer.as_mut().expect("png renderer initialized");
                r.set_font_size(appearance.font_size);
                r.apply_appearance(appearance.palette, appearance.font.clone());
                let frame = r.render(&snapshot);
                let png_bytes =
                    yshell_terminal::png::encode_rgba(frame.width, frame.height, &frame.rgba);
                let data_base64 = base64::engine::general_purpose::STANDARD.encode(&png_bytes);
                IpcResponse::ok(
                    request.id,
                    IpcResult::SessionScreenshotImage {
                        tab_id,
                        mime_type: "image/png".to_owned(),
                        data_base64,
                        width: frame.width,
                        height: frame.height,
                        columns,
                        rows,
                        cursor_column,
                        cursor_row,
                        cursor_visible,
                        cursor_in_viewport,
                        alternate_screen,
                    },
                )
            }
        };

        if let Some(r) = renderer {
            self.mcp_screenshot_renderer = Some(r);
        }
        response
    }

    fn mcp_session_input_ipc(&mut self, request: IpcRequest) -> IpcResponse {
        if let Err(error) = self.mcp_require_control(&request.client_id) {
            return IpcResponse::err_body(request.id, error);
        }
        let tab_id = request
            .params
            .get("tab_id")
            .and_then(|v| v.as_str())
            .unwrap_or_default();
        if let Err(error) = self.mcp_allow_control_tab(tab_id) {
            return IpcResponse::err_body(request.id, error);
        }
        if let Err(error) = self.mcp_require_connected_terminal(tab_id) {
            return IpcResponse::err_body(request.id, error);
        }
        if request.params.get("append_newline").is_some() {
            return IpcResponse::err(
                request.id,
                "invalid_arguments",
                "append_newline is no longer supported: session_input only types literal text and never presses Enter. Call session_send_key with key=\"enter\" after typing.",
            );
        }
        let text = request
            .params
            .get("text")
            .and_then(|v| v.as_str())
            .unwrap_or_default();
        if let Err((code, message)) = mcp_validate_typed_text(text) {
            return IpcResponse::err(request.id, code, message);
        }
        match self.mcp_send_terminal_input(tab_id, text) {
            Ok(()) => IpcResponse::ok(request.id, IpcResult::Ok),
            Err(error) => IpcResponse::err(request.id, "input_failed", error.to_string()),
        }
    }

    fn mcp_session_output_ipc(&mut self, request: IpcRequest) -> IpcResponse {
        if let Err(error) = self.mcp_require_control(&request.client_id) {
            return IpcResponse::err(request.id, error.code, error.message);
        }
        let tab_id = request
            .params
            .get("tab_id")
            .and_then(|v| v.as_str())
            .unwrap_or_default();
        if !self.mcp_allow_view_tab(tab_id) {
            return IpcResponse::err(
                request.id,
                "user_connection_denied",
                "AI view of user-created connections is disabled in Settings → MCP",
            );
        }
        let mode_raw = request
            .params
            .get("mode")
            .and_then(|v| v.as_str())
            .unwrap_or_default();
        let Some(mode) = OutputMode::parse(mode_raw) else {
            return IpcResponse::err(
                request.id,
                "invalid_mode",
                format!("unknown mode `{mode_raw}`"),
            );
        };
        let n = request
            .params
            .get("n")
            .and_then(|v| v.as_u64())
            .map(|v| v as usize);
        match self.mcp_read_terminal_output(tab_id, mode, n) {
            Ok(text) => IpcResponse::ok(
                request.id,
                IpcResult::SessionOutput {
                    text,
                    mode: mode.as_str().to_owned(),
                },
            ),
            Err(error) => IpcResponse::err(request.id, "output_failed", error.to_string()),
        }
    }

    fn mcp_session_send_key_ipc(&mut self, request: IpcRequest) -> IpcResponse {
        if let Err(error) = self.mcp_require_control(&request.client_id) {
            return IpcResponse::err_body(request.id, error);
        }
        let tab_id = request
            .params
            .get("tab_id")
            .and_then(|v| v.as_str())
            .unwrap_or_default();
        if let Err(error) = self.mcp_allow_control_tab(tab_id) {
            return IpcResponse::err_body(request.id, error);
        }
        if let Err(error) = self.mcp_require_connected_terminal(tab_id) {
            return IpcResponse::err_body(request.id, error);
        }
        let key = request
            .params
            .get("key")
            .and_then(|v| v.as_str())
            .unwrap_or_default();
        match self.mcp_send_terminal_key(tab_id, key) {
            Ok(()) => IpcResponse::ok(request.id, IpcResult::Ok),
            Err(error) => IpcResponse::err(request.id, "key_failed", error.to_string()),
        }
    }

    fn mcp_connect_saved_ipc(&mut self, request: IpcRequest) -> IpcResponse {
        if let Err(error) = self.mcp_require_control(&request.client_id) {
            return IpcResponse::err(request.id, error.code, error.message);
        }
        let profile_id = request
            .params
            .get("profile_id")
            .and_then(|v| v.as_str())
            .unwrap_or_default();
        let before: Vec<_> = self.tabs.iter().map(|t| t.tab_id.clone()).collect();
        // Global routing rule: reuse a reusable focused tab, otherwise open a
        // fresh page; a live connection is never replaced.
        match self.open_saved_session(profile_id) {
            Ok(_) => {
                let tab_id = self
                    .tabs
                    .iter()
                    .map(|t| t.tab_id.clone())
                    .find(|id| !before.contains(id))
                    .or_else(|| self.active_tab_id.clone())
                    .unwrap_or_default();
                // D34 / tab-bar 原型：MCP 打开的工作区标签带 AI 标志。
                self.mark_tab_ai_origin(&tab_id);
                let info = self.mcp_connected_info_for_tab(&tab_id);
                let session_id = info.as_ref().map(|s| s.session_id.clone());
                let state = info
                    .as_ref()
                    .map(|s| s.state.clone())
                    .unwrap_or_else(|| "unknown".to_owned());
                let blocker = info
                    .as_ref()
                    .map(|s| s.blocker.clone())
                    .unwrap_or_else(|| "none".to_owned());
                IpcResponse::ok(
                    request.id,
                    IpcResult::TabOpened {
                        tab_id,
                        session_id,
                        state,
                        blocker,
                    },
                )
            }
            Err(error) => IpcResponse::err(request.id, "connect_failed", error.to_string()),
        }
    }

    fn mcp_disconnect_ipc(&mut self, request: IpcRequest) -> IpcResponse {
        if let Err(error) = self.mcp_require_control(&request.client_id) {
            return IpcResponse::err(request.id, error.code, error.message);
        }
        let tab_id = request
            .params
            .get("tab_id")
            .and_then(|v| v.as_str())
            .unwrap_or_default();
        let close_tab = request
            .params
            .get("close_tab")
            .and_then(|v| v.as_bool())
            .unwrap_or(true);
        if let Err(error) = self.mcp_allow_control_tab(tab_id) {
            return IpcResponse::err(request.id, error.code, error.message);
        }
        let closed_window = self.window_of_tab(tab_id);
        match self.disconnect_tab_session(tab_id) {
            Ok(_) => {
                if close_tab {
                    self.close_tab_immediate(tab_id);
                    self.reopen_new_tab_if_window_emptied(closed_window);
                }
                IpcResponse::ok(request.id, IpcResult::Ok)
            }
            Err(error) => IpcResponse::err(request.id, "disconnect_failed", error.to_string()),
        }
    }

    fn mcp_duplicate_ipc(&mut self, request: IpcRequest) -> IpcResponse {
        if let Err(error) = self.mcp_require_control(&request.client_id) {
            return IpcResponse::err(request.id, error.code, error.message);
        }
        let tab_id = request
            .params
            .get("tab_id")
            .and_then(|v| v.as_str())
            .unwrap_or_default();
        if let Err(error) = self.mcp_allow_control_tab(tab_id) {
            return IpcResponse::err(request.id, error.code, error.message);
        }
        let before: Vec<_> = self.tabs.iter().map(|t| t.tab_id.clone()).collect();
        match self.duplicate_tab(tab_id) {
            Ok(_) => {
                let new_tab = self
                    .tabs
                    .iter()
                    .map(|t| t.tab_id.clone())
                    .find(|id| !before.contains(id))
                    .or_else(|| self.active_tab_id.clone())
                    .unwrap_or_default();
                self.mark_tab_ai_origin(&new_tab);
                let info = self.mcp_connected_info_for_tab(&new_tab);
                IpcResponse::ok(
                    request.id,
                    IpcResult::TabOpened {
                        tab_id: new_tab,
                        session_id: info.as_ref().map(|s| s.session_id.clone()),
                        state: info
                            .as_ref()
                            .map(|s| s.state.clone())
                            .unwrap_or_else(|| "unknown".to_owned()),
                        blocker: info
                            .as_ref()
                            .map(|s| s.blocker.clone())
                            .unwrap_or_else(|| "none".to_owned()),
                    },
                )
            }
            Err(error) => IpcResponse::err(request.id, "duplicate_failed", error.to_string()),
        }
    }

    fn mcp_sftp_upload_ipc(&mut self, request: IpcRequest) -> IpcResponse {
        if let Err(error) = self.mcp_require_control(&request.client_id) {
            return IpcResponse::err_body(request.id, error);
        }
        let params = &request.params;
        let tab_id = params
            .get("tab_id")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .trim()
            .to_owned();
        if let Err(error) = self.mcp_allow_control_tab(&tab_id) {
            return IpcResponse::err_body(request.id, error);
        }
        let config = match self.mcp_ssh_sftp_config_for_tab(&tab_id) {
            Ok(config) => config,
            Err(error) => return IpcResponse::err_body(request.id, error),
        };
        let local_raw = params
            .get("local_path")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .trim()
            .to_owned();
        let remote_raw = params
            .get("remote_path")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .trim()
            .to_owned();
        if local_raw.is_empty() {
            return IpcResponse::err(request.id, "invalid_arguments", "local_path is required");
        }
        if remote_raw.is_empty() {
            return IpcResponse::err(request.id, "invalid_arguments", "remote_path is required");
        }
        let overwrite = match params.get("overwrite") {
            None => false,
            Some(value) => match value.as_bool() {
                Some(flag) => flag,
                None => {
                    return IpcResponse::err(
                        request.id,
                        "invalid_arguments",
                        "overwrite must be a boolean",
                    )
                }
            },
        };
        let remote_path = match normalize_remote_path(&remote_raw) {
            Ok(path) => path,
            Err(error) => {
                return IpcResponse::err(request.id, "invalid_arguments", error.to_string())
            }
        };
        if remote_raw.ends_with('/') || remote_path == "/" || remote_path.ends_with('/') {
            return IpcResponse::err(
                request.id,
                "invalid_arguments",
                "remote_path must be a file path, not a directory",
            );
        }
        let local_path = PathBuf::from(&local_raw);
        let metadata = match fs::metadata(&local_path) {
            Ok(metadata) => metadata,
            Err(error) => {
                return IpcResponse::err(
                    request.id,
                    "local_path_unavailable",
                    format!(
                        "local path `{}` is not readable: {error}",
                        local_path.display()
                    ),
                )
            }
        };
        if !metadata.is_file() {
            return IpcResponse::err(
                request.id,
                "invalid_arguments",
                format!(
                    "local_path `{}` must be a regular file for sftp_upload",
                    local_path.display()
                ),
            );
        }
        let policy = if overwrite {
            OverwritePolicy::Overwrite
        } else {
            OverwritePolicy::Skip
        };
        let spec = SftpJobSpec::UploadFile {
            config,
            local: local_path.clone(),
            remote: remote_path.clone(),
            options: TreeTransferOptions {
                overwrite: policy,
                follow_symlinks: false,
            },
        };
        let local_text = local_path.display().to_string();
        self.mcp_queue_sftp_transfer(
            request,
            tab_id,
            "upload",
            local_text,
            remote_path,
            overwrite,
            spec,
        )
    }

    fn mcp_sftp_download_ipc(&mut self, request: IpcRequest) -> IpcResponse {
        if let Err(error) = self.mcp_require_control(&request.client_id) {
            return IpcResponse::err_body(request.id, error);
        }
        let params = &request.params;
        let tab_id = params
            .get("tab_id")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .trim()
            .to_owned();
        if let Err(error) = self.mcp_allow_control_tab(&tab_id) {
            return IpcResponse::err_body(request.id, error);
        }
        let config = match self.mcp_ssh_sftp_config_for_tab(&tab_id) {
            Ok(config) => config,
            Err(error) => return IpcResponse::err_body(request.id, error),
        };
        let remote_raw = params
            .get("remote_path")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .trim()
            .to_owned();
        let local_raw = params
            .get("local_path")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .trim()
            .to_owned();
        if remote_raw.is_empty() {
            return IpcResponse::err(request.id, "invalid_arguments", "remote_path is required");
        }
        if local_raw.is_empty() {
            return IpcResponse::err(request.id, "invalid_arguments", "local_path is required");
        }
        let overwrite = match params.get("overwrite") {
            None => false,
            Some(value) => match value.as_bool() {
                Some(flag) => flag,
                None => {
                    return IpcResponse::err(
                        request.id,
                        "invalid_arguments",
                        "overwrite must be a boolean",
                    )
                }
            },
        };
        let remote_path = match normalize_remote_path(&remote_raw) {
            Ok(path) => path,
            Err(error) => {
                return IpcResponse::err(request.id, "invalid_arguments", error.to_string())
            }
        };
        if remote_raw.ends_with('/') || remote_path == "/" || remote_path.ends_with('/') {
            return IpcResponse::err(
                request.id,
                "invalid_arguments",
                "remote_path must be a file path, not a directory",
            );
        }
        if local_raw.ends_with('/') || local_raw.ends_with('\\') {
            return IpcResponse::err(
                request.id,
                "invalid_arguments",
                "local_path must be a file path, not a directory",
            );
        }
        let local_path = PathBuf::from(&local_raw);
        if fs::metadata(&local_path).is_ok_and(|metadata| metadata.is_dir()) {
            return IpcResponse::err(
                request.id,
                "invalid_arguments",
                format!(
                    "local_path `{}` is a directory; pass a destination file path",
                    local_path.display()
                ),
            );
        }
        let policy = if overwrite {
            OverwritePolicy::Overwrite
        } else {
            OverwritePolicy::Skip
        };
        let spec = SftpJobSpec::DownloadFile {
            config,
            remote: remote_path.clone(),
            local: local_path.clone(),
            options: TreeTransferOptions {
                overwrite: policy,
                follow_symlinks: false,
            },
        };
        let local_text = local_path.display().to_string();
        self.mcp_queue_sftp_transfer(
            request,
            tab_id,
            "download",
            local_text,
            remote_path,
            overwrite,
            spec,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn mcp_queue_sftp_transfer(
        &mut self,
        request: IpcRequest,
        tab_id: String,
        direction: &'static str,
        local_path: String,
        remote_path: String,
        overwrite: bool,
        spec: SftpJobSpec,
    ) -> IpcResponse {
        let policy = if overwrite {
            OverwritePolicy::Overwrite
        } else {
            OverwritePolicy::Skip
        };
        let transfer_id = match self.submit_sftp_spec(spec) {
            Ok(transfer_id) => transfer_id,
            Err(error) => {
                return IpcResponse::err(request.id, "sftp_queue_failed", error.to_string())
            }
        };
        let status = self
            .transfer_queue
            .tasks
            .iter()
            .find(|task| task.id == transfer_id)
            .map(|task| mcp_transfer_status_id(task.status).to_owned())
            .unwrap_or_else(|| "queued".to_owned());
        let completed = status == "completed";
        IpcResponse::ok(
            request.id,
            IpcResult::SftpTransfer {
                tab_id,
                direction: direction.to_owned(),
                transfer_id,
                status,
                local_path,
                remote_path,
                overwrite,
                policy: overwrite_policy_id(policy).to_owned(),
                completed,
            },
        )
    }

    /// Type literal text into a specific terminal tab as simulated keyboard
    /// input, without appending Enter, stealing focus, or syncing to peers.
    pub fn mcp_send_terminal_input(&mut self, tab_id: &str, text: &str) -> AppResult<()> {
        if tab_id.is_empty() {
            return Err(AppError::new("tab_id is required"));
        }
        self.mcp_require_connected_terminal(tab_id)
            .map_err(|error| AppError::new(error.message))?;
        if let Err((_, message)) = mcp_validate_typed_text(text) {
            return Err(AppError::new(message));
        }
        let bytes = self.encode_mcp_text_input(tab_id, text)?;
        self.mcp_write_terminal_bytes(tab_id, &bytes)
    }

    /// Encodes MCP terminal *text* one character at a time with the target
    /// runtime's current encoding (the same simulated-key text path).
    ///
    /// Text containing characters that the encoding cannot represent is
    /// rejected as a whole (nothing is sent) with an explicit status/error; the
    /// raw `send_key` path never goes through this text encoding.
    fn encode_mcp_text_input(&mut self, tab_id: &str, payload: &str) -> AppResult<Vec<u8>> {
        let session_key = self
            .tabs
            .iter()
            .find(|tab| tab.tab_id == tab_id)
            .and_then(|tab| tab.session_id().map(str::to_owned))
            .ok_or_else(|| AppError::new(format!("tab `{tab_id}` was not found")))?;
        let (bytes, unmappable, encoding_label) = {
            let runtime = self
                .sessions
                .get_mut(&session_key)
                .ok_or_else(|| AppError::new("runtime session is missing"))?;
            if runtime.is_local() || !runtime.supports_encoding() {
                let mut bytes = Vec::new();
                for ch in payload.chars() {
                    let mut buffer = [0u8; 4];
                    bytes.extend_from_slice(ch.encode_utf8(&mut buffer).as_bytes());
                }
                (bytes, Vec::new(), String::new())
            } else {
                let encoding_label = runtime.encoding.label().to_owned();
                let unmappable = runtime.unmappable_text_input(payload);
                if unmappable.is_empty() {
                    let mut bytes = Vec::new();
                    let mut missing_all = Vec::new();
                    for ch in payload.chars() {
                        let (encoded, missing) = runtime.encode_text_input(&ch.to_string());
                        bytes.extend_from_slice(&encoded);
                        missing_all.extend(missing);
                    }
                    if missing_all.is_empty() {
                        (bytes, Vec::new(), encoding_label)
                    } else {
                        (Vec::new(), missing_all, encoding_label)
                    }
                } else {
                    (Vec::new(), unmappable, encoding_label)
                }
            }
        };
        if !unmappable.is_empty() {
            let omitted: String = unmappable.iter().collect();
            let message = format!(
                "{} character(s) cannot be encoded in {encoding_label} and nothing was sent: {omitted}",
                unmappable.len()
            );
            self.set_status_kind(
                "terminal-input-unmappable",
                message.clone(),
                encoding_label,
                unmappable.len().to_string(),
            );
            self.mark_ui_dirty();
            return Err(AppError::new(message));
        }
        Ok(bytes)
    }

    pub fn mcp_send_terminal_key(&mut self, tab_id: &str, key: &str) -> AppResult<()> {
        if tab_id.is_empty() {
            return Err(AppError::new("tab_id is required"));
        }
        self.mcp_require_connected_terminal(tab_id)
            .map_err(|error| AppError::new(error.message))?;
        let bytes = self.mcp_encode_key_input(tab_id, key)?;
        self.mcp_write_terminal_bytes(tab_id, &bytes)
    }

    /// Encodes an MCP `send_key` specification for the target tab.
    ///
    /// A single-character literal key (optionally with printable Shift/Alt
    /// modifiers) uses the target runtime's current encoding exactly like
    /// `mcp_send_terminal_input`, with whole-payload rejection + status for
    /// unmappable characters. Control/named keys (arrows, function keys,
    /// Enter/Tab/... and Ctrl chords) keep their raw VT bytes.
    fn mcp_encode_key_input(&mut self, tab_id: &str, key: &str) -> AppResult<Vec<u8>> {
        if let Some((text, alt_prefix)) = mcp_key_literal_text(key) {
            let encoded = self.encode_mcp_text_input(tab_id, &text)?;
            if encoded.is_empty() {
                return Err(AppError::new(format!("key `{key}` produced no input")));
            }
            if !alt_prefix {
                return Ok(encoded);
            }
            let mut bytes = Vec::with_capacity(encoded.len() + 1);
            bytes.push(0x1b);
            bytes.extend_from_slice(&encoded);
            return Ok(bytes);
        }
        let mode = self
            .tabs
            .iter()
            .find(|tab| tab.tab_id == tab_id)
            .and_then(|tab| tab.session_id())
            .and_then(|session_key| self.sessions.get(session_key))
            .map(SessionRuntime::key_mode)
            .unwrap_or_default();
        let bytes = yshell_terminal::encode_named_key(key, mode).map_err(AppError::new)?;
        if bytes.is_empty() {
            return Err(AppError::new(format!("key `{key}` produced no input")));
        }
        Ok(bytes)
    }

    fn mcp_write_terminal_bytes(&mut self, tab_id: &str, bytes: &[u8]) -> AppResult<()> {
        if bytes.is_empty() {
            return Ok(());
        }
        // Host-authoritative connection gate: never write into a handshaking,
        // blocked, disconnected, or failed session. A connected local shell
        // is an ordinary terminal and remains writable.
        self.mcp_require_connected_terminal(tab_id)
            .map_err(|error| AppError::new(error.message))?;
        let session_key = self
            .tabs
            .iter()
            .find(|tab| tab.tab_id == tab_id)
            .and_then(|tab| tab.session_id().map(str::to_owned))
            .ok_or_else(|| AppError::new(format!("tab `{tab_id}` was not found")))?;
        // N9（组模型）：AI/MCP 输入不得被广播——写入前把该会话移出同步组，
        // 并在状态栏留一次性说明（chip notice + status kind）。
        if self.disable_input_sync_for_tab(tab_id) {
            let title = self.tab_display_title(tab_id);
            self.set_status_kind(
                "input-sync-ai-opt-out",
                format!("AI input turned off input sync for `{title}`."),
                title,
                String::new(),
            );
        }
        let session_id = self
            .sessions
            .get(&session_key)
            .map(|session| session.session_id().clone())
            .ok_or_else(|| AppError::new("runtime session is missing"))?;
        self.dispatcher
            .dispatch(SessionCommand::SendTerminalInput {
                session_id,
                bytes: bytes.to_vec(),
            })
            .map_err(AppError::from_error)?;
        let runtime = self
            .sessions
            .get_mut(&session_key)
            .ok_or_else(|| AppError::new("runtime session is missing"))?;
        let _ = runtime
            .write_terminal_input(bytes)
            .map_err(AppError::from_error)?;
        // Intentionally no activate_tab and no broadcast_synced_input.
        self.fold_logging_notice_from_session(&session_key);
        Ok(())
    }

    /// Read terminal text for a tab using the requested output mode.
    pub fn mcp_read_terminal_output(
        &mut self,
        tab_id: &str,
        mode: OutputMode,
        n: Option<usize>,
    ) -> AppResult<String> {
        if tab_id.is_empty() {
            return Err(AppError::new("tab_id is required"));
        }
        let session_key = self
            .tabs
            .iter()
            .find(|tab| tab.tab_id == tab_id)
            .and_then(|tab| tab.session_id().map(str::to_owned))
            .ok_or_else(|| AppError::new(format!("tab `{tab_id}` was not found")))?;
        if let Some(session) = self.sessions.get_mut(&session_key) {
            let _ = session.poll_shell_output();
        }
        let session = self
            .sessions
            .get(&session_key)
            .ok_or_else(|| AppError::new("runtime session is missing"))?;
        Ok(session.mcp_output_text(mode, n))
    }
}

/// Validates literal text for simulated typing. Control characters (Enter,
/// Tab, Esc, Ctrl+C, ...) are not text: they must be sent as keys through
/// `session_send_key` so `session_input` can never submit/execute a command.
fn mcp_validate_typed_text(text: &str) -> Result<(), (&'static str, String)> {
    if text.is_empty() {
        return Err((
            "invalid_text",
            "text must not be empty; type literal text with session_input and press keys with session_send_key"
                .to_owned(),
        ));
    }
    for ch in text.chars() {
        if ch.is_control() || ('\u{e000}'..='\u{f8ff}').contains(&ch) {
            return Err((
                "invalid_text",
                format!(
                    "text contains control/key character U+{:04X}; session_input types literal text only and never presses Enter. Use session_send_key for enter, tab, escape, backspace, arrows, ctrl+c, and other keys",
                    u32::from(ch)
                ),
            ));
        }
    }
    Ok(())
}

fn mcp_transfer_status_id(status: TransferStatus) -> &'static str {
    match status {
        TransferStatus::Queued => "queued",
        TransferStatus::Running => "running",
        TransferStatus::Paused => "paused",
        TransferStatus::Completed => "completed",
        TransferStatus::Failed => "failed",
        TransferStatus::Cancelled => "cancelled",
    }
}

/// Parses an MCP `send_key` spec into a single-character literal text (plus
/// whether Alt should prefix a raw ESC), mirroring
/// `yshell_terminal::encode_named_key`'s modifier parsing.
///
/// Returns `None` for named keys (arrows/function keys/Enter/Tab/...), Ctrl
/// chords/control characters, private-use key codes and multi-character specs.
fn mcp_key_literal_text(spec: &str) -> Option<(String, bool)> {
    let trimmed = spec.trim();
    if trimmed.is_empty() {
        return None;
    }
    let mut ctrl = false;
    let mut alt = false;
    let mut shift = false;
    let mut rest = trimmed;
    while let Some((prefix, tail)) = rest.split_once('+') {
        if tail.is_empty() {
            break;
        }
        match prefix.trim().to_ascii_lowercase().as_str() {
            "ctrl" | "control" => ctrl = true,
            "alt" | "option" | "meta" => alt = true,
            "shift" => shift = true,
            _ => break,
        }
        rest = tail;
    }
    if ctrl {
        return None;
    }
    let mut chars = rest.chars();
    let ch = chars.next()?;
    if chars.next().is_some() {
        return None;
    }
    if ch.is_control() || ('\u{e000}'..='\u{f8ff}').contains(&ch) {
        return None;
    }
    // `encode_named_key` resolves Shift for ASCII letters only (and only when
    // no Ctrl/Alt is held); non-ASCII characters keep their original glyph.
    let text = if shift && !alt && ch.is_ascii_lowercase() {
        ch.to_ascii_uppercase().to_string()
    } else {
        ch.to_string()
    };
    Some((text, alt))
}

impl SessionRuntime {
    /// Absolute line index of the cursor row (scrollback + screen).
    #[must_use]
    pub fn absolute_cursor_line(&self) -> usize {
        self.terminal_grid
            .scrollback_len()
            .saturating_add(usize::from(self.terminal_grid.cursor_row))
    }

    /// Mark the watermark used by [`OutputMode::SinceInput`].
    pub fn mark_mcp_input_watermark(&mut self) {
        self.mcp_output_watermark = Some(self.absolute_cursor_line());
    }

    fn active_content_line_end(&self) -> usize {
        let total = self.terminal_grid.total_lines();
        (0..total)
            .rev()
            .find(|&idx| {
                self.terminal_grid
                    .line_text_absolute(idx)
                    .is_some_and(|line| !line.is_empty())
            })
            .map_or(0, |idx| idx + 1)
    }

    #[must_use]
    pub fn mcp_output_text(&self, mode: OutputMode, n: Option<usize>) -> String {
        match mode {
            OutputMode::Visible => trim_trailing_empty_lines(self.visible_text()),
            OutputMode::Viewport => trim_trailing_empty_lines(self.viewport_text()),
            OutputMode::LastLine => {
                let active_end = self.active_content_line_end();
                if active_end == 0 {
                    String::new()
                } else {
                    self.terminal_grid
                        .line_text_absolute(active_end - 1)
                        .unwrap_or_default()
                }
            }
            OutputMode::LastN => {
                let count = n.unwrap_or(20).max(1);
                let active_end = self.active_content_line_end();
                let start = active_end.saturating_sub(count);
                (start..active_end)
                    .filter_map(|idx| self.terminal_grid.line_text_absolute(idx))
                    .collect::<Vec<_>>()
                    .join("\n")
            }
            OutputMode::SinceInput => {
                let active_end = self.active_content_line_end();
                let start = self.mcp_output_watermark.unwrap_or(0).min(active_end);
                (start..active_end)
                    .filter_map(|idx| self.terminal_grid.line_text_absolute(idx))
                    .collect::<Vec<_>>()
                    .join("\n")
            }
        }
    }
}

fn trim_trailing_empty_lines(text: String) -> String {
    let mut lines: Vec<&str> = text.split('\n').collect();
    while lines.last().is_some_and(|line| line.is_empty()) {
        lines.pop();
    }
    lines.join("\n")
}

fn session_state_id(state: SessionState) -> &'static str {
    match state {
        SessionState::Idle => "idle",
        SessionState::Connecting => "connecting",
        SessionState::Connected => "connected",
        SessionState::Disconnected => "disconnected",
        SessionState::Failed => "failed",
    }
}

fn session_endpoint_parts(session: &yshell_config::SessionProfile) -> (String, u16, String) {
    (
        session.host.clone(),
        session.port,
        session.username.clone().unwrap_or_default(),
    )
}

fn folder_name_by_id(folder: &yshell_config::FolderProfile, id: &str) -> Option<String> {
    if folder.id == id {
        return Some(folder.name.clone());
    }
    folder
        .folders
        .iter()
        .find_map(|child| folder_name_by_id(child, id))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    fn mcp_runtime_with_control() -> (tempfile::TempDir, AppRuntime) {
        let dir = tempdir().expect("tempdir");
        let mut runtime = AppRuntime::new(dir.path().to_path_buf()).expect("runtime");
        runtime.mcp_endpoint_token = Some("secret".into());
        runtime.set_mcp_enabled(true).expect("enable");
        runtime.set_mcp_auto_approve_control(true).expect("auto");
        let (tx, rx) = mpsc::channel();
        runtime.mcp_begin_request_control("client-a".into(), tx);
        rx.recv().expect("reply").expect("granted");
        runtime
            .set_mcp_view_user_connections(true)
            .expect("view user connections");
        runtime
            .set_mcp_control_user_connections(true)
            .expect("control user connections");
        (dir, runtime)
    }

    fn sftp_ssh_session() -> SessionRuntime {
        SessionRuntime::from_quick_connect(
            yshell_config::QuickConnectTarget {
                username: Some("u".into()),
                host: "example.test".into(),
                port: 22,
            },
            1,
        )
    }

    #[test]
    fn disabled_mcp_rejects_control() {
        let dir = tempdir().expect("tempdir");
        let mut runtime = AppRuntime::new(dir.path().to_path_buf()).expect("runtime");
        runtime.mcp_endpoint_token = Some("secret".into());
        assert!(!runtime.mcp_enabled());
        let (tx, rx) = mpsc::channel();
        runtime.mcp_begin_request_control("client-a".into(), tx);
        let err = rx.recv().expect("reply").expect_err("denied");
        assert!(err.contains("disabled"));
    }

    #[test]
    fn auto_approve_grants_control_without_dialog() {
        let dir = tempdir().expect("tempdir");
        let mut runtime = AppRuntime::new(dir.path().to_path_buf()).expect("runtime");
        runtime.mcp_endpoint_token = Some("secret".into());
        runtime.set_mcp_enabled(true).expect("enable");
        runtime.set_mcp_auto_approve_control(true).expect("persist");
        let (tx, rx) = mpsc::channel();
        runtime.mcp_begin_request_control("client-a".into(), tx);
        rx.recv().expect("reply").expect("granted");
        assert!(runtime.mcp.is_controlling());
        assert_eq!(runtime.mcp.controlling_client_id(), Some("client-a"));
    }

    #[test]
    fn mutating_tools_require_control() {
        let dir = tempdir().expect("tempdir");
        let mut runtime = AppRuntime::new(dir.path().to_path_buf()).expect("runtime");
        runtime.mcp_endpoint_token = Some("secret".into());
        runtime.set_mcp_enabled(true).expect("enable");
        for (id, method, params) in [
            (
                2,
                METHOD_SESSION_INPUT,
                serde_json::json!({ "tab_id": "missing", "text": "pwd" }),
            ),
            (
                3,
                METHOD_SESSION_SEND_KEY,
                serde_json::json!({ "tab_id": "missing", "key": "enter" }),
            ),
            (
                4,
                METHOD_SFTP_UPLOAD,
                serde_json::json!({
                    "tab_id": "missing",
                    "local_path": "C:/tmp/in.bin",
                    "remote_path": "/tmp/in.bin"
                }),
            ),
            (
                5,
                METHOD_SFTP_DOWNLOAD,
                serde_json::json!({
                    "tab_id": "missing",
                    "remote_path": "/tmp/out.bin",
                    "local_path": "C:/tmp/out.bin"
                }),
            ),
        ] {
            let response = runtime.handle_mcp_ipc(IpcRequest {
                id,
                method: method.to_owned(),
                params,
                token: "secret".into(),
                client_id: "client-a".into(),
            });
            let error = response.error.expect("error");
            assert_eq!(error.code, "control_required", "method={method}");
        }
    }

    #[test]
    fn exit_control_clears_lock() {
        let dir = tempdir().expect("tempdir");
        let mut runtime = AppRuntime::new(dir.path().to_path_buf()).expect("runtime");
        runtime.mcp_endpoint_token = Some("secret".into());
        runtime.set_mcp_enabled(true).expect("enable");
        let _ = runtime.set_mcp_auto_approve_control(true);
        let (tx, rx) = mpsc::channel();
        runtime.mcp_begin_request_control("client-a".into(), tx);
        rx.recv().expect("reply").expect("granted");
        assert!(runtime.mcp.is_controlling());
        runtime.exit_mcp_control();
        assert!(!runtime.mcp.is_controlling());
    }

    #[test]
    fn request_control_waits_for_consent_and_accept_grants_it() {
        let dir = tempdir().expect("tempdir");
        let mut runtime = AppRuntime::new(dir.path().to_path_buf()).expect("runtime");
        runtime.mcp_endpoint_token = Some("secret".into());
        runtime.set_mcp_enabled(true).expect("enable");
        let (tx, rx) = mpsc::channel();
        runtime.mcp_begin_request_control("client-a".into(), tx);
        // Without auto-approve the worker must stay blocked until the user
        // answers: the Host projects the pending dialog and no control lock.
        assert!(runtime.mcp.consent_visible());
        assert!(!runtime.mcp.is_controlling());
        assert_eq!(runtime.mcp.controlling_client_id(), Some("client-a"));
        assert_eq!(runtime.mcp_status_kind(), "awaiting-consent");
        let projection = runtime.projection();
        assert!(projection.mcp_consent_visible);
        assert!(!projection.mcp_controlling);

        runtime.resolve_mcp_consent(McpConsentDecision::Accept {
            dont_ask_again: false,
        });
        rx.try_recv()
            .expect("request_control reply is sent on consent")
            .expect("control granted");
        assert!(!runtime.mcp.consent_visible());
        assert!(runtime.mcp.is_controlling());
        assert_eq!(runtime.mcp_status_kind(), "controlling");
        assert_eq!(runtime.mcp_control_state_label(), "controlling");
        let projection = runtime.projection();
        assert!(!projection.mcp_consent_visible);
        assert!(projection.mcp_controlling);
        // The default "Don't ask again" is unchecked, so the preference is not
        // silently persisted by granting once.
        assert!(!runtime.config_document.ui.mcp_auto_approve_control);
    }

    #[test]
    fn reject_consent_clears_lock_and_allows_a_new_request() {
        let dir = tempdir().expect("tempdir");
        let mut runtime = AppRuntime::new(dir.path().to_path_buf()).expect("runtime");
        runtime.mcp_endpoint_token = Some("secret".into());
        runtime.set_mcp_enabled(true).expect("enable");
        let (tx, rx) = mpsc::channel();
        runtime.mcp_begin_request_control("client-a".into(), tx);
        runtime.resolve_mcp_consent(McpConsentDecision::Reject);
        let error = rx
            .try_recv()
            .expect("request_control reply is sent on rejection")
            .expect_err("rejected");
        assert!(error.contains("denied"));
        assert!(!runtime.mcp.consent_visible());
        assert!(!runtime.mcp.is_controlling());
        assert_eq!(runtime.mcp_control_state_label(), "idle");
        let projection = runtime.projection();
        assert!(!projection.mcp_consent_visible);
        assert!(!projection.mcp_controlling);

        // A second request starts a fresh consent dialog (still safe default).
        let (tx, rx) = mpsc::channel();
        runtime.mcp_begin_request_control("client-b".into(), tx);
        assert!(runtime.mcp.consent_visible());
        runtime.resolve_mcp_consent(McpConsentDecision::Accept {
            dont_ask_again: true,
        });
        rx.try_recv().expect("second reply").expect("granted");
        assert!(runtime.mcp.is_controlling());
        assert_eq!(runtime.mcp.controlling_client_id(), Some("client-b"));
        assert!(runtime.config_document.ui.mcp_auto_approve_control);
    }

    #[test]
    fn dispatch_resolve_mcp_consent_reaches_host_state_machine() {
        use crate::host::runtime_dispatch::dispatch;

        let dir = tempdir().expect("tempdir");
        let mut runtime = AppRuntime::new(dir.path().to_path_buf()).expect("runtime");
        runtime.mcp_endpoint_token = Some("secret".into());
        runtime.set_mcp_enabled(true).expect("enable");
        let (tx, rx) = mpsc::channel();
        runtime.mcp_begin_request_control("client-a".into(), tx);

        // Reject through the exact Host UiCall the GPUI dialog emits.
        let rejected = dispatch(
            &mut runtime,
            "resolve_mcp_consent",
            serde_json::json!([false, false]),
        )
        .expect("reject dispatch");
        assert_eq!(rejected["mcp_consent_visible"], serde_json::json!(false));
        assert_eq!(rejected["mcp_controlling"], serde_json::json!(false));
        rx.try_recv().expect("reply").expect_err("rejected");
        assert!(!runtime.mcp.consent_visible());

        // Accept through the same call: Host projection flips to controlling.
        let (tx, rx) = mpsc::channel();
        runtime.mcp_begin_request_control("client-b".into(), tx);
        let accepted = dispatch(
            &mut runtime,
            "resolve_mcp_consent",
            serde_json::json!([true, false]),
        )
        .expect("accept dispatch");
        assert_eq!(accepted["mcp_consent_visible"], serde_json::json!(false));
        assert_eq!(accepted["mcp_controlling"], serde_json::json!(true));
        rx.try_recv().expect("reply").expect("granted");
        assert!(runtime.mcp.is_controlling());
    }

    #[test]
    fn stale_reject_does_not_drop_control_already_granted() {
        let dir = tempdir().expect("tempdir");
        let mut runtime = AppRuntime::new(dir.path().to_path_buf()).expect("runtime");
        runtime.mcp_endpoint_token = Some("secret".into());
        runtime.set_mcp_enabled(true).expect("enable");
        runtime.set_mcp_auto_approve_control(true).expect("auto");
        let (tx, rx) = mpsc::channel();
        runtime.mcp_begin_request_control("client-a".into(), tx);
        rx.try_recv().expect("reply").expect("granted");
        assert!(runtime.mcp.is_controlling());
        // A late/duplicate Reject (dialog already answered) must not release
        // the active control lock; only AwaitingConsent can be rejected.
        runtime.resolve_mcp_consent(McpConsentDecision::Reject);
        assert!(runtime.mcp.is_controlling());
        assert_eq!(runtime.mcp_status_kind(), "controlling");
        assert_eq!(runtime.mcp.controlling_client_id(), Some("client-a"));
    }

    #[test]
    fn list_saved_does_not_need_control() {
        let dir = tempdir().expect("tempdir");
        let mut runtime = AppRuntime::new(dir.path().to_path_buf()).expect("runtime");
        runtime.mcp_endpoint_token = Some("secret".into());
        runtime.set_mcp_enabled(true).expect("enable");
        let response = runtime.handle_mcp_ipc(IpcRequest {
            id: 3,
            method: METHOD_LIST_SAVED.to_owned(),
            params: serde_json::json!({}),
            token: "secret".into(),
            client_id: "client-a".into(),
        });
        assert!(response.error.is_none());
        assert!(matches!(
            response.result,
            Some(IpcResult::SavedSessions { .. })
        ));
    }

    #[test]
    fn get_mcp_info_returns_boundaries() {
        let dir = tempdir().expect("tempdir");
        let mut runtime = AppRuntime::new(dir.path().to_path_buf()).expect("runtime");
        runtime.mcp_endpoint_token = Some("secret".into());
        runtime.set_mcp_enabled(true).expect("enable");
        let response = runtime.handle_mcp_ipc(IpcRequest {
            id: 4,
            method: METHOD_GET_MCP_INFO.to_owned(),
            params: serde_json::json!({}),
            token: "secret".into(),
            client_id: "client-a".into(),
        });
        let Some(IpcResult::McpInfo {
            boundaries,
            host_config,
            ..
        }) = response.result
        else {
            panic!("expected mcp info");
        };
        assert!(boundaries.contains("Cannot"));
        assert!(host_config.contains("/mcp"));
        // The snippet advertises the endpoint configured in Settings (default
        // Local port 18765), never a hard-coded stale URL.
        assert!(host_config.contains("http://127.0.0.1:18765/mcp"));
        assert!(!host_config.contains("0.0.0.0"));
    }

    #[test]
    fn host_config_snippet_tracks_configured_port_and_listen_mode() {
        let dir = tempdir().expect("tempdir");
        let mut runtime = AppRuntime::new(dir.path().to_path_buf()).expect("runtime");
        runtime.mcp_endpoint_token = Some("secret".into());
        runtime.set_mcp_enabled(true).expect("enable");

        // Pull the host config through the real MCP `get_mcp_info` reply too.
        let info_host_config = |runtime: &mut AppRuntime| -> String {
            let response = runtime.handle_mcp_ipc(IpcRequest {
                id: 9,
                method: METHOD_GET_MCP_INFO.to_owned(),
                params: serde_json::json!({}),
                token: "secret".into(),
                client_id: "client-a".into(),
            });
            assert!(response.error.is_none());
            match response.result {
                Some(IpcResult::McpInfo { host_config, .. }) => host_config,
                other => panic!("expected McpInfo, got {other:?}"),
            }
        };

        // Default: Local 127.0.0.1, default port 18765.
        let default_snippet = runtime.projection().settings_mcp_host_config_text;
        assert!(default_snippet.contains("http://127.0.0.1:18765/mcp"));
        assert_eq!(info_host_config(&mut runtime), default_snippet);

        // Changing the port changes both the Settings projection and the MCP
        // client-facing snippet (and drops the stale 18765 URL).
        runtime.set_mcp_port(18766).expect("set port");
        let projection = runtime.projection();
        assert_eq!(projection.settings_mcp_port_text, "18766");
        assert!(projection
            .settings_mcp_host_config_text
            .contains("http://127.0.0.1:18766/mcp"));
        assert!(!projection.settings_mcp_host_config_text.contains("18765"));
        let local_18766 = info_host_config(&mut runtime);
        assert_eq!(local_18766, projection.settings_mcp_host_config_text);

        // LAN switches the advertised host to the configured listen address
        // (0.0.0.0, same as the Settings status line), keeping the new port.
        runtime.generate_mcp_api_key().expect("LAN key");
        runtime
            .set_mcp_listen_mode(McpListenMode::Lan)
            .expect("lan mode");
        let projection = runtime.projection();
        assert!(projection.settings_mcp_listen_lan);
        assert!(projection
            .settings_mcp_host_config_text
            .contains("http://0.0.0.0:18766/mcp"));
        assert!(!projection
            .settings_mcp_host_config_text
            .contains("127.0.0.1"));
        let lan_snippet = info_host_config(&mut runtime);
        assert_eq!(lan_snippet, projection.settings_mcp_host_config_text);
        let parsed: serde_json::Value =
            serde_json::from_str(&lan_snippet).expect("LAN snippet is valid JSON");
        assert_eq!(
            parsed["mcpServers"]["gterm"]["url"],
            "http://0.0.0.0:18766/mcp"
        );

        // Switching back to Local restores 127.0.0.1 with the same port.
        runtime
            .set_mcp_listen_mode(McpListenMode::Local)
            .expect("local mode");
        let projection = runtime.projection();
        assert!(!projection.settings_mcp_listen_lan);
        assert!(projection
            .settings_mcp_host_config_text
            .contains("http://127.0.0.1:18766/mcp"));
        assert_eq!(
            info_host_config(&mut runtime),
            projection.settings_mcp_host_config_text
        );
    }

    #[test]
    fn projection_status_kind_and_detail_track_listener_state() {
        let dir = tempdir().expect("tempdir");
        let mut runtime = AppRuntime::new(dir.path().to_path_buf()).expect("runtime");

        // Default: MCP off.
        assert_eq!(runtime.mcp_status_kind(), "disabled");
        assert_eq!(runtime.mcp_status_detail(), "");

        // Enabled, listener not up yet: the UI template shows "Starting".
        runtime.set_mcp_enabled(true).expect("enable");
        assert_eq!(runtime.mcp_status_kind(), "starting");

        // Ready / failed carry their detail to the UI template (host:port / reason).
        runtime.set_mcp_listener_status(McpListenerStatus::Ready { port: 6123 });
        assert_eq!(runtime.mcp_status_kind(), "ready");
        assert_eq!(runtime.mcp_status_detail(), "127.0.0.1:6123");

        runtime.set_mcp_listener_status(McpListenerStatus::Failed {
            message: "bind failed".to_owned(),
        });
        assert_eq!(runtime.mcp_status_kind(), "failed");
        assert_eq!(runtime.mcp_status_detail(), "bind failed");
    }

    #[test]
    fn listen_lan_allows_enable_without_api_key() {
        let dir = tempdir().expect("tempdir");
        let mut runtime = AppRuntime::new(dir.path().to_path_buf()).expect("runtime");
        runtime
            .set_mcp_listen_mode(McpListenMode::Lan)
            .expect("select LAN without key");
        assert_eq!(runtime.config_document.ui.mcp_listen, McpListenMode::Lan);
        runtime
            .set_mcp_enabled(true)
            .expect("enable LAN without key");
        runtime.generate_mcp_api_key().expect("generate key");
        assert!(!runtime.config_document.ui.mcp_api_key.is_empty());
        runtime.set_mcp_api_key("").expect("clear key while on LAN");
        assert!(runtime.config_document.ui.mcp_api_key.is_empty());
    }

    #[test]
    fn control_user_implies_view_and_view_off_clears_control() {
        let dir = tempdir().expect("tempdir");
        let mut runtime = AppRuntime::new(dir.path().to_path_buf()).expect("runtime");
        runtime
            .set_mcp_control_user_connections(true)
            .expect("control on");
        assert!(runtime.config_document.ui.mcp_control_user_connections);
        assert!(runtime.config_document.ui.mcp_view_user_connections);

        runtime
            .set_mcp_view_user_connections(false)
            .expect("view off");
        assert!(!runtime.config_document.ui.mcp_view_user_connections);
        assert!(!runtime.config_document.ui.mcp_control_user_connections);
    }

    #[test]
    fn user_tabs_hidden_until_view_enabled() {
        let dir = tempdir().expect("tempdir");
        let mut runtime = AppRuntime::new(dir.path().to_path_buf()).expect("runtime");
        let key = "sess-user".to_owned();
        let session = SessionRuntime::from_quick_connect(
            yshell_config::QuickConnectTarget {
                username: Some("u".into()),
                host: "example.test".into(),
                port: 22,
            },
            1,
        );
        runtime.sessions.insert(key.clone(), session);
        runtime
            .tabs
            .push(tabs::TabEntry::terminal("tab-user".into(), key));

        assert!(runtime.mcp_list_connected_sessions().is_empty());
        runtime
            .set_mcp_view_user_connections(true)
            .expect("view on");
        assert_eq!(runtime.mcp_list_connected_sessions().len(), 1);

        let key_ai = "sess-ai".to_owned();
        let session_ai = SessionRuntime::from_quick_connect(
            yshell_config::QuickConnectTarget {
                username: Some("u".into()),
                host: "ai.test".into(),
                port: 22,
            },
            1,
        );
        runtime.sessions.insert(key_ai.clone(), session_ai);
        runtime
            .tabs
            .push(tabs::TabEntry::terminal("tab-ai".into(), key_ai));
        runtime.mark_tab_ai_origin("tab-ai");
        runtime
            .set_mcp_view_user_connections(false)
            .expect("view off");
        let listed = runtime.mcp_list_connected_sessions();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].tab_id, "tab-ai");
    }

    #[test]
    fn connected_session_reports_password_blocker() {
        let dir = tempdir().expect("tempdir");
        let mut runtime = AppRuntime::new(dir.path().to_path_buf()).expect("runtime");
        let key = "sess-mcp-block".to_owned();
        let mut session = SessionRuntime::from_quick_connect(
            yshell_config::QuickConnectTarget {
                username: Some("alice".into()),
                host: "example.test".into(),
                port: 22,
            },
            1,
        );
        session.state = SessionState::Connecting;
        runtime.sessions.insert(key.clone(), session);
        runtime.tabs.push(tabs::TabEntry::terminal(
            "tab-mcp-block".into(),
            key.clone(),
        ));
        runtime.pending_password_prompt = Some(connection::PendingPasswordPrompt {
            profile_id: "p1".into(),
            host: "example.test".into(),
            port: 22,
            username: "alice".into(),
            auth_method: connection::PendingPasswordAuthMethod::Password,
            reuse_tab_id: Some("tab-mcp-block".into()),
            view_mode: crate::session_runtime::SessionViewMode::Terminal,
        });
        let info = runtime
            .mcp_connected_info_for_tab("tab-mcp-block")
            .expect("info");
        assert_eq!(info.blocker, "password");
    }

    #[test]
    fn output_modes_read_grid_lines() {
        let dir = tempdir().expect("tempdir");
        let mut runtime = AppRuntime::new(dir.path().to_path_buf()).expect("runtime");
        let key = "sess-mcp-out".to_owned();
        let mut session = SessionRuntime::from_quick_connect(
            yshell_config::QuickConnectTarget {
                username: Some("u".into()),
                host: "example.test".into(),
                port: 22,
            },
            1,
        );
        session.terminal_grid.resize(40, 4);
        for (row, text) in ["one", "two", "three", "four"].into_iter().enumerate() {
            for (col, ch) in text.chars().enumerate() {
                if let Some(cell) = session.terminal_grid.cells.get_mut(row * 40 + col) {
                    cell.grapheme = ch.to_string();
                }
            }
        }
        session.mcp_output_watermark = Some(1);
        runtime.sessions.insert(key.clone(), session);
        runtime
            .tabs
            .push(tabs::TabEntry::terminal("tab-mcp-out".into(), key.clone()));
        let last = runtime
            .mcp_read_terminal_output("tab-mcp-out", OutputMode::LastLine, None)
            .expect("last");
        assert_eq!(last, "four");
        let last_n = runtime
            .mcp_read_terminal_output("tab-mcp-out", OutputMode::LastN, Some(2))
            .expect("last_n");
        assert!(last_n.contains("three"));
        assert!(last_n.contains("four"));
        let since = runtime
            .mcp_read_terminal_output("tab-mcp-out", OutputMode::SinceInput, None)
            .expect("since");
        assert!(since.contains("two"));
        assert!(!since.starts_with("one"));
    }

    #[test]
    fn mcp_encode_ctrl_c() {
        let bytes =
            yshell_terminal::encode_named_key("ctrl+c", yshell_terminal::KeyMode::default())
                .expect("key");
        assert_eq!(bytes, b"\x03");
    }

    #[test]
    fn mcp_text_input_encodes_in_session_charset_and_rejects_unmappable() {
        let dir = tempdir().expect("tempdir");
        let mut runtime = AppRuntime::new(dir.path().to_path_buf()).expect("runtime");
        let key = "sess-gbk".to_owned();
        let mut session = SessionRuntime::from_quick_connect(
            yshell_config::QuickConnectTarget {
                username: Some("u".into()),
                host: "example.test".into(),
                port: 22,
            },
            1,
        );
        session.set_encoding(yshell_config::Encoding::Gbk);
        session.state = SessionState::Connected;
        runtime.sessions.insert(key.clone(), session);
        runtime
            .tabs
            .push(tabs::TabEntry::terminal("tab-gbk".into(), key.clone()));

        // Plain MCP text is encoded character by character in the target
        // session's GBK charset, not UTF-8, and no newline is added.
        let bytes = runtime
            .encode_mcp_text_input("tab-gbk", "中文")
            .expect("encode GBK text");
        assert_eq!(bytes, vec![0xD6, 0xD0, 0xCE, 0xC4]);

        // Unmappable characters reject the whole payload (nothing is sent) and
        // leave an explicit status + error.
        let error = runtime
            .encode_mcp_text_input("tab-gbk", "ok😀")
            .expect_err("emoji cannot be encoded in GBK");
        assert!(error.message.contains("GBK"), "{}", error.message);
        assert!(
            error.message.contains("not sent") || error.message.contains("nothing"),
            "{}",
            error.message
        );
        assert_eq!(runtime.status_kind, "terminal-input-unmappable");

        // Shift_JIS ("日本語") uses the newly selected session charset.
        runtime
            .sessions
            .get_mut(&key)
            .expect("session")
            .set_encoding(yshell_config::Encoding::ShiftJis);
        let bytes = runtime
            .encode_mcp_text_input("tab-gbk", "日本語")
            .expect("encode Shift_JIS text");
        assert_eq!(bytes, vec![0x93, 0xFA, 0x96, 0x7B, 0x8C, 0xEA]);

        let missing = runtime
            .encode_mcp_text_input("no-such-tab", "x")
            .expect_err("missing tab");
        assert!(
            missing.message.contains("was not found"),
            "{}",
            missing.message
        );
    }

    #[test]
    fn mcp_single_char_key_uses_session_encoding_and_named_keys_stay_raw() {
        let dir = tempdir().expect("tempdir");
        let mut runtime = AppRuntime::new(dir.path().to_path_buf()).expect("runtime");
        let key = "sess-key-charset".to_owned();
        let mut session = SessionRuntime::from_quick_connect(
            yshell_config::QuickConnectTarget {
                username: Some("u".into()),
                host: "example.test".into(),
                port: 22,
            },
            1,
        );
        session.set_encoding(yshell_config::Encoding::Gbk);
        session.state = SessionState::Connected;
        runtime.sessions.insert(key.clone(), session);
        runtime
            .tabs
            .push(tabs::TabEntry::terminal("tab-key".into(), key.clone()));

        // Single non-ASCII literal text is encoded in the session's GBK charset.
        let bytes = runtime
            .mcp_encode_key_input("tab-key", "中")
            .expect("GBK single-char key");
        assert_eq!(bytes, vec![0xD6, 0xD0]);

        // Printable Shift/Alt/Meta text specs mirror encode_named_key's text
        // semantics while using the session encoding for the character.
        assert_eq!(
            runtime
                .mcp_encode_key_input("tab-key", "shift+a")
                .expect("shift+a"),
            b"A".to_vec()
        );
        assert_eq!(
            runtime
                .mcp_encode_key_input("tab-key", "alt+中")
                .expect("alt+中"),
            vec![0x1b, 0xD6, 0xD0]
        );
        assert_eq!(
            runtime
                .mcp_encode_key_input("tab-key", "meta+中")
                .expect("meta+中"),
            vec![0x1b, 0xD6, 0xD0]
        );

        // Control/named keys keep their raw VT bytes.
        assert_eq!(
            runtime.mcp_encode_key_input("tab-key", "up").expect("up"),
            b"\x1b[A".to_vec()
        );
        assert_eq!(
            runtime
                .mcp_encode_key_input("tab-key", "enter")
                .expect("enter"),
            b"\r".to_vec()
        );
        assert_eq!(
            runtime
                .mcp_encode_key_input("tab-key", "ctrl+c")
                .expect("ctrl+c"),
            vec![0x03]
        );
        assert_eq!(
            runtime
                .mcp_encode_key_input("tab-key", "ctrl+alt+c")
                .expect("ctrl+alt+c"),
            vec![0x1b, 0x03]
        );

        // Unmappable single-char text rejects the whole key with a clear error +
        // status (nothing is sent), including through the public send_key path.
        let error = runtime
            .mcp_encode_key_input("tab-key", "😀")
            .expect_err("emoji cannot be encoded in GBK");
        assert!(error.message.contains("GBK"), "{}", error.message);
        assert!(
            error.message.contains("nothing was sent") || error.message.contains("not sent"),
            "{}",
            error.message
        );
        assert_eq!(runtime.status_kind, "terminal-input-unmappable");
        let error = runtime
            .mcp_send_terminal_key("tab-key", "alt+😀")
            .expect_err("emoji cannot be encoded in GBK");
        assert!(error.message.contains("GBK"), "{}", error.message);

        // Shift_JIS single-character text uses Shift_JIS bytes; named keys stay raw.
        runtime
            .sessions
            .get_mut(&key)
            .expect("session")
            .set_encoding(yshell_config::Encoding::ShiftJis);
        assert_eq!(
            runtime
                .mcp_encode_key_input("tab-key", "日")
                .expect("Shift_JIS 日"),
            vec![0x93, 0xFA]
        );
        assert_eq!(
            runtime
                .mcp_encode_key_input("tab-key", "語")
                .expect("Shift_JIS 語"),
            vec![0x8C, 0xEA]
        );
        assert_eq!(
            runtime
                .mcp_encode_key_input("tab-key", "shift+日")
                .expect("shift+日"),
            vec![0x93, 0xFA]
        );
        assert_eq!(
            runtime.mcp_encode_key_input("tab-key", "up").expect("up"),
            b"\x1b[A".to_vec()
        );
    }

    #[test]
    fn mcp_input_types_literal_text_without_enter_and_keys_submit_separately() {
        let (_dir, mut runtime) = mcp_runtime_with_control();
        let key = "sess-type".to_owned();
        let mut session = sftp_ssh_session();
        session.state = SessionState::Connected;
        let shell =
            yshell_test_support::TestShellSession::open(&session.ssh_config).expect("test shell");
        session.attach_shell_session(Box::new(shell));
        runtime
            .dispatcher
            .dispatch(SessionCommand::OpenSession {
                tab_id: yshell_core::TabId::new("tab-type"),
                session_id: session.session_id().clone(),
            })
            .expect("open session in dispatcher");
        runtime
            .dispatcher
            .dispatch(SessionCommand::SetSessionState {
                session_id: session.session_id().clone(),
                state: SessionState::Connected,
            })
            .expect("set connected state in dispatcher");
        runtime.sessions.insert(key.clone(), session);
        runtime
            .tabs
            .push(tabs::TabEntry::terminal("tab-type".into(), key.clone()));

        // session_input types literal text only: no Enter is appended.
        let typed = runtime.handle_mcp_ipc(IpcRequest {
            id: 1,
            method: METHOD_SESSION_INPUT.to_owned(),
            params: serde_json::json!({ "tab_id": "tab-type", "text": "ls" }),
            token: "secret".into(),
            client_id: "client-a".into(),
        });
        assert!(typed.error.is_none(), "unexpected error: {:?}", typed.error);
        let text = runtime.sessions.get(&key).expect("session").visible_text();
        assert!(text.contains("test-shell received input: ls"), "{text:?}");
        assert!(
            !text.contains("test-shell received input: ls\\r"),
            "session_input must not append Enter: {text:?}"
        );

        // Old callers asking for the removed auto-newline get a clear error.
        let legacy = runtime.handle_mcp_ipc(IpcRequest {
            id: 2,
            method: METHOD_SESSION_INPUT.to_owned(),
            params: serde_json::json!({
                "tab_id": "tab-type",
                "text": "ls",
                "append_newline": true
            }),
            token: "secret".into(),
            client_id: "client-a".into(),
        });
        let error = legacy.error.expect("append_newline rejected");
        assert_eq!(error.code, "invalid_arguments");
        assert!(
            error.message.contains("no longer supported"),
            "{}",
            error.message
        );

        // Control characters in text are rejected; keys go through send_key.
        let control_text = runtime.handle_mcp_ipc(IpcRequest {
            id: 3,
            method: METHOD_SESSION_INPUT.to_owned(),
            params: serde_json::json!({ "tab_id": "tab-type", "text": "ls\n" }),
            token: "secret".into(),
            client_id: "client-a".into(),
        });
        let error = control_text.error.expect("control text rejected");
        assert_eq!(error.code, "invalid_text");
        assert!(
            error.message.contains("session_send_key"),
            "{}",
            error.message
        );

        // The person-like sequence continues with a simulated Enter key.
        let key_resp = runtime.handle_mcp_ipc(IpcRequest {
            id: 4,
            method: METHOD_SESSION_SEND_KEY.to_owned(),
            params: serde_json::json!({ "tab_id": "tab-type", "key": "enter" }),
            token: "secret".into(),
            client_id: "client-a".into(),
        });
        assert!(
            key_resp.error.is_none(),
            "unexpected error: {:?}",
            key_resp.error
        );
        let text = runtime.sessions.get(&key).expect("session").visible_text();
        assert!(text.contains("test-shell received input: \\r"), "{text:?}");
        let info = runtime
            .mcp_connected_info_for_tab("tab-type")
            .expect("info");
        assert_eq!(info.blocker, "none");
        assert_eq!(info.state, "connected");
    }

    #[test]
    fn mcp_input_and_keys_require_connected_terminal_with_structured_error() {
        let (_dir, mut runtime) = mcp_runtime_with_control();

        let connecting_key = "sess-connecting".to_owned();
        let connecting = sftp_ssh_session();
        assert_eq!(connecting.state, SessionState::Connecting);
        runtime.sessions.insert(connecting_key.clone(), connecting);
        runtime.tabs.push(tabs::TabEntry::terminal(
            "tab-connecting".into(),
            connecting_key,
        ));

        let password_key = "sess-password".to_owned();
        let password = sftp_ssh_session();
        let password_host = password.ssh_config.host.clone();
        let password_port = password.ssh_config.port;
        let password_username = password.ssh_config.username().to_owned();
        runtime.sessions.insert(password_key.clone(), password);
        runtime.tabs.push(tabs::TabEntry::terminal(
            "tab-password".into(),
            password_key.clone(),
        ));
        runtime.pending_password_prompt = Some(connection::PendingPasswordPrompt {
            profile_id: "p-password".into(),
            host: password_host,
            port: password_port,
            username: password_username,
            auth_method: connection::PendingPasswordAuthMethod::Password,
            reuse_tab_id: Some("tab-password".into()),
            view_mode: crate::session_runtime::SessionViewMode::Terminal,
        });

        let disconnected_key = "sess-disconnected".to_owned();
        let mut disconnected = sftp_ssh_session();
        disconnected.state = SessionState::Disconnected;
        runtime
            .sessions
            .insert(disconnected_key.clone(), disconnected);
        runtime.tabs.push(tabs::TabEntry::terminal(
            "tab-disconnected".into(),
            disconnected_key,
        ));

        let cases = [
            ("tab-connecting", "connecting", "password"),
            ("tab-password", "connecting", "password"),
            ("tab-disconnected", "disconnected", "password"),
        ];
        for (index, (tab_id, expected_state, expected_blocker)) in cases.into_iter().enumerate() {
            for (method, params) in [
                (
                    METHOD_SESSION_INPUT,
                    serde_json::json!({ "tab_id": tab_id, "text": "echo hi" }),
                ),
                (
                    METHOD_SESSION_SEND_KEY,
                    serde_json::json!({ "tab_id": tab_id, "key": "enter" }),
                ),
            ] {
                let response = runtime.handle_mcp_ipc(IpcRequest {
                    id: 10 + index as u64,
                    method: method.to_owned(),
                    params,
                    token: "secret".into(),
                    client_id: "client-a".into(),
                });
                let error = response.error.expect("blocked input must error");
                assert_eq!(error.code, "not_connected", "tab={tab_id} method={method}");
                assert_eq!(error.state.as_deref(), Some(expected_state));
                assert_eq!(
                    error.blocker.as_deref(),
                    Some(expected_blocker),
                    "tab={tab_id} state={:?}",
                    error.state
                );
                assert_eq!(error.tab_id.as_deref(), Some(tab_id));
            }
        }
    }

    #[test]
    fn sftp_tools_reject_non_ssh_disconnected_and_unauthorized_tabs() {
        let (_dir, mut runtime) = mcp_runtime_with_control();

        // Control is required before anything else.
        runtime.exit_mcp_control();
        let no_control = runtime.handle_mcp_ipc(IpcRequest {
            id: 1,
            method: METHOD_SFTP_UPLOAD.to_owned(),
            params: serde_json::json!({
                "tab_id": "tab-local",
                "local_path": "C:/tmp/in.bin",
                "remote_path": "/tmp/in.bin"
            }),
            token: "secret".into(),
            client_id: "client-a".into(),
        });
        assert_eq!(
            no_control.error.expect("control required").code,
            "control_required"
        );
        let (tx, rx) = mpsc::channel();
        runtime.mcp_begin_request_control("client-a".into(), tx);
        rx.recv().expect("reply").expect("granted");

        let local_key = "sftp-local-session".to_owned();
        let mut local = sftp_ssh_session();
        local.state = SessionState::Connected;
        local.source = crate::session_runtime::SessionSource::Local;
        local.transport_kind = crate::session_runtime::TransportKind::Local;
        runtime.sessions.insert(local_key.clone(), local);
        runtime
            .tabs
            .push(tabs::TabEntry::terminal("sftp-tab-local".into(), local_key));

        let telnet_key = "sftp-telnet-session".to_owned();
        let mut telnet = sftp_ssh_session();
        telnet.state = SessionState::Connected;
        telnet.transport_kind = crate::session_runtime::TransportKind::Telnet;
        runtime.sessions.insert(telnet_key.clone(), telnet);
        runtime.tabs.push(tabs::TabEntry::terminal(
            "sftp-tab-telnet".into(),
            telnet_key,
        ));

        let serial_key = "sftp-serial-session".to_owned();
        let mut serial = sftp_ssh_session();
        serial.state = SessionState::Connected;
        serial.transport_kind = crate::session_runtime::TransportKind::Serial;
        runtime.sessions.insert(serial_key.clone(), serial);
        runtime.tabs.push(tabs::TabEntry::terminal(
            "sftp-tab-serial".into(),
            serial_key,
        ));

        let connecting_key = "sftp-connecting-session".to_owned();
        let connecting = sftp_ssh_session();
        runtime.sessions.insert(connecting_key.clone(), connecting);
        runtime.tabs.push(tabs::TabEntry::terminal(
            "sftp-tab-connecting".into(),
            connecting_key,
        ));

        for (index, (tab_id, expected_code, expected_state, expected_blocker)) in [
            (
                "sftp-tab-local",
                "unsupported_session",
                "connected",
                "local",
            ),
            (
                "sftp-tab-telnet",
                "unsupported_session",
                "connected",
                "telnet",
            ),
            (
                "sftp-tab-serial",
                "unsupported_session",
                "connected",
                "serial",
            ),
            (
                "sftp-tab-connecting",
                "not_connected",
                "connecting",
                "connecting",
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let cases = [
                (
                    METHOD_SFTP_UPLOAD,
                    serde_json::json!({
                        "tab_id": tab_id,
                        "local_path": "C:/tmp/in.bin",
                        "remote_path": "/tmp/in.bin"
                    }),
                ),
                (
                    METHOD_SFTP_DOWNLOAD,
                    serde_json::json!({
                        "tab_id": tab_id,
                        "remote_path": "/tmp/out.bin",
                        "local_path": "C:/tmp/out.bin"
                    }),
                ),
            ];
            for (method, params) in cases {
                let response = runtime.handle_mcp_ipc(IpcRequest {
                    id: 20 + index as u64,
                    method: method.to_owned(),
                    params,
                    token: "secret".into(),
                    client_id: "client-a".into(),
                });
                let error = response.error.expect("SFTP rejection");
                assert_eq!(error.code, expected_code, "tab={tab_id} method={method}");
                assert_eq!(error.state.as_deref(), Some(expected_state));
                assert_eq!(error.blocker.as_deref(), Some(expected_blocker));
                assert_eq!(error.tab_id.as_deref(), Some(tab_id));
            }
        }

        // Capability/permission checks come before the connection check.
        let connected_key = "sftp-connected-session".to_owned();
        let mut connected = sftp_ssh_session();
        connected.state = SessionState::Connected;
        runtime.sessions.insert(connected_key.clone(), connected);
        runtime.tabs.push(tabs::TabEntry::terminal(
            "sftp-tab-user".into(),
            connected_key,
        ));
        runtime
            .set_mcp_control_user_connections(false)
            .expect("control user connections off");
        let denied = runtime.handle_mcp_ipc(IpcRequest {
            id: 90,
            method: METHOD_SFTP_UPLOAD.to_owned(),
            params: serde_json::json!({
                "tab_id": "sftp-tab-user",
                "local_path": "C:/tmp/in.bin",
                "remote_path": "/tmp/in.bin"
            }),
            token: "secret".into(),
            client_id: "client-a".into(),
        });
        assert_eq!(denied.error.expect("denied").code, "user_connection_denied");
    }

    #[test]
    fn sftp_tools_queue_real_worker_jobs_without_claiming_completion() {
        let (_dir, mut runtime) = mcp_runtime_with_control();
        let file_dir = tempdir().expect("tempdir");
        let local_file = file_dir.path().join("upload.txt");
        fs::write(&local_file, b"hello sftp").expect("write local upload");

        let key = "sftp-queue-session".to_owned();
        let mut session = sftp_ssh_session();
        session.state = SessionState::Connected;
        runtime.sessions.insert(key.clone(), session);
        runtime
            .tabs
            .push(tabs::TabEntry::terminal("sftp-tab-queue".into(), key));

        let (job_tx, job_rx) = mpsc::channel::<crate::sftp_jobs::SftpJob>();
        runtime.sftp_jobs = Some(crate::sftp_jobs::SftpJobHandle::with_limiter(
            job_tx,
            std::sync::Arc::new(crate::sftp_jobs::TransferLimiter::new(1)),
        ));

        let upload = runtime.handle_mcp_ipc(IpcRequest {
            id: 1,
            method: METHOD_SFTP_UPLOAD.to_owned(),
            params: serde_json::json!({
                "tab_id": "sftp-tab-queue",
                "local_path": local_file.display().to_string(),
                "remote_path": "/home/u/upload.txt"
            }),
            token: "secret".into(),
            client_id: "client-a".into(),
        });
        assert!(
            upload.error.is_none(),
            "unexpected error: {:?}",
            upload.error
        );
        let Some(IpcResult::SftpTransfer {
            direction,
            transfer_id,
            status,
            local_path,
            remote_path,
            overwrite,
            policy,
            completed,
            ..
        }) = upload.result
        else {
            panic!("expected SftpTransfer result");
        };
        assert_eq!(direction, "upload");
        assert_eq!(status, "running");
        assert!(!completed);
        assert!(!overwrite);
        assert_eq!(policy, "skip");
        assert_eq!(local_path, local_file.display().to_string());
        assert_eq!(remote_path, "/home/u/upload.txt");
        let upload_job = job_rx.try_recv().expect("upload job queued");
        assert_eq!(upload_job.id, transfer_id);
        match upload_job.spec {
            SftpJobSpec::UploadFile {
                local,
                remote,
                options,
                ..
            } => {
                assert_eq!(local, local_file);
                assert_eq!(remote, "/home/u/upload.txt");
                assert_eq!(options.overwrite, OverwritePolicy::Skip);
                assert!(!options.follow_symlinks);
            }
            other => panic!("expected UploadFile spec, got {other:?}"),
        }

        let local_dest = file_dir.path().join("download.txt");
        let download = runtime.handle_mcp_ipc(IpcRequest {
            id: 2,
            method: METHOD_SFTP_DOWNLOAD.to_owned(),
            params: serde_json::json!({
                "tab_id": "sftp-tab-queue",
                "remote_path": "/home/u/remote.txt",
                "local_path": local_dest.display().to_string(),
                "overwrite": true
            }),
            token: "secret".into(),
            client_id: "client-a".into(),
        });
        assert!(
            download.error.is_none(),
            "unexpected error: {:?}",
            download.error
        );
        let Some(IpcResult::SftpTransfer {
            direction,
            transfer_id,
            status,
            overwrite,
            policy,
            completed,
            ..
        }) = download.result
        else {
            panic!("expected SftpTransfer result");
        };
        assert_eq!(direction, "download");
        assert_eq!(status, "running");
        assert!(!completed);
        assert!(overwrite);
        assert_eq!(policy, "overwrite");
        let download_job = job_rx.try_recv().expect("download job queued");
        assert_eq!(download_job.id, transfer_id);
        match download_job.spec {
            SftpJobSpec::DownloadFile {
                remote,
                local,
                options,
                ..
            } => {
                assert_eq!(remote, "/home/u/remote.txt");
                assert_eq!(local, local_dest);
                assert_eq!(options.overwrite, OverwritePolicy::Overwrite);
                assert!(!options.follow_symlinks);
            }
            other => panic!("expected DownloadFile spec, got {other:?}"),
        }
    }

    #[test]
    fn session_status_scroll_viewport_screenshot_and_decckm_key_work() {
        let dir = tempdir().expect("tempdir");
        let mut runtime = AppRuntime::new(dir.path().to_path_buf()).expect("runtime");
        runtime.mcp_endpoint_token = Some("secret".into());
        runtime.set_mcp_enabled(true).expect("enable");
        runtime.set_mcp_auto_approve_control(true).expect("auto");
        runtime
            .set_mcp_view_user_connections(true)
            .expect("view user connections");
        runtime
            .set_mcp_control_user_connections(true)
            .expect("control user connections");
        let (tx, rx) = mpsc::channel();
        runtime.mcp_begin_request_control("client-a".into(), tx);
        rx.recv().expect("reply").expect("granted");

        let key = "sess-tools".to_owned();
        let mut session = SessionRuntime::from_quick_connect(
            yshell_config::QuickConnectTarget {
                username: Some("u".into()),
                host: "example.test".into(),
                port: 22,
            },
            1,
        );
        session.state = SessionState::Connected;
        session.terminal_grid.resize(20, 2);
        let shell =
            yshell_test_support::TestShellSession::open(&session.ssh_config).expect("test shell");
        session.attach_shell_session(Box::new(shell));
        let _ = session.poll_shell_output();
        session.terminal_parser.advance(
            &mut session.terminal_grid,
            b"\x1b[2J\x1b[1;1Hline1\r\nline2\r\nline3\r\n\x1b[32mgreen\x1b[0m\x1b[?1h",
        );
        runtime
            .dispatcher
            .dispatch(SessionCommand::OpenSession {
                tab_id: yshell_core::TabId::new("tab-tools"),
                session_id: session.session_id().clone(),
            })
            .expect("open session in dispatcher");
        runtime
            .dispatcher
            .dispatch(SessionCommand::SetSessionState {
                session_id: session.session_id().clone(),
                state: SessionState::Connected,
            })
            .expect("set connected state in dispatcher");
        runtime.sessions.insert(key.clone(), session);
        runtime
            .tabs
            .push(tabs::TabEntry::terminal("tab-tools".into(), key.clone()));

        let status_resp = runtime.handle_mcp_ipc(IpcRequest {
            id: 1,
            method: METHOD_SESSION_STATUS.to_owned(),
            params: serde_json::json!({ "tab_id": "tab-tools" }),
            token: "secret".to_owned(),
            client_id: "client-a".to_owned(),
        });
        match status_resp.result {
            Some(IpcResult::SessionInfo { session }) => {
                assert_eq!(session.columns, 20);
                assert_eq!(session.rows, 2);
                assert!(session.scrollback_lines >= 2);
                assert!(session.cursor_visible);
                assert!(session.cursor_in_viewport);
                assert!(session.application_cursor);
            }
            other => panic!(
                "unexpected status response: {other:?} (error: {:?})",
                status_resp.error
            ),
        }

        let scroll_resp = runtime.handle_mcp_ipc(IpcRequest {
            id: 2,
            method: METHOD_SESSION_SCROLL.to_owned(),
            params: serde_json::json!({ "tab_id": "tab-tools", "delta": 2 }),
            token: "secret".to_owned(),
            client_id: "client-a".to_owned(),
        });
        match scroll_resp.result {
            Some(IpcResult::SessionScroll {
                viewport_offset, ..
            }) => assert_eq!(viewport_offset, 2),
            other => panic!(
                "unexpected scroll response: {other:?} (error: {:?})",
                scroll_resp.error
            ),
        }

        let scrolled_status_resp = runtime.handle_mcp_ipc(IpcRequest {
            id: 20,
            method: METHOD_SESSION_STATUS.to_owned(),
            params: serde_json::json!({ "tab_id": "tab-tools" }),
            token: "secret".to_owned(),
            client_id: "client-a".to_owned(),
        });
        match scrolled_status_resp.result {
            Some(IpcResult::SessionInfo { session }) => {
                assert!(session.cursor_visible);
                assert!(!session.cursor_in_viewport);
            }
            other => panic!(
                "unexpected scrolled status response: {other:?} (error: {:?})",
                scrolled_status_resp.error
            ),
        }

        let viewport = runtime
            .mcp_read_terminal_output("tab-tools", OutputMode::Viewport, None)
            .expect("viewport");
        assert!(viewport.contains("line1") || viewport.contains("line2"));

        let ansi_resp = runtime.handle_mcp_ipc(IpcRequest {
            id: 3,
            method: METHOD_SESSION_SCREENSHOT.to_owned(),
            params: serde_json::json!({ "tab_id": "tab-tools", "format": "ansi" }),
            token: "secret".to_owned(),
            client_id: "client-a".to_owned(),
        });
        match ansi_resp.result {
            Some(IpcResult::SessionScreenshotText {
                format,
                text,
                cursor_visible,
                cursor_in_viewport,
                ..
            }) => {
                assert_eq!(format, "ansi");
                assert!(!text.is_empty());
                assert!(cursor_visible);
                assert!(!cursor_in_viewport);
            }
            other => panic!(
                "unexpected ansi screenshot response: {other:?} (error: {:?})",
                ansi_resp.error
            ),
        }

        let png_resp = runtime.handle_mcp_ipc(IpcRequest {
            id: 4,
            method: METHOD_SESSION_SCREENSHOT.to_owned(),
            params: serde_json::json!({ "tab_id": "tab-tools", "format": "png" }),
            token: "secret".to_owned(),
            client_id: "client-a".to_owned(),
        });
        match png_resp.result {
            Some(IpcResult::SessionScreenshotImage {
                mime_type,
                data_base64,
                width,
                height,
                cursor_visible,
                cursor_in_viewport,
                ..
            }) => {
                assert_eq!(mime_type, "image/png");
                assert!(width > 0 && height > 0);
                assert!(cursor_visible);
                assert!(!cursor_in_viewport);
                let png = base64::engine::general_purpose::STANDARD
                    .decode(data_base64)
                    .expect("valid base64");
                assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
            }
            other => panic!(
                "unexpected png screenshot response: {other:?} (error: {:?})",
                png_resp.error
            ),
        }

        // Scroll back to bottom, then hide DECTCEM cursor (`?25l`): both flags false.
        let to_bottom_resp = runtime.handle_mcp_ipc(IpcRequest {
            id: 21,
            method: METHOD_SESSION_SCROLL.to_owned(),
            params: serde_json::json!({ "tab_id": "tab-tools", "to_bottom": true }),
            token: "secret".to_owned(),
            client_id: "client-a".to_owned(),
        });
        assert!(matches!(
            to_bottom_resp.result,
            Some(IpcResult::SessionScroll {
                viewport_offset: 0,
                ..
            })
        ));
        {
            let sess = runtime.sessions.get_mut(&key).expect("session");
            sess.terminal_parser
                .advance(&mut sess.terminal_grid, b"\x1b[?25l");
        }
        let hidden_status_resp = runtime.handle_mcp_ipc(IpcRequest {
            id: 22,
            method: METHOD_SESSION_STATUS.to_owned(),
            params: serde_json::json!({ "tab_id": "tab-tools" }),
            token: "secret".to_owned(),
            client_id: "client-a".to_owned(),
        });
        match hidden_status_resp.result {
            Some(IpcResult::SessionInfo { session }) => {
                assert!(!session.cursor_visible);
                assert!(!session.cursor_in_viewport);
            }
            other => panic!(
                "unexpected hidden cursor status response: {other:?} (error: {:?})",
                hidden_status_resp.error
            ),
        }
        {
            let sess = runtime.sessions.get_mut(&key).expect("session");
            sess.terminal_parser
                .advance(&mut sess.terminal_grid, b"\x1b[?25h");
        }

        // Application cursor mode (`?1h`) encodes "up" as SS3 `\x1bOA`.
        runtime
            .sessions
            .get_mut(&key)
            .expect("session")
            .terminal_grid
            .resize(80, 10);
        runtime
            .mcp_send_terminal_key("tab-tools", "up")
            .expect("send up");
        let after = runtime.sessions.get(&key).expect("session");
        let text = after.visible_text();
        assert!(
            text.contains("test-shell received input: A"),
            "expected SS3 DECCKM echo in visible text, got: {text:?}"
        );
    }

    #[test]
    fn output_modes_omit_trailing_blank_screen_rows() {
        let dir = tempdir().expect("tempdir");
        let mut runtime = AppRuntime::new(dir.path().to_path_buf()).expect("runtime");
        let key = "sess-blank-rows".to_owned();
        let mut session = SessionRuntime::from_quick_connect(
            yshell_config::QuickConnectTarget {
                username: Some("u".into()),
                host: "example.test".into(),
                port: 22,
            },
            1,
        );
        session.terminal_grid.resize(40, 24);
        for (row, text) in ["one", "two", "three"].into_iter().enumerate() {
            for (col, ch) in text.chars().enumerate() {
                if let Some(cell) = session.terminal_grid.cells.get_mut(row * 40 + col) {
                    cell.grapheme = ch.to_string();
                }
            }
        }
        session.mcp_output_watermark = Some(1);
        runtime.sessions.insert(key.clone(), session);
        runtime
            .tabs
            .push(tabs::TabEntry::terminal("tab-blank".into(), key.clone()));

        assert_eq!(
            runtime
                .mcp_read_terminal_output("tab-blank", OutputMode::Visible, None)
                .expect("visible"),
            "one\ntwo\nthree"
        );
        assert_eq!(
            runtime
                .mcp_read_terminal_output("tab-blank", OutputMode::Viewport, None)
                .expect("viewport"),
            "one\ntwo\nthree"
        );
        assert_eq!(
            runtime
                .mcp_read_terminal_output("tab-blank", OutputMode::LastLine, None)
                .expect("last_line"),
            "three"
        );
        assert_eq!(
            runtime
                .mcp_read_terminal_output("tab-blank", OutputMode::LastN, Some(2))
                .expect("last_n"),
            "two\nthree"
        );
        assert_eq!(
            runtime
                .mcp_read_terminal_output("tab-blank", OutputMode::SinceInput, None)
                .expect("since_input"),
            "two\nthree"
        );

        runtime
            .sessions
            .get_mut(&key)
            .expect("session")
            .mcp_output_watermark = Some(10);
        assert_eq!(
            runtime
                .mcp_read_terminal_output("tab-blank", OutputMode::SinceInput, None)
                .expect("since_input after content"),
            ""
        );
    }

    #[test]
    fn mcp_disconnect_last_tab_reopens_new_tab_instead_of_closing_window() {
        let dir = tempdir().expect("tempdir");
        let mut runtime = AppRuntime::new(dir.path().to_path_buf()).expect("runtime");
        runtime.mcp_endpoint_token = Some("secret".into());
        runtime.set_mcp_enabled(true).expect("enable");
        runtime.set_mcp_auto_approve_control(true).expect("auto");
        runtime
            .set_mcp_view_user_connections(true)
            .expect("view user connections");
        runtime
            .set_mcp_control_user_connections(true)
            .expect("control user connections");
        let (tx, rx) = mpsc::channel();
        runtime.mcp_begin_request_control("client-a".into(), tx);
        rx.recv().expect("reply").expect("granted");

        runtime.register_window(1);
        runtime.focused_window = Some(1);
        let key = "sess-last".to_owned();
        let mut session = SessionRuntime::from_quick_connect(
            yshell_config::QuickConnectTarget {
                username: Some("u".into()),
                host: "example.test".into(),
                port: 22,
            },
            1,
        );
        session.state = SessionState::Connected;
        // Real disconnect updates the core dispatcher state and releases the
        // live shell, so register the fixture session/tab like the app does.
        let shell =
            yshell_test_support::TestShellSession::open(&session.ssh_config).expect("test shell");
        session.attach_shell_session(Box::new(shell));
        runtime
            .dispatcher
            .dispatch(SessionCommand::OpenSession {
                tab_id: yshell_core::TabId::new("tab-only"),
                session_id: session.session_id().clone(),
            })
            .expect("open session in dispatcher");
        runtime
            .dispatcher
            .dispatch(SessionCommand::SetSessionState {
                session_id: session.session_id().clone(),
                state: SessionState::Connected,
            })
            .expect("set connected state in dispatcher");
        runtime.sessions.insert(key.clone(), session);
        runtime
            .tabs
            .push(tabs::TabEntry::terminal("tab-only".into(), key));
        if let Some(window) = runtime.windows.get_mut(&1) {
            window.tabs.push("tab-only".to_owned());
            window.active_tab = Some("tab-only".to_owned());
        }
        runtime.active_tab_id = Some("tab-only".to_owned());

        let resp = runtime.handle_mcp_ipc(IpcRequest {
            id: 99,
            method: METHOD_DISCONNECT_SESSION.to_owned(),
            params: serde_json::json!({ "tab_id": "tab-only", "close_tab": true }),
            token: "secret".to_owned(),
            client_id: "client-a".to_owned(),
        });
        assert!(resp.error.is_none(), "unexpected error: {:?}", resp.error);
        assert!(runtime.requested_window_close.is_none());
        assert_eq!(runtime.windows[&1].tabs.len(), 1);
        assert_ne!(runtime.windows[&1].tabs[0], "tab-only");
    }
}
