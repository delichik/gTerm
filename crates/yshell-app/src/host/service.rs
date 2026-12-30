//! In-process Host facade: run-state, job, window counting, shutdown.
//!
//! Shell / WindowManager talk to Host through this type instead of owning
//! session cleanup themselves (D38).

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::process::Child;
use std::rc::Rc;
use std::time::{Duration, Instant};

use yshell_core::SessionState;

use crate::error::{AppError, AppResult};
use crate::mcp_server::McpInbox;
use crate::runtime::AppRuntime;

use super::api::{HostCommand, HostEvent, ProcessRole};
use super::bridge::HostBridgeHandle;
use super::job::JobObject;
use super::liveness::{current_pid, now_unix_ms};
use super::lock::InstanceLock;
use super::plugins::{self, PluginCommand, PluginHost, PluginManagementOutcome};
use super::runtime_dispatch;
use super::shell_inbox::{ShellCommand, ShellInbox};
use super::shell_ipc::{
    capture_pane_terminal_snapshot, capture_terminal_snapshot, projection_json, ShellRegistry,
};
use super::shell_jobs::{HostTickReply, ShellJob, ShellJobInbox};
use super::spawn::spawn_mcp_daemon;
use super::tray::TrayBridge;
use super::HostWakeup;
use yshell_config::PluginStore;

/// Which role a tracked child process plays.
#[derive(Debug, Clone, PartialEq, Eq)]
enum ChildRole {
    SessionWorker,
    McpDaemon,
    /// GUI Shell process spawned by the Host entry.
    Shell,
    /// Supervised plugin process (one generation per spawn).
    Plugin {
        id: String,
    },
}

/// A Host-owned child process plus the run-state identity it belongs to.
struct TrackedChild {
    pid: u32,
    child: Child,
    role: ChildRole,
    session_id: Option<String>,
}

/// Shared Host service (one per application generation).
pub struct HostService {
    config_dir: PathBuf,
    runtime: Rc<RefCell<AppRuntime>>,
    /// In-memory Host generation passed to children (never persisted).
    generation: u64,
    /// Running MCP daemon pid (in-memory bookkeeping).
    mcp_pid: Option<u32>,
    job: Option<JobObject>,
    window_count: u32,
    shutdown_requested: bool,
    pending_events: Vec<HostEvent>,
    /// Owned child processes (SessionWorker / McpDaemon), reaped on the
    /// supervisor tick so run-state never keeps stale worker pid records.
    children: Vec<TrackedChild>,
    /// Latest adopted worker PID per session key so delayed exits from older
    /// workers after a reconnect do not clobber the active session.
    active_session_workers: HashMap<String, u32>,
    /// Per-config-directory single-instance lock, held until the Host exits.
    _instance_lock: InstanceLock,
    /// MCP jobs from the out-of-process daemon land here; UI tick drains them.
    mcp_inbox: McpInbox,
    /// Second-instance / Shell attach commands; UI tick drains them.
    shell_inbox: ShellInbox,
    /// Shell IPC jobs (UiCall / tick / attach) drained on the Host loop.
    shell_jobs: ShellJobInbox,
    /// Condvar wakeup shared with all inboxes to wake the supervisor loop immediately.
    wakeup: HostWakeup,
    /// Thread-safe actions the Windows tray thread may request (open window /
    /// explicit quit). The tray thread never touches `HostService` itself.
    tray_bridge: TrayBridge,
    /// True for the GUI entry (`gterm` / `gterm --shell`) that owns the tray
    /// icon. `gterm --host` (headless debug) stays non-resident and shows no
    /// tray even when `[ui] resident_in_tray` is on in the config.
    tray_host: bool,
    /// Attached Shell processes and aggregated window counts.
    shell_registry: ShellRegistry,
    /// Explicit Shell quit (`host_request_shutdown`) received: keep servicing
    /// the Shell's graceful teardown for a short grace, then run
    /// `begin_shutdown`. `Some(deadline)` while that grace is pending.
    shell_quit_deadline: Option<Instant>,
    /// True while a GUI Shell spawn is in flight (avoids spawning duplicates for
    /// rapid `OpenWindow` requests from second launches).
    shell_spawn_pending: bool,
    /// Set when the spawned Shell exited before ever attaching (startup failure),
    /// so the Host entry can fail instead of lingering headless.
    shell_spawn_failed: bool,
    /// Whether the GUI Shell ever attached (after that, its exit must shut down
    /// the Host even if a detach message was lost).
    shell_ever_attached: bool,
    /// Loopback bridge the MCP daemon dials into.
    bridge: Option<HostBridgeHandle>,
    /// Fingerprint of the running MCP daemon child (`bind`, port, token, api_key).
    mcp_daemon_fingerprint: Option<(String, u16, String, String)>,
    /// Last failed MCP daemon fingerprint so the supervisor tick does not
    /// respawn-loop until Settings changes or MCP is toggled.
    mcp_failed_fingerprint: Option<(String, u16, String, String)>,
    /// Connect-job receiver when Host owns the worker (out-of-process Host).
    connect_job_rx: Option<std::sync::mpsc::Receiver<crate::connect_jobs::ConnectJobMessage>>,
    /// SFTP transfer worker messages drained on Host (D38 remote Shell).
    sftp_job_rx: Option<std::sync::mpsc::Receiver<crate::sftp_jobs::SftpJobMessage>>,
    /// Plugin hub shared with the runtime; commands/events pumped every tick.
    plugin_host: PluginHost,
}

/// One tab's projection-visible fields that a Host tick can change indirectly
/// (unread badge, fallback/rebound session, title).
#[derive(PartialEq, Eq)]
struct TabUiFingerprint {
    tab_id: String,
    unread: u32,
    local_shell_fallback: bool,
    retained_title: Option<String>,
    session_id: Option<String>,
    new_page_session_id: Option<String>,
}

/// One session's projection-visible terminal geometry (scrollback length,
/// viewport offset/columns/rows, scrollbar enablement, screen content,
/// selection summary). Terminal output changes these even when no
/// `mark_ui_dirty` fires, so they must be part of the tick fingerprint.
#[derive(PartialEq, Eq)]
struct SessionUiFingerprint {
    key: String,
    state: SessionState,
    viewport: (u16, u16, usize, usize),
    has_scrollback: bool,
    has_screen_content: bool,
    selection: Option<(usize, usize)>,
}

/// Projection-visible runtime state that can change as a side effect of
/// `poll_all_terminal_outputs_dirty`: unread badges, session state, sync-group
/// chips, SFTP cwd follow, terminal dataflow flags and status text.
///
/// Captured before and after the poll so a tick can be split into:
/// * `ui_dirty` when this fingerprint changed — the projection must be
///   refetched (anything visible in it may be stale);
/// * `terminal_dirty` when only terminal grid frames changed.
///
/// Only small scalars/short lists are copied; the projection itself is never
/// cloned here.
#[derive(PartialEq, Eq)]
struct TickUiFingerprint {
    tabs: Vec<TabUiFingerprint>,
    active_tab_id: Option<String>,
    active_session_id: Option<String>,
    focused_window: Option<u64>,
    sessions: Vec<SessionUiFingerprint>,
    status_kind: String,
    status_text: String,
    input_sync_members: BTreeSet<String>,
    input_sync_paused: bool,
    input_sync_notice_kind: String,
    input_sync_notice_param: String,
    sftp_path: String,
    sftp_listing_kind: String,
    sftp_listing_loading: bool,
    terminal_activity: BTreeMap<Option<u64>, (bool, bool)>,
    requested_window_close: Option<u64>,
}

impl TickUiFingerprint {
    fn capture(runtime: &AppRuntime) -> Self {
        Self {
            tabs: runtime
                .tabs
                .iter()
                .map(|tab| TabUiFingerprint {
                    tab_id: tab.tab_id.clone(),
                    unread: tab.unread,
                    local_shell_fallback: tab.local_shell_fallback,
                    retained_title: tab.retained_title.clone(),
                    session_id: tab.session_id().map(str::to_owned),
                    new_page_session_id: tab.new_page_session_id.clone(),
                })
                .collect(),
            active_tab_id: runtime.active_tab_id.clone(),
            active_session_id: runtime.active_session_id.clone(),
            focused_window: runtime.focused_window,
            sessions: runtime
                .sessions
                .iter()
                .map(|(key, session)| {
                    let metrics = session.terminal_viewport_metrics();
                    SessionUiFingerprint {
                        key: key.clone(),
                        state: session.state,
                        viewport: (
                            metrics.columns,
                            metrics.rows,
                            metrics.top_absolute_row,
                            metrics.viewport_offset,
                        ),
                        has_scrollback: session.has_scrollback(),
                        has_screen_content: session.has_screen_content(),
                        selection: session.terminal_selection_summary(),
                    }
                })
                .collect(),
            status_kind: runtime.status_kind.clone(),
            status_text: runtime.status_text.clone(),
            input_sync_members: runtime.input_sync.members.clone(),
            input_sync_paused: runtime.input_sync.paused,
            input_sync_notice_kind: runtime.input_sync.notice_kind.clone(),
            input_sync_notice_param: runtime.input_sync.notice_param.clone(),
            sftp_path: runtime.sftp_path.clone(),
            sftp_listing_kind: runtime.sftp_listing.kind_id().to_owned(),
            sftp_listing_loading: runtime.is_sftp_listing_loading(),
            terminal_activity: runtime.terminal_activity_reported.clone(),
            requested_window_close: runtime.requested_window_close,
        }
    }
}

impl HostService {
    /// Starts the Host generation wrapping `runtime`.
    pub fn start(runtime: AppRuntime) -> AppResult<Rc<RefCell<Self>>> {
        let config_dir = runtime.config_dir.clone();
        // One Host per config directory. The OS releases this lock if the Host
        // dies, so a stale lock can never block the next start.
        let instance_lock = InstanceLock::acquire(&config_dir)?;
        // No persisted run-state: the Host is discovered through the bridge and
        // children detect Host death via IPC EOF / parent liveness. Remove the
        // file left behind by older installs.
        let _ = std::fs::remove_file(config_dir.join("run-state.json"));
        let generation = now_unix_ms().max(1);

        let job = match JobObject::create() {
            Ok(job) => Some(job),
            Err(error) => {
                tracing::warn!(error = %error, "failed to create Host job object");
                None
            }
        };

        let wakeup = HostWakeup::new();
        let mcp_inbox = McpInbox::with_wakeup(wakeup.clone());
        let shell_inbox = ShellInbox::with_wakeup(wakeup.clone());
        let shell_jobs = ShellJobInbox::with_wakeup(wakeup.clone());
        let tray_bridge = TrayBridge::new(shell_inbox.clone(), wakeup.clone());
        let bridge = match super::bridge::start_host_bridge(
            config_dir.clone(),
            generation,
            mcp_inbox.clone(),
            shell_inbox.clone(),
            shell_jobs.clone(),
        ) {
            Ok(bridge) => Some(bridge),
            Err(error) => {
                tracing::warn!(error = %error, "failed to start host bridge for MCP daemon");
                None
            }
        };

        let mut runtime = runtime;
        runtime.host_generation = generation;
        let (connect_jobs, connect_job_rx) = crate::connect_jobs::start_connect_job_worker();
        runtime.connect_jobs = Some(connect_jobs);
        let parallel = runtime
            .config_document
            .ui
            .sftp_max_parallel_transfers
            .max(1);
        let (sftp_job_tx, sftp_job_rx, sftp_limiter) =
            crate::sftp_jobs::start_sftp_job_worker_with_limit(parallel);
        // The Host supervisor thread must never block on SFTP: liveness probes
        // and deferred listings run on a dedicated control worker and report
        // back to this tick.
        let sftp_control = crate::sftp_jobs::start_sftp_control_worker();
        runtime.sftp_jobs = Some(crate::sftp_jobs::SftpJobHandle::with_limiter_and_control(
            sftp_job_tx,
            sftp_limiter,
            sftp_control,
        ));
        runtime.set_sftp_parallel_transfer_limit(parallel);
        let plugin_host = PluginHost::new(&config_dir, wakeup.clone());
        runtime.attach_plugin_host(plugin_host.clone());

        let service = Rc::new(RefCell::new(Self {
            config_dir,
            runtime: Rc::new(RefCell::new(runtime)),
            generation,
            mcp_pid: None,
            job,
            window_count: 0,
            shutdown_requested: false,
            pending_events: Vec::new(),
            children: Vec::new(),
            active_session_workers: HashMap::new(),
            _instance_lock: instance_lock,
            mcp_inbox,
            shell_inbox,
            shell_jobs,
            wakeup,
            tray_bridge,
            tray_host: false,
            shell_registry: ShellRegistry::new(),
            shell_quit_deadline: None,
            shell_spawn_pending: false,
            shell_spawn_failed: false,
            shell_ever_attached: false,
            bridge,
            mcp_daemon_fingerprint: None,
            mcp_failed_fingerprint: None,
            connect_job_rx: Some(connect_job_rx),
            sftp_job_rx: Some(sftp_job_rx),
            plugin_host,
        }));
        {
            // Trigger loading of enabled plugins and apply their initial state.
            let mut host = service.borrow_mut();
            let _ = host.pump_plugins();
        }
        Ok(service)
    }

    #[must_use]
    pub fn wakeup(&self) -> HostWakeup {
        self.wakeup.clone()
    }

    /// Thread-safe bridge handed to the tray thread (open window / quit).
    #[must_use]
    pub fn tray_bridge(&self) -> TrayBridge {
        self.tray_bridge.clone()
    }

    /// Whether the user asked gTerm to quit from the tray icon (read-and-clear).
    #[must_use]
    pub fn take_tray_quit_request(&self) -> bool {
        self.tray_bridge.take_quit_request()
    }

    /// Marks this Host as the tray-owning GUI entry (`run_host_headless` with
    /// `spawn_shell = true`). A headless `--host` Host never calls this.
    pub fn set_tray_host(&mut self, tray_host: bool) {
        self.tray_host = tray_host;
    }

    /// `[ui] resident_in_tray`：常驻托盘。窗口自然关完时不结束 Host；显式的
    /// `RequestShutdown`（托盘退出 / 应用 Quit）不受它影响，始终真正退出。
    /// 只有带托盘的 GUI Host 才能常驻：`--host` headless 调试入口始终按旧行为
    /// 在窗口全关时退出。
    #[must_use]
    pub fn resident_in_tray(&self) -> bool {
        self.tray_host && self.runtime.borrow().resident_in_tray()
    }

    #[must_use]
    pub fn mcp_inbox(&self) -> McpInbox {
        self.mcp_inbox.clone()
    }

    #[must_use]
    pub fn shell_inbox(&self) -> ShellInbox {
        self.shell_inbox.clone()
    }

    #[must_use]
    #[allow(dead_code)] // bridge owns a clone; exposed for tests / tooling
    pub fn shell_jobs(&self) -> ShellJobInbox {
        self.shell_jobs.clone()
    }

    /// Take the connect-job receiver for in-process WindowManager draining.
    pub fn take_connect_job_rx(
        &mut self,
    ) -> Option<std::sync::mpsc::Receiver<crate::connect_jobs::ConnectJobMessage>> {
        self.connect_job_rx.take()
    }

    /// Take the SFTP job receiver for in-process WindowManager draining.
    pub fn take_sftp_job_rx(
        &mut self,
    ) -> Option<std::sync::mpsc::Receiver<crate::sftp_jobs::SftpJobMessage>> {
        self.sftp_job_rx.take()
    }

    /// One Host supervisor iteration: MCP, connect jobs, shell IPC, worker adopt.
    ///
    /// Returns `true` when shutdown was requested (caller should exit).
    pub fn supervisor_tick(&mut self) -> AppResult<bool> {
        self.poll_children();
        let _ = self.pump_plugins();
        self.drain_shell_inbox()?;
        {
            let mut runtime = self.runtime.borrow_mut();
            let mut dirty = self.mcp_inbox.drain(&mut runtime);
            if runtime.mcp_tick(Instant::now()) {
                dirty = true;
            }
            let open_window_requested = runtime.take_mcp_open_window_request();
            if let Some(rx) = self.connect_job_rx.as_ref() {
                while let Ok(message) = rx.try_recv() {
                    let _ = runtime.apply_connect_job_message(message);
                    dirty = true;
                }
            }
            // 兜底：卡死的后台连接任务不能把会话永远留在 "Connecting"。
            if runtime.expire_stalled_connect_jobs() {
                dirty = true;
            }
            if let Some(rx) = self.sftp_job_rx.as_ref() {
                while let Ok(message) = rx.try_recv() {
                    let _ = runtime.apply_sftp_job_message(message);
                    dirty = true;
                }
            }
            // Probe/listing work is submitted to the off-thread SFTP worker;
            // this tick only drains and applies what came back.
            if runtime.pump_sftp_control() {
                dirty = true;
            }
            if dirty {
                runtime.mark_ui_dirty();
            }
            let pending = std::mem::take(&mut runtime.pending_session_workers);
            drop(runtime);
            if open_window_requested && self.shell_registry.total_windows() == 0 {
                self.shell_inbox.push(ShellCommand::OpenWindow);
            }
            for worker in pending {
                let _ = self.adopt_session_worker(worker);
            }
        }
        self.drain_shell_jobs()?;
        // Reconcile MCP from runtime settings.
        {
            let enabled = self.runtime.borrow().mcp_enabled();
            if !enabled {
                let _ = self.reconcile_mcp_daemon(false, "", 0, "", "");
            } else if self.runtime.borrow().mcp_validate_listen_config().is_ok() {
                let (bind, port, token, api_key, retry_requested) = {
                    let runtime = self.runtime.borrow();
                    (
                        runtime.config_document.ui.mcp_listen.bind_host().to_owned(),
                        runtime.config_document.ui.mcp_port,
                        runtime.mcp_resolve_endpoint_token(),
                        runtime.config_document.ui.mcp_api_key.trim().to_owned(),
                        runtime.mcp_listener_status
                            == crate::runtime::mcp::McpListenerStatus::Disabled,
                    )
                };
                if retry_requested {
                    self.mcp_failed_fingerprint = None;
                }
                match self.reconcile_mcp_daemon(true, &bind, port, &token, &api_key) {
                    Ok(true) => {
                        let mut runtime = self.runtime.borrow_mut();
                        runtime.mcp_endpoint_token = Some(token);
                        runtime.set_mcp_listener_status(
                            crate::runtime::mcp::McpListenerStatus::Ready { port },
                        );
                    }
                    Ok(false) => {}
                    Err(error) => {
                        self.mcp_failed_fingerprint = Some((bind, port, token, api_key));
                        let mut runtime = self.runtime.borrow_mut();
                        runtime.mcp_endpoint_token = None;
                        runtime.set_mcp_listener_status(
                            crate::runtime::mcp::McpListenerStatus::Failed {
                                message: error.to_string(),
                            },
                        );
                    }
                }
            }
        }
        self.shell_registry
            .prune_stale(std::time::Duration::from_secs(45));
        let windows = self.shell_registry.total_windows();
        if windows != self.window_count {
            self.dispatch(HostCommand::SetWindowCount { count: windows })?;
        }
        // 显式退出（Shell 的 `host_request_shutdown`）：先回执、再给 Shell 一小段
        // 时间走完自己的 graceful teardown（stop_all_session_logging →
        // set_window_count(0) → detach）。Host 在这段时间继续 tick 并应答这些
        // UiCall，Shell 子进程退出后（或宽限期到）才真正 begin_shutdown，避免把
        // 仍在等回执的 Shell 卡到强制终止、也让 UI 的 Quit 立即完成。
        if let Some(deadline) = self.shell_quit_deadline {
            if self.shell_child_exited() || Instant::now() >= deadline {
                self.shell_quit_deadline = None;
                self.dispatch(HostCommand::RequestShutdown)?;
            }
        }
        // Headless Host with zero shells after at least one attach cycle: if no
        // shells are registered and shutdown was not requested, keep waiting —
        // Shell may still be starting. Zero windows from an attached shell
        // triggers shutdown via SetWindowCount.
        Ok(self.shutdown_requested)
    }

    /// True when the Host tracks no live Shell child process (the Shell was
    /// never Host-spawned, or it has already been reaped by `poll_children`).
    fn shell_child_exited(&self) -> bool {
        !self
            .children
            .iter()
            .any(|tracked| tracked.role == ChildRole::Shell)
    }

    /// Reap exited SessionWorker / McpDaemon children and update run-state.
    ///
    /// `Child` handles are waited on here; without this a dead worker would stay
    /// in `run-state.json` forever and a later Host could kill a reused pid.
    fn poll_children(&mut self) {
        let mut exited: Vec<(ChildRole, Option<String>, u32, String)> = Vec::new();
        self.children
            .retain_mut(|tracked| match tracked.child.try_wait() {
                Ok(Some(status)) => {
                    exited.push((
                        tracked.role.clone(),
                        tracked.session_id.clone(),
                        tracked.pid,
                        status.to_string(),
                    ));
                    false
                }
                Ok(None) => true,
                Err(error) => {
                    exited.push((
                        tracked.role.clone(),
                        tracked.session_id.clone(),
                        tracked.pid,
                        format!("wait failed: {error}"),
                    ));
                    false
                }
            });
        for (role, session_id, pid, detail) in exited {
            tracing::info!(
                role = ?&role,
                session_id = session_id.as_deref().unwrap_or(""),
                pid,
                detail,
                "host child exited"
            );
            match role {
                ChildRole::SessionWorker => {
                    if let Some(session_id) = session_id {
                        let _ = self.dispatch(HostCommand::WorkerExited { session_id, pid });
                    }
                }
                ChildRole::McpDaemon => {
                    let _ = self.dispatch(HostCommand::McpExited);
                }
                ChildRole::Plugin { id } => {
                    self.plugin_host.on_child_exited(&id, pid, &detail);
                }
                ChildRole::Shell => {
                    // `shell_spawn_pending` is still set only while this Shell
                    // has not attached yet: it died during (re)startup.
                    let died_before_attaching = self.shell_spawn_pending;
                    self.shell_spawn_pending = false;
                    if died_before_attaching {
                        // 附着前退出（首次启动或托盘重新拉起）是启动失败，不能
                        // 因为常驻就静默等待。
                        tracing::error!("GPUI GUI Shell exited before attaching to the Host");
                        self.shell_spawn_failed = true;
                    } else {
                        match super::ensure::shell_exit_outcome(
                            self.shell_ever_attached,
                            self.shell_registry.shell_count(),
                        ) {
                            super::ensure::ShellExitOutcome::Shutdown
                                if self.resident_in_tray() =>
                            {
                                // 常驻托盘：最后一个窗口自然关闭后 Shell 正常
                                // 退出，Host 留在托盘里（已启用的 MCP 继续服务）。
                                tracing::info!(
                                    "GUI Shell exited; resident Host keeps running in the tray"
                                );
                            }
                            super::ensure::ShellExitOutcome::Shutdown => {
                                // The Host entry's GUI is gone (normal quit or crash):
                                // there is nothing left to display, so shut down.
                                let _ = self.dispatch(HostCommand::RequestShutdown);
                            }
                            super::ensure::ShellExitOutcome::Ignore => {}
                            super::ensure::ShellExitOutcome::Exhausted => {
                                tracing::error!(
                                    "GPUI GUI Shell exited before attaching to the Host"
                                );
                                self.shell_spawn_failed = true;
                            }
                        }
                    }
                }
            }
        }
    }

    /// Handles second-launch / "open a window" requests from the bridge.
    ///
    /// When a Shell is connected its IPC thread drains the same inbox (it owns
    /// the connection writer). Only the "no Shell attached" case belongs to the
    /// Host: it spawns a fresh GUI Shell for the requested window.
    fn drain_shell_inbox(&mut self) -> AppResult<()> {
        if self.shell_registry.shell_count() > 0 {
            return Ok(());
        }
        while let Some(command) = self.shell_inbox.try_pop() {
            match command {
                ShellCommand::OpenWindow => self.spawn_shell_process()?,
            }
        }
        Ok(())
    }

    /// Spawns the GUI Shell child (Host entry path / window request without one).
    ///
    /// Only GPUI (`gterm-ui-gpui`) is launched. A missing GPUI sibling or a
    /// spawn failure is a startup error (the legacy Slint `gterm-ui` is never
    /// started); a GPUI process that exits before attaching marks
    /// `shell_spawn_failed` from `poll_children` (see
    /// [`super::ensure::shell_exit_outcome`]).
    pub fn spawn_shell_process(&mut self) -> AppResult<()> {
        if self.shell_registry.shell_count() > 0 || self.shell_spawn_pending {
            return Ok(());
        }
        self.shell_spawn_pending = true;
        self.shell_spawn_failed = false;
        let candidates = super::ensure::shell_launch_candidates();
        let Some(candidate) = candidates.first() else {
            self.shell_spawn_pending = false;
            self.shell_spawn_failed = true;
            let error = AppError::new(
                "GUI Shell binary `gterm-ui-gpui` is missing next to the Host entry; \
                 build the workspace binaries (`cargo xtask build`) or reinstall",
            );
            tracing::error!(%error, "GPUI GUI Shell is not available");
            return Err(error);
        };
        match super::ensure::spawn_shell_candidate(&self.config_dir, candidate) {
            Ok(child) => {
                let pid = child.id();
                if pid != current_pid() {
                    let _ = self.track_child_pid(pid);
                }
                tracing::info!(
                    pid,
                    shell = ?candidate.kind,
                    exe = %candidate.exe.display(),
                    "spawned GPUI GUI Shell for a window request (no Shell was attached)"
                );
                self.children.push(TrackedChild {
                    pid,
                    child,
                    role: ChildRole::Shell,
                    session_id: None,
                });
                Ok(())
            }
            Err(error) => {
                self.shell_spawn_pending = false;
                self.shell_spawn_failed = true;
                tracing::error!(
                    exe = %candidate.exe.display(),
                    %error,
                    "failed to spawn the GPUI GUI Shell"
                );
                Err(error)
            }
        }
    }

    /// Whether the spawned Shell died before attaching (Host entry startup error).
    #[must_use]
    pub fn shell_spawn_failed(&self) -> bool {
        self.shell_spawn_failed
    }

    /// Whether a spawned Shell is still on its way to attaching (used by the
    /// Host loop to arm the 30 s attach deadline for every spawn, including
    /// Shells re-launched from the tray after the windows were closed).
    #[must_use]
    pub fn shell_spawn_pending(&self) -> bool {
        self.shell_spawn_pending
    }

    fn drain_shell_jobs(&mut self) -> AppResult<()> {
        while let Some(job) = self.shell_jobs.try_pop() {
            match job {
                ShellJob::Attach {
                    pid,
                    window_count,
                    reply,
                } => {
                    self.shell_registry.attach(pid, window_count);
                    self.shell_spawn_pending = false;
                    self.shell_ever_attached = true;
                    let _ = reply.send(Ok((self.generation, current_pid())));
                }
                ShellJob::Detach { pid } => {
                    self.shell_registry.detach(pid);
                    if self.shell_registry.shell_count() == 0 {
                        self.dispatch(HostCommand::SetWindowCount { count: 0 })?;
                    }
                }
                ShellJob::SetWindowCount { pid, count } => {
                    self.shell_registry.set_window_count(pid, count);
                }
                ShellJob::Heartbeat { pid, window_count } => {
                    self.shell_registry.heartbeat(pid, window_count);
                }
                ShellJob::UiCall {
                    method,
                    args,
                    reply,
                } => {
                    // 应用级显式退出（File > Quit / Ctrl+Q / 托盘菜单）由 Shell 以
                    // UiCall `host_request_shutdown` 发出：它与“最后一个窗口自然关闭”
                    // （SetWindowCount { 0 }）不同，常驻开启时也必须真正结束 Host。
                    if method == "host_request_shutdown" {
                        // 先把 Ok(null) 回执交给 Shell IPC 线程，并只记下退出宽限
                        // 期；supervisor_tick 末尾看到 Shell 子进程退出（或宽限期
                        // 到）才 dispatch(RequestShutdown) → begin_shutdown。这样
                        // Shell 随后的 teardown UiCall（stop_all_session_logging
                        // 等）还能被正常应答，UI 的 worker.shutdown 不必等到
                        // grace 强制关闭连接；常驻与非驻都立即退出。
                        let _ = reply.send(Ok(serde_json::Value::Null));
                        self.shell_quit_deadline =
                            Some(Instant::now() + Duration::from_millis(500));
                        continue;
                    }
                    let is_plugin_call = method.starts_with("plugin_");
                    let result = {
                        let mut runtime = self.runtime.borrow_mut();
                        let result = runtime_dispatch::dispatch(&mut runtime, &method, args);
                        if result.is_ok()
                            && !matches!(
                                method.as_str(),
                                "projection"
                                    | "projection_for_window"
                                    | "take_ui_dirty"
                                    | "poll_all_terminal_outputs"
                                    | "reduce_motion"
                                    | "ensure_debug_log_dir"
                                    | "selected_private_key_public_line"
                                    | "generated_private_key_public_line"
                                    | "active_session_logging_path"
                                    | "mcp_enabled"
                                    | "ui_language"
                                    | "main_window_id"
                                    | "window_of_tab"
                                    | "auto_copy_terminal_selection"
                                    | "plugin_ui_asset"
                                    | "send_active_terminal_key_fast"
                                    | "scroll_active_terminal_fast"
                                    | "scroll_active_terminal_to_bottom_fast"
                                    | "scroll_active_terminal_to_line_fast"
                                    | "begin_active_terminal_selection_at_fast"
                                    | "update_active_terminal_selection_at_fast"
                                    | "finish_active_terminal_selection_fast"
                                    | "select_word_in_active_terminal_at_fast"
                            )
                        {
                            runtime.mark_ui_dirty();
                        }
                        result
                    };
                    if is_plugin_call {
                        // Apply queued lifecycle commands and drain events before
                        // replying so the Shell sees the resulting state quickly.
                        let _ = self.pump_plugins();
                    }
                    let _ = reply.send(result);
                }
                ShellJob::HostTick { reply } => {
                    let (ui_dirty, terminal_dirty) = {
                        let mut runtime = self.runtime.borrow_mut();
                        let mut ui_dirty = false;
                        if runtime.mcp_tick(std::time::Instant::now()) {
                            ui_dirty = true;
                        }
                        if let Some(rx) = self.connect_job_rx.as_ref() {
                            while let Ok(message) = rx.try_recv() {
                                let _ = runtime.apply_connect_job_message(message);
                                ui_dirty = true;
                            }
                        }
                        if runtime.expire_stalled_connect_jobs() {
                            ui_dirty = true;
                        }
                        if let Some(rx) = self.sftp_job_rx.as_ref() {
                            while let Ok(message) = rx.try_recv() {
                                let _ = runtime.apply_sftp_job_message(message);
                                ui_dirty = true;
                            }
                        }
                        // SFTP probes/listings run on the control worker; the
                        // Host tick only queues them and applies their results,
                        // so a slow/hung SFTP operation can no longer freeze
                        // Shell UiCall/HostTick handling.
                        if runtime.pump_sftp_control() {
                            ui_dirty = true;
                        }
                        if runtime.poll_proxy_test_result() {
                            ui_dirty = true;
                        }
                        if runtime.pump_login_script() {
                            ui_dirty = true;
                        }
                        if runtime.pending_remote_edit.is_some()
                            || runtime.is_sftp_listing_loading()
                        {
                            ui_dirty = true;
                        }
                        // Terminal polling also folds in projection-visible
                        // state changes (unread badges, session state, sync
                        // chips, SFTP cwd follow, dataflow flags). A tick is
                        // terminal-only only when none of those changed; any
                        // fingerprint change still needs a full projection
                        // refetch, exactly like the old aggregate dirty.
                        let before = TickUiFingerprint::capture(&runtime);
                        let polled = match runtime.poll_all_terminal_outputs_dirty() {
                            Ok(dirty) => dirty,
                            Err(error) => {
                                tracing::warn!(error = %error, "host terminal poll failed");
                                false
                            }
                        };
                        let projection_changed =
                            polled && before != TickUiFingerprint::capture(&runtime);
                        let terminal_dirty = polled && !projection_changed;
                        if projection_changed {
                            ui_dirty = true;
                        }
                        // Consumed last so a UI-dirty mark set by the poll
                        // itself is still folded into this tick.
                        if runtime.take_ui_dirty() {
                            ui_dirty = true;
                        }
                        (ui_dirty, terminal_dirty)
                    };
                    let pending = {
                        let mut runtime = self.runtime.borrow_mut();
                        std::mem::take(&mut runtime.pending_session_workers)
                    };
                    for worker in pending {
                        let _ = self.adopt_session_worker(worker);
                    }
                    let plugin_dirty = self.pump_plugins();
                    let ui_dirty = ui_dirty || plugin_dirty;
                    let _ = reply.send(Ok(HostTickReply {
                        dirty: ui_dirty || terminal_dirty,
                        ui_dirty,
                        terminal_dirty,
                        window_count: self.shell_registry.total_windows(),
                        shutdown: self.shutdown_requested,
                    }));
                }
                ShellJob::GetProjection { window_id, reply } => {
                    let runtime = self.runtime.borrow();
                    let value = projection_json(&runtime.projection_for_window(window_id));
                    let _ = reply.send(Ok(value));
                }
                ShellJob::GetTerminalSnapshot {
                    window_id,
                    secondary,
                    reply,
                } => {
                    let runtime = self.runtime.borrow();
                    let snap = capture_terminal_snapshot(&runtime, window_id, secondary);
                    let _ = reply.send(Ok(snap));
                }
                ShellJob::GetPaneTerminalSnapshot {
                    window_id,
                    pane_id,
                    reply,
                } => {
                    let runtime = self.runtime.borrow();
                    let snap = capture_pane_terminal_snapshot(&runtime, window_id, pane_id);
                    let _ = reply.send(Ok(snap));
                }
            }
        }
        Ok(())
    }

    /// Pump the plugin hub: request timeouts, bounded auto restarts, lifecycle
    /// commands (spawn/stop) and events applied to the runtime. Returns `true`
    /// when runtime plugin state changed (UI dirty is marked here).
    fn pump_plugins(&mut self) -> bool {
        self.plugin_host.poll_timeouts();
        self.plugin_host.enqueue_due_restarts();
        let mut dirty = self.apply_plugin_management_outcomes();
        let commands = self.plugin_host.take_commands();
        for command in commands {
            match command {
                PluginCommand::Start { id, manual } => self.start_plugin_process(&id, manual),
                PluginCommand::Stop { id } => self.stop_plugin_process(&id),
                PluginCommand::Restart { id, manual } => {
                    self.stop_plugin_process(&id);
                    self.start_plugin_process(&id, manual);
                }
                PluginCommand::Fail { id, error } => {
                    self.stop_plugin_process(&id);
                    self.plugin_host.mark_failed(&id, error);
                }
            }
        }
        let events = self.plugin_host.take_events();
        {
            let mut runtime = self.runtime.borrow_mut();
            for event in events {
                if runtime.apply_plugin_event(event) {
                    dirty = true;
                }
            }
            if runtime.prune_plugin_state() {
                dirty = true;
            }
            if dirty {
                runtime.mark_ui_dirty();
            }
        }
        dirty
    }

    /// Applies results from the background plugin-management jobs (install
    /// copy / directory rescan) on the Host main loop. Registers installs,
    /// reconciles hub and runtime cards, surfaces failures in the status bar
    /// text and marks the UI dirty.
    fn apply_plugin_management_outcomes(&mut self) -> bool {
        let outcomes = self.plugin_host.take_management_results();
        if outcomes.is_empty() {
            return false;
        }
        let mut dirty = false;
        for outcome in outcomes {
            match outcome {
                PluginManagementOutcome::Refresh { result } => match result {
                    Ok(scan) => {
                        let count = scan.len();
                        match self.plugin_host.apply_installed_scan(scan.clone()) {
                            Ok(report) => {
                                tracing::info!(
                                    added = ?report.added,
                                    removed = ?report.removed,
                                    changed = ?report.changed,
                                    restarted = ?report.restarted,
                                    "plugin directory rescanned"
                                );
                                let mut runtime = self.runtime.borrow_mut();
                                runtime.reconcile_installed_plugins(scan);
                                runtime.set_status_kind(
                                    "plugin-refreshed",
                                    format!("Plugins rescanned: {count} installed."),
                                    count.to_string(),
                                    String::new(),
                                );
                                runtime.finish_plugin_management(None);
                                runtime.mark_ui_dirty();
                            }
                            Err(error) => {
                                let mut runtime = self.runtime.borrow_mut();
                                runtime.set_status_kind(
                                    "plugin-refresh-failed",
                                    format!("Could not scan plugins: {error}"),
                                    error.to_string(),
                                    String::new(),
                                );
                                runtime.finish_plugin_management(Some(format!(
                                    "Could not scan plugins: {error}"
                                )));
                                runtime.mark_ui_dirty();
                            }
                        }
                        dirty = true;
                    }
                    Err(error) => {
                        let mut runtime = self.runtime.borrow_mut();
                        runtime.set_status_kind(
                            "plugin-refresh-failed",
                            format!("Could not scan plugins: {error}"),
                            error.to_string(),
                            String::new(),
                        );
                        runtime.finish_plugin_management(Some(format!(
                            "Could not scan plugins: {error}"
                        )));
                        runtime.mark_ui_dirty();
                        dirty = true;
                    }
                },
                PluginManagementOutcome::Install { result } => {
                    dirty = true;
                    match *result {
                        Ok(plugin) => {
                            let id = plugin.id.clone();
                            let store_result = {
                                let mut store = PluginStore::new(&self.config_dir);
                                store.register(&id, true)
                            };
                            if let Err(error) = store_result {
                                let _ = plugins::remove_installed_plugin_dir(&self.config_dir, &id);
                                let mut runtime = self.runtime.borrow_mut();
                                runtime.set_status_kind(
                                    "plugin-install-failed",
                                    format!("Could not register plugin `{id}`: {error}"),
                                    error.to_string(),
                                    String::new(),
                                );
                                runtime.finish_plugin_management(Some(format!(
                                    "Could not install plugin: could not register plugin `{id}`: {error}"
                                )));
                                runtime.mark_ui_dirty();
                            } else if let Err(error) =
                                self.plugin_host.apply_install(plugin.clone())
                            {
                                let _ = plugins::remove_installed_plugin_dir(&self.config_dir, &id);
                                let mut store = PluginStore::new(&self.config_dir);
                                let _ = store.remove(&id);
                                let _ = store.delete_settings(&id);
                                let mut runtime = self.runtime.borrow_mut();
                                runtime.set_status_kind(
                                    "plugin-install-failed",
                                    format!("Could not install plugin `{id}`: {error}"),
                                    error.to_string(),
                                    String::new(),
                                );
                                runtime.finish_plugin_management(Some(format!(
                                    "Could not install plugin: could not install plugin `{id}`: {error}"
                                )));
                                runtime.mark_ui_dirty();
                            } else {
                                let mut runtime = self.runtime.borrow_mut();
                                runtime.register_installed_plugin(plugin, true);
                                runtime.set_status_kind(
                                    "plugin-installed",
                                    format!("Installed plugin `{id}`."),
                                    id.clone(),
                                    String::new(),
                                );
                                runtime.finish_plugin_management(None);
                                runtime.mark_ui_dirty();
                            }
                        }
                        Err(error) => {
                            let mut runtime = self.runtime.borrow_mut();
                            runtime.set_status_kind(
                                "plugin-install-failed",
                                format!("Could not install plugin: {error}"),
                                error.clone(),
                                String::new(),
                            );
                            runtime.finish_plugin_management(Some(format!(
                                "Could not install plugin: {error}"
                            )));
                            runtime.mark_ui_dirty();
                        }
                    }
                }
            }
            self.plugin_host.finish_management();
        }
        dirty
    }

    fn start_plugin_process(&mut self, id: &str, manual: bool) {
        let Some(spec) = self.plugin_host.begin_start(id, manual) else {
            return;
        };
        if let Err(error) = self.spawn_plugin_process(&spec) {
            tracing::warn!(
                plugin = %spec.plugin_id,
                %error,
                "failed to start plugin process"
            );
            self.plugin_host.fail_start(
                &spec.plugin_id,
                spec.generation,
                format!("failed to start plugin: {error}"),
            );
        }
    }

    fn spawn_plugin_process(&mut self, spec: &plugins::PluginStartSpec) -> AppResult<()> {
        let data_dir = plugins::plugin_data_dir(&self.config_dir, &spec.plugin_id);
        let (listener, endpoint, token) = plugins::bind_plugin_endpoint()?;
        let child = plugins::spawn_plugin_process(
            &self.config_dir,
            &spec.manifest,
            &spec.install_dir,
            &data_dir,
            &endpoint,
            &token,
        )?;
        let pid = child.id();
        if pid != current_pid() {
            let _ = self.track_child_pid(pid);
        }
        let Some(alive) = self
            .plugin_host
            .attach_process(&spec.plugin_id, spec.generation, pid)
        else {
            let _ = super::liveness::force_terminate_pid(pid);
            return Ok(());
        };
        self.children.push(TrackedChild {
            pid,
            child,
            role: ChildRole::Plugin {
                id: spec.plugin_id.clone(),
            },
            session_id: None,
        });
        if let Err(error) = plugins::spawn_connection_worker(
            self.plugin_host.clone(),
            listener,
            spec.plugin_id.clone(),
            spec.generation,
            token,
            alive,
        ) {
            self.plugin_host.fail_generation(
                &spec.plugin_id,
                spec.generation,
                format!("failed to start plugin connection worker: {error}"),
            );
            let _ = super::liveness::force_terminate_pid(pid);
        }
        Ok(())
    }

    fn stop_plugin_process(&mut self, id: &str) {
        self.plugin_host.mark_stopped(id);
        self.terminate_plugin_children(id);
    }

    fn terminate_plugin_children(&mut self, id: &str) {
        for tracked in &mut self.children {
            if matches!(&tracked.role, ChildRole::Plugin { id: plugin_id } if plugin_id == id) {
                let _ = tracked.child.kill();
                let _ = tracked.child.wait();
            }
        }
        self.children.retain(|tracked| {
            !matches!(&tracked.role, ChildRole::Plugin { id: plugin_id } if plugin_id == id)
        });
    }

    /// Adopt a SessionWorker already spawned by the connect path.
    pub fn adopt_session_worker(
        &mut self,
        worker: super::session_ipc::SessionWorkerChild,
    ) -> AppResult<()> {
        let session_id = worker.session_id;
        let pid = worker.pid;
        self.dispatch(HostCommand::WorkerStarted {
            session_id: session_id.clone(),
            pid,
        })?;
        self.children.push(TrackedChild {
            pid,
            child: worker.child,
            role: ChildRole::SessionWorker,
            session_id: Some(session_id),
        });
        Ok(())
    }

    /// Ensure an out-of-process MCP daemon matches Settings bind/port/token.
    ///
    /// Returns `Ok(true)` when the listener status should be refreshed.
    pub fn reconcile_mcp_daemon(
        &mut self,
        enabled: bool,
        bind_host: &str,
        port: u16,
        token: &str,
        api_key: &str,
    ) -> AppResult<bool> {
        if !enabled {
            self.mcp_failed_fingerprint = None;
            return Ok(self.stop_mcp_daemon());
        }
        if self.bridge.is_none() {
            return Err(AppError::new(
                "host bridge is not running; cannot start MCP daemon",
            ));
        }
        if self
            .mcp_failed_fingerprint
            .as_ref()
            .is_some_and(|(h, p, t, k)| h == bind_host && *p == port && t == token && k == api_key)
        {
            return Ok(false);
        }
        if self
            .mcp_daemon_fingerprint
            .as_ref()
            .is_some_and(|(h, p, t, k)| h == bind_host && *p == port && t == token && k == api_key)
            && self.mcp_pid.is_some_and(super::liveness::process_is_alive)
        {
            return Ok(false);
        }
        let _ = self.stop_mcp_daemon();
        let child = spawn_mcp_daemon(
            &self.config_dir,
            bind_host,
            port,
            token,
            api_key,
            self.generation,
        )?;
        let pid = child.id();
        if pid != current_pid() {
            let _ = self.track_child_pid(pid);
        }
        self.mcp_pid = Some(pid);
        self.mcp_failed_fingerprint = None;
        self.mcp_daemon_fingerprint = Some((
            bind_host.to_owned(),
            port,
            token.to_owned(),
            api_key.to_owned(),
        ));
        self.children.push(TrackedChild {
            pid,
            child,
            role: ChildRole::McpDaemon,
            session_id: None,
        });
        self.pending_events.push(HostEvent::McpStatus {
            ready: true,
            detail: format!("mcp-daemon pid {pid} on {bind_host}:{port}"),
        });
        Ok(true)
    }

    fn stop_mcp_daemon(&mut self) -> bool {
        let had = self.mcp_daemon_fingerprint.take().is_some() || self.mcp_pid.is_some();
        if !had {
            // Called from every supervisor tick while MCP is disabled; do not
            // touch process state when nothing is running.
            return false;
        }
        if let Some(pid) = self.mcp_pid {
            let _ = super::liveness::terminate_pid(pid);
            self.children.retain(|tracked| tracked.child.id() != pid);
        }
        self.mcp_pid = None;
        had
    }

    #[must_use]
    #[allow(dead_code)]
    pub fn config_dir(&self) -> &Path {
        &self.config_dir
    }

    #[must_use]
    pub fn generation(&self) -> u64 {
        self.generation
    }

    #[must_use]
    pub fn runtime(&self) -> Rc<RefCell<AppRuntime>> {
        Rc::clone(&self.runtime)
    }

    #[must_use]
    pub fn window_count(&self) -> u32 {
        self.window_count
    }

    #[must_use]
    pub fn shell_registry_shell_count(&self) -> usize {
        self.shell_registry.shell_count()
    }

    #[must_use]
    #[allow(dead_code)] // used by HostService unit tests
    pub fn shutdown_requested(&self) -> bool {
        self.shutdown_requested
    }

    /// Assign a child pid to the Host job (best-effort).
    pub fn track_child_pid(&self, pid: u32) -> AppResult<()> {
        if let Some(job) = self.job.as_ref() {
            job.assign_pid(pid)?;
        }
        Ok(())
    }

    pub fn dispatch(&mut self, command: HostCommand) -> AppResult<()> {
        match command {
            HostCommand::SetWindowCount { count } => {
                self.window_count = count;
                // 窗口数归零只是“最后一个窗口自然关闭”。常驻托盘时它不结束
                // Host（MCP 继续运行，托盘仍可重新打开窗口）；显式退出走
                // `RequestShutdown`（托盘“退出 gTerm”/应用 quit），始终真正关机。
                if count == 0 && !self.resident_in_tray() {
                    self.begin_shutdown()?;
                }
            }
            HostCommand::RequestShutdown => {
                self.begin_shutdown()?;
            }
            HostCommand::WorkerStarted { session_id, pid } => {
                self.active_session_workers.insert(session_id, pid);
                // Never assign the Host process itself into its own job.
                if pid != current_pid() {
                    let _ = self.track_child_pid(pid);
                }
            }
            HostCommand::WorkerExited { session_id, pid } => {
                if pid != 0
                    && self
                        .active_session_workers
                        .get(&session_id)
                        .is_some_and(|&active_pid| active_pid != pid)
                {
                    tracing::debug!(
                        session_id = %session_id,
                        exited_pid = pid,
                        "ignoring exited stale session worker"
                    );
                    return Ok(());
                }
                if pid == 0 || self.active_session_workers.get(&session_id).copied() == Some(pid) {
                    self.active_session_workers.remove(&session_id);
                }
                // Surface the crash to the Shell through the projection instead
                // of leaving the tab "connected" until a poll notices.
                self.runtime
                    .borrow_mut()
                    .mark_session_worker_exited(&session_id);
                self.pending_events
                    .push(HostEvent::WorkerFaulted { session_id });
            }
            HostCommand::McpStarted { pid } => {
                if pid != current_pid() {
                    let _ = self.track_child_pid(pid);
                }
                self.mcp_pid = Some(pid);
                self.pending_events.push(HostEvent::McpStatus {
                    ready: true,
                    detail: format!("mcp pid {pid}"),
                });
            }
            HostCommand::McpExited => {
                self.mcp_pid = None;
                if let Some(fp) = self.mcp_daemon_fingerprint.take() {
                    self.mcp_failed_fingerprint = Some(fp);
                }
                self.runtime.borrow_mut().set_mcp_listener_status(
                    crate::runtime::mcp::McpListenerStatus::Failed {
                        message: "MCP daemon exited unexpectedly".to_owned(),
                    },
                );
                self.pending_events.push(HostEvent::McpStatus {
                    ready: false,
                    detail: "mcp exited".to_owned(),
                });
            }
            HostCommand::Heartbeat {
                generation,
                role,
                pid,
            } => {
                if generation != self.generation {
                    return Err(AppError::new(format!(
                        "heartbeat generation mismatch from {role} pid {pid}: got {generation}, host {}",
                        self.generation
                    )));
                }
            }
        }
        Ok(())
    }

    #[allow(dead_code)]
    pub fn take_events(&mut self) -> Vec<HostEvent> {
        std::mem::take(&mut self.pending_events)
    }

    /// Host shutdown sequence: stop MCP, disconnect workers, force-kill leftovers,
    /// clear run-state and close the bridge.
    ///
    /// Workers are asked to disconnect first (their shell handles are dropped),
    /// then given a short grace period before being terminated. The Job Object
    /// remains the final safety net on Windows.
    pub fn begin_shutdown(&mut self) -> AppResult<()> {
        if self.shutdown_requested {
            return Ok(());
        }
        self.shutdown_requested = true;
        self.shell_quit_deadline = None;
        self.pending_events.push(HostEvent::ShutdownStarted);
        // 1. MCP daemon first: it holds no session state.
        let _ = self.stop_mcp_daemon();
        // Stop plugins: cancel in-flight requests, close connections, kill
        // their child processes (the reaping loop below waits for them).
        self.plugin_host.shutdown();
        for tracked in &mut self.children {
            if matches!(&tracked.role, ChildRole::Plugin { .. }) {
                let _ = tracked.child.kill();
            }
        }
        // 2. Ask workers to disconnect and give them a moment to exit.
        self.runtime.borrow_mut().disconnect_all_sessions();
        let deadline = Instant::now() + Duration::from_secs(3);
        while !self.children.is_empty() && Instant::now() < deadline {
            self.poll_children();
            if !self.children.is_empty() {
                std::thread::sleep(Duration::from_millis(20));
            }
        }
        // 3. Force-kill anything that ignored the disconnect.
        for tracked in &mut self.children {
            let _ = super::liveness::force_terminate_pid(tracked.child.id());
        }
        self.children.clear();
        // 4. Close the bridge so second launches stop finding this Host.
        if let Some(bridge) = self.bridge.take() {
            bridge.shutdown();
        }
        tracing::info!(
            generation = self.generation,
            role = ProcessRole::Host.as_str(),
            "host shutdown sequence started"
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    fn runtime_in(temp: &TempDir) -> AppRuntime {
        AppRuntime::new(temp.path().to_path_buf()).expect("runtime")
    }

    #[test]
    fn zero_windows_requests_shutdown() {
        let temp = TempDir::new().expect("temp");
        let host = HostService::start(runtime_in(&temp)).expect("host");
        {
            let mut host = host.borrow_mut();
            host.dispatch(HostCommand::SetWindowCount { count: 1 })
                .expect("set");
            assert!(!host.shutdown_requested());
            host.dispatch(HostCommand::SetWindowCount { count: 0 })
                .expect("zero");
            assert!(host.shutdown_requested());
            let events = host.take_events();
            assert!(events
                .iter()
                .any(|event| matches!(event, HostEvent::ShutdownStarted)));
        }
    }

    #[test]
    fn worker_registration_is_bookkeeping_only() {
        let temp = TempDir::new().expect("temp");
        let host = HostService::start(runtime_in(&temp)).expect("host");
        // Use a non-self pid so we do not AssignProcessToJobObject(self).
        host.borrow_mut()
            .dispatch(HostCommand::WorkerStarted {
                session_id: "ses_1".to_owned(),
                pid: 1,
            })
            .expect("worker");
        assert!(!host.borrow().shutdown_requested());
        // No run-state file is created anymore.
        assert!(!temp.path().join("run-state.json").exists());
    }

    #[test]
    fn resident_host_survives_zero_windows_but_explicit_shutdown_still_ends_it() {
        let temp = TempDir::new().expect("temp");
        let mut runtime = runtime_in(&temp);
        runtime.config_document.ui.resident_in_tray = true;
        let host = HostService::start(runtime).expect("host");
        host.borrow_mut().set_tray_host(true);
        {
            let mut host = host.borrow_mut();
            host.dispatch(HostCommand::SetWindowCount { count: 1 })
                .expect("set");
            // 常驻：最后一个窗口自然关闭（窗口数归零）不结束 Host。
            host.dispatch(HostCommand::SetWindowCount { count: 0 })
                .expect("zero");
            assert!(
                !host.shutdown_requested(),
                "resident Host must keep running after the last window closes"
            );
            // 显式退出（托盘“退出 gTerm”/应用 Quit 走 RequestShutdown）始终生效。
            host.dispatch(HostCommand::RequestShutdown)
                .expect("explicit quit");
            assert!(
                host.shutdown_requested(),
                "explicit quit must end a resident Host"
            );
        }
    }

    #[test]
    fn headless_host_stays_non_resident_even_when_the_config_flag_is_on() {
        let temp = TempDir::new().expect("temp");
        let mut runtime = runtime_in(&temp);
        runtime.config_document.ui.resident_in_tray = true;
        let host = HostService::start(runtime).expect("host");
        // `gterm --host`（spawn_shell = false）不显示托盘，也不标记 tray_host：
        // 窗口数归零仍然按旧行为结束 Host，不会静默常驻。
        assert!(!host.borrow().resident_in_tray());
        host.borrow_mut()
            .dispatch(HostCommand::SetWindowCount { count: 0 })
            .expect("zero");
        assert!(host.borrow().shutdown_requested());
    }

    #[test]
    fn stale_worker_exit_does_not_drop_reconnected_session() {
        let temp = TempDir::new().expect("temp");
        let host = HostService::start(runtime_in(&temp)).expect("host");
        let mut host = host.borrow_mut();

        host.dispatch(HostCommand::WorkerStarted {
            session_id: "ses_1".to_owned(),
            pid: 1001,
        })
        .expect("start old worker");
        host.dispatch(HostCommand::WorkerStarted {
            session_id: "ses_1".to_owned(),
            pid: 1002,
        })
        .expect("start reconnected worker");

        host.dispatch(HostCommand::WorkerExited {
            session_id: "ses_1".to_owned(),
            pid: 1001,
        })
        .expect("stale worker exit");
        assert!(
            host.take_events().is_empty(),
            "stale worker exit must not fault the active reconnected session"
        );

        host.dispatch(HostCommand::WorkerExited {
            session_id: "ses_1".to_owned(),
            pid: 1002,
        })
        .expect("active worker exit");
        assert!(host
            .take_events()
            .into_iter()
            .any(|event| matches!(event, HostEvent::WorkerFaulted { session_id } if session_id == "ses_1")));
    }

    fn host_tick_reply(host: &mut HostService) -> HostTickReply {
        let (tx, rx) = crate::host::shell_jobs::oneshot();
        host.shell_jobs.push(ShellJob::HostTick { reply: tx });
        host.drain_shell_jobs().expect("drain shell jobs");
        rx.try_recv().expect("tick reply").expect("tick result")
    }

    /// Replace the active session's shell with an offline test shell that has
    /// `output` bytes pending for the next terminal poll.
    fn attach_test_shell_output(runtime: &mut AppRuntime, output: &[u8]) {
        let session_key = runtime.active_session_id.clone().expect("active session");
        let shell_config = runtime.sessions[&session_key].ssh_config.clone();
        let mut shell =
            yshell_test_support::TestShellSession::open(&shell_config).expect("test shell");
        shell.clear_pending_output();
        shell.push_pending_output(output.to_vec());
        runtime
            .sessions
            .get_mut(&session_key)
            .expect("session")
            .attach_shell_session(Box::new(shell));
    }

    /// Pending terminal output with no projection-visible state change marks
    /// only `terminal_dirty`; a UI change (mark_ui_dirty / UiCall) marks only
    /// `ui_dirty`; the aggregate `dirty` keeps the old meaning.
    #[test]
    fn host_tick_splits_terminal_output_from_ui_dirty() {
        let temp = TempDir::new().expect("temp");
        let mut runtime = runtime_in(&temp);
        runtime
            .handle_quick_connect("alice@example.com:2200")
            .expect("quick connect");
        attach_test_shell_output(&mut runtime, b"one\r\n");
        let _ = runtime.take_ui_dirty();
        let host = HostService::start(runtime).expect("host");
        let mut host = host.borrow_mut();
        let _ = host.runtime.borrow_mut().take_ui_dirty();

        // Prime the dataflow-flag baseline: the first output tick may also
        // light the projection's activity indicator (a UI change), so only
        // the aggregate dirty contract is asserted here.
        let primed = host_tick_reply(&mut host);
        assert!(
            primed.dirty,
            "output must still make the old aggregate dirty"
        );

        // Sustained output inside the activity hold window: the grid changed
        // but nothing the projection carries did, so this is terminal-only.
        attach_test_shell_output(&mut host.runtime.borrow_mut(), b"two\r\n");
        let _ = host.runtime.borrow_mut().take_ui_dirty();
        let terminal = host_tick_reply(&mut host);
        assert!(
            terminal.terminal_dirty,
            "pending terminal output must be terminal_dirty: {terminal:?}"
        );
        assert!(
            !terminal.ui_dirty,
            "output-only tick must not request a projection refresh: {terminal:?}"
        );
        assert!(
            terminal.dirty,
            "aggregate dirty = ui_dirty || terminal_dirty"
        );
        assert_eq!(
            terminal.dirty,
            terminal.ui_dirty || terminal.terminal_dirty,
            "aggregate dirty keeps the old OR contract"
        );

        host.runtime.borrow_mut().mark_ui_dirty();
        let ui = host_tick_reply(&mut host);
        assert!(ui.ui_dirty, "UI change must set ui_dirty: {ui:?}");
        assert!(
            !ui.terminal_dirty,
            "a UI-only tick must not be reported as terminal output: {ui:?}"
        );
        assert_eq!(ui.dirty, ui.ui_dirty || ui.terminal_dirty);
    }

    #[test]
    fn host_tick_ui_only_change_keeps_terminal_clean() {
        let temp = TempDir::new().expect("temp");
        let runtime = runtime_in(&temp);
        let host = HostService::start(runtime).expect("host");
        let mut host = host.borrow_mut();
        let _ = host.runtime.borrow_mut().take_ui_dirty();

        host.runtime.borrow_mut().mark_ui_dirty();
        let reply = host_tick_reply(&mut host);
        assert!(reply.ui_dirty, "UI change must set ui_dirty: {reply:?}");
        assert!(!reply.terminal_dirty, "no terminal output: {reply:?}");
        assert!(reply.dirty, "aggregate dirty must stay true");
    }
}
