//! SFTP browsing: listing state, selection, sorting, breadcrumbs and remote-edit
//! lifecycle tracking.

use std::collections::BTreeSet;
use std::time::Duration;

use super::*;
use crate::{
    error::AppError,
    error::AppResult,
    local_fs::LocalRowData,
    sftp_jobs::{SftpControlMessage, SftpControlRequest},
    sftp_view::format_sftp_modified,
    sftp_view::format_sftp_permissions,
    sftp_view::format_sftp_permissions_octal,
    sftp_view::format_sftp_size,
    sftp_view::sftp_kind_text,
    sftp_view::split_file_name,
    sftp_view::visible_entries,
    sftp_view::FileRowData,
    sftp_view::SftpSortColumn,
};
use yshell_sftp::{DirectoryListing, FsEntry, FsEntryKind, RealSftpBackend, SftpClient};
use yshell_ssh::SshConnectionConfig;

/// UI-thread live SFTP client bound to one runtime session key.
pub(crate) struct LiveSftpClient {
    #[allow(dead_code)]
    pub(crate) session_key: String,
    pub(crate) client: SftpClient<RealSftpBackend>,
}

/// Per-SFTP-tab view state parked while another tab is focused.
///
/// The active tab is mirrored into the `AppRuntime::sftp_*`/`local_pane`
/// fields so the existing SFTP browsing/mutation code can keep operating on
/// one set of fields. Switching tabs parks the current snapshot here and
/// restores the next one.
#[derive(Debug, Clone)]
pub(crate) struct SftpTabState {
    pub(crate) path: String,
    pub(crate) listing: SftpListingState,
    pub(crate) entries: Vec<FsEntry>,
    pub(crate) selected_index: Option<usize>,
    pub(crate) sort_column: SftpSortColumn,
    pub(crate) sort_ascending: bool,
    pub(crate) show_hidden: bool,
    pub(crate) selection: BTreeSet<String>,
    pub(crate) selection_anchor: Option<String>,
    pub(crate) session: SftpSessionLifecycle,
    pub(crate) listing_pending: bool,
    pub(crate) remote_edit_session: Option<RemoteEditSession>,
    pub(crate) local: LocalPaneState,
    /// Left local / right remote split ratio (0..1). Default 0.5, not
    /// persisted and not shared between tabs.
    pub(crate) column_ratio: f32,
    /// Whether this tab's remote pane still follows the terminal's reported
    /// working directory. Cleared for good once the user navigates manually.
    pub(crate) cwd_follow_enabled: bool,
    /// Last terminal cwd this tab adopted (or tried to adopt). `None` until a
    /// report has been seen.
    pub(crate) cwd_follow_last: Option<String>,
}

impl AppRuntime {
    /// Whether `tab_id` is currently a legacy SFTP tab (D40 removes SFTP tabs).
    pub(crate) fn is_sftp_tab(&self, tab_id: &str) -> bool {
        self.tab_index(tab_id)
            .is_some_and(|index| self.tabs[index].is_sftp())
    }

    /// Whether `tab_id` is a remote SSH tab that can drive the SFTP Dock panel.
    pub(crate) fn tab_supports_sftp(&self, tab_id: &str) -> bool {
        let Some(session_key) = self.sftp_tab_session_key(tab_id) else {
            return false;
        };
        self.sessions.get(&session_key).is_some_and(|runtime| {
            !runtime.is_local()
                && !matches!(
                    &runtime.source,
                    crate::session_runtime::SessionSource::Provider { .. }
                )
        })
    }

    /// Whether `tab_id` owns a live SFTP view right now (either legacy SFTP tab or D40 SFTP Dock open on an SSH tab).
    pub(crate) fn sftp_dock_linked_for(&self, tab_id: &str) -> bool {
        self.is_sftp_tab(tab_id)
            || (self.panel_visible(yshell_config::PanelId::Sftp) && self.tab_supports_sftp(tab_id))
    }

    fn sftp_tab_session_key(&self, tab_id: &str) -> Option<String> {
        self.tab_index(tab_id)
            .and_then(|index| self.tabs[index].session_id().map(str::to_owned))
    }

    /// Settings → SFTP 的「显示隐藏文件」默认值；新 SFTP 会话状态继承它。
    pub(crate) fn default_sftp_show_hidden(&self) -> bool {
        self.config_document.sftp.show_hidden
    }

    /// Creates the parked state for a tab's SFTP view (local listing included).
    fn fresh_sftp_tab_state(&self, tab_id: &str) -> SftpTabState {
        let session_key = self.sftp_tab_session_key(tab_id);
        let session = match &session_key {
            Some(key) => {
                let connected = self
                    .sessions
                    .get(key)
                    .is_some_and(|runtime| runtime.state == yshell_core::SessionState::Connected);
                if connected {
                    SftpSessionLifecycle::Ready {
                        session_key: key.clone(),
                    }
                } else {
                    SftpSessionLifecycle::Disconnected {
                        session_key: Some(key.clone()),
                    }
                }
            }
            None => SftpSessionLifecycle::Disconnected { session_key: None },
        };
        let mut local = LocalPaneState {
            dir: self.default_local_dir.clone(),
            ..LocalPaneState::default()
        };
        match crate::local_fs::list_pane(&local.dir, crate::local_fs::LocalPaneOptions::default()) {
            Ok(listing) => {
                local.listing = Some(listing);
                local.error = None;
            }
            Err(error) => {
                local.error = Some(error);
            }
        }
        SftpTabState {
            path: DEFAULT_SFTP_PATH.to_owned(),
            listing: SftpListingState::ConnectReal,
            entries: Vec::new(),
            selected_index: None,
            sort_column: SftpSortColumn::Name,
            sort_ascending: true,
            show_hidden: self.default_sftp_show_hidden(),
            selection: BTreeSet::new(),
            selection_anchor: None,
            session,
            listing_pending: false,
            remote_edit_session: None,
            local,
            column_ratio: 0.5,
            cwd_follow_enabled: true,
            cwd_follow_last: None,
        }
    }

    /// Ensures a parked state exists for `tab_id` (does not restore it).
    pub(crate) fn ensure_sftp_tab_state(&mut self, tab_id: &str) {
        if self.sftp_tab_states.contains_key(tab_id) {
            return;
        }
        let state = self.fresh_sftp_tab_state(tab_id);
        self.sftp_tab_states.insert(tab_id.to_owned(), state);
    }

    pub(crate) fn capture_live_sftp_state(&self) -> SftpTabState {
        SftpTabState {
            path: self.sftp_path.clone(),
            listing: self.sftp_listing.clone(),
            entries: self.sftp_entries.clone(),
            selected_index: self.sftp_selected_index,
            sort_column: self.sftp_sort_column,
            sort_ascending: self.sftp_sort_ascending,
            show_hidden: self.sftp_show_hidden,
            selection: self.sftp_selection.clone(),
            selection_anchor: self.sftp_selection_anchor.clone(),
            session: self.sftp_session.clone(),
            listing_pending: self.sftp_listing_pending,
            remote_edit_session: self.remote_edit_session.clone(),
            local: self.local_pane.clone(),
            column_ratio: self.sftp_column_ratio,
            cwd_follow_enabled: self.sftp_cwd_follow_enabled,
            cwd_follow_last: self.sftp_cwd_follow_last.clone(),
        }
    }

    fn apply_sftp_tab_state(&mut self, state: &SftpTabState) {
        self.sftp_column_ratio = state.column_ratio;
        self.sftp_path = state.path.clone();
        self.sftp_listing = state.listing.clone();
        self.sftp_entries = state.entries.clone();
        self.sftp_selected_index = state.selected_index;
        self.sftp_sort_column = state.sort_column;
        self.sftp_sort_ascending = state.sort_ascending;
        self.sftp_show_hidden = state.show_hidden;
        self.sftp_selection = state.selection.clone();
        self.sftp_selection_anchor = state.selection_anchor.clone();
        self.sftp_session = state.session.clone();
        self.sftp_listing_pending = state.listing_pending;
        self.remote_edit_session = state.remote_edit_session.clone();
        self.local_pane = state.local.clone();
        self.sftp_cwd_follow_enabled = state.cwd_follow_enabled;
        self.sftp_cwd_follow_last = state.cwd_follow_last.clone();
    }

    /// Parks the currently-live tab's SFTP mirrors into `sftp_tab_states`.
    ///
    /// Uses `sftp_live_tab_id` instead of `active_tab_id` so unlinked/hidden
    /// mirrors can never overwrite another tab's parked SFTP state.
    pub(crate) fn park_active_sftp_tab(&mut self) {
        let Some(tab_id) = self.sftp_live_tab_id.clone() else {
            return;
        };
        if !self.sftp_tab_states.contains_key(&tab_id) {
            return;
        }
        if !self.is_sftp_tab(&tab_id) && !self.tab_supports_sftp(&tab_id) {
            return;
        }
        let state = self.capture_live_sftp_state();
        self.sftp_tab_states.insert(tab_id, state);
    }

    /// Restores a parked tab's SFTP state into the live mirrors.
    pub(crate) fn restore_sftp_tab(&mut self, tab_id: &str) -> bool {
        let Some(state) = self.sftp_tab_states.get(tab_id).cloned() else {
            return false;
        };
        self.apply_sftp_tab_state(&state);
        self.sftp_live_tab_id = Some(tab_id.to_owned());
        true
    }

    fn clear_unlinked_sftp_mirrors(&mut self) {
        self.sftp_live_tab_id = None;
        self.sftp_session = SftpSessionLifecycle::Disconnected { session_key: None };
        self.sftp_listing = SftpListingState::RefreshNeedsSession;
        self.sftp_entries.clear();
        self.sftp_selected_index = None;
        self.sftp_selection.clear();
        self.sftp_selection_anchor = None;
        self.sftp_listing_pending = false;
    }

    /// Called when the SFTP Dock panel transitions between visible and hidden.
    pub(crate) fn on_sftp_dock_visibility_changed(&mut self, visible: bool) {
        if visible {
            self.refresh_active_view_mirrors();
        } else {
            self.park_active_sftp_tab();
            self.sftp_live_tab_id = None;
            self.sftp_listing_pending = false;
        }
    }

    /// Terminal right-click "Transfer Files" / `Ctrl+Shift+S` / Session > File Transfer:
    /// toggles the SFTP Dock panel (default `BottomLeft`), auto-linking to the active SSH tab.
    pub fn toggle_sftp_panel(&mut self) -> AppResult<AppProjection> {
        self.toggle_panel_visible(yshell_config::PanelId::Sftp)
    }

    /// After `active_tab_id` or SFTP Dock visibility changes, auto-link and load
    /// the active SSH terminal's SFTP view when the SFTP Dock panel is visible.
    pub(crate) fn refresh_active_view_mirrors(&mut self) {
        let Some(tab_id) = self.active_tab_id.clone() else {
            self.park_active_sftp_tab();
            self.clear_unlinked_sftp_mirrors();
            return;
        };
        if self.sftp_dock_linked_for(&tab_id) {
            if self.sftp_live_tab_id.as_deref() != Some(tab_id.as_str()) {
                self.park_active_sftp_tab();
                self.ensure_sftp_tab_state(&tab_id);
                self.restore_sftp_tab(&tab_id);
            }
            // Follow the terminal's reported cwd before the first listing is
            // queued, so opening the dock lands on the shell's directory
            // instead of flashing the default root first.
            self.sync_sftp_cwd_follow();
            if let Some(session_key) = self.sftp_tab_session_key(&tab_id) {
                let _ = self.sync_sftp_lifecycle_for_session(&session_key, false);
                let connected = self
                    .sessions
                    .get(&session_key)
                    .is_some_and(|runtime| runtime.state == yshell_core::SessionState::Connected);
                if connected
                    && matches!(
                        self.sftp_listing,
                        SftpListingState::ConnectReal
                            | SftpListingState::SyncDisconnected
                            | SftpListingState::RefreshNeedsSession
                    )
                {
                    self.sftp_listing = SftpListingState::ConnectReal;
                    self.sftp_listing_pending = true;
                    if self.sftp_control_handle().is_some() {
                        self.submit_pending_sftp_listing();
                    }
                }
            }
        } else {
            self.park_active_sftp_tab();
            self.clear_unlinked_sftp_mirrors();
            if self.tab_supports_sftp(&tab_id) {
                if let Some(session_key) = self.sftp_tab_session_key(&tab_id) {
                    let _ = self.sync_sftp_lifecycle_for_session(&session_key, false);
                }
            }
        }
    }

    /// Whether the SFTP view is still allowed to follow the terminal's cwd.
    ///
    /// Manual navigation (path bar, `..`, entry activation) calls
    /// [`Self::stop_sftp_cwd_follow`]; a view that was moved by hand is never
    /// pulled back by a later shell report.
    fn stop_sftp_cwd_follow(&mut self) {
        self.sftp_cwd_follow_enabled = false;
    }

    /// Follows the focused SSH terminal's reported working directory while the
    /// SFTP view is linked to it and the user has not navigated manually.
    ///
    /// A report is only adopted when the remote pane is still at the default
    /// directory or at the previously adopted cwd; otherwise the user has
    /// moved away and following stops for this tab. Returns `true` when the
    /// SFTP path was changed (a listing was queued or loaded).
    pub(crate) fn sync_sftp_cwd_follow(&mut self) -> bool {
        if !self.sftp_cwd_follow_enabled {
            return false;
        }
        let Some(tab_id) = self.active_tab_id.clone() else {
            return false;
        };
        if self.sftp_live_tab_id.as_deref() != Some(tab_id.as_str()) {
            return false;
        }
        let Some(session_key) = self.sftp_tab_session_key(&tab_id) else {
            return false;
        };
        if self.active_session_id.as_deref() != Some(session_key.as_str()) {
            return false;
        }
        let cwd = {
            let Some(runtime) = self.sessions.get(&session_key) else {
                return false;
            };
            if runtime.state != yshell_core::SessionState::Connected || runtime.is_local() {
                return false;
            }
            let Some(cwd) = runtime.reported_cwd() else {
                return false;
            };
            cwd.to_owned()
        };
        // Only absolute paths that the remote pane can represent are usable.
        let Some(target) = sftp_follow_target(&cwd) else {
            return false;
        };
        if self.sftp_cwd_follow_last.as_deref() == Some(target.as_str()) {
            return false;
        }
        let still_following = self.sftp_cwd_follow_last.is_none()
            || self.sftp_path == DEFAULT_SFTP_PATH
            || self.sftp_cwd_follow_last.as_deref() == Some(self.sftp_path.as_str());
        if !still_following {
            // The user navigated somewhere else: never steal the view again.
            self.stop_sftp_cwd_follow();
            self.park_active_sftp_tab();
            return false;
        }
        self.sftp_cwd_follow_last = Some(target.clone());
        self.sftp_path = target;
        // Show the loading state instead of the previous directory's rows;
        // also lets a re-activated tab re-queue the listing if this one was
        // lost while the dock was hidden.
        self.sftp_listing = SftpListingState::ConnectReal;
        let _ = self.refresh_active_sftp_listing();
        self.park_active_sftp_tab();
        true
    }

    /// Drops the parked state and live client when a tab closes.
    pub(crate) fn drop_sftp_tab_state(&mut self, tab_id: &str) {
        self.sftp_tab_states.remove(tab_id);
        if self.sftp_live_tab_id.as_deref() == Some(tab_id) {
            self.sftp_live_tab_id = None;
        }
        if let Some(session_key) = self.sftp_tab_session_key(tab_id) {
            self.drop_sftp_live_client_for(&session_key);
        }
    }

    /// Sets the per-tab local/remote ratio (0.2..0.8).
    pub fn set_sftp_column_ratio(&mut self, ratio: f32) -> AppProjection {
        let clamped = ratio.clamp(0.2, 0.8);
        self.sftp_column_ratio = clamped;
        if let Some(tab_id) = self.active_tab_id.clone() {
            if let Some(state) = self.sftp_tab_states.get_mut(&tab_id) {
                state.column_ratio = clamped;
            }
        }
        self.projection()
    }

    /// Marks a tab's SFTP state connected. When the SFTP Dock is visible on this
    /// tab, immediately syncs and queues directory loading.
    pub(crate) fn mark_sftp_tab_connected(&mut self, tab_id: &str, session_key: &str) {
        if self.active_tab_id.as_deref() == Some(tab_id) && self.sftp_dock_linked_for(tab_id) {
            self.ensure_sftp_tab_state(tab_id);
            if self.sftp_live_tab_id.as_deref() != Some(tab_id) {
                self.restore_sftp_tab(tab_id);
            }
            // The shell may have reported its cwd before the SFTP dock was
            // linked (or during reconnect); adopt it before listing.
            self.sync_sftp_cwd_follow();
            if matches!(
                self.sftp_listing,
                SftpListingState::SyncDisconnected
                    | SftpListingState::RefreshNeedsSession
                    | SftpListingState::ConnectReal
            ) {
                self.sftp_listing = SftpListingState::ConnectReal;
            }
            if self.sftp_control_handle().is_some() {
                let _ = self.sync_sftp_lifecycle_for_session(session_key, false);
                self.sftp_listing_pending = true;
                self.submit_pending_sftp_listing();
            } else {
                let _ = self.sync_sftp_lifecycle_for_session(session_key, true);
            }
            self.park_active_sftp_tab();
            return;
        }
        if self.active_tab_id.as_deref() == Some(tab_id) {
            let _ = self.sync_sftp_lifecycle_for_session(session_key, false);
        }
        if let Some(state) = self.sftp_tab_states.get_mut(tab_id) {
            state.session = SftpSessionLifecycle::Ready {
                session_key: session_key.to_owned(),
            };
            state.listing_pending = true;
            if matches!(
                state.listing,
                SftpListingState::SyncDisconnected
                    | SftpListingState::RefreshNeedsSession
                    | SftpListingState::ConnectReal
            ) {
                state.listing = SftpListingState::ConnectReal;
            }
        }
    }

    pub(crate) fn sftp_tab_id_for_session(&self, session_key: &str) -> Option<String> {
        self.tabs
            .iter()
            .find(|tab| tab.session_id() == Some(session_key))
            .map(|tab| tab.tab_id.clone())
    }

    /// Marks an SFTP tab disconnected/failed in its parked state.
    pub(crate) fn mark_sftp_tab_disconnected(&mut self, session_key: &str) {
        let Some(tab_id) = self.sftp_tab_id_for_session(session_key) else {
            return;
        };
        if self.active_tab_id.as_deref() == Some(tab_id.as_str()) {
            self.sftp_session = SftpSessionLifecycle::Disconnected {
                session_key: Some(session_key.to_owned()),
            };
            self.sftp_listing = SftpListingState::SyncDisconnected;
            self.park_active_sftp_tab();
        } else if let Some(state) = self.sftp_tab_states.get_mut(&tab_id) {
            state.session = SftpSessionLifecycle::Disconnected {
                session_key: Some(session_key.to_owned()),
            };
            state.listing = SftpListingState::SyncDisconnected;
            state.listing_pending = false;
        }
    }

    /// Drop every parked SFTP TCP/SSH session (backend switch / hard reset).
    #[allow(dead_code)]
    pub(crate) fn drop_sftp_live_client(&mut self) {
        self.sftp_live.clear();
    }

    /// Drop the live client for one session (disconnect / transport failure).
    pub(crate) fn drop_sftp_live_client_for(&mut self, session_key: &str) {
        self.sftp_live.remove(session_key);
        // The off-thread probe/listing worker keeps its own cached connections;
        // release them too so closed sessions do not leak SSH connections.
        self.close_sftp_control_session(session_key);
    }

    /// Tells the off-thread control worker to drop its cached connections for a
    /// session that closed or lost its transport.
    fn close_sftp_control_session(&mut self, session_key: &str) {
        if let Some(handle) = self.sftp_control_handle() {
            let _ = handle.submit(SftpControlRequest::CloseSession {
                session_key: session_key.to_owned(),
            });
        }
    }

    /// Reuse or create the live SFTP client for `session_key`.
    ///
    /// Clients stay in `sftp_live` across tab switches so revisiting a connected
    /// session does not redo TCP+SSH+auth on the UI thread.
    pub(crate) fn sftp_live_client_mut(
        &mut self,
        session_key: &str,
    ) -> AppResult<&mut SftpClient<RealSftpBackend>> {
        // TAB-4：本地终端没有 SSH/SFTP 后端；任何误入的 SFTP 操作直接失败。
        if self
            .sessions
            .get(session_key)
            .is_some_and(|runtime| runtime.is_local())
        {
            return Err(AppError::new(
                "SFTP is unavailable for local terminal sessions",
            ));
        }
        if !self.sftp_live.contains_key(session_key) {
            let (transport, ssh_config) = {
                let runtime = self
                    .sessions
                    .get(session_key)
                    .ok_or_else(|| AppError::new("active runtime session is missing"))?;
                (
                    runtime.transport.clone(),
                    self.effective_ssh_config(&runtime.ssh_config),
                )
            };
            let client = match transport {
                Some(transport) => SftpClient::with_shared_transport(transport),
                // Test/legacy path: no app-owned transport (unit tests or a
                // session that was never connected). Opening a fresh SSH
                // connection keeps the existing behavior.
                None => SftpClient::with_real_backend(ssh_config),
            };
            self.sftp_live.insert(
                session_key.to_owned(),
                LiveSftpClient {
                    session_key: session_key.to_owned(),
                    client,
                },
            );
        }
        self.sftp_live
            .get_mut(session_key)
            .map(|live| &mut live.client)
            .ok_or_else(|| AppError::new("SFTP live client missing after ensure"))
    }

    /// Drain a deferred listing requested by tab activation (non-blocking switch).
    pub fn drain_pending_sftp_listing(&mut self) -> Option<AppProjection> {
        if !self.sftp_listing_pending {
            return None;
        }
        self.sftp_listing_pending = false;
        match self.refresh_active_sftp_listing() {
            Ok(projection) => Some(projection),
            Err(error) => {
                tracing::warn!(
                    target: "yshell::app",
                    "deferred SFTP listing after tab switch failed: {error}"
                );
                None
            }
        }
    }

    pub fn refresh_active_sftp_listing(&mut self) -> AppResult<AppProjection> {
        let Some(session_key) = self.active_session_id.clone() else {
            self.sftp_session = SftpSessionLifecycle::Disconnected { session_key: None };
            self.sftp_listing = SftpListingState::RefreshNeedsSession;
            let text = self.sftp_session.legacy_status_text();
            self.set_status_kind("sftp-disconnected", text, String::new(), String::new());
            return Ok(self.projection());
        };
        if self.sftp_control_handle().is_some() {
            // Remote Host path: user navigation must not block the Host tick.
            // Queue the listing on the control worker and apply the result on a
            // later tick (`pump_sftp_control`); stale results are dropped by
            // session/tab/path.
            self.submit_sftp_listing_now(&session_key);
            return Ok(self.projection());
        }
        let status_text = self.sync_sftp_lifecycle_for_session(&session_key, true);
        self.record_sftp_refresh_status(status_text);
        Ok(self.projection())
    }

    /// Queues an immediate directory listing (user navigation) on the SFTP
    /// control worker, falling back to the synchronous path when the worker is
    /// gone.
    fn submit_sftp_listing_now(&mut self, session_key: &str) {
        let Some(control) = self.sftp_control_handle() else {
            return;
        };
        let Some(tab_id) = self.active_tab_id.clone() else {
            return;
        };
        let path = self.sftp_path.clone();
        let config = match self.plan_sftp_listing(session_key, true) {
            SftpListingPlan::Resolved(text) => {
                self.record_sftp_refresh_status(text);
                return;
            }
            SftpListingPlan::Remote(config) => *config,
        };
        // Plugin-backed sessions already hold an authenticated transport with
        // the provider key/proxy resolved; reuse it instead of dialing again.
        let transport = if config.uses_plugin_provider() {
            self.sessions
                .get(session_key)
                .and_then(|runtime| runtime.transport.clone())
        } else {
            None
        };
        if control.listing_in_flight_for(session_key, &tab_id, &path) {
            return;
        }
        if control.submit(SftpControlRequest::ListDir {
            session_key: session_key.to_owned(),
            tab_id,
            config,
            transport,
            path,
        }) {
            self.sftp_listing_pending = false;
        } else {
            // Worker gone mid-flight: keep the old synchronous behaviour so the
            // UI still gets an answer.
            let status_text = self.sync_sftp_lifecycle_for_session(session_key, true);
            self.record_sftp_refresh_status(status_text);
        }
    }

    pub(crate) fn record_sftp_refresh_status(&mut self, text: String) {
        // A remote-edit save queues a listing refresh; when that listing
        // completes it must not overwrite the fresh `sftp-remote-edit-saved`
        // confirmation with generic `sftp-ready` text. The GPUI save-pending
        // guard keys off that confirmation (BUG-A3). Navigating again after
        // the save is allowed to update the status normally once remote edit
        // is canceled / inactive.
        if self.remote_edit_session.is_some() && self.status_kind == "sftp-remote-edit-saved" {
            return;
        }
        let ready = matches!(self.sftp_session, SftpSessionLifecycle::Ready { .. });
        let failed = matches!(self.sftp_session, SftpSessionLifecycle::Failed { .. });
        if ready {
            let path = self.sftp_path.clone();
            let count = self.sftp_entries.len().to_string();
            self.set_status_kind("sftp-ready", text, path, count);
        } else if failed {
            let session_key = self.sftp_session.status_session_key().to_owned();
            let reason = self.sftp_session.status_detail().to_owned();
            self.set_status_kind("sftp-failed", text, session_key, reason);
        } else {
            let session_key = self.sftp_session.status_session_key().to_owned();
            self.set_status_kind("sftp-disconnected", text, session_key, String::new());
        }
    }

    pub fn open_sftp_path(&mut self, path: &str) -> AppResult<AppProjection> {
        let path = normalize_remote_path(path)?;
        self.stop_sftp_cwd_follow();
        self.sftp_path = path;
        self.refresh_active_sftp_listing()
    }

    pub fn open_sftp_parent(&mut self) -> AppResult<AppProjection> {
        self.stop_sftp_cwd_follow();
        self.sftp_path = parent_remote_path(&self.sftp_path);
        self.refresh_active_sftp_listing()
    }

    pub fn select_sftp_entry(&mut self, index: i32) -> AppProjection {
        self.select_sftp_row(index, false, false)
    }

    /// Multi-select click on the remote list: `ctrl` toggles, `shift` extends
    /// the range from the anchor (both mirror the local pane's semantics).
    pub fn select_sftp_row(&mut self, index: i32, ctrl: bool, shift: bool) -> AppProjection {
        // 记住修饰键：随后的拖动按资源管理器语义决定复制/移动。
        self.drag_ctrl = ctrl;
        self.drag_shift = shift;
        // A negative index is the "clear selection" signal used by the context
        // menu's blank-area path.
        if index < 0 {
            self.sftp_selected_index = None;
            self.sftp_selection.clear();
            self.sftp_selection_anchor = None;
            return self.projection();
        }
        let offset = i32::try_from(self.sftp_row_offset()).unwrap_or(0);
        // The synthetic `..` row is navigation, not an operation target: it
        // clears the selection instead of adding one (same as the local pane).
        if index < offset {
            self.sftp_selected_index = None;
            self.sftp_selection.clear();
            self.sftp_selection_anchor = None;
            return self.projection();
        }
        let visible = self.visible_sftp_entries();
        let Ok(row_index) = usize::try_from(index - offset) else {
            return self.projection();
        };
        let Some(entry) = visible.get(row_index).cloned() else {
            return self.projection();
        };
        self.sftp_selected_index = Some(row_index + offset as usize);
        let path = entry.path.clone();
        if shift {
            if let Some(anchor) = self.sftp_selection_anchor.clone() {
                let range = remote_entry_range(&visible, &anchor, &path);
                self.sftp_selection = range.into_iter().collect();
            } else {
                self.sftp_selection.clear();
                self.sftp_selection.insert(path.clone());
            }
        } else if ctrl {
            if !self.sftp_selection.remove(&path) {
                self.sftp_selection.insert(path.clone());
            }
            self.sftp_selection_anchor = Some(path);
        } else {
            self.sftp_selection.clear();
            self.sftp_selection.insert(path.clone());
            self.sftp_selection_anchor = Some(path);
        }
        self.projection()
    }

    /// Selected remote paths, in listing order (stable for batch operations).
    pub(crate) fn sftp_selected_paths(&self) -> Vec<String> {
        self.sftp_entries
            .iter()
            .filter(|entry| self.sftp_selection.contains(&entry.path))
            .map(|entry| entry.path.clone())
            .collect()
    }

    /// Selected remote entries (kind-aware, for batch jobs).
    pub(crate) fn selected_sftp_entries(&self) -> Vec<FsEntry> {
        self.sftp_entries
            .iter()
            .filter(|entry| self.sftp_selection.contains(&entry.path))
            .cloned()
            .collect()
    }

    pub(crate) fn sftp_selection_count(&self) -> usize {
        self.sftp_selected_paths().len()
    }

    /// True when the selection is a single regular file (single-file actions).
    pub(crate) fn sftp_selection_is_single_file(&self) -> bool {
        let entries = self.selected_sftp_entries();
        entries.len() == 1 && !matches!(entries[0].kind, FsEntryKind::Directory)
    }

    /// Prunes the multi-selection after a listing refresh.
    pub(crate) fn prune_sftp_selection(&mut self) {
        let existing = self
            .sftp_entries
            .iter()
            .map(|entry| entry.path.clone())
            .collect::<BTreeSet<_>>();
        self.sftp_selection.retain(|path| existing.contains(path));
        if let Some(anchor) = &self.sftp_selection_anchor {
            if !existing.contains(anchor) {
                self.sftp_selection_anchor = None;
            }
        }
    }

    /// The transfer drawer's disclosure state.
    pub fn toggle_transfer_drawer(&mut self) -> AppProjection {
        self.transfer_drawer_expanded = !self.transfer_drawer_expanded;
        self.projection()
    }

    /// Ensures the SFTP transfer drawer is expanded (shared queue with Transfers dock).
    pub fn open_transfer_drawer(&mut self) -> AppProjection {
        self.transfer_drawer_expanded = true;
        self.projection()
    }

    /// Opens the Properties dialog for the current remote selection.
    pub fn open_sftp_properties(&mut self) -> AppProjection {
        if self.selected_sftp_entry().is_none() {
            self.set_status_kind(
                "sftp-properties-requires-selection",
                "Select an SFTP entry before opening its properties.".to_owned(),
                String::new(),
                String::new(),
            );
            return self.projection();
        }
        self.sftp_properties_open = true;
        self.projection()
    }

    pub fn close_sftp_properties(&mut self) -> AppProjection {
        self.sftp_properties_open = false;
        self.projection()
    }

    /// The remote context menu's target kind: `file`/`dir`/`blank`/`multi`.
    pub(crate) fn sftp_menu_target_kind(&self) -> &'static str {
        let entries = self.selected_sftp_entries();
        if entries.is_empty() {
            "blank"
        } else if entries.len() > 1 {
            "multi"
        } else if matches!(entries[0].kind, FsEntryKind::Directory) {
            "dir"
        } else {
            "file"
        }
    }

    pub fn activate_sftp_entry(&mut self) -> AppResult<AppProjection> {
        let Some(entry) = self.selected_sftp_entry() else {
            self.set_status_kind(
                "sftp-open-requires-selection",
                "Select an SFTP entry before opening it.".to_owned(),
                String::new(),
                String::new(),
            );
            return Ok(self.projection());
        };
        if matches!(entry.kind, FsEntryKind::Directory) {
            return self.open_sftp_path(&entry.path);
        }
        self.edit_sftp_selected()
    }

    /// Double click on a remote row.
    ///
    /// The row index is resolved directly instead of going through the
    /// selection, so a double click enters a folder right away — the user
    /// does not have to select it first. The synthetic `..` row navigates up.
    pub fn activate_sftp_row(&mut self, index: i32) -> AppResult<AppProjection> {
        let offset = self.sftp_row_offset();
        let Ok(row_index) = usize::try_from(index) else {
            return Ok(self.projection());
        };
        if row_index < offset {
            return self.open_sftp_parent();
        }
        let Some(entry) = self.sftp_visible_entry_at(index) else {
            return Ok(self.projection());
        };
        if matches!(entry.kind, FsEntryKind::Directory) {
            return self.open_sftp_path(&entry.path);
        }
        self.sftp_remote_target = entry.path;
        self.start_sftp_remote_edit()
    }

    pub fn sort_sftp_by(&mut self, column: &str) -> AppProjection {
        let Some(column) = SftpSortColumn::from_label(column) else {
            let column_text = column.trim().to_owned();
            self.set_status_kind(
                "sftp-unknown-sort-column",
                format!("Unknown SFTP sort column `{column_text}`."),
                column_text,
                String::new(),
            );
            return self.projection();
        };
        let selected = self.selected_sftp_entry().map(|entry| entry.path);
        if self.sftp_sort_column == column {
            self.sftp_sort_ascending = !self.sftp_sort_ascending;
        } else {
            self.sftp_sort_column = column;
            self.sftp_sort_ascending = true;
        }
        self.reconcile_sftp_selection(selected.as_deref());
        let sort_text = self.sftp_sort_legacy_text();
        let column_id = self.sftp_sort_column.label().to_ascii_lowercase();
        let direction = if self.sftp_sort_ascending {
            "ascending"
        } else {
            "descending"
        };
        self.set_status_kind(
            "sftp-sorted",
            format!("Sorted SFTP entries by {sort_text}."),
            column_id,
            direction.to_owned(),
        );
        self.projection()
    }

    pub fn toggle_sftp_hidden_files(&mut self) -> AppProjection {
        let selected = self.selected_sftp_entry().map(|entry| entry.path);
        self.sftp_show_hidden = !self.sftp_show_hidden;
        self.reconcile_sftp_selection(selected.as_deref());
        if self.sftp_show_hidden {
            self.set_status_kind(
                "sftp-hidden-shown",
                "SFTP hidden files are now shown.".to_owned(),
                String::new(),
                String::new(),
            );
        } else {
            self.set_status_kind(
                "sftp-hidden-hidden",
                "SFTP hidden files are now hidden.".to_owned(),
                String::new(),
                String::new(),
            );
        }
        self.projection()
    }

    pub fn open_sftp_crumb(&mut self, index: i32) -> AppResult<AppProjection> {
        let crumbs = self.sftp_crumbs();
        let Some(crumb) = usize::try_from(index)
            .ok()
            .and_then(|index| crumbs.get(index))
        else {
            self.set_status_kind(
                "sftp-breadcrumb-missing",
                "That SFTP breadcrumb is no longer available.".to_owned(),
                String::new(),
                String::new(),
            );
            return Ok(self.projection());
        };
        let path = crumb.path.clone();
        self.open_sftp_path(&path)
    }

    pub(crate) fn visible_sftp_entries(&self) -> Vec<FsEntry> {
        visible_entries(
            &self.sftp_entries,
            self.sftp_show_hidden,
            self.sftp_sort_column,
            self.sftp_sort_ascending,
        )
    }

    /// Number of rows that sit in front of the real entries: the synthetic
    /// `..` row exists whenever the remote path is not the root.
    pub(crate) fn sftp_row_offset(&self) -> usize {
        usize::from(sftp_parent_row(&self.sftp_path).is_some())
    }

    /// The synthetic `..` row of the remote pane (`None` at the remote root).
    pub(crate) fn sftp_parent_row(&self) -> Option<SftpRowData> {
        sftp_parent_row(&self.sftp_path)
    }

    /// The entry the focused row points at (`None` for the `..` row).
    pub(crate) fn selected_sftp_entry(&self) -> Option<FsEntry> {
        let index = self.sftp_selected_index?;
        let entry_index = index.checked_sub(self.sftp_row_offset())?;
        self.visible_sftp_entries().into_iter().nth(entry_index)
    }

    /// Visible entry at a row index (drop targets resolve rows through this).
    pub(crate) fn sftp_visible_entry_at(&self, index: i32) -> Option<FsEntry> {
        let index = usize::try_from(index).ok()?;
        let entry_index = index.checked_sub(self.sftp_row_offset())?;
        self.visible_sftp_entries().into_iter().nth(entry_index)
    }

    pub(crate) fn reconcile_sftp_selection(&mut self, preferred_path: Option<&str>) {
        let visible = self.visible_sftp_entries();
        let offset = self.sftp_row_offset();
        self.sftp_selected_index = preferred_path.and_then(|path| {
            visible
                .iter()
                .position(|entry| entry.path == path)
                .map(|index| index + offset)
        });
    }

    pub(crate) fn reselect_sftp_path(&mut self, path: &str) {
        if path.is_empty() {
            return;
        }
        let offset = self.sftp_row_offset();
        if let Some(index) = self
            .visible_sftp_entries()
            .iter()
            .position(|entry| entry.path == path)
        {
            self.sftp_selected_index = Some(index + offset);
        }
    }

    pub(crate) fn sftp_relative_or_absolute_path(&self, target: &str) -> String {
        if target.starts_with('/') || is_windows_drive_path(target) {
            normalize_remote_path(target).unwrap_or_else(|_| target.to_owned())
        } else {
            join_remote_path(&self.sftp_path, target)
        }
    }

    pub(crate) fn sftp_rows(&self) -> Vec<SftpRowData> {
        sftp_rows_for(
            &self.sftp_entries,
            self.sftp_show_hidden,
            self.sftp_sort_column,
            self.sftp_sort_ascending,
            &self.sftp_selection,
            self.sftp_parent_row(),
        )
    }

    pub(crate) fn sftp_crumbs(&self) -> Vec<SftpCrumbData> {
        sftp_crumbs_for(&self.sftp_path)
    }

    pub(crate) fn sftp_sort_legacy_text(&self) -> String {
        let arrow = if self.sftp_sort_ascending {
            "↑"
        } else {
            "↓"
        };
        format!("{} {arrow}", self.sftp_sort_column.label())
    }

    pub(crate) fn sftp_item_summary_text(&self) -> String {
        let (items, directories) = self.sftp_visible_counts();
        format!(
            "{items} {} · {directories} {}",
            if items == 1 { "item" } else { "items" },
            if directories == 1 { "dir" } else { "dirs" }
        )
    }

    pub(crate) fn sftp_visible_counts(&self) -> (usize, usize) {
        let visible = self.visible_sftp_entries();
        let directories = visible
            .iter()
            .filter(|entry| matches!(entry.kind, FsEntryKind::Directory))
            .count();
        (visible.len(), directories)
    }

    pub(crate) fn sftp_empty_text(&self) -> String {
        if !self.visible_sftp_entries().is_empty() {
            return String::new();
        }
        if self.sftp_entries.is_empty() {
            // Slint falls back to the translated listing state for this case.
            return String::new();
        }
        if !self.sftp_show_hidden {
            return "No visible files. Enable Hidden to include dotfiles.".to_owned();
        }
        "This directory is empty.".to_owned()
    }

    pub(crate) fn sftp_selected_name_text(&self) -> String {
        self.selected_sftp_entry()
            .map(|entry| entry.name)
            .unwrap_or_default()
    }

    pub(crate) fn sftp_selected_path_text(&self) -> String {
        self.selected_sftp_entry()
            .map(|entry| entry.path)
            .unwrap_or_default()
    }

    pub(crate) fn sftp_selected_permissions_text(&self) -> String {
        self.selected_sftp_entry()
            .map(|entry| format_sftp_permissions_octal(entry.permissions))
            .unwrap_or_default()
    }

    pub(crate) fn apply_sftp_listing(&mut self, listing: &DirectoryListing) {
        self.sftp_path = listing.path.clone();
        let selected = self.selected_sftp_entry().map(|entry| entry.path);
        self.sftp_entries = listing.entries.clone();
        self.prune_sftp_selection();
        self.reconcile_sftp_selection(selected.as_deref());
        if self.sftp_remote_target.trim().is_empty() {
            if let Some(first_file) = listing
                .entries
                .iter()
                .find(|entry| matches!(entry.kind, FsEntryKind::File))
            {
                self.sftp_remote_target = first_file.path.clone();
            }
        }
        self.sftp_listing = Self::format_sftp_listing_state(&listing.entries);
    }

    fn format_sftp_listing_state(entries: &[FsEntry]) -> SftpListingState {
        if entries.is_empty() {
            return SftpListingState::EmptyDirectory;
        }
        SftpListingState::Rows(
            entries
                .iter()
                .map(|entry| {
                    let prefix = match entry.kind {
                        FsEntryKind::Directory => "[dir]",
                        FsEntryKind::File => "[file]",
                        FsEntryKind::Symlink => "[link]",
                        FsEntryKind::Other => "[other]",
                    };
                    if matches!(entry.kind, FsEntryKind::File) {
                        format!("{prefix} {} ({} B)", entry.name, entry.size_bytes)
                    } else {
                        format!("{prefix} {}", entry.name)
                    }
                })
                .collect::<Vec<_>>()
                .join("\n"),
        )
    }

    pub(crate) fn prepare_active_sftp_operation(
        &mut self,
        action_id: &str,
    ) -> AppResult<Option<String>> {
        let action = sftp_action_english_label(action_id);
        let Some(session_key) = self.active_session_id.clone() else {
            self.sftp_session = SftpSessionLifecycle::Disconnected { session_key: None };
            let lifecycle = self.sftp_session.legacy_status_text();
            tracing::info!(
                target: "yshell::runtime",
                "SFTP operation blocked because no runtime session is active: {lifecycle}"
            );
            self.set_status_kind(
                "sftp-not-ready",
                format!(
                    "{lifecycle} Cannot continue {action} until a runtime session is connected."
                ),
                action_id.to_owned(),
                String::new(),
            );
            return Ok(None);
        };
        let message = self.sync_sftp_lifecycle_for_session(&session_key, false);
        if self.sftp_ready_session_key().is_some() {
            Ok(Some(session_key))
        } else {
            tracing::info!(
                target: "yshell::runtime",
                "SFTP operation `{action_id}` cannot continue: {message}"
            );
            self.set_status_kind(
                "sftp-not-ready",
                format!("{message} Cannot continue {action}."),
                action_id.to_owned(),
                String::new(),
            );
            Ok(None)
        }
    }

    pub(crate) fn sync_sftp_lifecycle_for_session(
        &mut self,
        session_key: &str,
        refresh_listing: bool,
    ) -> String {
        match self.plan_sftp_listing(session_key, refresh_listing) {
            SftpListingPlan::Resolved(text) => text,
            SftpListingPlan::Remote(_config) => {
                let path = self.sftp_path.clone();
                let list_result = self
                    .sftp_live_client_mut(session_key)
                    .and_then(|client| client.list_dir(&path).map_err(AppError::from_error));
                match list_result {
                    Ok(listing) => self.apply_sftp_listing_load(listing),
                    Err(error) => {
                        if self.sftp_follow_failed_for(&path) {
                            tracing::info!(
                                target: "yshell::app",
                                "SFTP cwd follow: `{path}` is unavailable ({error}); falling back to `{DEFAULT_SFTP_PATH}`"
                            );
                            self.sftp_path = DEFAULT_SFTP_PATH.to_owned();
                            let fallback =
                                self.sftp_live_client_mut(session_key).and_then(|client| {
                                    client
                                        .list_dir(DEFAULT_SFTP_PATH)
                                        .map_err(AppError::from_error)
                                });
                            match fallback {
                                Ok(listing) => self.apply_sftp_listing_load(listing),
                                Err(error) => {
                                    self.apply_sftp_listing_failure(session_key, error.to_string())
                                }
                            }
                        } else {
                            self.apply_sftp_listing_failure(session_key, error.to_string())
                        }
                    }
                }
            }
        }
    }

    /// Resolves the SFTP lifecycle for `session_key` before a directory listing.
    ///
    /// `Remote` means a real (blocking) `list_dir` is needed and must run on a
    /// thread where blocking is allowed; `Resolved` carries the legacy status
    /// text for every case that needs no I/O (missing session, local terminal,
    /// disconnected session, test fixture without a real transport).
    fn plan_sftp_listing(&mut self, session_key: &str, refresh_listing: bool) -> SftpListingPlan {
        let Some((session_state, is_local)) = self
            .sessions
            .get(session_key)
            .map(|runtime| (runtime.state, runtime.is_local()))
        else {
            self.drop_sftp_live_client_for(session_key);
            self.sftp_session = SftpSessionLifecycle::Failed {
                session_key: Some(session_key.to_owned()),
                reason: "runtime session is missing".to_owned(),
            };
            self.sftp_listing = SftpListingState::SyncMissingSession;
            return SftpListingPlan::Resolved(self.sftp_session.legacy_status_text());
        };

        // TAB-4：本地终端没有远端文件系统；生命周期固定为 disconnected，
        // 不建 SFTP 连接（即使 shell 本身处于 connected）。
        if is_local {
            self.drop_sftp_live_client_for(session_key);
            self.sftp_session = SftpSessionLifecycle::Disconnected {
                session_key: Some(session_key.to_owned()),
            };
            self.sftp_listing = SftpListingState::SyncDisconnected;
            return SftpListingPlan::Resolved(
                "SFTP is unavailable for local terminal sessions.".to_owned(),
            );
        }

        if session_state != yshell_core::SessionState::Connected {
            self.drop_sftp_live_client_for(session_key);
            self.sftp_session = SftpSessionLifecycle::Disconnected {
                session_key: Some(session_key.to_owned()),
            };
            self.sftp_listing = SftpListingState::SyncDisconnected;
            return SftpListingPlan::Resolved(self.sftp_session.legacy_status_text());
        }

        self.sftp_session = SftpSessionLifecycle::Ready {
            session_key: session_key.to_owned(),
        };
        if !refresh_listing {
            return SftpListingPlan::Resolved(self.sftp_session.legacy_status_text());
        }
        // Unit tests without an SFTP control worker use a fake shell and have
        // no app-owned SSH transport; do not attempt a real TCP/SSH connection.
        #[cfg(test)]
        if self.sftp_control_handle().is_none()
            && self
                .sessions
                .get(session_key)
                .is_some_and(|runtime| runtime.transport.is_none())
        {
            self.sftp_listing = SftpListingState::EmptyDirectory;
            self.sftp_listing_pending = false;
            return SftpListingPlan::Resolved(self.sftp_session.legacy_status_text());
        }

        let config = self
            .sessions
            .get(session_key)
            .map(|runtime| self.effective_ssh_config(&runtime.ssh_config));
        match config {
            Some(config) => SftpListingPlan::Remote(Box::new(config)),
            None => SftpListingPlan::Resolved(self.sftp_session.legacy_status_text()),
        }
    }

    /// Applies a successful `list_dir` result (shared by the synchronous and the
    /// off-thread listing paths) and returns the legacy status text.
    fn apply_sftp_listing_load(&mut self, listing: DirectoryListing) -> String {
        let entry_count = listing.entries.len();
        let listing_path = listing.path.clone();
        self.apply_sftp_listing(&listing);
        self.sftp_listing_pending = false;
        format!(
            "SFTP session ready. Loaded {entry_count} SFTP entr{} from `{listing_path}`.",
            if entry_count == 1 { "y" } else { "ies" }
        )
    }

    /// Applies a failed `list_dir` result (shared by the synchronous and the
    /// off-thread listing paths) and returns the legacy status text.
    fn apply_sftp_listing_failure(&mut self, session_key: &str, error: String) -> String {
        self.sftp_listing_pending = false;
        // Force the next refresh to open a new SSH/SFTP channel for this session.
        self.drop_sftp_live_client_for(session_key);
        self.sftp_session = SftpSessionLifecycle::Failed {
            session_key: Some(session_key.to_owned()),
            reason: error.clone(),
        };
        self.sftp_listing = SftpListingState::SyncFailed {
            session_key: session_key.to_owned(),
            path: self.sftp_path.clone(),
            error,
        };
        self.sftp_session.legacy_status_text()
    }

    pub(crate) fn sftp_ready_session_key(&self) -> Option<&str> {
        match &self.sftp_session {
            SftpSessionLifecycle::Ready { session_key } => Some(session_key.as_str()),
            SftpSessionLifecycle::Disconnected { .. } | SftpSessionLifecycle::Failed { .. } => None,
        }
    }

    pub(crate) fn sftp_remote_edit_parts(&self) -> (String, String) {
        match &self.remote_edit_session {
            Some(session) => (session.remote_path.clone(), session.local_temp_path.clone()),
            None => (String::new(), String::new()),
        }
    }

    /// 探活当前 SFTP 标签的连接。
    ///
    /// libssh2 的 `session.authenticated()` 在 TCP 断开之后**仍然是 true**（它只
    /// 反映认证握手是否成功），所以它判断不了连接是否还活着——这正是断线后
    /// 标签还显示"已连接"的原因。真正的信号是一次 SFTP 操作失败：这里对当前
    /// 目录做一次廉价的 `stat` 探针。
    ///
    /// 返回 true 表示连接状态变了（调用方需要重新投影）。
    pub(crate) fn poll_sftp_connection(&mut self) -> bool {
        let Some(tab_id) = self.active_tab_id.clone() else {
            return false;
        };
        if !self.sftp_dock_linked_for(&tab_id) {
            return false;
        }
        let Some(session_key) = self.sftp_tab_session_key(&tab_id) else {
            return false;
        };
        let Some(runtime) = self.sessions.get(&session_key) else {
            return false;
        };
        if runtime.state != yshell_core::SessionState::Connected {
            return false;
        }
        let now = std::time::Instant::now();
        if now.duration_since(self.sftp_last_probe) < Duration::from_millis(SFTP_PROBE_INTERVAL_MS)
        {
            return false;
        }
        self.sftp_last_probe = now;

        // 探针用短超时：连接已经黑洞掉时不能按 connect timeout 卡住 UI。
        let path = self.sftp_path.clone();
        let transport = self
            .sessions
            .get(&session_key)
            .and_then(|runtime| runtime.transport.clone());
        if let Some(transport) = &transport {
            transport.set_io_timeout(Duration::from_secs(SFTP_PROBE_TIMEOUT_SECS));
        }
        let probe = match self.sftp_live_client_mut(&session_key) {
            Ok(client) => client.entry_kind(&path),
            Err(_) => return self.mark_sftp_session_disconnected(&session_key),
        };
        // 恢复常规超时与 SFTP 的阻塞模式。
        if let Some(transport) = &transport {
            let _ = transport.configure_sftp();
        }
        match probe {
            Ok(_) => false,
            // 只有传输层错误才算连接断开；"目录不存在"之类不算。
            Err(error) if error.kind == yshell_sftp::SftpErrorKind::Backend => {
                self.mark_sftp_session_disconnected(&session_key)
            }
            Err(_) => false,
        }
    }

    // ------------------------------------------------------------------
    // Host-tick pump for the off-thread SFTP control worker
    // ------------------------------------------------------------------
    //
    // The Host supervisor thread must never block on SFTP. The periodic
    // liveness probe and the deferred listing after tab activation are both
    // network operations, so the tick only submits them and applies whatever
    // the worker reports back on a later iteration. Results carry the
    // session/tab/path they were issued for and are dropped when stale.

    /// Drains the control worker, then queues the probe/listing that is due.
    ///
    /// Returns `true` when the applied results changed the projection. When no
    /// control worker is wired (unit tests / the in-process fallback path) the
    /// previous synchronous behaviour is kept so results are unchanged there.
    pub(crate) fn pump_sftp_control(&mut self) -> bool {
        // Adopt a terminal cwd report before applying/draining SFTP results:
        // a stale result for the old directory is dropped by path mismatch.
        let mut dirty = self.sync_sftp_cwd_follow();
        dirty |= self.apply_sftp_control_results();
        if self.sftp_control_handle().is_some() {
            self.submit_due_sftp_probe();
            self.submit_pending_sftp_listing();
        } else {
            if self.poll_sftp_connection() {
                dirty = true;
            }
            if self.drain_pending_sftp_listing().is_some() {
                dirty = true;
            }
        }
        dirty
    }

    /// Clone of the control-worker handle (cheap: an `Arc` + channel sender).
    fn sftp_control_handle(&self) -> Option<crate::sftp_jobs::SftpControlHandle> {
        self.sftp_jobs
            .as_ref()
            .and_then(crate::sftp_jobs::SftpJobHandle::control)
            .cloned()
    }

    /// Applies every result the off-thread SFTP control worker reported.
    fn apply_sftp_control_results(&mut self) -> bool {
        let Some(control) = self.sftp_control_handle() else {
            return false;
        };
        let mut dirty = false;
        for message in control.drain_results() {
            match message {
                SftpControlMessage::ProbeResult {
                    session_key,
                    tab_id,
                    ok,
                    transport_failed,
                    error,
                } => {
                    if self.apply_sftp_probe_result(
                        &session_key,
                        &tab_id,
                        ok,
                        transport_failed,
                        error.as_deref(),
                    ) {
                        dirty = true;
                    }
                }
                SftpControlMessage::ListingResult {
                    session_key,
                    tab_id,
                    path,
                    result,
                } => {
                    if self.apply_sftp_listing_message(&session_key, &tab_id, &path, result) {
                        dirty = true;
                    }
                }
            }
        }
        dirty
    }

    /// Applies one off-thread liveness-probe result.
    ///
    /// Same semantics as the synchronous probe: only a transport/backend
    /// failure marks the session disconnected ("directory missing" does not).
    /// Results for a closed or retargeted tab are dropped.
    fn apply_sftp_probe_result(
        &mut self,
        session_key: &str,
        tab_id: &str,
        ok: bool,
        transport_failed: bool,
        error: Option<&str>,
    ) -> bool {
        if self.sftp_tab_session_key(tab_id).as_deref() != Some(session_key) {
            return false;
        }
        if !transport_failed {
            if let (false, Some(error)) = (ok, error) {
                tracing::debug!(
                    target: "yshell::app",
                    "SFTP probe failed without a transport error (ignored): {error}"
                );
            }
            return false;
        }
        let still_connected = self.sessions.get(session_key).is_some_and(|runtime| {
            runtime.state == yshell_core::SessionState::Connected && !runtime.is_local()
        });
        if !still_connected {
            return false;
        }
        self.mark_sftp_session_disconnected(session_key)
    }

    /// True while the active SFTP tab is waiting for a directory listing to
    /// finish (queued locally or in flight on the control worker).
    pub(crate) fn is_sftp_listing_loading(&self) -> bool {
        if self.sftp_listing_pending {
            return true;
        }
        let Some(control) = self.sftp_control_handle() else {
            return false;
        };
        let (Some(session_key), Some(tab_id)) = (
            self.active_session_id.as_deref(),
            self.active_tab_id.as_deref(),
        ) else {
            return false;
        };
        self.sftp_dock_linked_for(tab_id)
            && control.listing_in_flight_for(session_key, tab_id, &self.sftp_path)
    }

    /// Applies one off-thread directory-listing result.
    ///
    /// Results for a background SFTP tab update its parked snapshot so
    /// switching back does not show an empty directory. Results are dropped
    /// only when the tab closed, points at another session, or navigated away.
    fn apply_sftp_listing_message(
        &mut self,
        session_key: &str,
        tab_id: &str,
        path: &str,
        result: Result<DirectoryListing, String>,
    ) -> bool {
        if self.sftp_tab_session_key(tab_id).as_deref() != Some(session_key) {
            return false;
        }
        let still_connected = self.sessions.get(session_key).is_some_and(|runtime| {
            runtime.state == yshell_core::SessionState::Connected && !runtime.is_local()
        });
        if !still_connected {
            return false;
        }
        if self.active_tab_id.as_deref() != Some(tab_id) {
            let mut drop_live_client = false;
            if let Some(state) = self.sftp_tab_states.get_mut(tab_id) {
                if state.path == path {
                    state.listing_pending = false;
                    match result {
                        Ok(listing) => {
                            state.path = listing.path;
                            state.entries = listing.entries;
                            state.selection.clear();
                            state.selection_anchor = None;
                            state.selected_index = (!state.entries.is_empty()).then_some(0);
                            state.session = SftpSessionLifecycle::Ready {
                                session_key: session_key.to_owned(),
                            };
                            state.listing = Self::format_sftp_listing_state(&state.entries);
                        }
                        Err(error) => {
                            let followed_cwd = state.cwd_follow_enabled
                                && state.path != DEFAULT_SFTP_PATH
                                && state.cwd_follow_last.as_deref() == Some(state.path.as_str());
                            if followed_cwd {
                                // The terminal cwd is gone on this server: go
                                // back to the default directory. The next
                                // activation queues its listing.
                                tracing::info!(
                                    target: "yshell::app",
                                    "SFTP cwd follow: `{}` is unavailable ({error}); falling back to `{DEFAULT_SFTP_PATH}`",
                                    state.path
                                );
                                state.path = DEFAULT_SFTP_PATH.to_owned();
                                state.listing_pending = true;
                                state.listing = SftpListingState::ConnectReal;
                                state.session = SftpSessionLifecycle::Ready {
                                    session_key: session_key.to_owned(),
                                };
                            } else {
                                state.session = SftpSessionLifecycle::Failed {
                                    session_key: Some(session_key.to_owned()),
                                    reason: error.clone(),
                                };
                                state.listing = SftpListingState::SyncFailed {
                                    session_key: session_key.to_owned(),
                                    path: state.path.clone(),
                                    error,
                                };
                                drop_live_client = true;
                            }
                        }
                    }
                }
            }
            if drop_live_client {
                self.drop_sftp_live_client_for(session_key);
            }
            return false;
        }
        if self.sftp_path != path {
            return false;
        }
        let text = match result {
            Ok(listing) => self.apply_sftp_listing_load(listing),
            Err(error) => {
                if self.sftp_follow_failed_for(path) {
                    self.begin_sftp_cwd_follow_fallback(session_key, path, &error)
                } else {
                    self.apply_sftp_listing_failure(session_key, error)
                }
            }
        };
        self.park_active_sftp_tab();
        self.record_sftp_refresh_status(text);
        true
    }

    /// True when `path` is the terminal cwd this SFTP view adopted and the
    /// view is still in follow mode. Failures for such paths fall back to the
    /// default directory instead of surfacing as a failed SFTP session.
    fn sftp_follow_failed_for(&self, path: &str) -> bool {
        self.sftp_cwd_follow_enabled
            && path != DEFAULT_SFTP_PATH
            && self.sftp_cwd_follow_last.as_deref() == Some(path)
    }

    /// Handles an unavailable followed cwd on the asynchronous listing path:
    /// queues a listing of the default directory and returns the status text
    /// to record for it. The failed cwd stays in `cwd_follow_last` so it is
    /// not retried until the shell reports a different directory.
    fn begin_sftp_cwd_follow_fallback(
        &mut self,
        session_key: &str,
        failed_path: &str,
        error: &str,
    ) -> String {
        tracing::info!(
            target: "yshell::app",
            "SFTP cwd follow: `{failed_path}` is unavailable ({error}); falling back to `{DEFAULT_SFTP_PATH}`"
        );
        self.sftp_path = DEFAULT_SFTP_PATH.to_owned();
        self.sftp_session = SftpSessionLifecycle::Ready {
            session_key: session_key.to_owned(),
        };
        if self.sftp_control_handle().is_some() {
            self.sftp_listing_pending = true;
            self.sftp_listing = SftpListingState::ConnectReal;
            self.submit_pending_sftp_listing();
            self.sftp_session.legacy_status_text()
        } else {
            self.sync_sftp_lifecycle_for_session(session_key, true)
        }
    }

    /// Queues the periodic liveness probe when it is due and none is running.
    ///
    /// Mirrors [`Self::poll_sftp_connection`]'s guards but performs no I/O; the
    /// probe interval is unchanged (5 s), but the worker keeps its connection
    /// cached so a probe does not redo a TCP+SSH handshake every time.
    fn submit_due_sftp_probe(&mut self) {
        let Some(control) = self.sftp_control_handle() else {
            return;
        };
        if control.probe_in_flight() {
            return;
        }
        let Some(tab_id) = self.active_tab_id.clone() else {
            return;
        };
        if !self.sftp_dock_linked_for(&tab_id) {
            return;
        }
        let Some(session_key) = self.sftp_tab_session_key(&tab_id) else {
            return;
        };
        let config = match self.sessions.get(&session_key) {
            Some(runtime)
                if runtime.state == yshell_core::SessionState::Connected && !runtime.is_local() =>
            {
                runtime.ssh_config.clone()
            }
            _ => return,
        };
        let now = std::time::Instant::now();
        if now.duration_since(self.sftp_last_probe) < Duration::from_millis(SFTP_PROBE_INTERVAL_MS)
        {
            return;
        }
        self.sftp_last_probe = now;
        let config = self.effective_ssh_config(&config);
        let transport = if config.uses_plugin_provider() {
            self.sessions
                .get(&session_key)
                .and_then(|runtime| runtime.transport.clone())
        } else {
            None
        };
        let path = self.sftp_path.clone();
        if !control.submit(SftpControlRequest::Probe {
            session_key,
            tab_id,
            config,
            transport,
            path,
            timeout_secs: SFTP_PROBE_TIMEOUT_SECS,
        }) {
            tracing::debug!(
                target: "yshell::app",
                "SFTP control worker is gone; the liveness probe could not be queued"
            );
        }
    }

    /// Queues the deferred listing requested by tab activation / reconnect.
    ///
    /// The lifecycle checks (missing session, local terminal, disconnected,
    /// test fixture) run on the tick because they need no I/O; only a real
    /// `list_dir` goes to the worker. The pending flag is cleared once the
    /// request is queued and a stale result is dropped instead of applied.
    fn submit_pending_sftp_listing(&mut self) {
        if !self.sftp_listing_pending {
            return;
        }
        let Some(control) = self.sftp_control_handle() else {
            return;
        };
        let Some(active_tab_id) = self.active_tab_id.clone() else {
            self.sftp_listing_pending = false;
            return;
        };
        let Some(session_key) = self
            .active_session_id
            .clone()
            .or_else(|| self.sftp_tab_session_key(&active_tab_id))
        else {
            self.sftp_listing_pending = false;
            self.sftp_session = SftpSessionLifecycle::Disconnected { session_key: None };
            self.sftp_listing = SftpListingState::RefreshNeedsSession;
            let text = self.sftp_session.legacy_status_text();
            self.set_status_kind("sftp-disconnected", text, String::new(), String::new());
            return;
        };
        let path = self.sftp_path.clone();
        let config = match self.plan_sftp_listing(&session_key, true) {
            SftpListingPlan::Resolved(text) => {
                self.sftp_listing_pending = false;
                self.record_sftp_refresh_status(text);
                return;
            }
            SftpListingPlan::Remote(config) => *config,
        };
        let transport = if config.uses_plugin_provider() {
            self.sessions
                .get(&session_key)
                .and_then(|runtime| runtime.transport.clone())
        } else {
            None
        };
        if control.listing_in_flight_for(&session_key, &active_tab_id, &path) {
            // The same listing is already running; a stale result for this
            // (session, tab, path) would be applied, so do not queue a duplicate.
            self.sftp_listing_pending = false;
            return;
        }
        if control.submit(SftpControlRequest::ListDir {
            session_key,
            tab_id: active_tab_id,
            config,
            transport,
            path,
        }) {
            self.sftp_listing_pending = false;
        } else {
            tracing::debug!(
                target: "yshell::app",
                "SFTP control worker is gone; the listing stayed pending"
            );
        }
    }

    /// 把 SFTP 会话标记为断开：会话状态、SFTP 生命周期、状态栏一起更新。
    ///
    /// 状态是 `Disconnected`（不是 `Failed`）：`Failed` 会弹出整屏的连接横幅，
    /// 而一个掉线的远端只需要标签角标上的一个红叉。
    fn mark_sftp_session_disconnected(&mut self, session_key: &str) -> bool {
        if let Some(runtime) = self.sessions.get_mut(session_key) {
            runtime.set_state(yshell_core::SessionState::Disconnected);
            runtime.log_runtime_event("SFTP transport closed; the connection was dropped.");
        }
        self.mark_sftp_tab_disconnected(session_key);
        let status = self.sync_sftp_lifecycle_for_session(session_key, false);
        self.set_status_kind(
            "session-sftp-transport-closed",
            format!("The SFTP connection was closed. {status}"),
            String::new(),
            String::new(),
        );
        true
    }
}

/// SFTP 连接探活的间隔（毫秒）。
const SFTP_PROBE_INTERVAL_MS: u64 = 5_000;

/// 探活时的 I/O 超时（秒）——探针必须快速失败。
const SFTP_PROBE_TIMEOUT_SECS: u64 = 3;

/// What the lifecycle check decided a listing needs.
enum SftpListingPlan {
    /// A real remote `list_dir` is required; the payload is the connection
    /// config the off-thread control worker should use.
    Remote(Box<SshConnectionConfig>),
    /// No I/O needed: the lifecycle/listing state was already updated and this
    /// is the legacy status text.
    Resolved(String),
}

/// One visible SFTP file-list row, ready for the Slint model.
///
/// The remote pane shares the row shape with the local pane (and therefore
/// the same Slint component).
pub type SftpRowData = FileRowData;

/// One clickable breadcrumb of the current path.
///
/// The local and the remote pane share the segmented path bar, so both sides
/// produce the very same shape.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct FileCrumbData {
    pub label: String,
    pub path: String,
}

/// The remote pane's breadcrumb rows (same shape as the local ones).
pub type SftpCrumbData = FileCrumbData;

fn sftp_rows_for(
    entries: &[FsEntry],
    show_hidden: bool,
    sort_column: SftpSortColumn,
    sort_ascending: bool,
    selection: &BTreeSet<String>,
    parent: Option<SftpRowData>,
) -> Vec<SftpRowData> {
    let mut rows = Vec::new();
    if let Some(parent) = parent {
        rows.push(parent);
    }
    rows.extend(
        visible_entries(entries, show_hidden, sort_column, sort_ascending)
            .iter()
            .map(|entry| sftp_row_from(entry, selection.contains(&entry.path))),
    );
    rows
}

fn sftp_row_from(entry: &FsEntry, selected: bool) -> SftpRowData {
    let is_dir = matches!(entry.kind, FsEntryKind::Directory);
    let (name_head, name_tail) = split_file_name(&entry.name);
    SftpRowData {
        name: entry.name.clone(),
        path_text: entry.path.clone(),
        kind_text: sftp_kind_text(entry.kind).to_owned(),
        size_text: if is_dir {
            String::new()
        } else {
            format_sftp_size(entry.size_bytes)
        },
        modified_text: format_sftp_modified(entry.modified),
        permissions_text: format_sftp_permissions(entry.kind, entry.permissions),
        is_dir,
        is_symlink: matches!(entry.kind, FsEntryKind::Symlink),
        is_parent: false,
        selected,
        name_head,
        name_tail,
    }
}

/// The synthetic `..` row of the remote pane (`None` at the remote root).
pub(crate) fn sftp_parent_row(path: &str) -> Option<SftpRowData> {
    let parent = parent_remote_path(path);
    if parent == path {
        return None;
    }
    Some(SftpRowData {
        name: "..".to_owned(),
        path_text: parent,
        kind_text: "Directory".to_owned(),
        size_text: String::new(),
        modified_text: String::new(),
        permissions_text: String::new(),
        is_dir: true,
        is_symlink: false,
        is_parent: true,
        selected: false,
        name_head: String::new(),
        name_tail: "..".to_owned(),
    })
}

fn sftp_crumbs_for(path: &str) -> Vec<SftpCrumbData> {
    let normalized = normalize_remote_path(path).unwrap_or_else(|_| "/".to_owned());
    let drive_root = normalized.len() >= 3 && is_windows_drive_path(&normalized);
    let (root_label, root_path, rest, mut current) = if drive_root {
        let root = normalized[..3].to_owned();
        (
            root.clone(),
            root.clone(),
            normalized[3..].trim_matches('/').to_owned(),
            root[..2].to_owned(),
        )
    } else {
        (
            "/".to_owned(),
            "/".to_owned(),
            normalized.trim_matches('/').to_owned(),
            String::new(),
        )
    };
    let mut crumbs = vec![SftpCrumbData {
        label: root_label,
        path: root_path,
    }];
    for part in rest.split('/').filter(|part| !part.is_empty()) {
        current.push('/');
        current.push_str(part);
        crumbs.push(SftpCrumbData {
            label: part.to_owned(),
            path: current.clone(),
        });
    }
    crumbs
}

/// Per-SFTP-tab data used by split panes (and reusable for a single page).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SftpPaneProjection {
    pub path_text: String,
    pub rows: Vec<SftpRowData>,
    pub crumbs: Vec<SftpCrumbData>,
    pub selected_index: i32,
    pub connected: bool,
    pub sort_column_text: String,
    pub sort_ascending: bool,
    pub sort_text: String,
    pub show_hidden: bool,
    pub item_count: i32,
    pub dir_count: i32,
    pub selected_count: i32,
    pub empty_text: String,
    pub error_text: String,
    pub remote_edit_active: bool,
    pub remote_edit_text: String,
    /// 远端文件下载中（加载指示器）。
    pub remote_edit_loading: bool,
    pub remote_edit_loading_text: String,
    /// 转圈相位（宿主按刷新推进）。
    pub spinner_phase: i32,
    pub local_rows: Vec<LocalRowData>,
    pub local_crumbs: Vec<FileCrumbData>,
    /// Separator between the local path segments (`\` on Windows).
    pub local_path_separator: String,
    /// Whether the local pane shows the Perm column (false on Windows).
    pub local_permissions_visible: bool,
    pub local_path_text: String,
    pub local_sort_column_text: String,
    pub local_sort_ascending: bool,
    pub local_sort_text: String,
    pub local_show_hidden: bool,
    pub local_item_count: i32,
    pub local_dir_count: i32,
    pub local_selected_count: i32,
    pub local_empty_text: String,
    pub local_error_text: String,
    pub local_retry_visible: bool,
    pub local_selected_name_text: String,
    pub local_selection_key: String,
    pub sftp_selection_key: String,
    pub column_ratio: f32,
    /// Local pane collapsed flag (per-tab `local_pane.collapsed`).
    pub local_collapsed: bool,
}

impl Default for SftpPaneProjection {
    fn default() -> Self {
        Self {
            path_text: "/".to_owned(),
            rows: Vec::new(),
            crumbs: Vec::new(),
            selected_index: -1,
            connected: false,
            sort_column_text: "name".to_owned(),
            sort_ascending: true,
            sort_text: "Name ↑".to_owned(),
            show_hidden: false,
            item_count: 0,
            dir_count: 0,
            selected_count: 0,
            empty_text: String::new(),
            error_text: String::new(),
            remote_edit_active: false,
            remote_edit_text: String::new(),
            remote_edit_loading: false,
            remote_edit_loading_text: String::new(),
            spinner_phase: 0,
            local_rows: Vec::new(),
            local_crumbs: Vec::new(),
            local_path_separator: crate::runtime::local_path_separator(),
            local_permissions_visible: !cfg!(windows),
            local_path_text: "/".to_owned(),
            local_sort_column_text: "name".to_owned(),
            local_sort_ascending: true,
            local_sort_text: "Name ↑".to_owned(),
            local_show_hidden: false,
            local_item_count: 0,
            local_dir_count: 0,
            local_selected_count: 0,
            local_empty_text: String::new(),
            local_error_text: String::new(),
            local_retry_visible: true,
            local_selected_name_text: String::new(),
            local_selection_key: String::new(),
            sftp_selection_key: String::new(),
            column_ratio: 0.5,
            local_collapsed: false,
        }
    }
}

impl SftpPaneProjection {
    /// Builds a pane projection from a parked per-tab state snapshot. This is
    /// also used for the focused pane, so split panes never need to share the
    /// mutable `sftp_*` mirrors.
    pub(crate) fn from_state(state: &SftpTabState, session_connected: bool) -> Self {
        let parent_row = sftp_parent_row(&state.path);
        let rows = sftp_rows_for(
            &state.entries,
            state.show_hidden,
            state.sort_column,
            state.sort_ascending,
            &state.selection,
            parent_row,
        );
        let visible = visible_entries(
            &state.entries,
            state.show_hidden,
            state.sort_column,
            state.sort_ascending,
        );
        let item_count = visible.len();
        let dir_count = visible
            .iter()
            .filter(|entry| matches!(entry.kind, FsEntryKind::Directory))
            .count();
        let hidden_count = state
            .entries
            .iter()
            .filter(|entry| entry.name.starts_with('.'))
            .count();
        let empty_text = if item_count > 0 {
            String::new()
        } else if hidden_count > 0 && !state.show_hidden {
            "No visible files. Enable Hidden to include dotfiles.".to_owned()
        } else {
            "This directory is empty.".to_owned()
        };
        let selected_paths = state
            .selection
            .iter()
            .cloned()
            .collect::<Vec<_>>()
            .join("\n");
        let local_rows = crate::runtime::local_pane::local_rows_for(&state.local);
        let local_selected_paths = state.local.selected.iter().collect::<Vec<_>>();
        let local_selected_name_text = local_selected_paths
            .iter()
            .filter_map(|path| path.file_name())
            .take(3)
            .map(|name| name.to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join(", ");
        let local_empty_text = match &state.local.listing {
            Some(listing) if listing.entries.is_empty() => {
                if listing.hidden_count > 0 && !state.local.show_hidden {
                    "No visible files. Enable Hidden to include dotfiles.".to_owned()
                } else {
                    "This directory is empty.".to_owned()
                }
            }
            _ => String::new(),
        };
        let local_error_text = state
            .local
            .error
            .as_ref()
            .map(ToString::to_string)
            .unwrap_or_default();
        let local_retry_visible = state
            .local
            .error
            .as_ref()
            .is_none_or(crate::local_fs::LocalFsError::retryable);
        Self {
            path_text: state.path.clone(),
            rows,
            crumbs: sftp_crumbs_for(&state.path),
            selected_index: state
                .selected_index
                .and_then(|index| i32::try_from(index).ok())
                .unwrap_or(-1),
            connected: session_connected
                && matches!(state.session, SftpSessionLifecycle::Ready { .. }),
            sort_column_text: state.sort_column.label().to_ascii_lowercase(),
            sort_ascending: state.sort_ascending,
            sort_text: format!(
                "{} {}",
                state.sort_column.label(),
                if state.sort_ascending { "↑" } else { "↓" }
            ),
            show_hidden: state.show_hidden,
            item_count: i32::try_from(item_count).unwrap_or(i32::MAX),
            dir_count: i32::try_from(dir_count).unwrap_or(i32::MAX),
            selected_count: i32::try_from(state.selection.len()).unwrap_or(i32::MAX),
            empty_text,
            error_text: state.listing.error().to_owned(),
            remote_edit_active: state.remote_edit_session.is_some(),
            remote_edit_text: state
                .remote_edit_session
                .as_ref()
                .map(|session| format!("{} → {}", session.remote_path, session.local_temp_path))
                .unwrap_or_default(),
            // 加载态由调用方按"挂起下载"填充（它是全局的，不在标签状态里）。
            remote_edit_loading: false,
            remote_edit_loading_text: String::new(),
            spinner_phase: 0,
            local_rows,
            local_crumbs: local_crumbs_for(&state.local.dir),
            local_path_separator: crate::runtime::local_path_separator(),
            // Windows 本地没有 POSIX 权限位：本地栏不显示 Perm 列。
            local_permissions_visible: !cfg!(windows),
            local_path_text: state.local.dir.display().to_string(),
            local_sort_column_text: state.local.sort_column.label().to_ascii_lowercase(),
            local_sort_ascending: state.local.sort_ascending,
            local_sort_text: format!(
                "{} {}",
                state.local.sort_column.label(),
                if state.local.sort_ascending {
                    "↑"
                } else {
                    "↓"
                }
            ),
            local_show_hidden: state.local.show_hidden,
            local_item_count: state
                .local
                .listing
                .as_ref()
                .map(|listing| i32::try_from(listing.item_count).unwrap_or(i32::MAX))
                .unwrap_or(0),
            local_dir_count: state
                .local
                .listing
                .as_ref()
                .map(|listing| i32::try_from(listing.dir_count).unwrap_or(i32::MAX))
                .unwrap_or(0),
            local_selected_count: i32::try_from(state.local.selected.len()).unwrap_or(i32::MAX),
            local_empty_text,
            local_error_text,
            local_retry_visible,
            local_selected_name_text,
            local_selection_key: local_selected_paths
                .iter()
                .map(|path| path.display().to_string())
                .collect::<Vec<_>>()
                .join("\n"),
            sftp_selection_key: selected_paths,
            column_ratio: state.column_ratio,
            local_collapsed: state.local.collapsed,
        }
    }
}

/// Value-only SFTP listing placeholder state (the row listing itself is data).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SftpListingState {
    ConnectReal,
    /// 草稿会话（旧 `+` 行为）下的占位状态；N2 起草稿标签暂无可达 UI 入口，
    /// 保留变体以维持既有投影代码（后续随草稿路径一起清理）。
    #[allow(dead_code)]
    DraftDisconnected,
    RefreshNeedsSession,
    EmptyDirectory,
    Rows(String),
    ReconnectFailed,
    SyncMissingSession,
    SyncDisconnected,
    #[allow(dead_code)]
    SyncReconnect,
    SyncFailed {
        session_key: String,
        path: String,
        error: String,
    },
}

impl SftpListingState {
    pub(crate) const fn kind_id(&self) -> &'static str {
        match self {
            Self::ConnectReal => "connect-real",
            Self::DraftDisconnected => "draft-disconnected",
            Self::RefreshNeedsSession => "refresh-needs-session",
            Self::EmptyDirectory => "empty-directory",
            Self::Rows(_) => "rows",
            Self::ReconnectFailed => "reconnect-failed",
            Self::SyncMissingSession => "sync-missing-session",
            Self::SyncDisconnected => "sync-disconnected",
            Self::SyncReconnect => "sync-reconnect",
            Self::SyncFailed { .. } => "sync-failed",
        }
    }

    pub(crate) fn rows(&self) -> &str {
        match self {
            Self::Rows(rows) => rows,
            _ => "",
        }
    }

    pub(crate) fn session_key(&self) -> &str {
        match self {
            Self::SyncFailed { session_key, .. } => session_key,
            _ => "",
        }
    }

    pub(crate) fn path(&self) -> &str {
        match self {
            Self::SyncFailed { path, .. } => path,
            _ => "",
        }
    }

    pub(crate) fn error(&self) -> &str {
        match self {
            Self::SyncFailed { error, .. } => error,
            _ => "",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SftpSessionLifecycle {
    Disconnected {
        session_key: Option<String>,
    },
    Ready {
        session_key: String,
    },
    Failed {
        session_key: Option<String>,
        reason: String,
    },
}

impl SftpSessionLifecycle {
    pub(crate) const fn status_kind(&self) -> &'static str {
        match self {
            Self::Disconnected { .. } => "disconnected",
            Self::Ready { .. } => "ready",
            Self::Failed { .. } => "failed",
        }
    }

    pub(crate) fn status_reason(&self) -> &'static str {
        ""
    }

    pub(crate) fn status_detail(&self) -> &str {
        match self {
            Self::Failed { reason, .. } => reason,
            Self::Disconnected { .. } | Self::Ready { .. } => "",
        }
    }

    pub(crate) fn status_session_key(&self) -> &str {
        match self {
            Self::Disconnected {
                session_key: Some(session_key),
            }
            | Self::Ready { session_key } => session_key,
            Self::Failed {
                session_key: Some(session_key),
                ..
            } => session_key,
            Self::Disconnected { session_key: None }
            | Self::Failed {
                session_key: None, ..
            } => "",
        }
    }

    /// English sentence kept only for the not-yet-migrated status bar channel.
    pub(crate) fn legacy_status_text(&self) -> String {
        match self {
            Self::Disconnected { session_key } => match session_key {
                Some(session_key) => {
                    format!("SFTP session disconnected for runtime session `{session_key}`.")
                }
                None => "SFTP session disconnected. Connect a runtime session first.".to_owned(),
            },
            Self::Ready { session_key } => {
                format!("SFTP session ready for runtime session `{session_key}`.")
            }
            Self::Failed {
                session_key,
                reason,
            } => match session_key {
                Some(session_key) => {
                    format!("SFTP session failed for runtime session `{session_key}`: {reason}")
                }
                None => format!("SFTP session failed: {reason}"),
            },
        }
    }
}

/// I18N-1：SFTP 操作 id → 英文回退文案里的动作短语。
///
/// 只用于 `status_text` 的英文回退；界面句子由
/// `TextFormats.sftp-action-label` 按同一个 id 翻译。
fn sftp_action_english_label(action_id: &str) -> &'static str {
    match action_id {
        "upload" => "uploading through SFTP",
        "download" => "downloading through SFTP",
        "delete" => "deleting through SFTP",
        "rename" => "renaming paths through SFTP",
        "chmod" => "changing permissions through SFTP",
        "mkdir" => "creating directories through SFTP",
        "remote-edit" => "starting remote file edit",
        "remote-edit-save" => "saving remote file edit",
        _ => "using SFTP",
    }
}

/// Default remote directory: the SFTP "home" target used when no usable
/// terminal cwd is known (and the fallback when a followed cwd is gone).
pub(crate) const DEFAULT_SFTP_PATH: &str = "/";

/// Whether `path` is an absolute Windows drive path (`C:/...` or `C:\...`).
pub(crate) fn is_windows_drive_path(path: &str) -> bool {
    let bytes = path.as_bytes();
    bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && matches!(bytes[2], b'/' | b'\\')
}

fn is_windows_drive_prefix(value: &str) -> bool {
    let bytes = value.as_bytes();
    bytes.len() == 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
}

fn is_windows_drive_root(path: &str) -> bool {
    path.len() == 3 && is_windows_drive_path(path)
}

/// Maps a shell-reported cwd to a path the remote SFTP pane can navigate to.
///
/// POSIX absolute paths and Windows drive paths are usable. UNC paths and
/// relative paths are not: the pane cannot represent them, so callers keep
/// the default directory.
fn sftp_follow_target(cwd: &str) -> Option<String> {
    let usable = if cwd.starts_with('/') {
        !cwd.starts_with("//")
    } else {
        is_windows_drive_path(cwd)
    };
    if !usable {
        return None;
    }
    normalize_remote_path(cwd).ok()
}

pub(crate) fn normalize_remote_path(path: &str) -> AppResult<String> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return Err(AppError::new("remote path must not be empty"));
    }
    if is_windows_drive_path(trimmed) {
        // SFTP uses forward slashes; `C:\Users` and `C:/Users` name the same
        // Windows directory. Upper-case the drive letter so the path compares
        // equal to a terminal cwd report.
        let mut normalized = String::with_capacity(trimmed.len());
        normalized.push(char::from(trimmed.as_bytes()[0].to_ascii_uppercase()));
        normalized.push(':');
        let rest = trimmed[2..].replace('\\', "/");
        normalized.push_str(rest.trim_end_matches('/'));
        if normalized.len() == 2 {
            normalized.push('/');
        }
        return Ok(normalized);
    }
    if !trimmed.starts_with('/') {
        return Err(AppError::new(format!(
            "remote path `{trimmed}` must start with `/`"
        )));
    }
    let normalized = if trimmed == "/" {
        "/".to_owned()
    } else {
        format!("/{}", trimmed.trim_matches('/'))
    };
    Ok(normalized)
}

pub(crate) fn parent_remote_path(path: &str) -> String {
    let normalized = normalize_remote_path(path).unwrap_or_else(|_| "/".to_owned());
    if normalized == "/" || is_windows_drive_root(&normalized) {
        return normalized;
    }
    let trimmed = normalized.trim_end_matches('/');
    match trimmed.rsplit_once('/') {
        Some(("", _)) | None => "/".to_owned(),
        Some((parent, _)) => {
            if is_windows_drive_prefix(parent) {
                format!("{parent}/")
            } else {
                parent.to_owned()
            }
        }
    }
}

pub(crate) fn join_remote_path(base: &str, name: &str) -> String {
    let base = normalize_remote_path(base).unwrap_or_else(|_| "/".to_owned());
    let name = name.trim_start_matches(['/', '\\']);
    if base == "/" {
        format!("/{name}")
    } else if base.ends_with('/') {
        format!("{base}{name}")
    } else {
        format!("{base}/{name}")
    }
}

/// Inclusive range between two visible remote entries (Shift selection).
fn remote_entry_range(visible: &[FsEntry], from: &str, to: &str) -> Vec<String> {
    let position = |path: &str| visible.iter().position(|entry| entry.path == path);
    let (Some(from_index), Some(to_index)) = (position(from), position(to)) else {
        return vec![to.to_owned()];
    };
    let (start, end) = if from_index <= to_index {
        (from_index, to_index)
    } else {
        (to_index, from_index)
    };
    visible[start..=end]
        .iter()
        .map(|entry| entry.path.clone())
        .collect()
}

pub(crate) fn parse_sftp_permissions(value: &str) -> AppResult<u32> {
    let trimmed = value.trim();
    let octal = trimmed.strip_prefix("0o").unwrap_or(trimmed);
    if octal.len() != 3 || !octal.chars().all(|digit| matches!(digit, '0'..='7')) {
        return Err(AppError::new(
            "SFTP permissions must be a three-digit octal value such as 644 or 755",
        ));
    }
    u32::from_str_radix(octal, 8)
        .map_err(|_| AppError::new("SFTP permissions must be valid octal digits"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn runtime() -> AppRuntime {
        let temp = tempfile::tempdir().expect("tempdir");
        AppRuntime::new(temp.path().to_path_buf()).expect("runtime")
    }

    #[test]
    fn probe_result_for_an_unknown_session_is_ignored() {
        let mut runtime = runtime();
        assert!(!runtime.apply_sftp_probe_result(
            "missing-session",
            "missing-tab",
            false,
            true,
            Some("transport closed"),
        ));
        assert!(!runtime.apply_sftp_probe_result(
            "missing-session",
            "missing-tab",
            true,
            false,
            None,
        ));
    }

    #[test]
    fn listing_result_for_a_closed_tab_is_dropped() {
        let mut runtime = runtime();
        let listing = DirectoryListing {
            path: "/srv".to_owned(),
            entries: vec![FsEntry::file("/srv/app.log", 3)],
        };
        assert!(!runtime.apply_sftp_listing_message(
            "missing-session",
            "missing-tab",
            "/srv",
            Ok(listing),
        ));
        assert!(runtime.sftp_entries.is_empty());
        assert_eq!(runtime.sftp_path, "/");
    }

    #[test]
    fn listing_failure_for_an_unknown_session_is_dropped() {
        let mut runtime = runtime();
        assert!(!runtime.apply_sftp_listing_message(
            "missing-session",
            "missing-tab",
            "/",
            Err("connection lost".to_owned()),
        ));
        assert!(matches!(
            runtime.sftp_listing,
            SftpListingState::ConnectReal
        ));
    }

    #[test]
    fn pump_without_a_control_worker_keeps_the_synchronous_listing_path() {
        // Unit tests and the in-process fallback have no SFTP control worker:
        // the pump must keep the previous synchronous (non-blocking in that
        // fixture) behaviour instead of leaving the listing queued forever.
        let mut runtime = runtime();
        runtime.sftp_listing_pending = true;
        assert!(runtime.pump_sftp_control());
        assert!(!runtime.sftp_listing_pending);
        assert!(matches!(
            runtime.sftp_listing,
            SftpListingState::RefreshNeedsSession
        ));
    }

    #[test]
    fn sftp_dock_auto_links_on_show_and_preserves_state_while_hidden() {
        use yshell_config::{FolderProfile, PanelId, SessionProfile};

        let temp = tempfile::tempdir().expect("tempdir");
        let mut runtime = AppRuntime::new(temp.path().to_path_buf()).expect("runtime");
        let mut root = FolderProfile::new(SAVED_SESSIONS_FOLDER_ID, SAVED_SESSIONS_FOLDER_NAME);
        root.sessions
            .push(SessionProfile::new("saved-0", "Server 0", "example.com"));
        runtime.config_document.folders.push(root);
        let first_proj = runtime.open_saved_session("saved-0").expect("open saved 0");
        let tab0 = first_proj.active_tab_id.clone();

        // Connected D38 terminal (transport is None on Host) allows Transfer Files.
        assert!(runtime.tab_supports_sftp(&tab0));
        assert!(first_proj.active_tab_can_switch_to_sftp);
        assert!(first_proj.sftp_available);
        assert!(runtime.tab_can_switch_to_sftp(&tab0));
        assert!(!runtime.panel_visible(PanelId::Sftp));
        assert_eq!(runtime.sftp_live_tab_id, None);

        // Toggling SFTP dock visible auto-links tab0 and prepares SFTP.
        runtime.toggle_sftp_panel().expect("show sftp dock");
        assert!(runtime.panel_visible(PanelId::Sftp));
        assert_eq!(runtime.sftp_live_tab_id.as_deref(), Some(tab0.as_str()));
        assert!(runtime.sftp_ready_session_key().is_some());

        // Simulate a loaded directory on tab0, then hide SFTP dock.
        runtime.apply_sftp_listing(&DirectoryListing {
            path: "/var/log".to_owned(),
            entries: vec![FsEntry::file("/var/log/syslog", 128)],
        });
        runtime.toggle_sftp_panel().expect("hide sftp dock");
        assert!(!runtime.panel_visible(PanelId::Sftp));
        assert_eq!(runtime.sftp_live_tab_id, None);

        // Switching to a New Tab while SFTP dock is hidden must NOT clobber tab0's parked state.
        let new_proj = runtime.open_new_tab();
        let tab1 = new_proj.active_tab_id.clone();
        assert_ne!(tab0, tab1);
        runtime.activate_tab(&tab0).expect("reactivate tab0");
        runtime.toggle_sftp_panel().expect("reopen sftp dock");
        assert_eq!(runtime.sftp_live_tab_id.as_deref(), Some(tab0.as_str()));
        assert_eq!(runtime.sftp_path, "/var/log");
        assert_eq!(runtime.sftp_entries.len(), 1);
    }

    #[test]
    fn windows_drive_remote_paths_work_with_the_path_helpers() {
        assert_eq!(
            normalize_remote_path(r"c:\Users\name\").unwrap(),
            "C:/Users/name"
        );
        assert_eq!(normalize_remote_path("C:/").unwrap(), "C:/");
        assert_eq!(parent_remote_path("C:/Users/name"), "C:/Users");
        assert_eq!(parent_remote_path("C:/Users"), "C:/");
        assert_eq!(parent_remote_path("C:/"), "C:/");
        assert_eq!(join_remote_path("C:/", "name"), "C:/name");
        assert_eq!(join_remote_path("C:/Users", "name"), "C:/Users/name");
        // Existing POSIX behavior is unchanged.
        assert_eq!(normalize_remote_path("/srv//logs").unwrap(), "/srv//logs");
        assert_eq!(parent_remote_path("/srv"), "/");
        assert_eq!(join_remote_path("/", "file.txt"), "/file.txt");
        let crumbs = sftp_crumbs_for("C:/Users/name");
        assert_eq!(
            crumbs
                .iter()
                .map(|crumb| (crumb.label.as_str(), crumb.path.as_str()))
                .collect::<Vec<_>>(),
            vec![
                ("C:/", "C:/"),
                ("Users", "C:/Users"),
                ("name", "C:/Users/name"),
            ]
        );
        assert_eq!(sftp_follow_target("/srv/app"), Some("/srv/app".to_owned()));
        assert_eq!(
            sftp_follow_target(r"C:\Users\name"),
            Some("C:/Users/name".to_owned())
        );
        assert_eq!(sftp_follow_target("relative/path"), None);
        // UNC paths cannot be represented by the remote pane.
        assert_eq!(sftp_follow_target("//server/share"), None);
    }

    #[test]
    fn sftp_follows_reported_cwd_until_manual_navigation() {
        use yshell_config::{FolderProfile, SessionProfile};

        let temp = tempfile::tempdir().expect("tempdir");
        let mut runtime = AppRuntime::new(temp.path().to_path_buf()).expect("runtime");
        let mut root = FolderProfile::new(SAVED_SESSIONS_FOLDER_ID, SAVED_SESSIONS_FOLDER_NAME);
        root.sessions
            .push(SessionProfile::new("saved-cwd", "Server", "example.com"));
        runtime.config_document.folders.push(root);
        runtime
            .open_saved_session("saved-cwd")
            .expect("open saved session");
        let tab_id = runtime.active_tab_id.clone().expect("active tab");
        let session_key = runtime.active_session_id.clone().expect("active session");

        // The shell reports its cwd before the SFTP dock is opened.
        runtime
            .sessions
            .get_mut(&session_key)
            .expect("session")
            .terminal_grid
            .set_reported_cwd(Some("/srv/app".to_owned()));
        runtime.toggle_sftp_panel().expect("show sftp dock");
        assert_eq!(runtime.sftp_path, "/srv/app");
        assert_eq!(runtime.sftp_cwd_follow_last.as_deref(), Some("/srv/app"));
        assert!(runtime.sftp_cwd_follow_enabled);

        // A later report moves the still-following pane.
        runtime
            .sessions
            .get_mut(&session_key)
            .expect("session")
            .terminal_grid
            .set_reported_cwd(Some("/srv/other".to_owned()));
        assert!(runtime.pump_sftp_control());
        assert_eq!(runtime.sftp_path, "/srv/other");

        // Manual navigation stops following for good.
        runtime.open_sftp_path("/etc").expect("manual navigation");
        assert!(!runtime.sftp_cwd_follow_enabled);
        runtime
            .sessions
            .get_mut(&session_key)
            .expect("session")
            .terminal_grid
            .set_reported_cwd(Some("/srv/third".to_owned()));
        runtime.pump_sftp_control();
        assert_eq!(runtime.sftp_path, "/etc");
        assert_eq!(runtime.sftp_cwd_follow_last.as_deref(), Some("/srv/other"));
        assert_eq!(runtime.sftp_live_tab_id.as_deref(), Some(tab_id.as_str()));
    }

    #[test]
    fn unavailable_followed_cwd_falls_back_to_the_default_directory() {
        use yshell_config::{FolderProfile, SessionProfile};

        let temp = tempfile::tempdir().expect("tempdir");
        let mut runtime = AppRuntime::new(temp.path().to_path_buf()).expect("runtime");
        let mut root = FolderProfile::new(SAVED_SESSIONS_FOLDER_ID, SAVED_SESSIONS_FOLDER_NAME);
        root.sessions.push(SessionProfile::new(
            "saved-fallback",
            "Server",
            "example.com",
        ));
        runtime.config_document.folders.push(root);
        runtime
            .open_saved_session("saved-fallback")
            .expect("open saved session");
        let tab_id = runtime.active_tab_id.clone().expect("active tab");
        let session_key = runtime.active_session_id.clone().expect("active session");
        runtime.toggle_sftp_panel().expect("show sftp dock");

        runtime.sftp_path = "/srv/gone".to_owned();
        runtime.sftp_cwd_follow_enabled = true;
        runtime.sftp_cwd_follow_last = Some("/srv/gone".to_owned());
        assert!(runtime.apply_sftp_listing_message(
            &session_key,
            &tab_id,
            "/srv/gone",
            Err("no such file or directory".to_owned()),
        ));
        assert_eq!(runtime.sftp_path, "/");
        assert!(matches!(
            runtime.sftp_session,
            SftpSessionLifecycle::Ready { .. }
        ));
        assert!(!matches!(
            runtime.sftp_listing,
            SftpListingState::SyncFailed { .. }
        ));
        // The failed cwd is remembered, so it is not retried on the next tick.
        assert!(!runtime.pump_sftp_control());
        assert_eq!(runtime.sftp_path, "/");
    }
}
