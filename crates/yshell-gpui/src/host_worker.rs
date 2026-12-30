//! Sole blocking Shell IPC worker for the GPUI window.
//!
//! The GPUI thread never blocks on a socket. It sends [`HostCommand`]s to this
//! worker and receives [`HostEvent`]s back through an ordinary channel. The
//! worker uses the transport in `yshell-gpui-host`; all Host state remains
//! authoritative and is read back through `get_projection` / snapshots.
//!
//! # Behaviour mirrored from the Slint Shell (`remote_shell.rs`)
//!
//! * Startup: `connect_when_ready(..15 s)` → `attach(1)` → the three
//!   `prepare_*` / `request_master_password_unlock` UiCalls →
//!   `register_window [0]` → `focus_window [0]` → first projection + snapshot
//!   refresh → `set_window_count(1)` (the Slint Shell publishes the live count
//!   in `create_remote_window` after the first frame was applied).
//! * Tick (~16 ms): `host_tick`; a UI-dirty (or forced) tick refreshes
//!   `get_projection(0)` and `get_terminal_snapshot(0, false)`, as does a
//!   failed refresh, any UiCall (success or failure), a recovered tick failure
//!   or a Host restart. A terminal-only tick (`terminal_dirty` without
//!   `ui_dirty`) skips `get_projection` and refetches terminal snapshots from
//!   the cached projection. A legacy Host that only reports the aggregate
//!   `dirty` keeps the old full refresh. The Host projection is authoritative,
//!   so the UI is re-synced even when the Host reports `dirty == false`.
//! * Heartbeat: first successful tick and then roughly every 2 s, carrying the
//!   live window count. The Host's stale-shell pruner is 45 s.
//! * Consecutive `host_tick` failures: each failure is reported; after 3 the
//!   worker treats the Host as gone (`client.shutdown()`, no redial, no
//!   `detach`) and emits [`HostEvent::Exited`]. The Host is the single owner of
//!   the sessions, so the Shell must not try to start another one.
//! * Graceful stop (`HostCommand::Shutdown`, command-channel disconnect or
//!   `tick.shutdown`): `stop_all_session_logging` → `set_window_count(0)` →
//!   `detach` → local close (the Slint `shutdown_shell` sequence).
//! * Reconnect to the **same** Host process (a tick fails once, the client's
//!   own one-retry reconnect succeeds): refresh even when `dirty == false`,
//!   like Slint's `was_failing`; the window bootstrap is not re-run.
//! * **Host restart** (the `Attached { generation, host_pid }` reply changed,
//!   detected even when the reconnect happened inside one successful
//!   `host_tick`): the fresh Host's in-memory runtime has no window 0 and no
//!   New Tab (real `gterm.exe --host` returns `tabs = []` until the bootstrap
//!   runs), so the worker re-runs [`window_bootstrap`] (`prepare_*`,
//!   `request_master_password_unlock`, `register_window [0]`, `focus_window
//!   [0]`) before refreshing and re-publishes `set_window_count(1)`. Slint's
//!   `start_shell_timer` does not do this — it only refreshes after a reconnect
//!   — and therefore shows an empty workspace after a Host restart. Every
//!   bootstrap call is idempotent on a live Host, and it only runs when the Host
//!   identity changed.
//! * Bounded, idempotent shutdown: `HostWorker::shutdown` first lets the
//!   worker finish the graceful sequence above; if a slow in-flight call has
//!   not finished within [`SHUTDOWN_GRACE`] it closes the client locally (which
//!   wakes the blocked socket read at once) so the UI thread never waits for a
//!   60 s reply timeout. A forced close skips `detach`, but the Host
//!   auto-detaches on EOF. The initial connection wait is cancellable too.
//!
//! # Multi-window
//!
//! The worker tracks the set of live Host window ids (initially `{0}`). Every
//! UI-dirty/forced refresh polls `get_projection(id)` +
//! `get_terminal_snapshot(id, false)` for each live window and tags the emitted
//! [`HostEvent`]s with `window_id`; when a window's projection reports an active
//! split it also fetches `get_terminal_snapshot(id, true)`. A terminal-only tick
//! refetches snapshots from the cached projection (per-leaf frames are always
//! requested because the cached projection's frame ids may be older than the
//! live grid). New windows are always allocated by the
//! Host: `allocate_window` (File > New Window / second-launch `OpenWindow`) and
//! `move_tab_to_new_window` return the Host window id, which the worker records
//! and forwards as [`HostEvent::WindowOpened`]. `window_count` in
//! `set_window_count` / `heartbeat` always mirrors the live set. The GPUI layer
//! owns native windows; the worker only talks about Host window ids.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use serde_json::Value;
use yshell_gpui_host::{AttachedHost, HostClientError, HostShellClient, WireTerminalSnapshot};
use yshell_gpui_wire::ShellProjection;

/// The Host's initial/main window id (window 0 is bootstrapped at startup).
pub(crate) const WINDOW_ID: u64 = 0;
/// Parity with `connect_shell_client_attached` in `yshell-app/src/host/ensure.rs`.
const CONNECT_WAIT: Duration = Duration::from_secs(15);
const TICK_INTERVAL: Duration = Duration::from_millis(16);
/// Slint sends a heartbeat roughly every 125 ticks (~2 s).
const HEARTBEAT_INTERVAL: Duration = Duration::from_secs(2);
/// Slint warns on the first tick failure and shuts down after 3 in a row.
const MAX_CONSECUTIVE_TICK_FAILURES: u32 = 3;
/// How long `HostWorker::shutdown` lets the worker finish the graceful
/// `stop_all_session_logging` → `set_window_count(0)` → `detach` sequence (and a
/// tick already in flight) before the UI thread stops waiting and forces the
/// client closed. An idle worker exits in at most one tick (~16 ms).
const SHUTDOWN_GRACE: Duration = Duration::from_millis(1000);
/// After forcing the client closed: how long to wait for the worker to notice.
/// Covers a dial already in flight (a refused loopback connect takes ~2 s on
/// Windows and cannot be interrupted); once it returns the worker exits at once.
const SHUTDOWN_FORCE_WAIT: Duration = Duration::from_millis(2600);

/// Status text reported before exiting after the Host stopped answering.
const HOST_LOST: &str = "Host connection lost (3 consecutive tick failures); shutting down";

/// The Host's decision for a native window-close request
/// (`request_close_window` in the Host dialog dispatch).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseWindowAction {
    /// Close the window now (the Host has already closed its tabs).
    CloseNow,
    /// The Host set a per-window close-pending flag: the projection carries
    /// `close_window_confirm_visible` and the view must show confirm/cancel.
    ConfirmClose,
    /// Last window with active connections: the Host did not set a pending
    /// flag (the quit prompt is Shell-local, as in the Slint shell). The view
    /// shows its quit confirmation and confirms through
    /// [`HostCommand::ConfirmCloseWindow`].
    ConfirmQuit,
}

#[derive(Debug)]
pub enum HostCommand {
    /// One Shell→Host UI call. The Host returns its own JSON result, but the
    /// authoritative state is refreshed afterwards with a projection/snapshot
    /// read, never patched from this result.
    UiCall { method: String, args: Value },
    /// Fetch one prompt image asset: `plugin_ui_asset([asset_id, revision])`.
    /// Unlike [`HostCommand::UiCall`] the reply value is kept and forwarded to
    /// the UI as [`HostEvent::PluginUiAsset`]; it is not a projection refresh.
    PluginUiAsset { asset_id: String, revision: u64 },
    /// Copy the host-owned terminal selection and return its text to the UI
    /// clipboard.
    CopySelection,
    /// Copy the active terminal line on the Host into its clipboard mirror,
    /// then read the mirror back and put it on the OS clipboard.
    CopyCurrentLine,
    /// Copy the visible terminal screen on the Host into its clipboard mirror,
    /// then read the mirror back and put it on the OS clipboard.
    CopyVisibleText,
    /// Automatic copy (selection finished): the Host copies the active terminal
    /// selection to its clipboard mirror and returns the text to put on the OS
    /// clipboard. Unlike [`HostCommand::CopySelection`] this is the Slint
    /// `auto_copy_terminal_selection` call_quiet path: no projection refresh is
    /// forced and a failure only surfaces as a status error.
    AutoCopySelection,
    /// Ask the Host to allocate/register/focus a fresh window (`allocate_window`,
    /// Host-authoritative id). The worker answers with `HostEvent::WindowOpened`.
    AllocateWindow,
    /// Ask the Host to move `tab_id` into a Host-allocated new window
    /// (`move_tab_to_new_window`). Answers with `HostEvent::WindowOpened`.
    MoveTabToNewWindow { tab_id: String },
    /// Move `tab_id` into the Host's main window (`main_window_id` +
    /// `move_tab_to_window`). No new OS window is opened.
    MoveTabToMainWindow { tab_id: String },
    /// Stop polling a Host window whose GPUI window is gone (e.g. an emptied
    /// secondary window or a tool window). The Host side is already settled by
    /// `close_window_tabs` / `confirm_close_window`.
    ForgetWindow { window_id: u64 },
    /// Native OS close button: ask the Host to classify the request
    /// (`request_close_window`) without closing the GPUI window yet.
    RequestCloseWindow { window_id: u64 },
    /// User confirmed closing the window: `confirm_close_window([id, dont_ask])`.
    /// On success the worker answers with `HostEvent::CloseWindowNow`.
    ConfirmCloseWindow { window_id: u64, dont_ask: bool },
    /// User cancelled the close confirmation: `cancel_close_window([id])`.
    CancelCloseWindow { window_id: u64 },
    /// Graceful shell shutdown: report zero windows, detach, close.
    Shutdown,
}

#[derive(Debug)]
pub enum HostEvent {
    /// Projection of one Host window (`projection_for_window(window_id)`).
    Projection {
        window_id: u64,
        projection: Box<ShellProjection>,
    },
    /// Active-pane terminal snapshot of one Host window.
    Snapshot {
        window_id: u64,
        snapshot: Option<Box<WireTerminalSnapshot>>,
    },
    /// Split-pane (secondary) terminal snapshot of one Host window. Only
    /// fetched while the projection reports `workspace_split.active`.
    /// Kept for the first non-focused leaf / Slint-compatible fallback; the
    /// per-leaf frames now come from [`HostEvent::LeafSnapshot`].
    SecondarySnapshot {
        window_id: u64,
        snapshot: Option<Box<WireTerminalSnapshot>>,
    },
    /// Stage F (Q7): one split leaf's own terminal snapshot, keyed by Host
    /// `pane_id`. Emitted only when that leaf's snapshot actually changed
    /// (tab/frame change, first frame, or the leaf stopped being a terminal —
    /// then `snapshot` is `None` and the UI must clear that leaf's frame).
    LeafSnapshot {
        window_id: u64,
        pane_id: i32,
        snapshot: Option<Box<WireTerminalSnapshot>>,
    },
    /// The Host registered a new window id. `allocate_window` (File > New
    /// Window), `move_tab_to_new_window`, or a second-launch `OpenWindow`
    /// notification. The UI opens a native GPUI window for this id.
    WindowOpened {
        window_id: u64,
    },
    /// Reply to [`HostCommand::PluginUiAsset`]: `Ok(png_base64)` or an error
    /// (Host returned null / an unexpected value / the call failed).
    PluginUiAsset {
        asset_id: String,
        revision: u64,
        result: Result<String, String>,
    },
    /// Answer to [`HostCommand::RequestCloseWindow`].
    CloseWindowDecision {
        window_id: u64,
        action: CloseWindowAction,
        active_count: i32,
        is_last: bool,
    },
    /// The Host confirmed the window close (`confirm_close_window`); the UI may
    /// now remove the native window. Its Host tabs are already closed.
    CloseWindowNow {
        window_id: u64,
    },
    /// Text from `copy_active_terminal_selection` (empty means nothing copied).
    Clipboard(Option<String>),
    Error(String),
    /// The worker stopped; the last window should close.
    Exited,
}

pub struct HostWorker {
    tx: Sender<HostCommand>,
    /// `Some(client)` while the worker is connected: `shutdown()` uses it to
    /// interrupt an in-flight IPC call once the graceful wait has expired.
    client: Arc<Mutex<Option<Arc<HostShellClient>>>>,
    join: Mutex<Option<JoinHandle<()>>>,
}

impl HostWorker {
    pub fn send(&self, command: HostCommand) {
        let _ = self.tx.send(command);
    }

    /// Explicit application quit (File → Quit / Ctrl+Q / menu Quit): tell the
    /// Host first (`host_request_shutdown`) so a resident Host, its MCP daemon
    /// and the tray icon exit too, then run the normal graceful teardown.
    ///
    /// Only for explicit quit actions — never for closing the last window,
    /// which in resident mode must leave the Host running in the tray.
    pub fn quit_application(&self) {
        self.send(HostCommand::UiCall {
            method: "host_request_shutdown".to_owned(),
            args: Value::Null,
        });
        self.shutdown();
    }

    /// Ask the worker to detach and wait for it. Bounded and idempotent.
    ///
    /// The graceful path is always tried first: `HostCommand::Shutdown` lets the
    /// worker finish its current IPC call, drain pending commands, run
    /// `stop_all_session_logging` → `set_window_count(0)` → `detach` and exit.
    /// For an idle worker that is at most one tick (~16 ms).
    ///
    /// The wait is bounded (safe from the UI thread / a window-close callback):
    /// if the worker is still inside a slow call after [`SHUTDOWN_GRACE`], the
    /// client is closed locally, which wakes its blocked socket read immediately
    /// and makes every later call fail fast; the worker then exits on its own.
    /// The forced path skips the detach, but the Host auto-detaches on EOF, so
    /// no zombie attachment is left. If the worker is stuck in an uninterruptible
    /// dial it is left to finish as a detached thread after
    /// [`SHUTDOWN_FORCE_WAIT`]; this call still returns, so quitting is bounded.
    ///
    /// Later calls (and `Drop` after an explicit call) are no-ops.
    pub fn shutdown(&self) {
        let _ = self.tx.send(HostCommand::Shutdown);
        let join = match self.join.lock() {
            Ok(mut guard) => guard.take(),
            Err(_) => None,
        };
        let Some(join) = join else {
            return; // already shut down, or another caller is waiting for it
        };
        if wait_for_exit(&join, SHUTDOWN_GRACE) {
            let _ = join.join();
            return;
        }
        // Grace expired: interrupt the in-flight IPC call, then give the worker
        // a short final window to leave its loop and finish the thread.
        if let Ok(slot) = self.client.lock() {
            if let Some(client) = slot.as_ref() {
                client.shutdown();
            }
        }
        if wait_for_exit(&join, SHUTDOWN_FORCE_WAIT) {
            let _ = join.join();
        } else {
            // Stuck in a dial that cannot be interrupted: never block the UI
            // thread indefinitely. Dropping the handle detaches the thread; it
            // observes the closed client and exits as soon as the dial returns.
            drop(join);
        }
    }
}

/// Poll `JoinHandle::is_finished` up to `timeout` (std has no timed join).
fn wait_for_exit(join: &JoinHandle<()>, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    loop {
        if join.is_finished() {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        thread::sleep(Duration::from_millis(2));
    }
}

impl Drop for HostWorker {
    /// Cover exit paths that never reach the explicit Quit action (e.g. the OS
    /// closing the last GPUI window): dropping the last handle still asks the
    /// worker to report zero windows and detach instead of leaving the Host to
    /// reap the dead socket.
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Starts the single Shell IPC thread. It connects when the Host's
/// `host-bridge.json` becomes available and keeps the UI updated from then on.
pub fn spawn(config_dir: PathBuf) -> (HostWorker, Receiver<HostEvent>) {
    let (command_tx, command_rx) = mpsc::channel();
    let (event_tx, event_rx) = mpsc::channel();
    let worker_events = event_tx.clone();
    let client_slot: Arc<Mutex<Option<Arc<HostShellClient>>>> = Arc::new(Mutex::new(None));
    let worker_client = Arc::clone(&client_slot);
    let join = thread::Builder::new()
        .name("gpui-host-ipc".to_owned())
        .spawn(move || worker_main(config_dir, command_rx, worker_events, worker_client));
    let join = match join {
        Ok(join) => Some(join),
        Err(error) => {
            // Surface a failed thread spawn instead of leaving the UI waiting
            // forever for Host events that can never arrive.
            let _ = event_tx.send(HostEvent::Error(format!(
                "Host worker spawn failed: {error}"
            )));
            let _ = event_tx.send(HostEvent::Exited);
            None
        }
    };
    (
        HostWorker {
            tx: command_tx,
            client: client_slot,
            join: Mutex::new(join),
        },
        event_rx,
    )
}

fn worker_main(
    config_dir: PathBuf,
    commands: Receiver<HostCommand>,
    events: Sender<HostEvent>,
    client_slot: Arc<Mutex<Option<Arc<HostShellClient>>>>,
) {
    let store_client = |client: Option<Arc<HostShellClient>>| {
        if let Ok(mut slot) = client_slot.lock() {
            *slot = client;
        }
    };

    // Connection wait, cancellable: the blocking `connect_when_ready` helper
    // would ignore `Shutdown` for up to `CONNECT_WAIT` (15 s). Commands the UI
    // sends meanwhile are kept for the normal command loop, never dropped.
    let mut deferred: VecDeque<HostCommand> = VecDeque::new();
    let Some(client) = connect_host(&config_dir, &commands, &mut deferred, &events) else {
        return;
    };

    // Live Host window ids owned by this Shell attachment. Window 0 is the
    // initial/main window bootstrapped below; every other id comes from the
    // Host's own `allocate_window` / `move_tab_to_new_window` replies.
    let mut windows: BTreeSet<u64> = BTreeSet::from([WINDOW_ID]);

    if let Err(error) = startup(&client, &windows) {
        // The Slint Shell's startup error path just drops the client (the Host
        // auto-detaches on EOF). Do not try to re-attach or send teardown
        // requests to a Host that just refused startup.
        // A locally forced shutdown (`client.is_closed()`) is not a Host error.
        if !client.is_closed() {
            let _ = events.send(HostEvent::Error(format!("Host startup failed: {error}")));
        }
        client.shutdown();
        let _ = events.send(HostEvent::Exited);
        return;
    }
    store_client(Some(Arc::clone(&client)));

    // Which Host process this Shell is attached to. A reconnect that reports a
    // different `(generation, host_pid)` means the Host restarted (fresh
    // in-memory runtime: no window 0, no New Tab), so the window bootstrap must
    // be re-run before refreshing. A reconnect to the same Host process keeps
    // this value and only refreshes, like Slint's `was_failing` path.
    let mut attached_host: Option<AttachedHost> = client.attached_host();

    // Stage F (Q7): per-window, per-leaf frame keys already delivered to the
    // UI. Owned by the loop so unchanged leaves are not re-requested on every
    // dirty tick; cleared on Host restart / reconnect / forgotten windows.
    let mut leaf_snapshots = LeafSnapshotState::default();

    // Latest projection per live window. A terminal-only tick reuses it to
    // decide which split leaves exist / whether secondary snapshots apply
    // without asking the Host for the whole projection again. Cleared on Host
    // restart / reconnect and when a window is forgotten.
    let mut latest_projections: BTreeMap<u64, ShellProjection> = BTreeMap::new();

    let mut force_refresh = match refresh(
        &client,
        &events,
        &windows,
        &mut leaf_snapshots,
        &mut latest_projections,
        true,
    ) {
        Ok(()) => false,
        Err(error) => {
            report_error(&client, &events, error);
            true
        }
    };
    // Slint publishes the live window count after the first projection and
    // terminal frame have been applied (`publish_window_count`).
    publish_window_count(&client, &events, &windows);

    let mut consecutive_tick_errors = 0u32;
    let mut last_heartbeat: Option<Instant> = None;
    let mut host_lost = false;

    loop {
        if client.is_closed() {
            // Locally forced close (HostWorker::shutdown grace expired): exit
            // quietly. The socket is already shut, so the Host auto-detaches.
            break;
        }
        // Drain every pending UI call before the next tick. Each call is
        // serialized by the client; UI state is refreshed after the batch.
        let mut stop = false;
        loop {
            let command = match deferred.pop_front() {
                Some(command) => Ok(command),
                None => commands.try_recv(),
            };
            match command {
                Ok(HostCommand::UiCall { method, args }) => {
                    // Refresh afterwards whether the call succeeded or not: the
                    // Host's projection is authoritative and a rejected call can
                    // still leave runtime state changed (Slint's
                    // `call_and_refresh` always re-projects).
                    force_refresh = true;
                    if let Err(error) = client.ui_call(&method, args) {
                        if client.is_closed() {
                            stop = true;
                            break;
                        }
                        let _ = events.send(HostEvent::Error(format!("{method}: {error}")));
                    }
                }
                Ok(HostCommand::PluginUiAsset { asset_id, revision }) => {
                    let result = client
                        .ui_call(
                            "plugin_ui_asset",
                            serde_json::json!([asset_id.clone(), revision]),
                        )
                        .map_err(|error| format!("plugin_ui_asset: {error}"))
                        .and_then(|value| match value {
                            Value::String(base64) if !base64.is_empty() => Ok(base64),
                            Value::String(_) | Value::Null => {
                                Err("plugin_ui_asset: image unavailable".to_owned())
                            }
                            other => Err(format!(
                                "plugin_ui_asset: expected PNG base64 string, got {other}"
                            )),
                        });
                    let _ = events.send(HostEvent::PluginUiAsset {
                        asset_id,
                        revision,
                        result,
                    });
                    if client.is_closed() {
                        stop = true;
                        break;
                    }
                }
                Ok(HostCommand::CopySelection) => {
                    force_refresh = true;
                    copy_selection(&client, &events);
                }
                Ok(HostCommand::CopyCurrentLine) => {
                    force_refresh = true;
                    copy_selection_with(&client, &events, "copy_active_terminal_current_line");
                }
                Ok(HostCommand::CopyVisibleText) => {
                    force_refresh = true;
                    copy_selection_with(&client, &events, "copy_active_terminal_visible_text");
                }
                Ok(HostCommand::AutoCopySelection) => {
                    // Mirrors Slint's call_quiet: no forced refresh here.
                    auto_copy_selection(&client, &events);
                }
                Ok(HostCommand::AllocateWindow) => {
                    force_refresh = true;
                    if let Err(error) = allocate_host_window(&client, &events, &mut windows) {
                        report_error(&client, &events, error);
                    }
                    if client.is_closed() {
                        stop = true;
                        break;
                    }
                }
                Ok(HostCommand::MoveTabToNewWindow { tab_id }) => {
                    force_refresh = true;
                    if let Err(error) =
                        move_tab_to_new_window(&client, &events, &mut windows, &tab_id)
                    {
                        report_error(&client, &events, error);
                    }
                    if client.is_closed() {
                        stop = true;
                        break;
                    }
                }
                Ok(HostCommand::MoveTabToMainWindow { tab_id }) => {
                    force_refresh = true;
                    if let Err(error) = move_tab_to_main_window(&client, &tab_id) {
                        report_error(&client, &events, error);
                    }
                    if client.is_closed() {
                        stop = true;
                        break;
                    }
                }
                Ok(HostCommand::ForgetWindow { window_id }) => {
                    leaf_snapshots.forget(window_id);
                    latest_projections.remove(&window_id);
                    let removed = windows.remove(&window_id);
                    let len = windows.len();
                    // Keep the Host's window_count in step with the windows the
                    // UI really still has. Never publish 0 here: the graceful
                    // shutdown sequence owns the zero report.
                    if removed && len > 0 {
                        publish_window_count(&client, &events, &windows);
                        force_refresh = true;
                    }
                }
                Ok(HostCommand::RequestCloseWindow { window_id }) => {
                    force_refresh = true;
                    if let Err(error) = request_close_window(&client, &events, window_id) {
                        report_error(&client, &events, error);
                    }
                    if client.is_closed() {
                        stop = true;
                        break;
                    }
                }
                Ok(HostCommand::ConfirmCloseWindow {
                    window_id,
                    dont_ask,
                }) => {
                    force_refresh = true;
                    if let Err(error) = confirm_close_window(&client, &events, window_id, dont_ask)
                    {
                        report_error(&client, &events, error);
                    }
                    if client.is_closed() {
                        stop = true;
                        break;
                    }
                }
                Ok(HostCommand::CancelCloseWindow { window_id }) => {
                    force_refresh = true;
                    if let Err(error) = cancel_close_window(&client, window_id) {
                        report_error(&client, &events, error);
                    }
                    if client.is_closed() {
                        stop = true;
                        break;
                    }
                }
                Ok(HostCommand::Shutdown) | Err(TryRecvError::Disconnected) => {
                    stop = true;
                    break;
                }
                Err(TryRecvError::Empty) => break,
            }
        }
        if stop {
            break;
        }
        if client.is_closed() {
            break;
        }

        match client.host_tick_detailed() {
            Ok(tick) => {
                let recovered = std::mem::take(&mut consecutive_tick_errors) > 0;
                if tick.shutdown {
                    break;
                }
                // A Host restart is detected by the attached Host identity, not
                // only by a failed tick: the client's own one-retry reconnect can
                // succeed inside a single `host_tick` call (then `recovered` is
                // false) while the fresh Host still has an empty runtime.
                let current_host = client.attached_host();
                let host_restarted = current_host.is_some() && current_host != attached_host;
                let mut bootstrap_done = false;
                if host_restarted {
                    match window_bootstrap(&client, &windows) {
                        Ok(()) => {
                            bootstrap_done = true;
                            attached_host = client.attached_host().or(current_host);
                            force_refresh = true;
                        }
                        Err(error) => {
                            if client.is_closed() {
                                break;
                            }
                            // Keep `attached_host` unchanged so the restart stays
                            // detected and the bootstrap is retried next tick.
                            let _ = events.send(HostEvent::Error(format!(
                                "window bootstrap after Host restart: {error}"
                            )));
                            force_refresh = true;
                        }
                    }
                }
                if recovered {
                    // Reconnected: refresh even when the tick says clean, so
                    // the status line and terminal frame are restored (Slint's
                    // `was_failing` path).
                    force_refresh = true;
                }
                // A second `yshell` launch reaches the Host as an `OpenWindow`
                // notification: the Host only asks, the Shell allocates and
                // opens the real OS window (mirrors Slint's second-launch path).
                let open_window_requested = client.take_open_window();
                if open_window_requested {
                    match allocate_host_window(&client, &events, &mut windows) {
                        Ok(()) => force_refresh = true,
                        Err(error) => report_error(&client, &events, error),
                    }
                }
                let republish_count = bootstrap_done;
                let ui_dirty = tick.ui_dirty;
                let terminal_dirty = tick.terminal_dirty;
                // A UI-dirty / forced tick refetches projections; a
                // terminal-only tick only needs fresh snapshots. UI-dirty also
                // fetches snapshots because the active tab / split / frame may
                // have changed with the projection.
                let need_projection = ui_dirty || force_refresh;
                let need_snapshots = need_projection || terminal_dirty;
                if need_snapshots {
                    // A reconnected / restarted Host may report the same frame
                    // ids for different content; never trust the old leaf keys
                    // or cached projections.
                    if host_restarted || recovered {
                        leaf_snapshots.clear();
                        latest_projections.clear();
                    }
                    match refresh(
                        &client,
                        &events,
                        &windows,
                        &mut leaf_snapshots,
                        &mut latest_projections,
                        need_projection,
                    ) {
                        Ok(()) => force_refresh = false,
                        Err(error) => {
                            // Keep retrying on the next tick even if the Host
                            // does not mark itself dirty again (e.g. a transport
                            // failure between the projection and snapshot).
                            report_error(&client, &events, error);
                            if client.is_closed() {
                                break;
                            }
                            force_refresh = true;
                        }
                    }
                }
                if republish_count {
                    publish_window_count(&client, &events, &windows);
                }
                // Slint heartbeats on its first tick and then every ~2 s with
                // the live window count. A heartbeat failure is non-fatal; the
                // next tick will discover a lost Host.
                if last_heartbeat.is_none_or(|last| last.elapsed() >= HEARTBEAT_INTERVAL) {
                    if let Err(error) = client.heartbeat(host_window_count(&windows)) {
                        report_error(&client, &events, format!("heartbeat: {error}"));
                    }
                    last_heartbeat = Some(Instant::now());
                }
            }
            Err(error) => {
                if client.is_closed() {
                    break;
                }
                consecutive_tick_errors = consecutive_tick_errors.saturating_add(1);
                let _ = events.send(HostEvent::Error(format!("host tick: {error}")));
                // The Host is the single owner: it was killed together with its
                // children (or is shutting down). Do not redial or detach while
                // the process tears down — Slint calls `client.shutdown()` and
                // quits. After 3 failures that is exactly what happens here.
                if consecutive_tick_errors >= MAX_CONSECUTIVE_TICK_FAILURES {
                    let _ = events.send(HostEvent::Error(HOST_LOST.to_owned()));
                    host_lost = true;
                    break;
                }
            }
        }

        // Commands are drained at the top of the next iteration, at most one
        // tick interval later. Never consume a command here and drop it.
        thread::sleep(TICK_INTERVAL);
    }

    if host_lost {
        // Terminal local teardown: the closed client never redials.
        client.shutdown();
    } else if !client.is_closed() {
        // Graceful stop (Shutdown / tick.shutdown / channel disconnect): the
        // Slint `shutdown_shell` sequence. A forced local close already happened
        // in `HostWorker::shutdown`, so there is nothing left to detach with.
        let _ = finish(&client);
    }
    store_client(None);
    let _ = events.send(HostEvent::Exited);
}

/// Emit a status error unless the client was force-closed by a local shutdown
/// (the UI is leaving; "…: connection closed" would only be noise).
fn report_error(client: &HostShellClient, events: &Sender<HostEvent>, message: impl Into<String>) {
    if !client.is_closed() {
        let _ = events.send(HostEvent::Error(message.into()));
    }
}

/// Wait for the Host bridge to accept a connection, like
/// [`HostShellClient::connect_when_ready`], but interruptible: it polls the
/// command channel between attempts so shutting the window while a Host is not
/// (yet) reachable does not block the UI thread for the full `CONNECT_WAIT`.
/// Any command other than `Shutdown` is kept in `deferred` for the normal
/// command loop. Emits `Error("Host connect failed: …")` + `Exited` when the
/// deadline expires; emits only `Exited` for a local shutdown.
fn connect_host(
    config_dir: &Path,
    commands: &Receiver<HostCommand>,
    deferred: &mut VecDeque<HostCommand>,
    events: &Sender<HostEvent>,
) -> Option<Arc<HostShellClient>> {
    let deadline = Instant::now() + CONNECT_WAIT;
    loop {
        let error = match HostShellClient::connect(config_dir) {
            Ok(client) => return Some(Arc::new(client)),
            Err(error) => error,
        };
        let now = Instant::now();
        if now >= deadline {
            let _ = events.send(HostEvent::Error(format!("Host connect failed: {error}")));
            let _ = events.send(HostEvent::Exited);
            return None;
        }
        let wait = (deadline - now).min(Duration::from_millis(50));
        match commands.recv_timeout(wait) {
            Ok(HostCommand::Shutdown) | Err(RecvTimeoutError::Disconnected) => {
                // Local shutdown before the Host was ever reached: the worker
                // still always terminates with `Exited`.
                let _ = events.send(HostEvent::Exited);
                return None;
            }
            Ok(command) => deferred.push_back(command),
            Err(RecvTimeoutError::Timeout) => {}
        }
    }
}

/// Number of live windows published to the Host (`set_window_count` / heartbeat).
fn host_window_count(windows: &BTreeSet<u64>) -> u32 {
    u32::try_from(windows.len()).unwrap_or(u32::MAX)
}

fn publish_window_count(
    client: &HostShellClient,
    events: &Sender<HostEvent>,
    windows: &BTreeSet<u64>,
) {
    if let Err(error) = client.set_window_count(host_window_count(windows)) {
        report_error(client, events, format!("set_window_count: {error}"));
    }
}

/// Startup sequence of the Slint Shell (`run_remote_shell`), minus the initial
/// projection/snapshot refresh and `set_window_count`, which the worker does
/// right after this returns so the window count is published only once the
/// first frame has been requested.
fn startup(client: &HostShellClient, windows: &BTreeSet<u64>) -> Result<(), HostClientError> {
    client.attach(host_window_count(windows))?;
    window_bootstrap(client, windows)
}

/// Window bootstrap: the three desktop-startup UiCalls, `register_window` for
/// every live Host window id and `focus_window` for the main one. It is
/// idempotent on a live Host (existing window 0 and its tabs/sessions are
/// kept): `prepare_desktop_startup_workspace` only opens a New Tab when the
/// runtime has none, `request_master_password_unlock` only opens the unlock
/// prompt while locked, and `register_window` is
/// `windows.entry(window_id).or_default()`. The worker re-runs it after a **Host
/// restart**, because the fresh Host's in-memory runtime has no window 0 and no
/// New Tab (verified against the real `gterm.exe --host`); a plain reconnect to
/// the same Host process does not run it.
fn window_bootstrap(
    client: &HostShellClient,
    windows: &BTreeSet<u64>,
) -> Result<(), HostClientError> {
    client.ui_call_null(
        "prepare_desktop_startup_projection",
        Value::Array(Vec::new()),
    )?;
    client.ui_call_null(
        "prepare_desktop_startup_workspace",
        Value::Array(Vec::new()),
    )?;
    client.ui_call_null("request_master_password_unlock", Value::Array(Vec::new()))?;
    for window_id in windows {
        client.ui_call_null("register_window", serde_json::json!([window_id]))?;
    }
    let main = if windows.contains(&WINDOW_ID) {
        WINDOW_ID
    } else {
        windows.iter().next().copied().unwrap_or(WINDOW_ID)
    };
    client.ui_call_null("focus_window", serde_json::json!([main]))?;
    Ok(())
}

/// Extract the Host-allocated window id from `allocate_window` (a bare number)
/// or `move_tab_to_new_window` (`{ "window_id": n }`).
fn window_id_from_value(value: &Value) -> Option<u64> {
    value
        .as_u64()
        .or_else(|| value.get("window_id").and_then(Value::as_u64))
}

/// `allocate_window` is Host-authoritative: the Host allocates and registers
/// the id, focuses the new window and opens a fresh New Tab in it. The worker
/// records the id, publishes the new live count and asks the UI to open a
/// native OS window.
fn allocate_host_window(
    client: &HostShellClient,
    events: &Sender<HostEvent>,
    windows: &mut BTreeSet<u64>,
) -> Result<(), String> {
    let value = client
        .ui_call("allocate_window", Value::Array(Vec::new()))
        .map_err(|error| format!("allocate_window: {error}"))?;
    let Some(window_id) = window_id_from_value(&value) else {
        return Err(format!(
            "allocate_window: unexpected reply without a window id: {value}"
        ));
    };
    if windows.insert(window_id) {
        publish_window_count(client, events, windows);
        let _ = events.send(HostEvent::WindowOpened { window_id });
    }
    Ok(())
}

/// `move_tab_to_new_window` returns `{ window_id }` after the Host allocated,
/// registered and moved the tab. The worker records the id and asks the UI to
/// open the real OS window for it.
fn move_tab_to_new_window(
    client: &HostShellClient,
    events: &Sender<HostEvent>,
    windows: &mut BTreeSet<u64>,
    tab_id: &str,
) -> Result<(), String> {
    let value = client
        .ui_call(
            "move_tab_to_new_window",
            Value::Array(vec![Value::String(tab_id.to_owned())]),
        )
        .map_err(|error| format!("move_tab_to_new_window: {error}"))?;
    let Some(window_id) = window_id_from_value(&value) else {
        return Err(format!(
            "move_tab_to_new_window: unexpected reply without a window id: {value}"
        ));
    };
    if windows.insert(window_id) {
        publish_window_count(client, events, windows);
        let _ = events.send(HostEvent::WindowOpened { window_id });
    }
    Ok(())
}

/// Move a tab into the Host's main window: `main_window_id` → `move_tab_to_window`.
/// The Host's own main-window rule (smallest live id) stays authoritative.
fn move_tab_to_main_window(client: &HostShellClient, tab_id: &str) -> Result<(), String> {
    let main = client
        .ui_call("main_window_id", Value::Array(Vec::new()))
        .map_err(|error| format!("main_window_id: {error}"))?;
    let Some(main_id) = main.as_u64() else {
        return Err("main_window_id: Host reported no main window".to_owned());
    };
    client
        .ui_call(
            "move_tab_to_window",
            Value::Array(vec![Value::String(tab_id.to_owned()), Value::from(main_id)]),
        )
        .map_err(|error| format!("move_tab_to_window: {error}"))?;
    Ok(())
}

/// Native OS close button → Host `request_close_window`. The Host decides
/// close-now / confirm-close (per-window pending flag) / confirm-quit (last
/// window); the worker forwards that decision without closing anything itself.
fn request_close_window(
    client: &HostShellClient,
    events: &Sender<HostEvent>,
    window_id: u64,
) -> Result<(), String> {
    let value = client
        .ui_call(
            "request_close_window",
            Value::Array(vec![Value::from(window_id)]),
        )
        .map_err(|error| format!("request_close_window: {error}"))?;
    let action = match value.get("action").and_then(Value::as_str) {
        Some("close_now") => CloseWindowAction::CloseNow,
        Some("confirm_close") => CloseWindowAction::ConfirmClose,
        Some("confirm_quit") => CloseWindowAction::ConfirmQuit,
        other => return Err(format!("request_close_window: unexpected action {other:?}")),
    };
    let active_count = value
        .get("active_count")
        .and_then(Value::as_i64)
        .map(|count| i32::try_from(count).unwrap_or(if count < 0 { i32::MIN } else { i32::MAX }))
        .unwrap_or(0);
    let is_last = value
        .get("is_last")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let _ = events.send(HostEvent::CloseWindowDecision {
        window_id,
        action,
        active_count,
        is_last,
    });
    Ok(())
}

/// `confirm_close_window([window_id, dont_ask])` closes the window's Host tabs
/// and removes its registration. Only after the Host accepted the call does
/// the worker tell the UI to remove the real GPUI window.
fn confirm_close_window(
    client: &HostShellClient,
    events: &Sender<HostEvent>,
    window_id: u64,
    dont_ask: bool,
) -> Result<(), String> {
    client
        .ui_call(
            "confirm_close_window",
            Value::Array(vec![Value::from(window_id), Value::Bool(dont_ask)]),
        )
        .map_err(|error| format!("confirm_close_window: {error}"))?;
    let _ = events.send(HostEvent::CloseWindowNow { window_id });
    Ok(())
}

/// `cancel_close_window([window_id])`: the Host clears the per-window pending
/// flag, so the next projection hides the confirmation overlay.
fn cancel_close_window(client: &HostShellClient, window_id: u64) -> Result<(), String> {
    client
        .ui_call(
            "cancel_close_window",
            Value::Array(vec![Value::from(window_id)]),
        )
        .map_err(|error| format!("cancel_close_window: {error}"))?;
    Ok(())
}

/// Copy the Host-owned selection, then read the Host clipboard mirror and send
/// only non-empty text to the UI. Mirrors the Slint copy handler, which leaves
/// the OS clipboard untouched when nothing was copied.
fn copy_selection(client: &HostShellClient, events: &Sender<HostEvent>) {
    copy_selection_with(client, events, "copy_active_terminal_selection");
}

/// Copy via one of the Host's copy-to-mirror methods (`copy_active_terminal_
/// selection`, `copy_active_terminal_current_line`,
/// `copy_active_terminal_visible_text`), then read the Host clipboard mirror
/// and send only non-empty text to the UI clipboard. A failed copy reports its
/// own method prefix; an empty mirror leaves the OS clipboard untouched.
fn copy_selection_with(client: &HostShellClient, events: &Sender<HostEvent>, method: &'static str) {
    if let Err(error) = client.ui_call(method, Value::Array(Vec::new())) {
        report_error(client, events, format!("{method}: {error}"));
        return;
    }
    match client.ui_call("terminal_clipboard_text", Value::Array(Vec::new())) {
        Ok(value) => {
            let text = value
                .as_str()
                .filter(|text| !text.is_empty())
                .map(str::to_owned);
            let _ = events.send(HostEvent::Clipboard(text));
        }
        Err(error) => {
            report_error(client, events, format!("terminal_clipboard_text: {error}"));
        }
    }
}

/// Automatic copy path for a finished terminal selection. The Host copies the
/// selection into its clipboard mirror and returns the text; only non-empty
/// text is pushed to the UI clipboard. Any other value (`""`, `null`, a
/// non-string) answers `Clipboard(None)` so the OS clipboard is left untouched.
/// A failed call is reported as a status error without forcing a projection
/// refresh (Slint's `call_quiet`; no `call_terminal_fast`), and does not tear
/// down the connection.
fn auto_copy_selection(client: &HostShellClient, events: &Sender<HostEvent>) {
    match client.ui_call("auto_copy_terminal_selection", Value::Array(Vec::new())) {
        Ok(Value::String(text)) if !text.is_empty() => {
            let _ = events.send(HostEvent::Clipboard(Some(text)));
        }
        Ok(_) => {
            let _ = events.send(HostEvent::Clipboard(None));
        }
        Err(error) => {
            report_error(
                client,
                events,
                format!("auto_copy_terminal_selection: {error}"),
            );
        }
    }
}

/// Stage F (Q7): per-leaf snapshot dedup state owned by the worker loop.
///
/// For every live window with an active split we remember, per pane, the leaf
/// identity and frame id last delivered to the UI, plus whether that delivery
/// carried a real snapshot. A leaf is requested again only when its tab id or
/// terminal frame id changed (or after a `None` reply, so it can recover).
/// Without this a 3+ leaf split would re-request every leaf's full grid on
/// every dirty tick even while only one leaf is producing output.
#[derive(Default)]
struct LeafSnapshotState {
    /// window_id → pane_id → (leaf key, last delivery had a snapshot)
    windows: BTreeMap<u64, BTreeMap<i32, (LeafSnapshotKey, bool)>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct LeafSnapshotKey {
    tab_id: String,
    frame_id: u64,
}

impl LeafSnapshotState {
    fn clear(&mut self) {
        self.windows.clear();
    }

    fn forget(&mut self, window_id: u64) {
        self.windows.remove(&window_id);
    }
}

/// Fetch, decode and emit one window's projection, returning it so the caller
/// can cache it for later terminal-only ticks.
fn fetch_projection(
    client: &HostShellClient,
    events: &Sender<HostEvent>,
    window_id: u64,
) -> Result<ShellProjection, String> {
    let value = client
        .get_projection(window_id)
        .map_err(|error| format!("get_projection: {error}"))?;
    let projection = ShellProjection::from_value(value)
        .map_err(|error| format!("projection decode: {error}"))?;
    let _ = events.send(HostEvent::Projection {
        window_id,
        projection: Box::new(projection.clone()),
    });
    Ok(projection)
}

/// Fetch the active (and, when split, per-leaf) terminal snapshots for one
/// window using the given projection. `force_leaves` refetches every
/// non-focused terminal leaf regardless of the dedup key: a terminal-only tick
/// reuses the cached projection, whose leaf frame ids may be older than the
/// live grid.
///
/// The legacy secondary snapshot (`get_terminal_snapshot(id, true)`) is
/// intentionally not fetched: the GPUI view paints every non-focused leaf from
/// its own `pane_id` frame, so a secondary frame would only add a duplicate
/// whole-grid capture, JSON payload and raster per tick. The Host API and the
/// view's SecondarySnapshot handler stay for compatibility.
fn refresh_snapshots(
    client: &HostShellClient,
    events: &Sender<HostEvent>,
    window_id: u64,
    projection: &ShellProjection,
    leaf_snapshots: &mut LeafSnapshotState,
    force_leaves: bool,
) -> Result<(), String> {
    let split_active = projection.workspace_split.active;
    let snapshot = client
        .get_terminal_snapshot(window_id, false)
        .map_err(|error| format!("get_terminal_snapshot: {error}"))?;
    let _ = events.send(HostEvent::Snapshot {
        window_id,
        snapshot: snapshot.map(Box::new),
    });
    if split_active {
        refresh_leaf_snapshots(
            client,
            events,
            window_id,
            projection,
            leaf_snapshots,
            force_leaves,
        )?;
    } else {
        // No split: the UI prunes leaf frames from the projection. Drop
        // the dedup keys so a later split fetches fresh frames even if the
        // leaf's frame id happens to be unchanged.
        leaf_snapshots.forget(window_id);
    }
    Ok(())
}

/// Fetch every live Host window's projection and active-pane snapshot and
/// publish them tagged with their `window_id`. When a window's projection
/// reports an active workspace split, its secondary-pane snapshot is fetched
/// too (`get_terminal_snapshot(window_id, true)`, Slint-compatible first
/// non-focused leaf) and **every** leaf gets its own real frame through
/// `get_pane_terminal_snapshot(window_id, pane_id)` (Stage F / Q7). The Host
/// stays authoritative; nothing here is patched locally.
///
/// `projection_dirty` is the UI-dirty / forced-refresh path: it refetches every
/// window's projection and updates `latest_projections`. A terminal-only tick
/// (`false`) keeps the cached projections and only refetches terminal
/// snapshots; a window with no cached projection falls back to a full fetch so
/// the tick is never a no-op.
fn refresh(
    client: &HostShellClient,
    events: &Sender<HostEvent>,
    windows: &BTreeSet<u64>,
    leaf_snapshots: &mut LeafSnapshotState,
    latest_projections: &mut BTreeMap<u64, ShellProjection>,
    projection_dirty: bool,
) -> Result<(), String> {
    for &window_id in windows {
        if projection_dirty {
            let projection = fetch_projection(client, events, window_id)?;
            refresh_snapshots(
                client,
                events,
                window_id,
                &projection,
                leaf_snapshots,
                false,
            )?;
            latest_projections.insert(window_id, projection);
            continue;
        }
        if let Some(projection) = latest_projections.get(&window_id) {
            refresh_snapshots(client, events, window_id, projection, leaf_snapshots, true)?;
            continue;
        }
        // A window never had a cached projection (or the cache was cleared):
        // fall back to the full fetch so the tick is never a no-op.
        let projection = fetch_projection(client, events, window_id)?;
        refresh_snapshots(
            client,
            events,
            window_id,
            &projection,
            leaf_snapshots,
            false,
        )?;
        latest_projections.insert(window_id, projection);
    }
    Ok(())
}

/// The focused leaf of a rendered split (same rule as the UI:
/// `SplitWorkspaceState::focused_leaf`): the per-leaf `focused` flag first, then
/// `focused_pane`. `None` when the projection is not a rendered split.
fn focused_split_pane(projection: &ShellProjection) -> Option<i32> {
    let split = &projection.workspace_split;
    if !split.active || split.leaves.len() < 2 {
        return None;
    }
    split
        .leaves
        .iter()
        .find(|leaf| leaf.focused)
        .or_else(|| {
            split
                .leaves
                .iter()
                .find(|leaf| leaf.pane_id == split.focused_pane)
        })
        .map(|leaf| leaf.pane_id)
}

/// Stage F (Q7): publish one real terminal snapshot per split leaf.
///
/// Every terminal leaf in the Host projection is resolved by its own `pane_id`
/// (`GetPaneTerminalSnapshot`), so 3+ leaves show their own session/frame/text
/// instead of sharing the secondary frame. A leaf is requested only when its
/// `(tab_id, terminal_frame_id)` key changed or the previous fetch returned
/// `None` (retry until the session produces a grid). Non-terminal / vanished
/// leaves get one `None` so the UI drops a frame that no longer belongs there.
fn refresh_leaf_snapshots(
    client: &HostShellClient,
    events: &Sender<HostEvent>,
    window_id: u64,
    projection: &ShellProjection,
    state: &mut LeafSnapshotState,
    force: bool,
) -> Result<(), String> {
    let split = &projection.workspace_split;
    if !split.active || split.leaves.len() < 2 {
        state.forget(window_id);
        return Ok(());
    }
    let previous = state.windows.remove(&window_id).unwrap_or_default();
    let mut next: BTreeMap<i32, (LeafSnapshotKey, bool)> = BTreeMap::new();
    let mut pending_clear: Vec<i32> = Vec::new();
    let focused_pane = focused_split_pane(projection);
    for leaf in &split.leaves {
        let pane_id = leaf.pane_id;
        let previous_entry = previous.get(&pane_id).cloned();
        if !leaf.has_terminal_frame() {
            // No terminal frame to show for this leaf (SFTP / empty /
            // sessionless New Tab): clear any frame previously shown for this
            // pane id. Do not fetch anything. A New Tab backed by its local
            // shell has a real `terminal_frame_id` and stays eligible above.
            if previous_entry.is_some_and(|(_, had_snapshot)| had_snapshot) {
                pending_clear.push(pane_id);
            }
            continue;
        }
        if focused_pane == Some(pane_id) {
            // The focused leaf is carried by the primary snapshot/slot; the
            // UI drops a focused leaf event, so don't spend a Host capture +
            // full-grid JSON + IPC round trip on it. When focus moves away the
            // nearest tick fetches it like any other non-focused leaf.
            continue;
        }
        let pane_u64 = u64::try_from(pane_id).map_err(|_| format!("invalid pane id {pane_id}"))?;
        let key = LeafSnapshotKey {
            tab_id: leaf.tab_id.clone(),
            frame_id: leaf.terminal_frame_id,
        };
        // This exact frame was already delivered: no IPC needed. A forced
        // (terminal-only) refresh cannot trust cached frame ids and refetches.
        let already_delivered = !force
            && previous_entry
                .as_ref()
                .is_some_and(|(seen, had_snapshot)| *had_snapshot && *seen == key);
        if already_delivered {
            next.insert(pane_id, (key, true));
            continue;
        }
        let snapshot = client
            .get_pane_terminal_snapshot(window_id, pane_u64)
            .map_err(|error| format!("get_pane_terminal_snapshot: {error}"))?;
        match snapshot {
            Some(snapshot) => {
                let _ = events.send(HostEvent::LeafSnapshot {
                    window_id,
                    pane_id,
                    snapshot: Some(Box::new(snapshot)),
                });
                next.insert(pane_id, (key, true));
            }
            None => {
                // Report "waiting" once per leaf/frame, not on every dirty
                // tick, but keep the entry (`false`) so the next refresh
                // retries until the Host has a grid for this leaf.
                let already_reported_none = previous_entry
                    .as_ref()
                    .is_some_and(|(seen, had_snapshot)| !*had_snapshot && seen == &key);
                if !already_reported_none {
                    let _ = events.send(HostEvent::LeafSnapshot {
                        window_id,
                        pane_id,
                        snapshot: None,
                    });
                }
                next.insert(pane_id, (key, false));
            }
        }
    }
    // Leaves that vanished (pane closed / moved out): clear a frame the UI may
    // still hold under that pane id.
    for (pane_id, (_, had_snapshot)) in &previous {
        if !split.leaves.iter().any(|leaf| leaf.pane_id == *pane_id) && *had_snapshot {
            pending_clear.push(*pane_id);
        }
    }
    for pane_id in pending_clear {
        let _ = events.send(HostEvent::LeafSnapshot {
            window_id,
            pane_id,
            snapshot: None,
        });
    }
    if next.is_empty() {
        state.windows.remove(&window_id);
    } else {
        state.windows.insert(window_id, next);
    }
    Ok(())
}

/// Graceful shutdown sequence of the Slint `shutdown_shell`: stop/flush active
/// session logging, report zero windows, detach, then close locally.
fn finish(client: &HostShellClient) -> Result<(), HostClientError> {
    let logging = client.ui_call_null("stop_all_session_logging", Value::Array(Vec::new()));
    let count = client.set_window_count(0);
    let detach = client.detach();
    client.shutdown();
    logging.and(count).and(detach)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;
    use std::io::{BufRead, BufReader, Write};
    use std::net::{SocketAddr, TcpListener, TcpStream};
    use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};

    use serde_json::json;
    use yshell_gpui_host::{BridgeInfo, HOST_BRIDGE_FILE_NAME};

    const WAIT: Duration = Duration::from_secs(5);
    const TOKEN: &str = "worker-test-token";

    /// What the loopback fixture does for one `host_tick` request.
    #[derive(Debug, Clone, Copy)]
    enum TickAction {
        Reply {
            dirty: bool,
        },
        /// Tick reply with explicit split dirty bits (`ui_dirty`,
        /// `terminal_dirty`), as sent by a new Host.
        Split {
            dirty: bool,
            ui_dirty: bool,
            terminal_dirty: bool,
        },
        /// Write an asynchronous `OpenWindow` notice, then a clean tick reply.
        OpenWindow,
        /// Tick reply with `shutdown: true` (last window closed / Host exit).
        Shutdown,
        /// Close the connection without replying (simulates a lost Host).
        Drop,
    }

    #[derive(Default)]
    struct Shared {
        stop: AtomicBool,
        accepts: AtomicUsize,
        /// Host generation published in every `Attached` reply (7 at start;
        /// bumped by `restart_host` to model a freshly started Host process).
        generation: AtomicU64,
        /// In-memory Host runtime window state: reset by `restart_host`.
        runtime: Mutex<RuntimeState>,
        requests: Mutex<Vec<Value>>,
        handshakes: Mutex<Vec<String>>,
        tick_script: Mutex<VecDeque<TickAction>>,
        clipboard: Mutex<String>,
        auto_copy_error: Mutex<Option<String>>,
        attach_error: Mutex<Option<String>>,
        /// Host window registry stand-in: `register_window` / `allocate_window`
        /// / `move_tab_to_new_window` add ids; a Host restart clears it.
        windows: Mutex<BTreeSet<u64>>,
        /// Next id returned by `allocate_window` / `move_tab_to_new_window`
        /// (the Host's `allocate_window_id` is monotonic from 0; window 0 is
        /// already registered, so new ids start at 1).
        next_window_id: AtomicU64,
        /// Scripted `request_close_window` replies, consumed in order.
        close_script: Mutex<VecDeque<Value>>,
        /// Stage F (Q7) test hook: when `Some`, `get_projection` reports an
        /// active workspace split with these leaves.
        split_leaves: Mutex<Option<Vec<Value>>>,
        /// Stage F (Q7) test hook: `get_pane_terminal_snapshot` answers from
        /// this pane id → snapshot JSON map (missing = null).
        pane_snapshots: Mutex<BTreeMap<u64, Value>>,
    }

    /// Stand-in for the Host runtime's in-memory window-0 state. A restarted
    /// Host has a fresh (empty) runtime; `prepare_desktop_startup_workspace`
    /// creates its New Tab and `register_window` / `focus_window` register it.
    #[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
    struct RuntimeState {
        tabs: bool,
        registered: bool,
        focused: bool,
    }

    /// Loopback fixture speaking the existing Host Shell IPC wire format. It is
    /// the same kind of transport-only stand-in as `yshell-gpui-host`'s
    /// `tests/local_socket.rs`; no SSH/SFTP backend is faked.
    struct HostFixture {
        config_dir: PathBuf,
        addr: SocketAddr,
        shared: Arc<Shared>,
        handle: Option<JoinHandle<()>>,
    }

    impl HostFixture {
        fn start() -> Self {
            let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
            listener
                .set_nonblocking(true)
                .expect("nonblocking listener");
            let addr = listener.local_addr().expect("local addr");
            let config_dir = unique_config_dir();
            std::fs::create_dir_all(&config_dir).expect("create fixture config dir");
            std::fs::write(
                config_dir.join(HOST_BRIDGE_FILE_NAME),
                serde_json::to_vec(&BridgeInfo {
                    host: "127.0.0.1".into(),
                    port: addr.port(),
                    token: TOKEN.to_owned(),
                    generation: 7,
                })
                .expect("encode bridge info"),
            )
            .expect("write bridge file");

            let shared = Arc::new(Shared::default());
            shared.generation.store(7, Ordering::SeqCst);
            let accept_shared = Arc::clone(&shared);
            let handle = thread::spawn(move || {
                while !accept_shared.stop.load(Ordering::SeqCst) {
                    match listener.accept() {
                        Ok((stream, _peer)) => {
                            accept_shared.accepts.fetch_add(1, Ordering::SeqCst);
                            let _ = stream.set_nonblocking(false);
                            let _ = stream.set_nodelay(true);
                            let shared = Arc::clone(&accept_shared);
                            thread::spawn(move || serve_connection(stream, shared));
                        }
                        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                            thread::sleep(Duration::from_millis(2));
                        }
                        Err(_) => break,
                    }
                }
            });
            Self {
                config_dir,
                addr,
                shared,
                handle: Some(handle),
            }
        }

        fn push_tick_actions(&self, actions: &[TickAction]) {
            self.shared
                .tick_script
                .lock()
                .expect("tick script lock")
                .extend(actions.iter().copied());
        }

        fn set_clipboard(&self, text: &str) {
            *self.shared.clipboard.lock().expect("clipboard lock") = text.to_owned();
        }

        fn set_auto_copy_error(&self, message: &str) {
            *self
                .shared
                .auto_copy_error
                .lock()
                .expect("auto copy error lock") = Some(message.to_owned());
        }

        fn set_attach_error(&self, message: &str) {
            *self.shared.attach_error.lock().expect("attach error lock") = Some(message.to_owned());
        }

        fn push_close_decision(&self, decision: Value) {
            self.shared
                .close_script
                .lock()
                .expect("close script lock")
                .push_back(decision);
        }

        /// Stage F (Q7): make `get_projection` report an active split with the
        /// given leaves (empty vec = split active? no: `None` restores no split).
        fn set_split_leaves(&self, leaves: Vec<Value>) {
            *self.shared.split_leaves.lock().expect("split leaves lock") = Some(leaves);
        }

        /// Stage F (Q7): install the snapshot JSON a pane's
        /// `get_pane_terminal_snapshot` reply carries.
        fn set_pane_snapshot(&self, pane_id: u64, snapshot: Value) {
            self.shared
                .pane_snapshots
                .lock()
                .expect("pane snapshots lock")
                .insert(pane_id, snapshot);
        }

        /// Model a Host restart: a fresh process (new generation) with an empty
        /// in-memory runtime (no window 0, no New Tab).
        fn restart_host(&self) {
            self.shared.generation.fetch_add(1, Ordering::SeqCst);
            *self.shared.runtime.lock().expect("runtime lock") = RuntimeState::default();
            self.shared.windows.lock().expect("windows lock").clear();
            self.shared.next_window_id.store(0, Ordering::SeqCst);
        }

        fn runtime_state(&self) -> RuntimeState {
            *self.shared.runtime.lock().expect("runtime lock")
        }

        fn requests(&self) -> Vec<Value> {
            self.shared.requests.lock().expect("requests lock").clone()
        }

        fn request_types(&self) -> Vec<String> {
            self.requests()
                .iter()
                .map(|request| request["type"].as_str().unwrap_or("").to_owned())
                .collect()
        }

        fn handshakes(&self) -> Vec<String> {
            self.shared
                .handshakes
                .lock()
                .expect("handshake lock")
                .clone()
        }

        fn accepts(&self) -> usize {
            self.shared.accepts.load(Ordering::SeqCst)
        }

        fn wait_for(&self, timeout: Duration, predicate: impl Fn(&[Value]) -> bool) -> bool {
            let deadline = Instant::now() + timeout;
            loop {
                if predicate(&self.requests()) {
                    return true;
                }
                if Instant::now() >= deadline {
                    return false;
                }
                thread::sleep(Duration::from_millis(5));
            }
        }
    }

    impl Drop for HostFixture {
        fn drop(&mut self) {
            self.shared.stop.store(true, Ordering::SeqCst);
            // Wake the non-blocking accept loop.
            let _ = TcpStream::connect(self.addr);
            if let Some(handle) = self.handle.take() {
                let _ = handle.join();
            }
            let _ = std::fs::remove_dir_all(&self.config_dir);
        }
    }

    fn unique_config_dir() -> PathBuf {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let seq = SEQ.fetch_add(1, Ordering::SeqCst);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        std::env::temp_dir().join(format!(
            "yshell-gpui-hostworker-{}-{}-{}",
            std::process::id(),
            seq,
            nanos
        ))
    }

    fn write_line(writer: &mut TcpStream, value: &Value) -> std::io::Result<()> {
        writeln!(writer, "{value}")?;
        writer.flush()
    }

    fn request_count(requests: &[Value], kind: &str) -> usize {
        requests
            .iter()
            .filter(|request| request["type"].as_str() == Some(kind))
            .count()
    }

    fn serve_connection(stream: TcpStream, shared: Arc<Shared>) {
        let mut writer = match stream.try_clone() {
            Ok(writer) => writer,
            Err(_) => return,
        };
        let mut reader = BufReader::new(stream);
        let _ = reader
            .get_ref()
            .set_read_timeout(Some(Duration::from_millis(100)));
        let mut first = String::new();
        let mut second = String::new();
        if reader.read_line(&mut first).is_err() || reader.read_line(&mut second).is_err() {
            return;
        }
        let presented = first.trim_end().to_owned();
        let role = second.trim_end().to_owned();
        shared
            .handshakes
            .lock()
            .expect("handshake lock")
            .push(format!("{presented}|{role}"));
        if presented != TOKEN || role != "shell" {
            let _ = write_line(
                &mut writer,
                &json!({"type": "err", "message": "invalid host bridge token"}),
            );
            return;
        }

        loop {
            if shared.stop.load(Ordering::SeqCst) {
                return;
            }
            let mut line = String::new();
            match reader.read_line(&mut line) {
                Ok(0) => return,
                Ok(_) => {}
                Err(error)
                    if matches!(
                        error.kind(),
                        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                    ) =>
                {
                    continue;
                }
                Err(_) => return,
            }
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let request: Value = match serde_json::from_str(trimmed) {
                Ok(request) => request,
                Err(_) => return,
            };
            let kind = request["type"].as_str().unwrap_or("").to_owned();
            let id = request["id"].as_u64().unwrap_or(0);
            shared
                .requests
                .lock()
                .expect("requests lock")
                .push(request.clone());

            let result = match kind.as_str() {
                "attach" => {
                    let error = shared
                        .attach_error
                        .lock()
                        .expect("attach error lock")
                        .clone();
                    let reply = match error {
                        Some(message) => json!({"type": "err", "message": message}),
                        None => json!({
                            "type": "attached",
                            "generation": shared.generation.load(Ordering::SeqCst),
                            "host_pid": std::process::id()
                        }),
                    };
                    write_line(&mut writer, &reply)
                }
                "ui_call" => {
                    let method = request["method"].as_str().unwrap_or("");
                    let reply = if method == "fail_me" {
                        json!({
                            "type": "ui_call_result",
                            "id": id,
                            "ok": false,
                            "value": null,
                            "error": "denied"
                        })
                    } else if method == "slow_call" {
                        // Used by the bounded-shutdown test: hold the reply for
                        // ten seconds unless the fixture is stopped.
                        for _ in 0..1000 {
                            if shared.stop.load(Ordering::SeqCst) {
                                return;
                            }
                            thread::sleep(Duration::from_millis(10));
                        }
                        return;
                    } else if matches!(
                        method,
                        "prepare_desktop_startup_projection"
                            | "prepare_desktop_startup_workspace"
                            | "request_master_password_unlock"
                            | "register_window"
                            | "focus_window"
                    ) {
                        // Bootstrap calls maintain the fixture's in-memory
                        // window-0 state; a restarted Host starts empty. The
                        // Host window registry is mirrored for `main_window_id`.
                        let mut runtime = shared.runtime.lock().expect("runtime lock");
                        match method {
                            "prepare_desktop_startup_workspace" => runtime.tabs = true,
                            "register_window" => {
                                runtime.registered = true;
                                if let Some(window_id) = request["args"][0].as_u64() {
                                    shared
                                        .windows
                                        .lock()
                                        .expect("windows lock")
                                        .insert(window_id);
                                }
                            }
                            "focus_window" => runtime.focused = true,
                            _ => {}
                        }
                        json!({
                            "type": "ui_call_result",
                            "id": id,
                            "ok": true,
                            "value": null,
                            "error": null
                        })
                    } else if method == "auto_copy_terminal_selection" {
                        let error = shared
                            .auto_copy_error
                            .lock()
                            .expect("auto copy error lock")
                            .clone();
                        match error {
                            Some(message) => json!({
                                "type": "ui_call_result",
                                "id": id,
                                "ok": false,
                                "value": null,
                                "error": message
                            }),
                            None => {
                                let text = shared.clipboard.lock().expect("clipboard lock").clone();
                                json!({
                                    "type": "ui_call_result",
                                    "id": id,
                                    "ok": true,
                                    "value": text,
                                    "error": null
                                })
                            }
                        }
                    } else if method == "terminal_clipboard_text" {
                        let text = shared.clipboard.lock().expect("clipboard lock").clone();
                        json!({
                            "type": "ui_call_result",
                            "id": id,
                            "ok": true,
                            "value": text,
                            "error": null
                        })
                    } else if method == "allocate_window" || method == "move_tab_to_new_window" {
                        // Host-authoritative allocation: same id for
                        // `move_tab_to_new_window`'s `{ "window_id": n }` reply.
                        let new_id = shared.next_window_id.fetch_add(1, Ordering::SeqCst) + 1;
                        shared.windows.lock().expect("windows lock").insert(new_id);
                        let value = if method == "allocate_window" {
                            json!(new_id)
                        } else {
                            json!({"window_id": new_id})
                        };
                        json!({
                            "type": "ui_call_result",
                            "id": id,
                            "ok": true,
                            "value": value,
                            "error": null
                        })
                    } else if method == "main_window_id" {
                        let value = shared
                            .windows
                            .lock()
                            .expect("windows lock")
                            .iter()
                            .next()
                            .copied()
                            .map_or(Value::Null, |window_id| json!(window_id));
                        json!({
                            "type": "ui_call_result",
                            "id": id,
                            "ok": true,
                            "value": value,
                            "error": null
                        })
                    } else if method == "request_close_window" {
                        let value = shared
                            .close_script
                            .lock()
                            .expect("close script lock")
                            .pop_front()
                            .unwrap_or_else(|| {
                                json!({"action": "close_now", "active_count": 0, "is_last": false})
                            });
                        json!({
                            "type": "ui_call_result",
                            "id": id,
                            "ok": true,
                            "value": value,
                            "error": null
                        })
                    } else {
                        json!({
                            "type": "ui_call_result",
                            "id": id,
                            "ok": true,
                            "value": null,
                            "error": null
                        })
                    };
                    write_line(&mut writer, &reply)
                }
                "host_tick" => {
                    let action = shared
                        .tick_script
                        .lock()
                        .expect("tick script lock")
                        .pop_front()
                        .unwrap_or(TickAction::Reply { dirty: false });
                    match action {
                        TickAction::Drop => return,
                        TickAction::Reply { dirty } => write_line(
                            &mut writer,
                            &json!({
                                "type": "host_tick_result",
                                "id": id,
                                "dirty": dirty,
                                "window_count": 1,
                                "shutdown": false
                            }),
                        ),
                        TickAction::Split {
                            dirty,
                            ui_dirty,
                            terminal_dirty,
                        } => write_line(
                            &mut writer,
                            &json!({
                                "type": "host_tick_result",
                                "id": id,
                                "dirty": dirty,
                                "ui_dirty": ui_dirty,
                                "terminal_dirty": terminal_dirty,
                                "window_count": 1,
                                "shutdown": false
                            }),
                        ),
                        TickAction::Shutdown => write_line(
                            &mut writer,
                            &json!({
                                "type": "host_tick_result",
                                "id": id,
                                "dirty": false,
                                "window_count": 0,
                                "shutdown": true
                            }),
                        ),
                        TickAction::OpenWindow => {
                            if write_line(&mut writer, &json!({"type": "open_window"})).is_err() {
                                return;
                            }
                            write_line(
                                &mut writer,
                                &json!({
                                    "type": "host_tick_result",
                                    "id": id,
                                    "dirty": false,
                                    "window_count": 1,
                                    "shutdown": false
                                }),
                            )
                        }
                    }
                }
                "get_projection" => {
                    let window_id = request["window_id"].as_u64().unwrap_or(0);
                    // Projection of window 0 reflects the fixture's runtime: a
                    // fresh (restarted) Host has no tabs until the worker
                    // re-runs prepare_desktop_startup_workspace.
                    let generation = shared.generation.load(Ordering::SeqCst);
                    let tabs = if shared.runtime.lock().expect("runtime lock").tabs {
                        json!([{"id": format!("tab-{generation}")}])
                    } else {
                        json!([])
                    };
                    let split_leaves = shared
                        .split_leaves
                        .lock()
                        .expect("split leaves lock")
                        .clone();
                    let mut projection = json!({"tabs": tabs});
                    if let Some(leaves) = split_leaves {
                        let active = leaves.len() > 1;
                        projection["workspace_split"] = json!({
                            "active": active,
                            "pane_count": leaves.len(),
                            "can_split": true,
                            "can_close_pane": active,
                            "leaves": leaves,
                        });
                    }
                    write_line(
                        &mut writer,
                        &json!({
                            "type": "projection",
                            "id": id,
                            "window_id": window_id,
                            "projection": projection
                        }),
                    )
                }
                "get_terminal_snapshot" => write_line(
                    &mut writer,
                    &json!({"type": "terminal_snapshot", "id": id, "snapshot": null}),
                ),
                "get_pane_terminal_snapshot" => {
                    let pane_id = request["pane_id"].as_u64().unwrap_or(0);
                    let snapshot = shared
                        .pane_snapshots
                        .lock()
                        .expect("pane snapshots lock")
                        .get(&pane_id)
                        .cloned()
                        .unwrap_or(Value::Null);
                    write_line(
                        &mut writer,
                        &json!({
                            "type": "pane_terminal_snapshot",
                            "id": id,
                            "pane_id": pane_id,
                            "snapshot": snapshot
                        }),
                    )
                }
                // One-way notifications: the Host never replies.
                "set_window_count" | "heartbeat" | "detach" => Ok(()),
                _ => Ok(()),
            };
            if result.is_err() {
                return;
            }
        }
    }

    struct Events {
        rx: Receiver<HostEvent>,
        seen: Vec<HostEvent>,
    }

    impl Events {
        fn new(rx: Receiver<HostEvent>) -> Self {
            Self {
                rx,
                seen: Vec::new(),
            }
        }

        /// Receive until `predicate` matches a newly received event (inclusive).
        fn wait_for(
            &mut self,
            timeout: Duration,
            mut predicate: impl FnMut(&HostEvent) -> bool,
        ) -> bool {
            let deadline = Instant::now() + timeout;
            loop {
                let now = Instant::now();
                if now >= deadline {
                    return false;
                }
                match self.rx.recv_timeout(deadline - now) {
                    Ok(event) => {
                        let matched = predicate(&event);
                        self.seen.push(event);
                        if matched {
                            return true;
                        }
                    }
                    Err(_) => return false,
                }
            }
        }

        fn drain(&mut self) {
            while let Ok(event) = self.rx.try_recv() {
                self.seen.push(event);
            }
        }

        fn errors(&self) -> Vec<&str> {
            self.seen
                .iter()
                .filter_map(|event| match event {
                    HostEvent::Error(message) => Some(message.as_str()),
                    _ => None,
                })
                .collect()
        }

        fn count(&self, predicate: impl Fn(&HostEvent) -> bool) -> usize {
            self.seen.iter().filter(|event| predicate(event)).count()
        }
    }

    /// Startup order/args, tick + heartbeat cadence, and the graceful
    /// `stop_all_session_logging` → `set_window_count(0)` → `detach` teardown.
    #[test]
    fn startup_tick_heartbeat_and_graceful_shutdown_match_the_slint_sequence() {
        let fixture = HostFixture::start();
        let (worker, rx) = spawn(fixture.config_dir.clone());
        let mut events = Events::new(rx);

        assert!(
            events.wait_for(WAIT, |event| matches!(event, HostEvent::Snapshot { .. })),
            "startup must fetch projection + snapshot; events: {:?}",
            events.seen
        );
        assert!(
            fixture.wait_for(WAIT, |requests| {
                requests
                    .iter()
                    .any(|request| request["type"] == "host_tick")
                    && requests
                        .iter()
                        .any(|request| request["type"] == "heartbeat")
            }),
            "the worker should tick and heartbeat; requests: {:?}",
            fixture.request_types()
        );

        worker.send(HostCommand::Shutdown);
        assert!(
            events.wait_for(WAIT, |event| matches!(event, HostEvent::Exited)),
            "worker must exit after Shutdown; events: {:?}",
            events.seen
        );
        worker.shutdown();
        events.drain();

        assert_eq!(fixture.handshakes(), vec![format!("{TOKEN}|shell")]);
        let requests = fixture.requests();
        let types: Vec<&str> = requests
            .iter()
            .map(|request| request["type"].as_str().unwrap_or(""))
            .collect();
        let prefix = [
            "attach",
            "ui_call",
            "ui_call",
            "ui_call",
            "ui_call",
            "ui_call",
            "get_projection",
            "get_terminal_snapshot",
            "set_window_count",
        ];
        assert!(
            types.len() >= prefix.len() + 4,
            "expected startup prefix, tick(s), heartbeat(s) and teardown; got {types:?}"
        );
        assert_eq!(&types[..prefix.len()], &prefix, "requests: {requests:#?}");

        // attach: this process pid and the one real window.
        assert_eq!(requests[0]["pid"], json!(std::process::id()));
        assert_eq!(requests[0]["window_count"], json!(1));

        // prepare_* + register/focus: same methods and args as run_remote_shell.
        let ui_calls: Vec<(String, Value)> = requests[1..6]
            .iter()
            .map(|request| {
                (
                    request["method"].as_str().unwrap_or("").to_owned(),
                    request["args"].clone(),
                )
            })
            .collect();
        assert_eq!(
            ui_calls,
            vec![
                ("prepare_desktop_startup_projection".to_owned(), json!([])),
                ("prepare_desktop_startup_workspace".to_owned(), json!([])),
                ("request_master_password_unlock".to_owned(), json!([])),
                ("register_window".to_owned(), json!([0])),
                ("focus_window".to_owned(), json!([0])),
            ]
        );
        assert_eq!(requests[6]["window_id"], json!(0));
        assert_eq!(requests[7]["window_id"], json!(0));
        assert_eq!(requests[7]["secondary"], json!(false));
        // The count is published only after the first projection/snapshot.
        assert_eq!(requests[8]["count"], json!(1));

        // Tick loop: only host_tick / heartbeat between startup and teardown.
        let tail_start = requests.len() - 3;
        for request in &requests[prefix.len()..tail_start] {
            let kind = request["type"].as_str().unwrap_or("");
            assert!(
                kind == "host_tick" || kind == "heartbeat",
                "unexpected request in the tick loop: {request}"
            );
            if kind == "heartbeat" {
                assert_eq!(request["window_count"], json!(1));
                assert_eq!(request["pid"], json!(std::process::id()));
            }
        }

        // Graceful teardown mirrors Slint's shutdown_shell.
        assert_eq!(
            &types[tail_start..],
            ["ui_call", "set_window_count", "detach"]
        );
        assert_eq!(requests[tail_start]["method"], "stop_all_session_logging");
        assert_eq!(requests[tail_start]["args"], json!([]));
        assert_eq!(requests[tail_start + 1]["count"], json!(0));
        assert_eq!(requests[tail_start + 2]["pid"], json!(std::process::id()));

        assert_eq!(
            events.errors(),
            Vec::<&str>::new(),
            "events: {:?}",
            events.seen
        );
        assert_eq!(events.count(|event| matches!(event, HostEvent::Exited)), 1);
    }

    /// A tick that only succeeds after the client's internal reconnect must
    /// refresh the UI even when the Host reports `dirty == false` (Slint's
    /// `was_failing` path), otherwise the error text would stay in the status
    /// line.
    #[test]
    fn recovered_tick_refreshes_even_when_the_host_reports_clean() {
        let fixture = HostFixture::start();
        fixture.push_tick_actions(&[
            TickAction::Drop,
            TickAction::Drop,
            TickAction::Reply { dirty: false },
        ]);
        let (worker, rx) = spawn(fixture.config_dir.clone());
        let mut events = Events::new(rx);

        assert!(
            events.wait_for(WAIT, |event| matches!(event, HostEvent::Snapshot { .. })),
            "initial refresh; events: {:?}",
            events.seen
        );
        assert!(
            events.wait_for(WAIT, |event| matches!(event, HostEvent::Error(message) if message.starts_with("host tick:"))),
            "a host_tick call whose retry also fails must surface an error; events: {:?}",
            events.seen
        );
        assert!(
            events.wait_for(WAIT, |event| matches!(event, HostEvent::Projection { .. })),
            "recovered tick must force a refresh even though dirty=false; events: {:?}",
            events.seen
        );
        assert!(
            events.wait_for(WAIT, |event| matches!(event, HostEvent::Snapshot { .. })),
            "recovery refresh must also fetch the snapshot; events: {:?}",
            events.seen
        );

        worker.send(HostCommand::Shutdown);
        assert!(events.wait_for(WAIT, |event| matches!(event, HostEvent::Exited)));
        worker.shutdown();
        events.drain();

        let requests = fixture.requests();
        let tick_indices: Vec<usize> = requests
            .iter()
            .enumerate()
            .filter(|(_, request)| request["type"] == "host_tick")
            .map(|(index, _)| index)
            .collect();
        let projection_indices: Vec<usize> = requests
            .iter()
            .enumerate()
            .filter(|(_, request)| request["type"] == "get_projection")
            .map(|(index, _)| index)
            .collect();
        assert!(
            tick_indices.len() >= 3,
            "two failed attempts plus the recovered tick: {:?}",
            fixture.request_types()
        );
        assert!(
            projection_indices.len() >= 2,
            "initial + recovery refresh: {:?}",
            fixture.request_types()
        );
        assert!(
            projection_indices[1] > tick_indices[2],
            "recovery refresh must follow the recovered tick: {:?}",
            fixture.request_types()
        );

        // Initial attach + one re-attach per failed attempt, always with the
        // remembered window count.
        let attach_counts: Vec<&Value> = requests
            .iter()
            .filter(|request| request["type"] == "attach")
            .map(|request| &request["window_count"])
            .collect();
        assert_eq!(
            attach_counts.len(),
            3,
            "requests: {:?}",
            fixture.request_types()
        );
        assert!(attach_counts.iter().all(|count| **count == json!(1)));

        // Reconnects that reach the same Host process (same `Attached`
        // generation) keep Slint's behaviour: refresh only, no window bootstrap.
        let bootstrap_calls = requests
            .iter()
            .filter(|request| request["type"] == "ui_call")
            .filter(|request| {
                matches!(
                    request["method"].as_str().unwrap_or(""),
                    "prepare_desktop_startup_projection"
                        | "prepare_desktop_startup_workspace"
                        | "request_master_password_unlock"
                        | "register_window"
                        | "focus_window"
                )
            })
            .count();
        assert_eq!(
            bootstrap_calls,
            5,
            "a same-Host reconnect must not re-run the window bootstrap: {:?}",
            fixture.request_types()
        );
        // First attachment = OS pid; every redial gets its own identity so an
        // abandoned connection's teardown cannot detach its replacement.
        let attach_pids: Vec<u64> = requests
            .iter()
            .filter(|request| request["type"] == "attach")
            .map(|request| request["pid"].as_u64().expect("attach pid"))
            .collect();
        assert_eq!(attach_pids[0], u64::from(std::process::id()));
        assert!(
            attach_pids
                .iter()
                .collect::<std::collections::HashSet<_>>()
                .len()
                == attach_pids.len()
                && attach_pids[1..]
                    .iter()
                    .all(|pid| *pid != u64::from(std::process::id())),
            "each re-attach needs a distinct non-OS-pid identity: {attach_pids:?}"
        );
    }

    /// Three consecutive failed `host_tick` calls: report each failure, then
    /// close locally without redialling or detaching (Slint's Host-is-gone path).
    #[test]
    fn three_consecutive_tick_failures_exit_without_detach_or_redial() {
        let fixture = HostFixture::start();
        fixture.push_tick_actions(&[TickAction::Drop; 8]);
        let (worker, rx) = spawn(fixture.config_dir.clone());
        let mut events = Events::new(rx);

        assert!(
            events.wait_for(WAIT, |event| matches!(event, HostEvent::Exited)),
            "worker must exit after 3 failed ticks; events: {:?}",
            events.seen
        );
        worker.shutdown();
        events.drain();

        let errors = events.errors();
        assert_eq!(
            errors
                .iter()
                .filter(|message| message.starts_with("host tick:"))
                .count(),
            3,
            "one error per failed host_tick call: {errors:?}"
        );
        assert!(
            errors.contains(&HOST_LOST),
            "lost-Host notice expected: {errors:?}"
        );

        let requests = fixture.requests();
        let types = fixture.request_types();
        assert_eq!(
            types.iter().filter(|kind| *kind == "host_tick").count(),
            6,
            "3 failed calls x (attempt + retry): {types:?}"
        );
        assert_eq!(
            types.iter().filter(|kind| *kind == "attach").count(),
            6,
            "initial attach + one re-attach per attempt: {types:?}"
        );
        assert!(
            !types.iter().any(|kind| kind == "detach"),
            "must not detach against a Host that is already gone: {types:?}"
        );
        assert!(
            !requests.iter().any(
                |request| request["type"] == "set_window_count" && request["count"] == json!(0)
            ),
            "must not publish zero windows while closing locally: {types:?}"
        );
        assert!(
            !requests.iter().any(|request| {
                request["type"] == "ui_call" && request["method"] == "stop_all_session_logging"
            }),
            "must not make further UiCalls while closing locally: {types:?}"
        );
    }

    /// Helpers for the multi-window tests: wait until the worker has sent a
    /// given ui_call, or shut down cleanly and return the seen errors.
    fn ui_call_seen(fixture: &HostFixture, method: &str, args: Value) -> bool {
        fixture.wait_for(WAIT, |requests| {
            requests.iter().any(|request| {
                request["type"] == "ui_call"
                    && request["method"] == method
                    && request["args"] == args
            })
        })
    }

    fn shutdown_worker(worker: HostWorker, events: &mut Events) {
        worker.send(HostCommand::Shutdown);
        assert!(events.wait_for(WAIT, |event| matches!(event, HostEvent::Exited)));
        worker.shutdown();
        events.drain();
    }

    /// A second-launch `OpenWindow` notification is no longer ignored: the
    /// worker asks the Host to allocate/register the new window
    /// (`allocate_window`), publishes the live count (2), tells the UI to open
    /// a real OS window and polls the new window's projection + snapshot with
    /// its Host-allocated id.
    #[test]
    fn open_window_notification_allocates_and_polls_a_real_second_window() {
        let fixture = HostFixture::start();
        fixture.push_tick_actions(&[TickAction::OpenWindow]);
        let (worker, rx) = spawn(fixture.config_dir.clone());
        let mut events = Events::new(rx);

        assert!(
            events.wait_for(
                WAIT,
                |event| matches!(event, HostEvent::Snapshot { window_id, .. } if *window_id == 0)
            ),
            "initial window-0 refresh; events: {:?}",
            events.seen
        );
        assert!(
            events.wait_for(
                WAIT,
                |event| matches!(event, HostEvent::WindowOpened { window_id } if *window_id == 1)
            ),
            "OpenWindow must allocate a Host window and notify the UI; events: {:?}",
            events.seen
        );
        assert!(
            events.wait_for(
                WAIT,
                |event| matches!(event, HostEvent::Projection { window_id, .. } if *window_id == 1)
            ),
            "the new window must get its own projection; events: {:?}",
            events.seen
        );
        assert!(
            events.wait_for(
                WAIT,
                |event| matches!(event, HostEvent::Snapshot { window_id, .. } if *window_id == 1)
            ),
            "the new window must get its own terminal snapshot; events: {:?}",
            events.seen
        );
        assert!(ui_call_seen(&fixture, "allocate_window", json!([])));
        assert!(
            fixture.wait_for(WAIT, |requests| {
                requests.iter().any(|request| {
                    request["type"] == "set_window_count" && request["count"] == json!(2)
                })
            }),
            "live window_count must become 2; requests: {:?}",
            fixture.request_types()
        );
        assert!(
            fixture.wait_for(WAIT, |requests| {
                requests.iter().any(|request| {
                    request["type"] == "get_projection" && request["window_id"] == json!(1)
                })
            }),
            "window 1 must be polled through get_projection"
        );
        shutdown_worker(worker, &mut events);
        assert!(
            events.errors().is_empty(),
            "no errors expected: {:?}",
            events.seen
        );
    }

    /// File > New Window (`HostCommand::AllocateWindow`): Host-authoritative
    /// id, WindowOpened, per-window polling and ForgetWindow dropping it again.
    #[test]
    fn allocate_window_and_forget_window_track_the_live_window_set() {
        let fixture = HostFixture::start();
        let (worker, rx) = spawn(fixture.config_dir.clone());
        let mut events = Events::new(rx);
        assert!(events.wait_for(
            WAIT,
            |event| matches!(event, HostEvent::Snapshot { window_id, .. } if *window_id == 0)
        ));

        worker.send(HostCommand::AllocateWindow);
        assert!(
            events.wait_for(
                WAIT,
                |event| matches!(event, HostEvent::WindowOpened { window_id } if *window_id == 1)
            ),
            "allocate_window reply must become WindowOpened(1); events: {:?}",
            events.seen
        );
        assert!(events.wait_for(
            WAIT,
            |event| matches!(event, HostEvent::Projection { window_id, .. } if *window_id == 1)
        ));
        assert!(ui_call_seen(&fixture, "allocate_window", json!([])));
        assert!(fixture.wait_for(WAIT, |requests| requests
            .iter()
            .any(
                |request| request["type"] == "set_window_count" && request["count"] == json!(2)
            )));

        worker.send(HostCommand::ForgetWindow { window_id: 1 });
        assert!(
            fixture.wait_for(WAIT, |requests| {
                requests
                    .iter()
                    .filter(|request| {
                        request["type"] == "set_window_count" && request["count"] == json!(1)
                    })
                    .count()
                    >= 2
            }),
            "after ForgetWindow the live count returns to 1; requests: {:?}",
            fixture.request_types()
        );
        // After forgetting, a refresh must only poll window 0 again.
        let stamp = fixture.requests().len();
        worker.send(HostCommand::UiCall {
            method: "noop_after_forget".to_owned(),
            args: json!([]),
        });
        assert!(fixture.wait_for(WAIT, |requests| requests.len() > stamp + 2));
        let later = fixture.requests();
        assert!(
            !later[stamp..]
                .iter()
                .any(|request| request["type"] == "get_projection"
                    && request["window_id"] == json!(1)),
            "a forgotten window must not be polled: {:?}",
            &later[stamp..]
        );
        shutdown_worker(worker, &mut events);
        assert!(
            events.errors().is_empty(),
            "no errors expected: {:?}",
            events.seen
        );
    }

    /// Tab context > Move to New Window: `move_tab_to_new_window([tab_id])`
    /// returns `{ window_id }`; the worker records it, emits WindowOpened and
    /// starts polling the new window.
    #[test]
    fn move_tab_to_new_window_emits_window_opened_for_the_host_allocated_id() {
        let fixture = HostFixture::start();
        let (worker, rx) = spawn(fixture.config_dir.clone());
        let mut events = Events::new(rx);
        assert!(events.wait_for(
            WAIT,
            |event| matches!(event, HostEvent::Snapshot { window_id, .. } if *window_id == 0)
        ));

        worker.send(HostCommand::MoveTabToNewWindow {
            tab_id: "tab-42".to_owned(),
        });
        assert!(
            events.wait_for(
                WAIT,
                |event| matches!(event, HostEvent::WindowOpened { window_id } if *window_id == 1)
            ),
            "move_tab_to_new_window reply must become WindowOpened(1); events: {:?}",
            events.seen
        );
        assert!(ui_call_seen(
            &fixture,
            "move_tab_to_new_window",
            json!(["tab-42"])
        ));
        assert!(events.wait_for(
            WAIT,
            |event| matches!(event, HostEvent::Projection { window_id, .. } if *window_id == 1)
        ));
        assert!(fixture.wait_for(WAIT, |requests| requests
            .iter()
            .any(
                |request| request["type"] == "set_window_count" && request["count"] == json!(2)
            )));
        shutdown_worker(worker, &mut events);
        assert!(
            events.errors().is_empty(),
            "no errors expected: {:?}",
            events.seen
        );
    }

    /// Tab context > Move to Main Window: `main_window_id` then
    /// `move_tab_to_window([tab_id, main_id])`; no new OS window is opened.
    #[test]
    fn move_tab_to_main_window_uses_the_hosts_main_window_id() {
        let fixture = HostFixture::start();
        let (worker, rx) = spawn(fixture.config_dir.clone());
        let mut events = Events::new(rx);
        assert!(events.wait_for(
            WAIT,
            |event| matches!(event, HostEvent::Snapshot { window_id, .. } if *window_id == 0)
        ));

        worker.send(HostCommand::MoveTabToMainWindow {
            tab_id: "tab-43".to_owned(),
        });
        assert!(ui_call_seen(&fixture, "main_window_id", json!([])));
        assert!(ui_call_seen(
            &fixture,
            "move_tab_to_window",
            json!(["tab-43", 0])
        ));
        // The post-call authoritative refresh follows.
        assert!(events.wait_for(
            WAIT,
            |event| matches!(event, HostEvent::Snapshot { window_id, .. } if *window_id == 0)
        ));
        assert!(
            !events
                .seen
                .iter()
                .any(|event| matches!(event, HostEvent::WindowOpened { .. })),
            "moving to main must not open a new window: {:?}",
            events.seen
        );
        shutdown_worker(worker, &mut events);
        assert!(
            events.errors().is_empty(),
            "no errors expected: {:?}",
            events.seen
        );
    }

    /// Native close: `request_close_window` decisions are forwarded verbatim;
    /// a confirmation closes only after the Host accepted
    /// `confirm_close_window([id, dont_ask])`; cancel calls
    /// `cancel_close_window([id])` and emits no CloseWindowNow.
    #[test]
    fn close_window_requests_follow_the_host_decision_and_only_close_after_host_ack() {
        let fixture = HostFixture::start();
        let (worker, rx) = spawn(fixture.config_dir.clone());
        let mut events = Events::new(rx);
        assert!(events.wait_for(
            WAIT,
            |event| matches!(event, HostEvent::Snapshot { window_id, .. } if *window_id == 0)
        ));

        fixture.push_close_decision(json!({
            "action": "confirm_close",
            "active_count": 2,
            "is_last": false
        }));
        worker.send(HostCommand::RequestCloseWindow { window_id: 0 });
        assert!(
            events.wait_for(WAIT, |event| matches!(
                event,
                HostEvent::CloseWindowDecision {
                    window_id: 0,
                    action: CloseWindowAction::ConfirmClose,
                    active_count: 2,
                    is_last: false
                }
            )),
            "confirm_close decision must reach the UI; events: {:?}",
            events.seen
        );
        assert!(ui_call_seen(&fixture, "request_close_window", json!([0])));
        assert!(
            !events
                .seen
                .iter()
                .any(|event| matches!(event, HostEvent::CloseWindowNow { .. })),
            "ConfirmClose must not close before the user confirms"
        );

        worker.send(HostCommand::CancelCloseWindow { window_id: 0 });
        assert!(ui_call_seen(&fixture, "cancel_close_window", json!([0])));
        assert!(
            !events
                .seen
                .iter()
                .any(|event| matches!(event, HostEvent::CloseWindowNow { .. })),
            "cancel must not close the window"
        );

        worker.send(HostCommand::ConfirmCloseWindow {
            window_id: 0,
            dont_ask: true,
        });
        assert!(
            events.wait_for(WAIT, |event| matches!(
                event,
                HostEvent::CloseWindowNow { window_id: 0 }
            )),
            "CloseWindowNow must follow Host confirmation; events: {:?}",
            events.seen
        );
        assert!(ui_call_seen(
            &fixture,
            "confirm_close_window",
            json!([0, true])
        ));

        fixture.push_close_decision(json!({
            "action": "confirm_quit",
            "active_count": 3,
            "is_last": true
        }));
        worker.send(HostCommand::RequestCloseWindow { window_id: 0 });
        assert!(
            events.wait_for(WAIT, |event| matches!(
                event,
                HostEvent::CloseWindowDecision {
                    window_id: 0,
                    action: CloseWindowAction::ConfirmQuit,
                    active_count: 3,
                    is_last: true
                }
            )),
            "confirm_quit decision must reach the UI; events: {:?}",
            events.seen
        );
        fixture.push_close_decision(json!({
            "action": "close_now",
            "active_count": 0,
            "is_last": true
        }));
        worker.send(HostCommand::RequestCloseWindow { window_id: 0 });
        assert!(
            events.wait_for(WAIT, |event| matches!(
                event,
                HostEvent::CloseWindowDecision {
                    action: CloseWindowAction::CloseNow,
                    is_last: true,
                    ..
                }
            )),
            "close_now decision must reach the UI; events: {:?}",
            events.seen
        );
        shutdown_worker(worker, &mut events);
        assert!(
            events.errors().is_empty(),
            "no errors expected: {:?}",
            events.seen
        );
    }

    /// A failed UiCall must reach the UI as `HostEvent::Error`, and the
    /// authoritative projection must still be refreshed afterwards.
    #[test]
    fn ui_call_error_reaches_ui_and_triggers_authoritative_refresh() {
        let fixture = HostFixture::start();
        let (worker, rx) = spawn(fixture.config_dir.clone());
        let mut events = Events::new(rx);

        assert!(events.wait_for(WAIT, |event| matches!(event, HostEvent::Snapshot { .. })));
        worker.send(HostCommand::UiCall {
            method: "fail_me".to_owned(),
            args: json!([]),
        });
        assert!(
            events.wait_for(
                WAIT,
                |event| matches!(event, HostEvent::Error(message) if message == "fail_me: denied")
            ),
            "UiCall failure must reach the UI; events: {:?}",
            events.seen
        );
        assert!(
            events.wait_for(WAIT, |event| matches!(event, HostEvent::Projection { .. })),
            "a failed UiCall must still trigger a refresh; events: {:?}",
            events.seen
        );
        assert!(
            events.wait_for(WAIT, |event| matches!(event, HostEvent::Snapshot { .. })),
            "refresh must fetch the snapshot as well; events: {:?}",
            events.seen
        );

        worker.send(HostCommand::Shutdown);
        assert!(events.wait_for(WAIT, |event| matches!(event, HostEvent::Exited)));
        worker.shutdown();
        events.drain();

        let requests = fixture.requests();
        let call_index = requests
            .iter()
            .position(|request| request["type"] == "ui_call" && request["method"] == "fail_me")
            .expect("fail_me ui_call was sent");
        let refresh_index = requests
            .iter()
            .enumerate()
            .skip(call_index + 1)
            .find(|(_, request)| request["type"] == "get_projection")
            .map(|(index, _)| index);
        assert!(
            refresh_index.is_some(),
            "get_projection must follow the failed UiCall: {:?}",
            fixture.request_types()
        );
        assert_eq!(
            events.count(
                |event| matches!(event, HostEvent::Error(message) if message == "fail_me: denied")
            ),
            1
        );
    }

    /// Empty clipboard text means "nothing copied": the worker must not send
    /// `Clipboard(Some(""))` (which would clear the user's clipboard). Non-empty
    /// text is forwarded unchanged.
    #[test]
    fn copy_selection_never_clears_the_clipboard_with_empty_text() {
        let fixture = HostFixture::start();
        let (worker, rx) = spawn(fixture.config_dir.clone());
        let mut events = Events::new(rx);
        assert!(events.wait_for(WAIT, |event| matches!(event, HostEvent::Snapshot { .. })));

        worker.send(HostCommand::CopySelection);
        assert!(
            events.wait_for(WAIT, |event| matches!(event, HostEvent::Clipboard(_))),
            "empty copy must still answer the UI; events: {:?}",
            events.seen
        );
        assert!(
            matches!(events.seen.last(), Some(HostEvent::Clipboard(None))),
            "empty text must be reported as nothing copied: {:?}",
            events.seen
        );

        fixture.set_clipboard("hello");
        worker.send(HostCommand::CopySelection);
        assert!(
            events.wait_for(
                WAIT,
                |event| matches!(event, HostEvent::Clipboard(Some(text)) if text == "hello")
            ),
            "non-empty text must reach the UI clipboard; events: {:?}",
            events.seen
        );

        worker.send(HostCommand::Shutdown);
        assert!(events.wait_for(WAIT, |event| matches!(event, HostEvent::Exited)));
        worker.shutdown();
        events.drain();

        assert!(
            !events
                .seen
                .iter()
                .any(|event| matches!(event, HostEvent::Clipboard(Some(text)) if text.is_empty())),
            "Some(\"\") would overwrite the user's clipboard with nothing: {:?}",
            events.seen
        );
        assert_eq!(
            events.count(|event| matches!(event, HostEvent::Clipboard(_))),
            2
        );

        let requests = fixture.requests();
        let methods: Vec<&str> = requests
            .iter()
            .filter(|request| request["type"] == "ui_call")
            .filter_map(|request| request["method"].as_str())
            .collect();
        let copy_positions: Vec<usize> = methods
            .iter()
            .enumerate()
            .filter(|(_, method)| **method == "copy_active_terminal_selection")
            .map(|(index, _)| index)
            .collect();
        let text_positions: Vec<usize> = methods
            .iter()
            .enumerate()
            .filter(|(_, method)| **method == "terminal_clipboard_text")
            .map(|(index, _)| index)
            .collect();
        assert!(
            copy_positions.len() >= 2 && text_positions.len() >= 2,
            "{methods:?}"
        );
        assert!(text_positions[0] > copy_positions[0]);
        assert!(text_positions[1] > copy_positions[1]);
    }

    /// Automatic copy (selection finished): forwards non-empty text as
    /// `Clipboard(Some)`, answers `Clipboard(None)` for empty/non-string
    /// results, and reports a failed call as a status error only. Unlike
    /// `CopySelection` it never forces a projection refresh, and neither
    /// outcome breaks the connection.
    #[test]
    fn auto_copy_selection_reports_clipboard_text_without_forcing_a_refresh() {
        let fixture = HostFixture::start();
        let (worker, rx) = spawn(fixture.config_dir.clone());
        let mut events = Events::new(rx);
        assert!(
            events.wait_for(WAIT, |event| matches!(event, HostEvent::Snapshot { .. })),
            "initial refresh; events: {:?}",
            events.seen
        );
        // Let at least one clean tick pass with no refresh requested, so a
        // spurious force_refresh from the auto-copy command would be visible.
        thread::sleep(Duration::from_millis(80));
        events.drain();
        let projections_before = fixture
            .request_types()
            .iter()
            .filter(|kind| *kind == "get_projection")
            .count();

        // Empty clipboard mirror: the command still answers, with None.
        worker.send(HostCommand::AutoCopySelection);
        assert!(
            events.wait_for(WAIT, |event| matches!(event, HostEvent::Clipboard(None))),
            "empty auto copy must answer Clipboard(None); events: {:?}",
            events.seen
        );

        // Non-empty text is forwarded unchanged.
        fixture.set_clipboard("selected text");
        worker.send(HostCommand::AutoCopySelection);
        assert!(
            events.wait_for(
                WAIT,
                |event| matches!(event, HostEvent::Clipboard(Some(text)) if text == "selected text")
            ),
            "non-empty text must reach the UI clipboard; events: {:?}",
            events.seen
        );
        assert!(
            !events
                .seen
                .iter()
                .any(|event| matches!(event, HostEvent::Error(_))),
            "successful auto copies must not report errors: {:?}",
            events.seen
        );

        // A failed auto copy becomes a status error, nothing else, and keeps
        // the connection usable (the next command is answered on the same one).
        fixture.set_auto_copy_error("selection unavailable");
        let clipboard_events_before =
            events.count(|event| matches!(event, HostEvent::Clipboard(_)));
        worker.send(HostCommand::AutoCopySelection);
        assert!(
            events.wait_for(
                WAIT,
                |event| matches!(event, HostEvent::Error(message) if message == "auto_copy_terminal_selection: selection unavailable")
            ),
            "auto copy failure must be reported with its method prefix; events: {:?}",
            events.seen
        );
        // Give the worker time to (incorrectly) refresh if force_refresh was set.
        thread::sleep(Duration::from_millis(120));
        events.drain();
        assert_eq!(
            events.count(|event| matches!(event, HostEvent::Clipboard(_))),
            clipboard_events_before,
            "a failed auto copy must not emit a clipboard event: {:?}",
            events.seen
        );
        let projections_after = fixture
            .request_types()
            .iter()
            .filter(|kind| *kind == "get_projection")
            .count();
        assert_eq!(
            projections_before,
            projections_after,
            "AutoCopySelection must never force a projection/snapshot refresh: {:?}",
            fixture.request_types()
        );
        assert_eq!(
            fixture
                .request_types()
                .iter()
                .filter(|kind| *kind == "get_terminal_snapshot")
                .count(),
            1,
            "only the startup snapshot should have been fetched: {:?}",
            fixture.request_types()
        );

        // The client re-used the original connection for all three auto copies
        // and the graceful teardown still works.
        worker.send(HostCommand::Shutdown);
        assert!(events.wait_for(WAIT, |event| matches!(event, HostEvent::Exited)));
        worker.shutdown();
        events.drain();

        let requests = fixture.requests();
        let auto_copy_requests = requests
            .iter()
            .filter(|request| {
                request["type"] == "ui_call" && request["method"] == "auto_copy_terminal_selection"
            })
            .count();
        assert_eq!(
            auto_copy_requests,
            3,
            "requests: {:?}",
            fixture.request_types()
        );
        assert_eq!(
            fixture.handshakes().len(),
            1,
            "auto copy (including its failure) must not reconnect: {:?}",
            fixture.handshakes()
        );
        let types = fixture.request_types();
        let n = types.len();
        assert!(
            n >= 3 && types[n - 3..] == ["ui_call", "set_window_count", "detach"],
            "graceful teardown must follow the auto copies: {types:?}"
        );
        assert_eq!(requests[n - 3]["method"], "stop_all_session_logging");
        assert_eq!(requests[n - 2]["count"], json!(0));
        // Only the three auto-copy errors were reported; the earlier success
        // path produced none.
        assert_eq!(
            events.errors(),
            vec!["auto_copy_terminal_selection: selection unavailable"],
            "events: {:?}",
            events.seen
        );
        // The existing manual CopySelection command still uses its own
        // two-call path; assert it was not involved here.
        assert!(
            !requests.iter().any(|request| {
                request["type"] == "ui_call"
                    && matches!(
                        request["method"].as_str(),
                        Some("copy_active_terminal_selection" | "terminal_clipboard_text")
                    )
            }),
            "AutoCopySelection must stay separate from CopySelection: {types:?}"
        );
    }

    /// A Host that refuses `Attach` must surface the startup error, then exit
    /// without sending teardown requests or trying to redial forever.
    #[test]
    fn startup_failure_reports_the_error_and_exits_without_teardown_requests() {
        let fixture = HostFixture::start();
        fixture.set_attach_error("attach timed out");
        let (worker, rx) = spawn(fixture.config_dir.clone());
        let mut events = Events::new(rx);

        assert!(
            events.wait_for(WAIT, |event| matches!(event, HostEvent::Error(message) if message.starts_with("Host startup failed:"))),
            "startup failure must reach the UI; events: {:?}",
            events.seen
        );
        assert!(
            events.wait_for(WAIT, |event| matches!(event, HostEvent::Exited)),
            "worker must exit after startup failure; events: {:?}",
            events.seen
        );
        worker.shutdown();
        events.drain();

        let types = fixture.request_types();
        assert_eq!(
            types,
            vec!["attach".to_owned(), "attach".to_owned()],
            "the client retries a failed attach once: {types:?}"
        );
        assert_eq!(fixture.accepts(), 2);
        let errors = events.errors();
        assert!(
            errors
                .iter()
                .any(|message| message.contains("Host startup failed:")
                    && message.contains("attach timed out")),
            "{errors:?}"
        );
    }

    /// `tick.shutdown` (Host exit / last window closed) uses the same graceful
    /// teardown as `HostCommand::Shutdown` and reports no error.
    #[test]
    fn host_requested_shutdown_runs_the_graceful_teardown_sequence() {
        let fixture = HostFixture::start();
        fixture.push_tick_actions(&[TickAction::Shutdown]);
        let (worker, rx) = spawn(fixture.config_dir.clone());
        let mut events = Events::new(rx);

        assert!(events.wait_for(WAIT, |event| matches!(event, HostEvent::Snapshot { .. })));
        assert!(
            events.wait_for(WAIT, |event| matches!(event, HostEvent::Exited)),
            "tick.shutdown must stop the worker; events: {:?}",
            events.seen
        );
        worker.shutdown();
        events.drain();

        let requests = fixture.requests();
        let types = fixture.request_types();
        let n = types.len();
        assert!(n >= 3, "requests: {types:?}");
        assert_eq!(
            &types[n - 3..],
            ["ui_call", "set_window_count", "detach"],
            "{types:?}"
        );
        assert_eq!(requests[n - 3]["method"], "stop_all_session_logging");
        assert_eq!(requests[n - 2]["count"], json!(0));
        assert!(
            events.errors().is_empty(),
            "clean shutdown must not report errors: {:?}",
            events.errors()
        );
        assert_eq!(events.count(|event| matches!(event, HostEvent::Exited)), 1);
    }

    /// A Host restart is detected from the new `Attached` generation even when
    /// the client's own one-retry reconnect succeeds inside a single
    /// `host_tick` (so no worker-level tick failure happened). The fresh Host
    /// runtime has no window 0 / New Tab: the worker must re-run the window
    /// bootstrap *before* refreshing and then re-publish `set_window_count(1)`.
    /// Without the bootstrap the refreshed projection would have zero tabs.
    #[test]
    fn host_restart_reruns_window_bootstrap_before_refreshing_and_republishes_count() {
        let fixture = HostFixture::start();
        let (worker, rx) = spawn(fixture.config_dir.clone());
        let mut events = Events::new(rx);

        assert!(
            events.wait_for(
                WAIT,
                |event| matches!(event, HostEvent::Projection { projection, .. } if projection.tabs.len() == 1 && projection.tabs[0].id == "tab-7")
            ),
            "initial projection must show the first Host's New Tab; events: {:?}",
            events.seen
        );
        assert!(
            events.wait_for(WAIT, |event| matches!(event, HostEvent::Snapshot { .. })),
            "initial snapshot; events: {:?}",
            events.seen
        );
        assert_eq!(
            fixture.runtime_state(),
            RuntimeState {
                tabs: true,
                registered: true,
                focused: true
            }
        );

        // Restart the Host: new process/generation, empty in-memory runtime.
        // The next tick drops the old connection so the client redials and
        // re-attaches (all inside that one `host_tick` call).
        fixture.restart_host();
        fixture.push_tick_actions(&[TickAction::Drop]);
        assert_eq!(fixture.runtime_state(), RuntimeState::default());

        assert!(
            events.wait_for(
                WAIT,
                |event| matches!(event, HostEvent::Projection { projection, .. } if projection.tabs.len() == 1 && projection.tabs[0].id == "tab-8")
            ),
            "the post-restart refresh must show the New Tab created by the re-run bootstrap \
             (a projection with zero tabs would mean the bootstrap was skipped); events: {:?}",
            events.seen
        );
        assert!(
            events.wait_for(WAIT, |event| matches!(event, HostEvent::Snapshot { .. })),
            "the recovery refresh must also fetch the snapshot; events: {:?}",
            events.seen
        );
        assert!(
            fixture.wait_for(WAIT, |requests| {
                requests
                    .iter()
                    .filter(|request| {
                        request["type"] == "set_window_count" && request["count"] == json!(1)
                    })
                    .count()
                    >= 2
            }),
            "the live window count must be re-published to the fresh Host: {:?}",
            fixture.request_types()
        );
        assert_eq!(
            fixture.runtime_state(),
            RuntimeState {
                tabs: true,
                registered: true,
                focused: true
            },
            "bootstrap must re-register and focus window 0 on the fresh Host"
        );

        worker.send(HostCommand::Shutdown);
        assert!(events.wait_for(WAIT, |event| matches!(event, HostEvent::Exited)));
        worker.shutdown();
        events.drain();

        let requests = fixture.requests();
        let types = fixture.request_types();
        let reattach = types
            .iter()
            .enumerate()
            .filter(|(_, kind)| *kind == "attach")
            .map(|(index, _)| index)
            .nth(1)
            .expect("a second attach on the restarted Host");
        assert_eq!(
            types.iter().filter(|kind| *kind == "attach").count(),
            2,
            "initial attach + one re-attach: {types:?}"
        );
        assert_eq!(
            fixture.handshakes().len(),
            2,
            "one handshake per connection: {:?}",
            fixture.handshakes()
        );
        let restart_requests = &requests[reattach..];
        let restart_types: Vec<&str> = restart_requests
            .iter()
            .map(|request| request["type"].as_str().unwrap_or(""))
            .collect();
        assert_eq!(
            &restart_types[..10],
            &[
                "attach",
                "host_tick",
                "ui_call",
                "ui_call",
                "ui_call",
                "ui_call",
                "ui_call",
                "get_projection",
                "get_terminal_snapshot",
                "set_window_count",
            ],
            "after the restart: tick -> full window bootstrap -> refresh -> count; requests: {restart_types:?}"
        );
        let bootstrap: Vec<(String, Value)> = restart_requests[2..7]
            .iter()
            .map(|request| {
                (
                    request["method"].as_str().unwrap_or("").to_owned(),
                    request["args"].clone(),
                )
            })
            .collect();
        assert_eq!(
            bootstrap,
            vec![
                ("prepare_desktop_startup_projection".to_owned(), json!([])),
                ("prepare_desktop_startup_workspace".to_owned(), json!([])),
                ("request_master_password_unlock".to_owned(), json!([])),
                ("register_window".to_owned(), json!([0])),
                ("focus_window".to_owned(), json!([0])),
            ],
            "the restart bootstrap must be the startup window sequence"
        );
        assert_eq!(restart_requests[7]["window_id"], json!(0));
        assert_eq!(restart_requests[8]["window_id"], json!(0));
        assert_eq!(restart_requests[9]["count"], json!(1));
        // `Attached` generations / attachment identities: the fresh Host saw a
        // different generation and the re-attach its own non-OS-pid identity.
        let attach_pids: Vec<u64> = requests
            .iter()
            .filter(|request| request["type"] == "attach")
            .map(|request| request["pid"].as_u64().expect("attach pid"))
            .collect();
        assert_eq!(attach_pids[0], u64::from(std::process::id()));
        assert_ne!(attach_pids[1], attach_pids[0]);

        // Graceful teardown against the restarted Host mirrors shutdown_shell.
        let n = types.len();
        assert_eq!(
            &types[n - 3..],
            ["ui_call", "set_window_count", "detach"],
            "teardown tail missing: {types:?}"
        );
        assert_eq!(requests[n - 3]["method"], "stop_all_session_logging");
        assert_eq!(requests[n - 2]["count"], json!(0));
        assert_eq!(requests[n - 1]["pid"], json!(attach_pids[1]));
        assert!(
            events.errors().is_empty(),
            "a reconnect + bootstrap after a Host restart must not report errors: {:?}",
            events.errors()
        );
        assert_eq!(events.count(|event| matches!(event, HostEvent::Exited)), 1);
    }

    /// `HostWorker::shutdown` must stay bounded when a UI call is stuck: the
    /// worker is given the graceful window to finish/detach, then the client is
    /// closed locally (waking the blocked socket read at once). The UI thread
    /// waits ~`SHUTDOWN_GRACE`, not the 60 s reply timeout. A forced close sends
    /// no detach (the Host auto-detaches on EOF); calling shutdown again and
    /// dropping the handle are immediate no-ops.
    #[test]
    fn shutdown_is_bounded_while_a_ui_call_is_blocked_and_is_idempotent() {
        let fixture = HostFixture::start();
        let (worker, rx) = spawn(fixture.config_dir.clone());
        let mut events = Events::new(rx);
        assert!(events.wait_for(WAIT, |event| matches!(event, HostEvent::Snapshot { .. })));

        // The fixture never answers `slow_call` quickly (it would take 10 s).
        worker.send(HostCommand::UiCall {
            method: "slow_call".to_owned(),
            args: json!([]),
        });
        assert!(
            fixture.wait_for(WAIT, |requests| {
                requests
                    .iter()
                    .any(|request| request["type"] == "ui_call" && request["method"] == "slow_call")
            }),
            "the slow UiCall must be in flight before shutdown: {:?}",
            fixture.request_types()
        );

        let started = Instant::now();
        worker.shutdown();
        let elapsed = started.elapsed();
        assert!(
            elapsed >= SHUTDOWN_GRACE,
            "the graceful window must be honoured first, took {elapsed:?}"
        );
        assert!(
            elapsed < SHUTDOWN_GRACE + Duration::from_secs(1),
            "shutdown must be bounded by the grace + force window, not the 60 s reply timeout; \
             took {elapsed:?}"
        );

        // Idempotent: a second call and the Drop are immediate no-ops.
        let again = Instant::now();
        worker.shutdown();
        assert!(
            again.elapsed() < Duration::from_millis(100),
            "second shutdown must not wait, took {:?}",
            again.elapsed()
        );

        assert!(
            events.wait_for(WAIT, |event| matches!(event, HostEvent::Exited)),
            "the worker must still emit Exited after a forced close; events: {:?}",
            events.seen
        );
        events.drain();
        assert!(
            events.errors().is_empty(),
            "a local forced close is not a Host error: {:?}",
            events.errors()
        );
        let types = fixture.request_types();
        assert!(
            !types.iter().any(|kind| kind == "detach"),
            "the forced path cannot detach (the Host auto-detaches on EOF): {types:?}"
        );
        assert!(
            !fixture.requests().iter().any(|request| {
                (request["type"] == "set_window_count" && request["count"] == json!(0))
                    || (request["type"] == "ui_call"
                        && request["method"] == "stop_all_session_logging")
            }),
            "no graceful teardown requests after the client was forced closed: {types:?}"
        );
        assert_eq!(
            fixture.handshakes().len(),
            1,
            "a forced close must not redial or re-attach: {:?}",
            fixture.handshakes()
        );
        drop(worker);
        assert_eq!(events.count(|event| matches!(event, HostEvent::Exited)), 1);
    }

    /// Closing the window before any Host bridge exists must not block the UI
    /// for the full 15 s connect wait: the worker's connect phase observes
    /// `Shutdown`, emits only `Exited` (no bogus "Host connect failed"), and
    /// shutdown stays idempotent.
    #[test]
    fn shutdown_during_the_host_connect_wait_is_prompt_and_quiet() {
        let config_dir = unique_config_dir();
        std::fs::create_dir_all(&config_dir).expect("create empty config dir");
        let (worker, rx) = spawn(config_dir.clone());
        let mut events = Events::new(rx);
        // Let the worker enter its connect-wait loop.
        thread::sleep(Duration::from_millis(150));

        let started = Instant::now();
        worker.shutdown();
        let elapsed = started.elapsed();
        assert!(
            elapsed < Duration::from_millis(600),
            "shutdown must cancel the connect wait (CONNECT_WAIT is 15 s), took {elapsed:?}"
        );
        assert!(
            events.wait_for(WAIT, |event| matches!(event, HostEvent::Exited)),
            "worker must still end with Exited; events: {:?}",
            events.seen
        );
        assert!(
            events.errors().is_empty(),
            "a local shutdown before connecting must not report a Host error: {:?}",
            events.errors()
        );
        let again = Instant::now();
        worker.shutdown();
        assert!(again.elapsed() < Duration::from_millis(100));
        drop(worker);
        let _ = std::fs::remove_dir_all(&config_dir);
    }

    // ---------- real Host (manual, ignored by default) ----------

    fn real_host_exe() -> PathBuf {
        // `YSHELL_TEST*` is the allowlisted family for manual test harness
        // toggles (see crates/yshell-app/tests/env_config_guard.rs).
        if let Ok(path) = std::env::var("YSHELL_TEST_GPUI_REAL_HOST_EXE") {
            return PathBuf::from(path);
        }
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("target")
            .join("debug")
            .join("gterm.exe")
    }

    fn start_real_host(exe: &Path, dir: &Path, tag: &str) -> std::process::Child {
        use std::process::{Command, Stdio};
        let stdout = std::fs::File::create(dir.join(format!("worker-probe-host-{tag}-stdout.log")))
            .expect("host stdout log");
        let stderr = std::fs::File::create(dir.join(format!("worker-probe-host-{tag}-stderr.log")))
            .expect("host stderr log");
        Command::new(exe)
            .arg("--host")
            .arg("--config-dir")
            .arg(dir)
            .stdin(Stdio::null())
            .stdout(stdout)
            .stderr(stderr)
            .spawn()
            .expect("spawn real gterm --host")
    }

    /// `{dir}/host-bridge.json` points at a port that accepts loopback connections.
    fn bridge_listening(dir: &Path) -> bool {
        let Ok(bytes) = std::fs::read(dir.join(HOST_BRIDGE_FILE_NAME)) else {
            return false;
        };
        let Ok(value) = serde_json::from_slice::<Value>(&bytes) else {
            return false;
        };
        let Some(port) = value["port"].as_u64() else {
            return false;
        };
        std::net::TcpStream::connect_timeout(
            &std::net::SocketAddr::from(([127, 0, 0, 1], port as u16)),
            Duration::from_millis(100),
        )
        .is_ok()
    }

    /// Manual real-Host verification (ignored by default; no fake SSH, no fake
    /// Host): launches the real `target/debug/gterm.exe --host` against a
    /// throwaway config dir, drives the **actual worker loop**, kills the Host,
    /// restarts it on the same config dir and checks the worker's recovery:
    /// the refreshed projection must show the New Tab that only the re-run
    /// bootstrap creates on the fresh runtime, the restarted Host must stay
    /// alive after the reconnect, and the worker's graceful teardown must make
    /// it exit cleanly.
    ///
    /// Run:
    /// `cargo test --offline --manifest-path crates/yshell-gpui/Cargo.toml --bin gterm-ui-gpui host_worker::tests::real_host_restart -- --ignored --nocapture`
    #[test]
    #[ignore = "manual real-Host check: launches target/debug/gterm.exe --host"]
    fn real_host_restart_recover_with_the_real_worker() {
        let exe = real_host_exe();
        if !exe.is_file() {
            eprintln!("skip: real Host executable not found at {}", exe.display());
            return;
        }
        let dir = unique_config_dir();
        std::fs::create_dir_all(&dir).expect("create real host config dir");
        const REAL_WAIT: Duration = Duration::from_secs(30);

        let mut host_a = start_real_host(&exe, &dir, "A");
        eprintln!("[real] Host A pid={}", host_a.id());
        let ready_deadline = Instant::now() + REAL_WAIT;
        while !bridge_listening(&dir) {
            assert!(
                Instant::now() < ready_deadline,
                "Host A did not publish a listening host-bridge.json"
            );
            thread::sleep(Duration::from_millis(25));
        }

        let (worker, rx) = spawn(dir.clone());
        let mut events = Events::new(rx);
        assert!(
            events.wait_for(
                REAL_WAIT,
                |event| matches!(event, HostEvent::Projection { projection, .. } if projection.tabs.len() == 1)
            ),
            "initial projection must show Host A's New Tab; events: {:?}",
            events.seen
        );
        assert!(
            events.wait_for(REAL_WAIT, |event| matches!(
                event,
                HostEvent::Snapshot { .. }
            )),
            "initial snapshot; events: {:?}",
            events.seen
        );
        let tab_a = events
            .seen
            .iter()
            .rev()
            .find_map(|event| match event {
                HostEvent::Projection { projection, .. } => {
                    projection.tabs.first().map(|tab| tab.id.clone())
                }
                _ => None,
            })
            .expect("Host A New Tab id");
        eprintln!("[real] worker attached + bootstrapped window 0 on Host A (tab {tab_a})");

        // Kill Host A and immediately restart a fresh Host B on the same dir.
        host_a.kill().expect("kill Host A");
        let _ = host_a.wait();
        let mut host_b = start_real_host(&exe, &dir, "B");
        eprintln!("[real] killed Host A; started Host B pid={}", host_b.id());

        // The post-restart refresh must carry Host B's *new* New Tab (different
        // opaque id). A refresh without the re-run bootstrap would deliver a
        // zero-tab projection instead (see examples/host_restart_probe).
        let recovered = events.wait_for(REAL_WAIT, |event| {
            matches!(
                event,
                HostEvent::Projection { projection, .. }
                    if projection.tabs.len() == 1
                        && projection.tabs.first().is_some_and(|tab| tab.id != tab_a)
            )
        });
        assert!(
            recovered,
            "worker did not re-bootstrap window 0 on the restarted Host \
             (a zero-tab refreshed projection is the failure signature); events: {:?}",
            events.seen
        );
        assert!(
            events.wait_for(REAL_WAIT, |event| matches!(
                event,
                HostEvent::Snapshot { .. }
            )),
            "recovery snapshot; events: {:?}",
            events.seen
        );
        let tab_b = events
            .seen
            .iter()
            .rev()
            .find_map(|event| match event {
                HostEvent::Projection { projection, .. } => {
                    projection.tabs.first().map(|tab| tab.id.clone())
                }
                _ => None,
            })
            .expect("Host B New Tab id");
        eprintln!("[real] worker recovered on Host B: refreshed projection shows new tab {tab_b}");

        // A few ticks later Host B must still be alive and listening: the
        // reconnect used a fresh attachment identity, so neither the killed
        // connection's teardown nor anything else may have detached the new
        // Shell / started Host shutdown.
        thread::sleep(Duration::from_millis(400));
        assert!(
            host_b.try_wait().expect("try_wait Host B").is_none(),
            "Host B must still be running after the reconnect (stale detach race?)"
        );
        assert!(
            bridge_listening(&dir),
            "Host B's bridge must still be listening after recovery"
        );
        eprintln!("[real] Host B still alive with bridge listening 400 ms after recovery");

        // Graceful shutdown against the restarted Host.
        worker.send(HostCommand::Shutdown);
        assert!(
            events.wait_for(REAL_WAIT, |event| matches!(event, HostEvent::Exited)),
            "worker must exit after Shutdown; events: {:?}",
            events.seen
        );
        worker.shutdown();
        let exit_deadline = Instant::now() + Duration::from_secs(10);
        let status = loop {
            match host_b.try_wait().expect("try_wait Host B") {
                Some(status) => break Some(status),
                None if Instant::now() >= exit_deadline => break None,
                None => thread::sleep(Duration::from_millis(25)),
            }
        };
        eprintln!("[real] Host B exit after graceful worker teardown: {status:?}");
        assert!(
            matches!(status, Some(status) if status.success()),
            "the restarted Host must exit cleanly after the worker's set_window_count(0)/detach: {status:?}"
        );
        let errors = events.errors();
        eprintln!("[real] worker error events: {errors:?}");
        let trace: Vec<String> = events
            .seen
            .iter()
            .map(|event| match event {
                HostEvent::Projection { projection, .. } => format!(
                    "Projection(tabs={}, first={:?})",
                    projection.tabs.len(),
                    projection.tabs.first().map(|tab| tab.id.as_str())
                ),
                HostEvent::Snapshot {
                    snapshot: Some(_), ..
                } => "Snapshot(Some)".to_owned(),
                HostEvent::Snapshot { snapshot: None, .. } => "Snapshot(None)".to_owned(),
                HostEvent::SecondarySnapshot { .. } => "SecondarySnapshot".to_owned(),
                HostEvent::LeafSnapshot {
                    pane_id, snapshot, ..
                } => format!(
                    "LeafSnapshot({pane_id}, {})",
                    if snapshot.is_some() { "Some" } else { "None" }
                ),
                HostEvent::WindowOpened { window_id } => {
                    format!("WindowOpened({window_id})")
                }
                HostEvent::CloseWindowDecision {
                    window_id, action, ..
                } => format!("CloseWindowDecision({window_id}, {action:?})"),
                HostEvent::CloseWindowNow { window_id } => {
                    format!("CloseWindowNow({window_id})")
                }
                HostEvent::PluginUiAsset { .. } => "PluginUiAsset".to_owned(),
                HostEvent::Clipboard(_) => "Clipboard".to_owned(),
                HostEvent::Error(message) => format!("Error({message})"),
                HostEvent::Exited => "Exited".to_owned(),
            })
            .collect();
        eprintln!("[real] worker event trace: {trace:#?}");
        assert!(
            errors.iter().all(|message| {
                message.starts_with("host tick:")
                    || message.starts_with("get_projection:")
                    || message.starts_with("get_terminal_snapshot:")
            }) && !errors.iter().any(|message| message.contains("bootstrap")),
            "only transient post-kill transport errors are expected (the refresh is retried on \
             the next tick), not bootstrap errors: {errors:?}"
        );
        assert_eq!(events.count(|event| matches!(event, HostEvent::Exited)), 1);
        let _ = host_a.kill();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Minimal `WorkspacePaneLeaf` JSON for the Stage F (Q7) split fixtures.
    fn test_leaf(
        pane_id: i32,
        tab_id: &str,
        frame_id: u64,
        mode_text: &str,
        focused: bool,
    ) -> Value {
        json!({
            "pane_id": pane_id,
            "focused": focused,
            "tab_id": tab_id,
            "mode_text": mode_text,
            "terminal_frame_id": frame_id,
            "empty": false,
            "x": 0.0,
            "y": 0.0,
            "w": 0.5,
            "h": 0.5
        })
    }

    /// Minimal 1x1 `WireTerminalSnapshot` JSON carrying one marker grapheme.
    fn test_snapshot(session_key: &str, frame_id: u64, marker: &str) -> Value {
        json!({
            "session_key": session_key,
            "frame_id": frame_id,
            "columns": 1,
            "rows": 1,
            "cursor": [0, 0],
            "cells": [{
                "grapheme": marker,
                "fg": [255, 255, 255],
                "bg": [0, 0, 0],
                "bold": false,
                "italic": false,
                "underline": false,
                "wide_continuation": false
            }]
        })
    }

    /// Stage F (Q7): a >2 leaf split fetches one real snapshot per leaf (by
    /// pane id), dedups unchanged leaves on dirty ticks, refetches a leaf only
    /// when its frame id changes, and clears a leaf that stops being a
    /// terminal without requesting a snapshot for it.
    #[test]
    fn split_leaf_snapshots_are_per_pane_deduped_and_refetched_on_frame_change() {
        let fixture = HostFixture::start();
        fixture.set_split_leaves(vec![
            test_leaf(10, "tab-a", 1, "terminal", true),
            test_leaf(11, "tab-b", 1, "terminal", false),
            test_leaf(12, "tab-c", 1, "terminal", false),
        ]);
        fixture.set_pane_snapshot(10, test_snapshot("session-a", 1, "A"));
        fixture.set_pane_snapshot(11, test_snapshot("session-b", 1, "B"));
        fixture.set_pane_snapshot(12, test_snapshot("session-c", 1, "C"));
        let (worker, rx) = spawn(fixture.config_dir.clone());
        let mut events = Events::new(rx);

        // Initial refresh: the two non-focused leaves each get their own
        // LeafSnapshot event with their own session key and text, never one
        // shared secondary frame. The focused leaf (10) is carried by the
        // primary snapshot and is not requested.
        for pane in [11, 12] {
            assert!(
                events.wait_for(WAIT, |event| matches!(
                    event,
                    HostEvent::LeafSnapshot { pane_id, snapshot: Some(_), .. } if *pane_id == pane
                )),
                "leaf {pane} snapshot; events: {:?}",
                events.seen
            );
        }
        let mut delivered: BTreeMap<i32, (String, String, u64)> = BTreeMap::new();
        for event in &events.seen {
            if let HostEvent::LeafSnapshot {
                pane_id,
                snapshot: Some(snapshot),
                ..
            } = event
            {
                delivered.insert(
                    *pane_id,
                    (
                        snapshot.session_key.clone(),
                        snapshot
                            .cells
                            .iter()
                            .map(|cell| cell.grapheme.clone())
                            .collect::<String>(),
                        snapshot.frame_id,
                    ),
                );
            }
        }
        assert!(
            !delivered.contains_key(&10),
            "focused leaf must be carried by the primary snapshot, not a leaf frame"
        );
        assert_eq!(
            delivered.get(&11),
            Some(&("session-b".to_owned(), "B".to_owned(), 1))
        );
        assert_eq!(
            delivered.get(&12),
            Some(&("session-c".to_owned(), "C".to_owned(), 1))
        );

        let pane_request_count = |requests: &[Value]| {
            requests
                .iter()
                .filter(|request| request["type"] == "get_pane_terminal_snapshot")
                .count()
        };
        assert_eq!(
            pane_request_count(&fixture.requests()),
            2,
            "one request per non-focused terminal leaf at startup: {:?}",
            fixture.requests()
        );

        // Two dirty ticks with unchanged frame ids must not re-request any leaf.
        let projections_before = fixture
            .requests()
            .iter()
            .filter(|request| request["type"] == "get_projection")
            .count();
        fixture.push_tick_actions(&[
            TickAction::Reply { dirty: true },
            TickAction::Reply { dirty: true },
        ]);
        assert!(
            fixture.wait_for(WAIT, |requests| {
                requests
                    .iter()
                    .filter(|request| request["type"] == "get_projection")
                    .count()
                    >= projections_before + 2
            }),
            "two dirty refreshes must run; requests: {:?}",
            fixture.requests()
        );
        thread::sleep(Duration::from_millis(120));
        assert_eq!(
            pane_request_count(&fixture.requests()),
            2,
            "unchanged leaves must be deduped on dirty ticks: {:?}",
            fixture.requests()
        );

        // Only leaf 12's frame changes → only pane 12 is fetched again.
        fixture.set_split_leaves(vec![
            test_leaf(10, "tab-a", 1, "terminal", true),
            test_leaf(11, "tab-b", 1, "terminal", false),
            test_leaf(12, "tab-c", 2, "terminal", false),
        ]);
        fixture.set_pane_snapshot(12, test_snapshot("session-c", 2, "CC"));
        fixture.push_tick_actions(&[TickAction::Reply { dirty: true }]);
        assert!(
            events.wait_for(WAIT, |event| matches!(
                event,
                HostEvent::LeafSnapshot { pane_id: 12, snapshot: Some(snapshot), .. }
                    if snapshot.frame_id == 2
                        && snapshot.cells.iter().any(|cell| cell.grapheme == "CC")
            )),
            "changed leaf must be refetched with its new frame; events: {:?}",
            events.seen
        );
        thread::sleep(Duration::from_millis(80));
        assert_eq!(
            pane_request_count(&fixture.requests()),
            3,
            "only the changed leaf may be re-requested: {:?}",
            fixture.requests()
        );
        let last_pane_request = fixture
            .requests()
            .into_iter()
            .rfind(|request| request["type"] == "get_pane_terminal_snapshot")
            .expect("pane request");
        assert_eq!(last_pane_request["pane_id"], json!(12));

        // Leaf 11 turns into an SFTP leaf → its frame is cleared (None) with no
        // further snapshot request.
        fixture.set_split_leaves(vec![
            test_leaf(10, "tab-a", 1, "terminal", true),
            test_leaf(11, "tab-b", 1, "sftp", false),
            test_leaf(12, "tab-c", 2, "terminal", false),
        ]);
        fixture.push_tick_actions(&[TickAction::Reply { dirty: true }]);
        assert!(
            events.wait_for(WAIT, |event| matches!(
                event,
                HostEvent::LeafSnapshot {
                    pane_id: 11,
                    snapshot: None,
                    ..
                }
            )),
            "a leaf that stops being a terminal must clear its frame; events: {:?}",
            events.seen
        );
        thread::sleep(Duration::from_millis(80));
        assert_eq!(
            pane_request_count(&fixture.requests()),
            3,
            "clearing a non-terminal leaf sends no snapshot request: {:?}",
            fixture.requests()
        );

        worker.send(HostCommand::Shutdown);
        assert!(events.wait_for(WAIT, |event| matches!(event, HostEvent::Exited)));
        worker.shutdown();
        assert!(
            events.errors().is_empty(),
            "worker errors: {:?}",
            events.errors()
        );
    }

    /// Regression: the default New Tab page is backed by a local shell and the
    /// Host reports its leaf as `mode_text == "new"` with a live
    /// `terminal_frame_id`. As a non-focused split leaf it must still be fetched
    /// via its own pane snapshot (the legacy secondary frame is no longer
    /// requested), while focused leaves and sessionless `new` leaves stay
    /// unfetched.
    #[test]
    fn non_focused_new_tab_local_shell_leaf_is_fetched_without_focused_duplicates() {
        let fixture = HostFixture::start();
        fixture.set_split_leaves(vec![
            test_leaf(10, "tab-focused", 1, "terminal", true),
            test_leaf(11, "tab-new-local-shell", 2, "new", false),
            test_leaf(12, "tab-new-sessionless", 0, "new", false),
        ]);
        fixture.set_pane_snapshot(11, test_snapshot("session-new-local-shell", 2, "N"));
        let (worker, rx) = spawn(fixture.config_dir.clone());
        let mut events = Events::new(rx);

        assert!(
            events.wait_for(WAIT, |event| matches!(
                event,
                HostEvent::LeafSnapshot {
                    pane_id: 11,
                    snapshot: Some(snapshot),
                    ..
                } if snapshot.frame_id == 2
                    && snapshot.cells.iter().any(|cell| cell.grapheme == "N")
            )),
            "a non-focused New Tab local-shell leaf must receive its pane snapshot; events: {:?}",
            events.seen
        );
        let pane_requests = |requests: &[Value], pane_id: i32| {
            requests
                .iter()
                .filter(|request| {
                    request["type"] == "get_pane_terminal_snapshot"
                        && request["pane_id"] == json!(pane_id)
                })
                .count()
        };
        assert!(
            fixture.wait_for(WAIT, |requests| pane_requests(requests, 11) == 1),
            "the new leaf must be requested exactly once at startup; requests: {:?}",
            fixture.requests()
        );
        assert_eq!(
            pane_requests(&fixture.requests(), 10),
            0,
            "the focused leaf is carried by the primary snapshot; requests: {:?}",
            fixture.requests()
        );
        assert_eq!(
            pane_requests(&fixture.requests(), 12),
            0,
            "a sessionless New Tab leaf must not request a terminal frame; requests: {:?}",
            fixture.requests()
        );

        worker.send(HostCommand::Shutdown);
        assert!(events.wait_for(WAIT, |event| matches!(event, HostEvent::Exited)));
        worker.shutdown();
        assert!(
            events.errors().is_empty(),
            "worker errors: {:?}",
            events.errors()
        );
    }

    /// W3: a terminal-only tick (`terminal_dirty` without `ui_dirty`) refetches
    /// terminal snapshots but must not send `get_projection`; a UI-dirty tick
    /// and a legacy Host that only sends `dirty` still refetch the projection.
    #[test]
    fn terminal_only_tick_skips_projection_while_ui_dirty_and_legacy_ticks_refresh_it() {
        let fixture = HostFixture::start();
        let (worker, rx) = spawn(fixture.config_dir.clone());
        let mut events = Events::new(rx);

        assert!(
            events.wait_for(WAIT, |event| matches!(event, HostEvent::Snapshot { .. })),
            "startup must fetch projection + snapshot; events: {:?}",
            events.seen
        );
        assert!(
            fixture.wait_for(WAIT, |requests| {
                request_count(requests, "get_projection") == 1
                    && request_count(requests, "get_terminal_snapshot") == 1
            }),
            "startup request sequence; requests: {:?}",
            fixture.requests()
        );

        // Terminal-only tick: output changed, the projection did not.
        fixture.push_tick_actions(&[TickAction::Split {
            dirty: true,
            ui_dirty: false,
            terminal_dirty: true,
        }]);
        assert!(
            fixture.wait_for(WAIT, |requests| {
                request_count(requests, "get_terminal_snapshot") >= 2
            }),
            "terminal-only tick must refetch the snapshot; requests: {:?}",
            fixture.requests()
        );
        assert!(
            events.wait_for(WAIT, |event| matches!(event, HostEvent::Snapshot { .. })),
            "terminal-only refresh must emit a snapshot; events: {:?}",
            events.seen
        );
        thread::sleep(Duration::from_millis(80));
        assert_eq!(
            request_count(&fixture.requests(), "get_projection"),
            1,
            "terminal-only ticks must not request the projection: {:?}",
            fixture.requests()
        );

        // UI-dirty tick: projection changed → refetch projection + snapshot.
        fixture.push_tick_actions(&[TickAction::Split {
            dirty: true,
            ui_dirty: true,
            terminal_dirty: false,
        }]);
        assert!(
            fixture.wait_for(WAIT, |requests| {
                request_count(requests, "get_projection") >= 2
                    && request_count(requests, "get_terminal_snapshot") >= 3
            }),
            "ui-dirty tick must refetch projection + snapshot; requests: {:?}",
            fixture.requests()
        );
        assert!(
            events.wait_for(WAIT, |event| matches!(event, HostEvent::Projection { .. })),
            "ui-dirty tick must emit a projection; events: {:?}",
            events.seen
        );

        // Legacy Host (only `dirty: true`): full refresh, exactly as before.
        fixture.push_tick_actions(&[TickAction::Reply { dirty: true }]);
        assert!(
            fixture.wait_for(WAIT, |requests| {
                request_count(requests, "get_projection") >= 3
                    && request_count(requests, "get_terminal_snapshot") >= 4
            }),
            "legacy dirty tick must keep the old full refresh; requests: {:?}",
            fixture.requests()
        );

        worker.send(HostCommand::Shutdown);
        assert!(events.wait_for(WAIT, |event| matches!(event, HostEvent::Exited)));
        worker.shutdown();
        assert!(
            events.errors().is_empty(),
            "worker errors: {:?}",
            events.errors()
        );
    }

    /// W3 + Q7: a terminal-only tick on an active split reuses the cached
    /// projection (no `get_projection`) but still refetches every non-focused
    /// split leaf snapshot, because the cached projection's leaf frame ids are
    /// stale while output streams. The focused leaf is carried by the primary
    /// snapshot and is deliberately not requested.
    #[test]
    fn terminal_only_tick_refetches_split_leaves_without_projection() {
        let fixture = HostFixture::start();
        fixture.set_split_leaves(vec![
            test_leaf(10, "tab-a", 1, "terminal", true),
            test_leaf(11, "tab-b", 1, "terminal", false),
            test_leaf(12, "tab-c", 1, "terminal", false),
        ]);
        fixture.set_pane_snapshot(10, test_snapshot("session-a", 1, "A"));
        fixture.set_pane_snapshot(11, test_snapshot("session-b", 1, "B"));
        fixture.set_pane_snapshot(12, test_snapshot("session-c", 1, "C"));
        let (worker, rx) = spawn(fixture.config_dir.clone());
        let mut events = Events::new(rx);

        assert!(
            fixture.wait_for(WAIT, |requests| {
                request_count(requests, "get_projection") == 1
                    && request_count(requests, "get_pane_terminal_snapshot") == 2
            }),
            "startup must fetch the projection and one snapshot per non-focused leaf: {:?}",
            fixture.requests()
        );
        let snapshot_requests_before = request_count(&fixture.requests(), "get_terminal_snapshot");

        fixture.push_tick_actions(&[TickAction::Split {
            dirty: true,
            ui_dirty: false,
            terminal_dirty: true,
        }]);
        assert!(
            fixture.wait_for(WAIT, |requests| {
                request_count(requests, "get_pane_terminal_snapshot") >= 4
            }),
            "terminal-only tick must refetch every non-focused split leaf: {:?}",
            fixture.requests()
        );
        thread::sleep(Duration::from_millis(80));
        assert_eq!(
            request_count(&fixture.requests(), "get_projection"),
            1,
            "terminal-only split tick must not request the projection: {:?}",
            fixture.requests()
        );
        assert_eq!(
            request_count(&fixture.requests(), "get_pane_terminal_snapshot"),
            4,
            "one refetch per non-focused terminal leaf on the terminal-only tick: {:?}",
            fixture.requests()
        );
        assert_eq!(
            request_count(&fixture.requests(), "get_terminal_snapshot"),
            snapshot_requests_before + 1,
            "only the active snapshot is refetched (no legacy secondary frame): {:?}",
            fixture.requests()
        );

        worker.send(HostCommand::Shutdown);
        assert!(events.wait_for(WAIT, |event| matches!(event, HostEvent::Exited)));
        worker.shutdown();
        assert!(
            events.errors().is_empty(),
            "worker errors: {:?}",
            events.errors()
        );
    }
}
