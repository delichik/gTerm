//! HTTP/SSE MCP server hosted by `gterm-mcp-daemon` and forwarded to Host.
//!
//! Worker threads never touch `AppRuntime` directly. They enqueue jobs onto
//! [`McpInbox`]; the Host / UI tick drains them on the main thread.

use std::collections::VecDeque;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use yshell_mcp::{
    handle_http_connection, IpcRequest, IpcResponse, IpcResult, McpHttpState,
    METHOD_REQUEST_CONTROL,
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

    let (tx, rx) = mpsc::channel();
    let id = request.id;
    inbox.push(McpJob::Handle { request, reply: tx });
    rx.recv()
        .unwrap_or_else(|_| IpcResponse::err(id, "unavailable", "MCP UI dispatch failed"))
}
