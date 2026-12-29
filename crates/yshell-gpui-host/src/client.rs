//! Blocking Host Shell IPC client for the GPUI Shell.
//!
//! Wire-compatible with the existing Slint Shell's `HostShellClient`
//! (`crates/yshell-app/src/host/shell_ipc.rs`): same `host-bridge.json`
//! discovery, same `token` + `shell` role handshake, same NDJSON requests,
//! same timeouts and same reconnect/re-attach policy. It deliberately depends
//! on neither `yshell-app`, Slint, nor GPUI, so a GPUI Shell can link it alone.
//!
//! # Threading
//!
//! Every network method blocks and must be called **off the UI thread**. The
//! client is `Send + Sync`; clone-free sharing is via `Arc<HostShellClient>`.
//! A single mutex serializes calls on the one connection, so issuing a slow
//! `ui_call` from one worker blocks other calls until it finishes or times
//! out. The intended GPUI shape is one I/O worker thread (or a small pool)
//! owning an `Arc<HostShellClient>` and talking to the UI through channels /
//! GPUI foreground tasks. `shutdown()` is non-blocking and safe from any
//! thread; all other calls may block for up to the configured timeout.

use std::io::{ErrorKind, Read, Write};
use std::net::{Shutdown, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::error::HostClientError;
use crate::wire::{
    BridgeInfo, HostToShell, ShellToHost, WireTerminalAppearance, WireTerminalSnapshot,
    HOST_BRIDGE_FILE_NAME,
};

/// Longest NDJSON line accepted from the Host (terminal snapshots are the
/// largest payloads; 64 MiB is far above any real viewport).
const MAX_LINE_BYTES: usize = 64 * 1024 * 1024;
/// Longest a single `read` may block before the client re-checks its `closed`
/// flag / deadline. `shutdown()` also calls `TcpStream::shutdown` on a cloned
/// handle of the live socket, which wakes a blocked read immediately; this
/// slice is the fallback for platforms/handles where that does not happen.
const READ_SLICE: Duration = Duration::from_millis(100);

/// Default per-operation timeouts, identical to the existing Slint Shell
/// (`SHELL_IPC_REPLY_TIMEOUT`, `SHELL_IPC_TICK_TIMEOUT`,
/// `SHELL_IPC_QUERY_TIMEOUT`, `SHELL_IPC_ATTACH_TIMEOUT` in
/// `crates/yshell-app/src/host/shell_ipc.rs`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Timeouts {
    /// Slow UI calls (`ui_call`).
    pub reply: Duration,
    /// `host_tick` (the Shell's 16 ms poll must not hang on a stuck Host).
    pub tick: Duration,
    /// Projection and terminal snapshot queries.
    pub query: Duration,
    /// `Attach` handshake.
    pub attach: Duration,
}

impl Default for Timeouts {
    fn default() -> Self {
        Self {
            reply: Duration::from_secs(60),
            tick: Duration::from_secs(5),
            query: Duration::from_secs(15),
            attach: Duration::from_secs(10),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::HostTickDetail;

    #[test]
    fn tick_detail_uses_split_flags_when_present() {
        let ui = HostTickDetail::from_wire(true, Some(true), Some(false), 2, false);
        assert!(ui.dirty);
        assert!(ui.ui_dirty);
        assert!(!ui.terminal_dirty);
        assert_eq!(ui.window_count, 2);

        let terminal = HostTickDetail::from_wire(true, Some(false), Some(true), 1, false);
        assert!(terminal.dirty);
        assert!(!terminal.ui_dirty);
        assert!(terminal.terminal_dirty);

        let clean = HostTickDetail::from_wire(false, Some(false), Some(false), 0, true);
        assert!(!clean.dirty);
        assert!(!clean.ui_dirty);
        assert!(!clean.terminal_dirty);
        assert!(clean.shutdown);
    }

    #[test]
    fn tick_detail_legacy_host_falls_back_to_both_dirty_flags() {
        let dirty = HostTickDetail::from_wire(true, None, None, 1, false);
        assert!(dirty.dirty);
        assert!(
            dirty.ui_dirty && dirty.terminal_dirty,
            "legacy dirty must keep the old full projection+snapshot refresh"
        );

        let clean = HostTickDetail::from_wire(false, None, None, 1, false);
        assert!(!clean.dirty);
        assert!(!clean.ui_dirty && !clean.terminal_dirty);
    }

    #[test]
    fn tick_detail_aggregate_dirty_without_split_bits_is_conservative() {
        let reply = HostTickDetail::from_wire(true, Some(false), Some(false), 1, false);
        assert!(reply.dirty, "aggregate dirty wins over clean split bits");
        assert!(reply.ui_dirty && reply.terminal_dirty);

        // A present split bit is kept; a missing one falls back to `dirty`.
        let partial = HostTickDetail::from_wire(true, Some(false), None, 1, false);
        assert!(!partial.ui_dirty);
        assert!(
            partial.terminal_dirty,
            "missing terminal_dirty falls back to dirty"
        );
    }
}

impl Timeouts {
    fn validate(&self) -> Result<(), HostClientError> {
        if [self.reply, self.tick, self.query, self.attach]
            .iter()
            .any(Duration::is_zero)
        {
            return Err(HostClientError::InvalidTimeouts);
        }
        Ok(())
    }
}

/// Result of [`HostShellClient::host_tick`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HostTick {
    /// Runtime state changed; refresh projections/snapshots.
    pub dirty: bool,
    /// Host-side total window count reported by the tick.
    pub window_count: u32,
    /// Host asks the Shell to exit (last window closed / Explicit shutdown).
    pub shutdown: bool,
}

impl HostTick {
    /// Tuple view for drop-in parity with the existing client
    /// (`(dirty, window_count, shutdown)`).
    #[must_use]
    pub const fn into_tuple(self) -> (bool, u32, bool) {
        (self.dirty, self.window_count, self.shutdown)
    }
}

/// Detailed result of [`HostShellClient::host_tick_detailed`].
///
/// `ui_dirty` means runtime/UI state changed and the projection must be
/// refetched; `terminal_dirty` means terminal output changed and refetching
/// terminal snapshots is enough. A legacy Host that only reports the aggregate
/// `dirty` maps both flags to that value (old full-refresh behaviour).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HostTickDetail {
    /// Aggregate dirty (`ui_dirty || terminal_dirty`).
    pub dirty: bool,
    /// Runtime/UI state changed: refetch projections.
    pub ui_dirty: bool,
    /// Terminal output changed: refetch terminal snapshots.
    pub terminal_dirty: bool,
    /// Host-side total window count reported by the tick.
    pub window_count: u32,
    /// Host asks the Shell to exit (last window closed / Explicit shutdown).
    pub shutdown: bool,
}

impl HostTickDetail {
    /// Combine the wire flags. Missing split fields (older Host) fall back to
    /// the aggregate dirty so callers keep the old full refresh. An aggregate
    /// `dirty` with neither split bit is also treated conservatively as both.
    #[must_use]
    pub fn from_wire(
        dirty: bool,
        ui_dirty: Option<bool>,
        terminal_dirty: Option<bool>,
        window_count: u32,
        shutdown: bool,
    ) -> Self {
        let ui = ui_dirty.unwrap_or(dirty);
        let terminal = terminal_dirty.unwrap_or(dirty);
        let dirty = dirty || ui || terminal;
        let (ui_dirty, terminal_dirty) = if dirty && !ui && !terminal {
            (true, true)
        } else {
            (ui, terminal)
        };
        Self {
            dirty,
            ui_dirty,
            terminal_dirty,
            window_count,
            shutdown,
        }
    }
}

/// Identity of the Host process the current connection attached to (from the
/// `Attached { generation, host_pid }` reply). The generation changes every
/// time the Host process starts, so a different [`AttachedHost`] after a
/// reconnect means the Shell is now talking to a **restarted** Host whose
/// in-memory runtime (registered windows, tabs, sessions) is empty.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AttachedHost {
    /// Host generation from `Attached`.
    pub generation: u64,
    /// Host process id from `Attached`.
    pub host_pid: u32,
}

/// Blocking Host Shell IPC client.
///
/// `Send + Sync`: share one instance through `Arc<HostShellClient>` and call
/// it from a background thread. Never call the blocking methods on the GPUI UI
/// thread; see the module docs for the recommended thread model.
pub struct HostShellClient {
    config_dir: PathBuf,
    timeouts: Timeouts,
    state: Mutex<ClientState>,
    next_id: AtomicU64,
    open_window: AtomicBool,
    /// Set once the client shut down for good (quit / Host gone). A closed
    /// client never redials. Deliberately checked without holding `state` so
    /// `shutdown()` can mark the client closed even while a caller is blocked
    /// in `read()` holding the state lock.
    closed: AtomicBool,
    /// Clone of the live connection's socket used only by [`Self::shutdown`] to
    /// wake a reader blocked in `read()` (and a writer blocked in `write()`)
    /// without waiting for `state`. Never used for I/O.
    interrupt: Mutex<Option<TcpStream>>,
}

#[derive(Default)]
struct ClientState {
    conn: Option<ClientConn>,
    window_count: u32,
    attached: bool,
    /// How many connections this client has dialed (1-based). Connection #1
    /// identifies itself to the Host with the OS pid; every redial gets a
    /// fresh attachment identity (see [`attachment_identity`]).
    connections: u64,
    /// Attachment identity used in `Attach`, `Heartbeat` and `Detach` on the
    /// current connection. The Host's Shell registry is keyed by this id and
    /// tears an attachment down with `Detach { pid }` when a connection ends,
    /// so an abandoned connection must not be able to detach its replacement.
    identity: u32,
    /// Host process reported by the last successful `Attached` reply.
    attached_host: Option<AttachedHost>,
}

struct ClientConn {
    /// Writer half (a cloned socket handle). `TcpStream` timeouts are
    /// per-handle, so this also sets the read timeout on `reader`.
    stream: TcpStream,
    reader: TcpStream,
    /// Bytes read from the Host but not yet terminated by `\n`. Kept across
    /// timeouts / `OpenWindow` interleavings so a partially received line is
    /// never lost.
    pending: Vec<u8>,
}

impl HostShellClient {
    /// Dial the Host published in `{config_dir}/host-bridge.json` and perform
    /// the `token` + `shell` role handshake. Does **not** send `Attach`; call
    /// [`Self::attach`] next. A missing bridge file is an error (use
    /// [`Self::connect_when_ready`] to poll an already-starting Host).
    pub fn connect(config_dir: &Path) -> Result<Self, HostClientError> {
        Self::connect_with_timeouts(config_dir, Timeouts::default())
    }

    /// Like [`Self::connect`] with custom timeouts.
    pub fn connect_with_timeouts(
        config_dir: &Path,
        timeouts: Timeouts,
    ) -> Result<Self, HostClientError> {
        timeouts.validate()?;
        let client = Self {
            config_dir: config_dir.to_path_buf(),
            timeouts,
            state: Mutex::new(ClientState::default()),
            next_id: AtomicU64::new(1),
            open_window: AtomicBool::new(false),
            closed: AtomicBool::new(false),
            interrupt: Mutex::new(None),
        };
        {
            let mut state = client.state_lock()?;
            let conn = dial_host(&client.config_dir, &client.timeouts)?;
            state.connections = 1;
            state.identity = std::process::id();
            client.note_socket(&conn.stream);
            state.conn = Some(conn);
        }
        Ok(client)
    }

    /// Attach-only wait loop mirroring the existing
    /// `connect_shell_client_attached`: retry [`Self::connect`] every 50 ms
    /// until `wait` elapsed. Never spawns a Host. Returns the last error when
    /// the wait expires.
    pub fn connect_when_ready(config_dir: &Path, wait: Duration) -> Result<Self, HostClientError> {
        let deadline = Instant::now() + wait;
        loop {
            match Self::connect(config_dir) {
                Ok(client) => return Ok(client),
                Err(error) => {
                    let now = Instant::now();
                    if now >= deadline {
                        return Err(error);
                    }
                    std::thread::sleep(Duration::from_millis(50).min(deadline - now));
                }
            }
        }
    }

    /// Config directory this client was created for.
    #[must_use]
    pub fn config_dir(&self) -> &Path {
        &self.config_dir
    }

    /// `true` after [`Self::shutdown`] / [`Self::detach`]; a closed client
    /// refuses all further calls and never redials.
    #[must_use]
    pub fn is_closed(&self) -> bool {
        self.closed.load(Ordering::SeqCst)
    }

    /// Consume the pending `OpenWindow` request (second `yshell` launch).
    ///
    /// Returns `true` once per notification seen while reading `Attach` /
    /// `host_tick` / other replies. Check it on every tick; on `true` the
    /// Shell is responsible for opening another OS window (the Host only
    /// asks; it does not create windows).
    #[must_use]
    pub fn take_open_window(&self) -> bool {
        self.open_window.swap(false, Ordering::SeqCst)
    }

    /// The Host process the current connection is attached to (`Attached`
    /// generation + host pid), or `None` while there is no live attachment.
    ///
    /// A caller that keeps the previous value can detect a **restarted** Host
    /// after a reconnect: same-process reconnects return the same value, while
    /// a new Host process reports a new generation/host pid.
    #[must_use]
    pub fn attached_host(&self) -> Option<AttachedHost> {
        let state = self.state.try_lock().ok()?;
        if state.attached {
            state.attached_host
        } else {
            None
        }
    }

    fn state_lock(&self) -> Result<MutexGuard<'_, ClientState>, HostClientError> {
        self.state.lock().map_err(|_| HostClientError::LockPoisoned)
    }

    /// Remember a clone of the live socket so `shutdown()` can interrupt it.
    /// A failed clone only loses the fast-wake path; `closed` is still checked
    /// between read slices.
    fn note_socket(&self, stream: &TcpStream) {
        if let Ok(clone) = stream.try_clone() {
            if let Ok(mut slot) = self.interrupt.lock() {
                *slot = Some(clone);
            }
        }
    }

    fn next_id(&self) -> u64 {
        self.next_id.fetch_add(1, Ordering::SeqCst)
    }

    /// Dial (if needed) and re-attach (if needed), returning the live
    /// connection. Takes `conn` out of `state`; on error the connection is
    /// dropped and `attached` stays `false`.
    fn open_ready_conn(&self, state: &mut ClientState) -> Result<ClientConn, HostClientError> {
        if self.closed.load(Ordering::SeqCst) {
            return Err(HostClientError::Closed);
        }
        if state.conn.is_none() {
            let conn = dial_host(&self.config_dir, &self.timeouts)?;
            state.connections = state.connections.saturating_add(1);
            state.identity = attachment_identity(std::process::id(), state.connections);
            state.attached = false;
            state.attached_host = None;
            self.note_socket(&conn.stream);
            state.conn = Some(conn);
        }
        let mut conn = state.conn.take().ok_or(HostClientError::Disconnected)?;
        if !state.attached {
            let window_count = state.window_count;
            let identity = state.identity;
            let host = self.send_attach(&mut conn, window_count, identity)?;
            if self.closed.load(Ordering::SeqCst) {
                return Err(HostClientError::Closed);
            }
            state.attached = true;
            state.attached_host = Some(host);
        }
        Ok(conn)
    }

    fn send_attach(
        &self,
        conn: &mut ClientConn,
        window_count: u32,
        identity: u32,
    ) -> Result<AttachedHost, HostClientError> {
        // A fresh connection has no stale bytes; an explicit re-`attach` on
        // an existing connection must not carry leftovers from a prior reply.
        conn.pending.clear();
        let timeout = self.timeouts.attach;
        let _ = conn.stream.set_write_timeout(Some(timeout));
        write_req(
            conn,
            &ShellToHost::Attach {
                pid: identity,
                window_count,
            },
        )?;
        let deadline = Instant::now() + timeout;
        loop {
            match read_message(conn, "attach", deadline, timeout, &self.closed)? {
                HostToShell::OpenWindow => {
                    self.open_window.store(true, Ordering::SeqCst);
                }
                HostToShell::Attached {
                    generation,
                    host_pid,
                } => {
                    return Ok(AttachedHost {
                        generation,
                        host_pid,
                    });
                }
                HostToShell::Err { message } => return Err(HostClientError::Remote(message)),
                other => {
                    return Err(HostClientError::Protocol(format!(
                        "unexpected attach reply: {other:?}"
                    )));
                }
            }
        }
    }

    /// Send a request and wait for the reply carrying its id; reconnect and
    /// re-attach exactly once on a transport failure. Host `Err` replies are
    /// returned immediately as [`HostClientError::Remote`] (not retried) and
    /// keep the connection.
    fn request(
        &self,
        req: ShellToHost,
        timeout: Duration,
        operation: &'static str,
    ) -> Result<HostToShell, HostClientError> {
        let id = req
            .request_id()
            .ok_or_else(|| HostClientError::Protocol("shell ipc request without an id".into()))?;
        let mut state = self.state_lock()?;
        let mut last_error = HostClientError::Protocol("host shell ipc unavailable".into());
        for _ in 0..2 {
            let mut conn = match self.open_ready_conn(&mut state) {
                Ok(conn) => conn,
                Err(error) => {
                    last_error = error;
                    state.conn = None;
                    state.attached = false;
                    continue;
                }
            };
            if self.closed.load(Ordering::SeqCst) {
                return Err(HostClientError::Closed);
            }
            let _ = conn.stream.set_write_timeout(Some(timeout));
            if let Err(error) = write_req(&mut conn, &req) {
                last_error = error;
                state.conn = None;
                state.attached = false;
                continue;
            }
            let deadline = Instant::now() + timeout;
            loop {
                match read_message(&mut conn, operation, deadline, timeout, &self.closed) {
                    Ok(HostToShell::OpenWindow) => {
                        self.open_window.store(true, Ordering::SeqCst);
                    }
                    Ok(HostToShell::Err { message }) => {
                        if self.closed.load(Ordering::SeqCst) {
                            return Err(HostClientError::Closed);
                        }
                        state.conn = Some(conn);
                        return Err(HostClientError::Remote(message));
                    }
                    Ok(reply) => {
                        if reply.request_id() == Some(id) {
                            if self.closed.load(Ordering::SeqCst) {
                                return Err(HostClientError::Closed);
                            }
                            state.conn = Some(conn);
                            return Ok(reply);
                        }
                        let message = format!("unexpected shell ipc reply: {reply:?}");
                        if self.closed.load(Ordering::SeqCst) {
                            return Err(HostClientError::Closed);
                        }
                        state.conn = Some(conn);
                        return Err(HostClientError::Protocol(message));
                    }
                    Err(error) => {
                        last_error = error;
                        state.conn = None;
                        state.attached = false;
                        break;
                    }
                }
            }
        }
        Err(last_error)
    }

    /// Send a one-way notification (the Host never replies to these). Same
    /// one-retry reconnect policy as [`Self::request`].
    fn send(&self, req: ShellToHost, operation: &'static str) -> Result<(), HostClientError> {
        let mut state = self.state_lock()?;
        // `Heartbeat` / `Detach` carry an attachment identity, not literally
        // the OS pid: the Host's Shell registry is keyed by the `pid` field of
        // `Attach`, so these must name the *current* attachment. The caller
        // builds them with a placeholder; fill in the live identity here, under
        // the state lock, so it always matches the connection they travel on.
        let req = match req {
            ShellToHost::Heartbeat { window_count, .. } => ShellToHost::Heartbeat {
                pid: state.identity,
                window_count,
            },
            ShellToHost::Detach { .. } => ShellToHost::Detach {
                pid: state.identity,
            },
            other => other,
        };
        match &req {
            ShellToHost::SetWindowCount { count } => state.window_count = *count,
            ShellToHost::Heartbeat { window_count, .. } => state.window_count = *window_count,
            _ => {}
        }
        let mut last_error = HostClientError::Protocol("host shell ipc unavailable".into());
        for _ in 0..2 {
            let mut conn = match self.open_ready_conn(&mut state) {
                Ok(conn) => conn,
                Err(error) => {
                    last_error = error;
                    state.conn = None;
                    state.attached = false;
                    continue;
                }
            };
            if self.closed.load(Ordering::SeqCst) {
                return Err(HostClientError::Closed);
            }
            let _ = conn.stream.set_write_timeout(Some(self.timeouts.reply));
            match write_req(&mut conn, &req) {
                Ok(()) => {
                    if self.closed.load(Ordering::SeqCst) {
                        return Err(HostClientError::Closed);
                    }
                    state.conn = Some(conn);
                    let _ = operation;
                    return Ok(());
                }
                Err(error) => {
                    last_error = error;
                    state.conn = None;
                    state.attached = false;
                }
            }
        }
        Err(last_error)
    }

    /// Attach this Shell to the Host with `window_count` local windows.
    ///
    /// Re-sends `Attach` on the current connection (or dials first) and waits
    /// up to the attach timeout for `Attached`. Must be called before other
    /// calls; retries once on failure. Blocks: run it on the I/O worker.
    pub fn attach(&self, window_count: u32) -> Result<(), HostClientError> {
        let mut state = self.state_lock()?;
        state.window_count = window_count;
        state.attached = false;
        let mut last_error = HostClientError::Protocol("host shell ipc unavailable".into());
        for _ in 0..2 {
            match self.open_ready_conn(&mut state) {
                Ok(conn) => {
                    if self.closed.load(Ordering::SeqCst) {
                        return Err(HostClientError::Closed);
                    }
                    state.conn = Some(conn);
                    return Ok(());
                }
                Err(error) => {
                    last_error = error;
                    state.conn = None;
                    state.attached = false;
                }
            }
        }
        Err(last_error)
    }

    /// Tell the Host this Shell is leaving, then close locally. Best effort:
    /// even if the send fails the client becomes closed. Blocks on the send
    /// (call it on the I/O worker), unlike [`Self::shutdown`].
    pub fn detach(&self) -> Result<(), HostClientError> {
        // `send` fills in the current attachment identity.
        let result = self.send(
            ShellToHost::Detach {
                pid: std::process::id(),
            },
            "detach",
        );
        self.shutdown();
        result
    }

    /// Terminal local teardown: drop the connection and refuse to redial.
    ///
    /// **Non-blocking** and safe from any thread, including the UI thread: it
    /// sets the closed flag, shuts down a cloned handle of the live socket (so
    /// an in-flight `read()`/`write()` wakes immediately) and clears the
    /// connection if the state lock is immediately available. If an I/O call
    /// is in flight, that call observes the flag, drops the connection itself
    /// and returns [`HostClientError::Closed`] — quickly, not after its full
    /// reply timeout. A closed client never redials. Calling it repeatedly is
    /// harmless.
    pub fn shutdown(&self) {
        self.closed.store(true, Ordering::SeqCst);
        // Do not wait for `state`: the worker thread holds it while blocked in
        // I/O. `interrupt` is only ever locked for a moment while installing a
        // freshly dialed socket, so this cannot deadlock with `state`.
        if let Ok(mut slot) = self.interrupt.lock() {
            if let Some(stream) = slot.take() {
                let _ = stream.shutdown(Shutdown::Both);
            }
        }
        if let Ok(mut state) = self.state.try_lock() {
            state.attached = false;
            state.conn = None;
        }
    }

    /// Publish the current local window count (one-way, no reply).
    pub fn set_window_count(&self, count: u32) -> Result<(), HostClientError> {
        self.send(ShellToHost::SetWindowCount { count }, "set_window_count")
    }

    /// Heartbeat for the Host's 45 s stale-shell pruner (one-way, no reply).
    /// The existing Shell sends this roughly every 2 s. `send` fills in the
    /// current attachment identity (the OS pid on the first connection).
    pub fn heartbeat(&self, window_count: u32) -> Result<(), HostClientError> {
        self.send(
            ShellToHost::Heartbeat {
                pid: std::process::id(),
                window_count,
            },
            "heartbeat",
        )
    }

    /// Invoke any Host runtime method (the same `ui_call` surface the Slint
    /// Shell uses: `register_window`, `focus_window`, `projection_for_window`,
    /// `sync_window_terminal_size`, `window_terminal_appearance`, …). Blocks
    /// up to the reply timeout.
    pub fn ui_call(&self, method: &str, args: Value) -> Result<Value, HostClientError> {
        let id = self.next_id();
        match self.request(
            ShellToHost::UiCall {
                id,
                method: method.to_owned(),
                args,
            },
            self.timeouts.reply,
            "ui_call",
        )? {
            HostToShell::UiCallResult {
                ok: true, value, ..
            } => Ok(value),
            HostToShell::UiCallResult {
                ok: false, error, ..
            } => Err(HostClientError::Remote(
                error.unwrap_or_else(|| "ui call failed".into()),
            )),
            other => Err(HostClientError::Protocol(format!(
                "unexpected ui_call reply: {other:?}"
            ))),
        }
    }

    /// Convenience: `ui_call` when the reply value is ignored.
    pub fn ui_call_null(&self, method: &str, args: Value) -> Result<(), HostClientError> {
        let _ = self.ui_call(method, args)?;
        Ok(())
    }

    /// Convenience: `ui_call` with a boolean result (`false` for non-bool
    /// JSON, matching `RemoteRuntimeClient::call_bool`).
    pub fn ui_call_bool(&self, method: &str, args: Value) -> Result<bool, HostClientError> {
        Ok(self.ui_call(method, args)?.as_bool().unwrap_or(false))
    }

    /// Convenience for `projection_for_window`: the per-window projection as
    /// raw JSON (same as `get_projection`, which is the dedicated request).
    pub fn projection_for_window(&self, window_id: u64) -> Result<Value, HostClientError> {
        self.ui_call("projection_for_window", serde_json::json!([window_id]))
    }

    /// Typed convenience for the `window_terminal_appearance` ui_call: the
    /// frozen appearance of the window's active session, or `None` when the
    /// Host replies `null`.
    pub fn window_terminal_appearance(
        &self,
        window_id: u64,
    ) -> Result<Option<WireTerminalAppearance>, HostClientError> {
        let value = self.ui_call("window_terminal_appearance", serde_json::json!([window_id]))?;
        if value.is_null() {
            return Ok(None);
        }
        serde_json::from_value(value)
            .map(Some)
            .map_err(|error| HostClientError::Decode {
                operation: "window_terminal_appearance",
                message: error.to_string(),
            })
    }

    /// Host tick: poll terminal output / runtime state. The existing Shell
    /// calls this from its ~16 ms timer (on the I/O worker for a GPUI Shell).
    /// On `shutdown == true` (or after ~3 consecutive transport failures) the
    /// Shell should tear down and exit; see the README.
    pub fn host_tick(&self) -> Result<HostTick, HostClientError> {
        let detailed = self.host_tick_detailed()?;
        Ok(HostTick {
            dirty: detailed.dirty,
            window_count: detailed.window_count,
            shutdown: detailed.shutdown,
        })
    }

    /// Like [`Self::host_tick`], but exposes the split dirty flags of
    /// `HostTickResult` (`ui_dirty` / `terminal_dirty`). A legacy Host that
    /// only sends `dirty` reports both as `dirty`.
    pub fn host_tick_detailed(&self) -> Result<HostTickDetail, HostClientError> {
        let id = self.next_id();
        match self.request(
            ShellToHost::HostTick { id },
            self.timeouts.tick,
            "host_tick",
        )? {
            HostToShell::HostTickResult {
                dirty,
                ui_dirty,
                terminal_dirty,
                window_count,
                shutdown,
                ..
            } => Ok(HostTickDetail::from_wire(
                dirty,
                ui_dirty,
                terminal_dirty,
                window_count,
                shutdown,
            )),
            other => Err(HostClientError::Protocol(format!(
                "unexpected tick reply: {other:?}"
            ))),
        }
    }

    /// Fetch the full projection for `window_id` as raw JSON.
    pub fn get_projection(&self, window_id: u64) -> Result<Value, HostClientError> {
        let id = self.next_id();
        match self.request(
            ShellToHost::GetProjection { id, window_id },
            self.timeouts.query,
            "get_projection",
        )? {
            HostToShell::Projection { projection, .. } => Ok(projection),
            other => Err(HostClientError::Protocol(format!(
                "unexpected projection reply: {other:?}"
            ))),
        }
    }

    /// Fetch a terminal snapshot for `window_id`'s active (`secondary ==
    /// false`) or split (`secondary == true`) pane. `None` means the Host has
    /// no snapshot for that pane yet.
    pub fn get_terminal_snapshot(
        &self,
        window_id: u64,
        secondary: bool,
    ) -> Result<Option<WireTerminalSnapshot>, HostClientError> {
        let id = self.next_id();
        match self.request(
            ShellToHost::GetTerminalSnapshot {
                id,
                window_id,
                secondary,
            },
            self.timeouts.query,
            "get_terminal_snapshot",
        )? {
            HostToShell::TerminalSnapshot { snapshot, .. } => Ok(snapshot),
            other => Err(HostClientError::Protocol(format!(
                "unexpected snapshot reply: {other:?}"
            ))),
        }
    }

    /// Stage F (Q7): fetch one split leaf's own terminal snapshot by Host
    /// `pane_id`. `None` means the Host has no snapshot for that leaf yet
    /// (empty pane / no active terminal session). The reply's `pane_id` must
    /// echo the request so a mismatched frame is never installed on a leaf.
    pub fn get_pane_terminal_snapshot(
        &self,
        window_id: u64,
        pane_id: u64,
    ) -> Result<Option<WireTerminalSnapshot>, HostClientError> {
        let id = self.next_id();
        match self.request(
            ShellToHost::GetPaneTerminalSnapshot {
                id,
                window_id,
                pane_id,
            },
            self.timeouts.query,
            "get_pane_terminal_snapshot",
        )? {
            HostToShell::PaneTerminalSnapshot {
                pane_id: echoed,
                snapshot,
                ..
            } if echoed == pane_id => Ok(snapshot),
            other => Err(HostClientError::Protocol(format!(
                "unexpected pane snapshot reply: {other:?}"
            ))),
        }
    }
}

impl std::fmt::Debug for HostShellClient {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("HostShellClient")
            .field("config_dir", &self.config_dir)
            .field("timeouts", &self.timeouts)
            .field("closed", &self.is_closed())
            .finish_non_exhaustive()
    }
}

/// Attachment identity for the `connection`-th connection (1-based) of this
/// Shell process.
///
/// The first connection uses the real OS pid, exactly like the Slint Shell, so
/// the common case is wire-identical. The Host's Shell registry is keyed by the
/// `pid` field of `Attach` and a connection that ends always enqueues
/// `Detach { pid }` (even when the Shell abandoned it after a timeout and has
/// already attached again). Reusing the same pid for a redial therefore lets
/// the *old* connection's teardown detach the *new* attachment; the Host then
/// sees zero windows and begins its shutdown sequence.
///
/// The Host treats that pid purely as a registry key (it is stored, matched
/// against `Heartbeat`/`SetWindowCount` and removed by `Detach`). Giving every
/// redial its own identity keeps the abandoned attachment's teardown limited to
/// its own registry entry. The derivation is bijective in `connection`
/// (`pid XOR odd * connection`), so one client never repeats an identity; it
/// is also forced away from zero and from the real pid.
fn attachment_identity(real_pid: u32, connection: u64) -> u32 {
    if connection <= 1 {
        return real_pid;
    }
    let ordinal = u32::try_from(connection).unwrap_or(u32::MAX);
    let derived = real_pid ^ 0x9E37_79B9u32.wrapping_mul(ordinal);
    if derived == 0 || derived == real_pid {
        // Astronomically unlikely (requires a specific 32-bit pid); stay
        // distinct from both the real pid and every other ordinal by folding
        // in the high bit.
        derived ^ 0x8000_0000 | 1
    } else {
        derived
    }
}

/// Read `{config_dir}/host-bridge.json`.
fn load_bridge(config_dir: &Path) -> Result<BridgeInfo, HostClientError> {
    let path = config_dir.join(HOST_BRIDGE_FILE_NAME);
    let bytes = std::fs::read(&path).map_err(|source| HostClientError::BridgeFile {
        path: path.clone(),
        source,
    })?;
    serde_json::from_slice(&bytes).map_err(|error| HostClientError::BridgeFile {
        path,
        source: std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("invalid host-bridge.json: {error}"),
        ),
    })
}

/// Dial the Host and perform the `token` + `shell` role handshake. The Host
/// replies with `Attached` only after an explicit `Attach` request, so no
/// read is required here (same as the existing Slint Shell).
fn dial_host(config_dir: &Path, timeouts: &Timeouts) -> Result<ClientConn, HostClientError> {
    let info = load_bridge(config_dir)?;
    let stream = TcpStream::connect((info.host.as_str(), info.port)).map_err(|source| {
        HostClientError::Io {
            context: "connect",
            source,
        }
    })?;
    stream
        .set_nodelay(true)
        .map_err(|source| HostClientError::Io {
            context: "set_nodelay",
            source,
        })?;
    stream
        .set_read_timeout(Some(timeouts.reply))
        .map_err(|source| HostClientError::Io {
            context: "set_read_timeout",
            source,
        })?;
    stream
        .set_write_timeout(Some(timeouts.reply))
        .map_err(|source| HostClientError::Io {
            context: "set_write_timeout",
            source,
        })?;
    let reader = stream.try_clone().map_err(|source| HostClientError::Io {
        context: "clone stream",
        source,
    })?;
    let mut handshake = String::with_capacity(info.token.len() + 8);
    handshake.push_str(&info.token);
    handshake.push('\n');
    handshake.push_str("shell\n");
    let mut writer = &stream;
    writer
        .write_all(handshake.as_bytes())
        .and_then(|()| writer.flush())
        .map_err(|source| HostClientError::Io {
            context: "handshake",
            source,
        })?;
    Ok(ClientConn {
        stream,
        reader,
        pending: Vec::new(),
    })
}

/// Encode one request as a single NDJSON line and flush it.
fn write_req(conn: &mut ClientConn, req: &ShellToHost) -> Result<(), HostClientError> {
    let mut body = serde_json::to_vec(req)
        .map_err(|error| HostClientError::Protocol(format!("shell ipc encode: {error}")))?;
    body.push(b'\n');
    conn.stream
        .write_all(&body)
        .and_then(|()| conn.stream.flush())
        .map_err(|source| HostClientError::Io {
            context: "write request",
            source,
        })
}

/// Read one NDJSON reply line before `deadline`, tolerating `OpenWindow`
/// interleavings, socket read timeouts, and lines split across reads.
fn read_message(
    conn: &mut ClientConn,
    operation: &'static str,
    deadline: Instant,
    timeout: Duration,
    closed: &AtomicBool,
) -> Result<HostToShell, HostClientError> {
    let line = read_line_until(conn, operation, deadline, timeout, closed)?;
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return Err(HostClientError::Decode {
            operation,
            message: "empty host reply line".into(),
        });
    }
    serde_json::from_str(trimmed).map_err(|error| HostClientError::Decode {
        operation,
        message: error.to_string(),
    })
}

fn read_line_until(
    conn: &mut ClientConn,
    operation: &'static str,
    deadline: Instant,
    timeout: Duration,
    closed: &AtomicBool,
) -> Result<String, HostClientError> {
    loop {
        // A closed client must stop waiting for a reply (and must not deliver
        // a late reply as if the connection were still usable).
        if closed.load(Ordering::SeqCst) {
            return Err(HostClientError::Closed);
        }
        if let Some(index) = conn.pending.iter().position(|byte| *byte == b'\n') {
            if index > MAX_LINE_BYTES {
                conn.pending.clear();
                return Err(HostClientError::Decode {
                    operation,
                    message: "host reply line exceeds 64 MiB".into(),
                });
            }
            let mut line: Vec<u8> = conn.pending.drain(..=index).collect();
            line.pop(); // '\n'
            if line.last() == Some(&b'\r') {
                line.pop();
            }
            return String::from_utf8(line).map_err(|error| HostClientError::Decode {
                operation,
                message: format!("host reply is not valid UTF-8: {error}"),
            });
        }
        if conn.pending.len() > MAX_LINE_BYTES {
            conn.pending.clear();
            return Err(HostClientError::Decode {
                operation,
                message: "host reply line exceeds 64 MiB".into(),
            });
        }
        let now = Instant::now();
        if now >= deadline {
            return Err(HostClientError::Timeout { operation, timeout });
        }
        // Wait in slices (`README`/`shutdown()`): the short slice bounds how
        // long a closed client or an expired deadline can go unnoticed even if
        // the socket was not woken by `TcpStream::shutdown`. Windows rejects a
        // zero `set_read_timeout`; clamp to 1 ms instead of keeping a longer
        // previous timeout.
        let remaining = deadline - now;
        let slice = remaining.min(READ_SLICE).max(Duration::from_millis(1));
        conn.reader
            .set_read_timeout(Some(slice))
            .map_err(|source| HostClientError::Io {
                context: "set_read_timeout",
                source,
            })?;
        let mut chunk = [0u8; 16 * 1024];
        match conn.reader.read(&mut chunk) {
            Ok(0) => {
                if closed.load(Ordering::SeqCst) {
                    return Err(HostClientError::Closed);
                }
                return Err(HostClientError::Disconnected);
            }
            Ok(read) => conn.pending.extend_from_slice(&chunk[..read]),
            Err(error) if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                if closed.load(Ordering::SeqCst) {
                    return Err(HostClientError::Closed);
                }
                if Instant::now() >= deadline {
                    return Err(HostClientError::Timeout { operation, timeout });
                }
            }
            Err(error) if error.kind() == ErrorKind::Interrupted => {}
            Err(source) => {
                if closed.load(Ordering::SeqCst) {
                    return Err(HostClientError::Closed);
                }
                return Err(HostClientError::Io {
                    context: operation,
                    source,
                });
            }
        }
    }
}
