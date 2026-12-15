//! HTTP/SSE MCP server hosted by `gterm-mcp-daemon` and forwarded to Host.
//!
//! Worker threads never touch `AppRuntime` directly. They enqueue jobs onto
//! [`McpInbox`]; the Host / UI tick drains them on the main thread.

use std::collections::VecDeque;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use yshell_mcp::{
    handle_http_connection, IpcRequest, IpcResponse, IpcResult, McpHttpState,
    METHOD_REQUEST_CONTROL, METHOD_SESSION_RUN,
};

use crate::error::{AppError, AppResult};
use crate::host::HostWakeup;
use crate::runtime::AppRuntime;

/// Job waiting for the UI thread.
pub enum McpJob {
    Handle {
        request: IpcRequest,
        reply: mpsc::Sender<IpcResponse>,
    },
    BeginControl {
        client_id: String,
        endpoint_token: String,
        reply: mpsc::Sender<Result<(), String>>,
    },
    ReleaseClient {
        client_id: String,
    },
}

/// Shared inbox drained from the window timer tick or daemon loop.
#[derive(Clone, Default)]
pub struct McpInbox {
    inner: Arc<(Mutex<VecDeque<McpJob>>, Condvar)>,
    wakeup: Option<HostWakeup>,
}

impl McpInbox {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn with_wakeup(wakeup: HostWakeup) -> Self {
        Self {
            inner: Arc::new((Mutex::new(VecDeque::new()), Condvar::new())),
            wakeup: Some(wakeup),
        }
    }

    pub fn push(&self, job: McpJob) {
        if let Ok(mut queue) = self.inner.0.lock() {
            queue.push_back(job);
            self.inner.1.notify_all();
        }
        if let Some(wakeup) = &self.wakeup {
            wakeup.notify();
        }
    }

    /// Process all pending jobs on the UI thread. Returns `true` if any job ran.
    pub fn drain(&self, runtime: &mut AppRuntime) -> bool {
        let jobs: Vec<McpJob> = {
            let Ok(mut queue) = self.inner.0.lock() else {
                return false;
            };
            queue.drain(..).collect()
        };
        if jobs.is_empty() {
            return false;
        }
        for job in jobs {
            match job {
                McpJob::Handle { request, reply } => {
                    let response = runtime.handle_mcp_ipc(request);
                    let _ = reply.send(response);
                }
                McpJob::BeginControl {
                    client_id,
                    endpoint_token,
                    reply,
                } => {
                    if !runtime
                        .mcp_endpoint_token
                        .as_deref()
                        .is_some_and(|expected| expected == endpoint_token)
                    {
                        let _ = reply.send(Err("invalid MCP endpoint token".to_owned()));
                        continue;
                    }
                    if !runtime.mcp_enabled() {
                        let _ = reply.send(Err("MCP is disabled in Settings → MCP".to_owned()));
                        continue;
                    }
                    runtime.mcp_begin_request_control(client_id, reply);
                }
                McpJob::ReleaseClient { client_id } => {
                    runtime.release_mcp_control_for_client(&client_id);
                }
            }
        }
        true
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.inner
            .0
            .lock()
            .map(|queue| queue.is_empty())
            .unwrap_or(true)
    }

    /// Pop one pending job (used by the standalone `--mcp-daemon` drain loop).
    pub fn try_pop(&self) -> Option<McpJob> {
        self.inner.0.lock().ok()?.pop_front()
    }

    /// Block until a job arrives or `timeout` elapses, then pop one job.
    pub fn wait_pop(&self, timeout: Duration) -> Option<McpJob> {
        let Ok(mut queue) = self.inner.0.lock() else {
            return None;
        };
        if queue.is_empty() {
            if let Ok((guard, _)) = self.inner.1.wait_timeout(queue, timeout) {
                queue = guard;
            } else {
                return None;
            }
        }
        queue.pop_front()
    }
}

/// Stops the HTTP/SSE accept loop.
pub struct McpServerHandle {
    shutdown: Arc<AtomicBool>,
    wake_addr: SocketAddr,
    pub port: u16,
}

impl McpServerHandle {
    pub fn shutdown(&self) {
        self.shutdown.store(true, Ordering::SeqCst);
        let _ = TcpStream::connect_timeout(&self.wake_addr, Duration::from_millis(100));
    }
}

impl Drop for McpServerHandle {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Bind TCP on `bind_host:port` and serve standard MCP over HTTP/SSE.
pub fn start_mcp_server(
    bind_host: &str,
    port: u16,
    internal_token: String,
    api_key: String,
    inbox: McpInbox,
) -> AppResult<McpServerHandle> {
    let listener = TcpListener::bind((bind_host, port)).map_err(AppError::from_error)?;
    let local_addr = listener.local_addr().map_err(AppError::from_error)?;
    let bound_port = local_addr.port();
    let wake_ip = match local_addr.ip() {
        IpAddr::V4(ip) if ip.is_unspecified() => IpAddr::V4(Ipv4Addr::LOCALHOST),
        IpAddr::V6(ip) if ip.is_unspecified() => IpAddr::V6(Ipv6Addr::LOCALHOST),
        other => other,
    };
    let wake_addr = SocketAddr::new(wake_ip, bound_port);

    let inbox_for_req = inbox.clone();
    let inbox_for_disc = inbox;
    let state = McpHttpState::new(
        internal_token,
        api_key,
        move |request| dispatch_via_inbox(&inbox_for_req, request),
        move |client_id| inbox_for_disc.push(McpJob::ReleaseClient { client_id }),
    );

    let shutdown = Arc::new(AtomicBool::new(false));
    let accept_shutdown = Arc::clone(&shutdown);
    thread::Builder::new()
        .name("yshell-mcp-accept".into())
        .spawn(move || accept_loop(listener, accept_shutdown, state))
        .map_err(AppError::from_error)?;

    Ok(McpServerHandle {
        shutdown,
        wake_addr,
        port: bound_port,
    })
}

/// Mint a fresh internal Host ↔ daemon token for this session.
#[must_use]
pub fn new_endpoint_token() -> String {
    format!(
        "tok-{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0)
    )
}

fn accept_loop(listener: TcpListener, shutdown: Arc<AtomicBool>, state: McpHttpState) {
    while !shutdown.load(Ordering::SeqCst) {
        match listener.accept() {
            Ok((stream, _)) => {
                if shutdown.load(Ordering::SeqCst) {
                    break;
                }
                let _ = stream.set_nodelay(true);
                let state = state.clone();
                let conn_shutdown = Arc::clone(&shutdown);
                let _ = thread::Builder::new()
                    .name("yshell-mcp-conn".into())
                    .spawn(move || {
                        if let Err(error) = handle_http_connection(stream, &state, &conn_shutdown) {
                            tracing::debug!(error = %error, "mcp HTTP connection closed");
                        }
                    });
            }
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
            Err(error) => {
                tracing::warn!(error = %error, "mcp accept failed");
                break;
            }
        }
    }
}

fn dispatch_via_inbox(inbox: &McpInbox, request: IpcRequest) -> IpcResponse {
    if request.method == METHOD_REQUEST_CONTROL {
        let (tx, rx) = mpsc::channel();
        let id = request.id;
        inbox.push(McpJob::BeginControl {
            client_id: request.client_id,
            endpoint_token: request.token,
            reply: tx,
        });
        return match rx.recv() {
            Ok(Ok(())) => IpcResponse::ok(id, IpcResult::ControlGranted),
            Ok(Err(message)) => IpcResponse::err(id, "control_denied", message),
            Err(_) => IpcResponse::err(id, "control_denied", "control request cancelled"),
        };
    }

    if request.method == METHOD_SESSION_RUN {
        return dispatch_session_run(inbox, request);
    }

    let (tx, rx) = mpsc::channel();
    let id = request.id;
    inbox.push(McpJob::Handle { request, reply: tx });
    rx.recv()
        .unwrap_or_else(|_| IpcResponse::err(id, "unavailable", "MCP UI dispatch failed"))
}

fn sync_handle(inbox: &McpInbox, request: IpcRequest) -> IpcResponse {
    let (tx, rx) = mpsc::channel();
    let id = request.id;
    inbox.push(McpJob::Handle { request, reply: tx });
    rx.recv()
        .unwrap_or_else(|_| IpcResponse::err(id, "unavailable", "MCP UI dispatch failed"))
}

/// Wait loop runs on the IPC worker; each poll/write is a UI-thread job.
fn dispatch_session_run(inbox: &McpInbox, request: IpcRequest) -> IpcResponse {
    let id = request.id;
    let tab_id = request
        .params
        .get("tab_id")
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_owned();
    let text = request
        .params
        .get("text")
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_owned();
    let append_newline = request
        .params
        .get("append_newline")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    let timeout_ms = request
        .params
        .get("timeout_ms")
        .and_then(|v| v.as_u64())
        .unwrap_or(15_000)
        .clamp(100, 120_000);
    let until_quiet_ms = request
        .params
        .get("until_quiet_ms")
        .and_then(|v| v.as_u64())
        .unwrap_or(400)
        .min(60_000);
    let until_regex = request
        .params
        .get("until_regex")
        .and_then(|v| v.as_str())
        .map(str::to_owned)
        .filter(|s| !s.is_empty());
    let cancel_on_timeout = request
        .params
        .get("cancel_on_timeout")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);

    if !text.is_empty() {
        let write = IpcRequest {
            id: request.id.wrapping_add(1),
            method: yshell_mcp::METHOD_SESSION_INPUT.to_owned(),
            params: serde_json::json!({
                "tab_id": tab_id,
                "text": text,
                "append_newline": append_newline,
            }),
            token: request.token.clone(),
            client_id: request.client_id.clone(),
        };
        let response = sync_handle(inbox, write);
        if let Some(error) = response.error {
            return IpcResponse::err(id, error.code, error.message);
        }
    }

    let regex = match until_regex.as_deref() {
        Some(pattern) => match regex::Regex::new(pattern) {
            Ok(re) => Some(re),
            Err(error) => {
                return IpcResponse::err(id, "invalid_regex", error.to_string());
            }
        },
        None => None,
    };

    let timeout = Duration::from_millis(timeout_ms);
    let quiet = Duration::from_millis(until_quiet_ms);
    let start = Instant::now();
    let mut last_text = String::new();
    let mut last_change = Instant::now();
    let mut saw_output = false;
    let mut timed_out = false;
    let mut poll_id = request.id.wrapping_add(2);

    // Brief settle after write so the first poll is not empty-by-race.
    if !text.is_empty() {
        thread::sleep(Duration::from_millis(15));
    }

    loop {
        let poll = IpcRequest {
            id: poll_id,
            method: yshell_mcp::METHOD_SESSION_OUTPUT.to_owned(),
            params: serde_json::json!({
                "tab_id": tab_id,
                "mode": if text.is_empty() { "visible" } else { "since_input" },
            }),
            token: request.token.clone(),
            client_id: request.client_id.clone(),
        };
        poll_id = poll_id.wrapping_add(1);
        let response = sync_handle(inbox, poll);
        if let Some(error) = response.error {
            return IpcResponse::err(id, error.code, error.message);
        }
        let text_now = match response.result {
            Some(IpcResult::SessionOutput { text, .. }) => text,
            other => {
                return IpcResponse::err(
                    id,
                    "output_failed",
                    format!("unexpected poll result: {other:?}"),
                );
            }
        };
        if text_now != last_text {
            if !text_now.is_empty() {
                saw_output = true;
            }
            last_text = text_now;
            last_change = Instant::now();
        }

        if let Some(re) = regex.as_ref() {
            if re.is_match(&last_text) {
                break;
            }
        } else if until_quiet_ms == 0 {
            if saw_output || text.is_empty() {
                break;
            }
        } else if (saw_output || text.is_empty()) && last_change.elapsed() >= quiet {
            // Quiet after change, or (no input) after one settle window.
            if saw_output || start.elapsed() >= quiet {
                break;
            }
        }

        if start.elapsed() >= timeout {
            timed_out = true;
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }

    if timed_out && cancel_on_timeout {
        let cancel = IpcRequest {
            id: poll_id,
            method: yshell_mcp::METHOD_SESSION_SEND_KEY.to_owned(),
            params: serde_json::json!({
                "tab_id": tab_id,
                "key": "ctrl+c",
            }),
            token: request.token.clone(),
            client_id: request.client_id.clone(),
        };
        poll_id = poll_id.wrapping_add(1);
        let _ = sync_handle(inbox, cancel);
    }

    let info = IpcRequest {
        id: poll_id,
        method: yshell_mcp::METHOD_GET_SESSION.to_owned(),
        params: serde_json::json!({ "tab_id": tab_id }),
        token: request.token.clone(),
        client_id: request.client_id.clone(),
    };
    let (state, blocker) = match sync_handle(inbox, info).result {
        Some(IpcResult::SessionInfo { session }) => (session.state, session.blocker),
        _ => ("unknown".to_owned(), "none".to_owned()),
    };

    IpcResponse::ok(
        id,
        IpcResult::SessionRun {
            text: last_text,
            timed_out,
            state,
            blocker,
            tab_id,
        },
    )
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use std::thread;
    use std::time::{Duration, Instant};

    use yshell_mcp::{
        ConnectedSessionInfo, IpcRequest, IpcResponse, IpcResult, METHOD_GET_SESSION,
        METHOD_SESSION_INPUT, METHOD_SESSION_OUTPUT, METHOD_SESSION_RUN,
    };

    use super::{dispatch_session_run, McpInbox, McpJob};

    #[test]
    fn session_run_until_quiet_zero_returns_immediately_without_timing_out() {
        let inbox = McpInbox::new();
        let stop = Arc::new(AtomicBool::new(false));
        let worker_inbox = inbox.clone();
        let worker_stop = Arc::clone(&stop);
        let worker = thread::spawn(move || {
            while !worker_stop.load(Ordering::SeqCst) {
                let Some(job) = worker_inbox.wait_pop(Duration::from_millis(50)) else {
                    continue;
                };
                if let McpJob::Handle { request, reply } = job {
                    let resp = match request.method.as_str() {
                        METHOD_SESSION_INPUT => IpcResponse::ok(request.id, IpcResult::Ok),
                        METHOD_SESSION_OUTPUT => IpcResponse::ok(
                            request.id,
                            IpcResult::SessionOutput {
                                text: "done\n".to_owned(),
                                mode: "since_input".to_owned(),
                            },
                        ),
                        METHOD_GET_SESSION => IpcResponse::ok(
                            request.id,
                            IpcResult::SessionInfo {
                                session: ConnectedSessionInfo {
                                    tab_id: "t1".to_owned(),
                                    session_id: "s1".to_owned(),
                                    title: "demo".to_owned(),
                                    state: "connected".to_owned(),
                                    connected: true,
                                    kind: "ssh".to_owned(),
                                    blocker: "none".to_owned(),
                                    columns: 80,
                                    rows: 24,
                                    cursor_column: 0,
                                    cursor_row: 0,
                                    cursor_visible: true,
                                    cursor_in_viewport: true,
                                    top_line: 0,
                                    viewport_offset: 0,
                                    scrollback_lines: 0,
                                    total_lines: 24,
                                    alternate_screen: false,
                                    application_cursor: false,
                                },
                            },
                        ),
                        other => IpcResponse::err(request.id, "unexpected", other),
                    };
                    let _ = reply.send(resp);
                }
            }
        });

        let req = IpcRequest {
            id: 1,
            method: METHOD_SESSION_RUN.to_owned(),
            params: serde_json::json!({
                "tab_id": "t1",
                "text": "echo hi",
                "until_quiet_ms": 0,
                "timeout_ms": 5000,
            }),
            token: "tok".to_owned(),
            client_id: "c1".to_owned(),
        };

        let started = Instant::now();
        let response = dispatch_session_run(&inbox, req);
        let elapsed = started.elapsed();

        stop.store(true, Ordering::SeqCst);
        worker.join().expect("worker");

        assert!(
            response.error.is_none(),
            "unexpected error: {:?}",
            response.error
        );
        assert!(
            elapsed < Duration::from_secs(1),
            "until_quiet_ms=0 should return immediately, took {elapsed:?}"
        );
        match response.result {
            Some(IpcResult::SessionRun {
                text, timed_out, ..
            }) => {
                assert!(!timed_out);
                assert_eq!(text, "done\n");
            }
            other => panic!("unexpected result: {other:?}"),
        }
    }
}
