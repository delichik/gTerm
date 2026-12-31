//! Real SSH port-forwarding engine.
//!
//! [`TunnelManager`] drives three kinds of forwards over one authenticated,
//! **non-blocking** `ssh2::Session` (the same session the interactive shell
//! uses; `ssh2::Session` is `Clone + Send + Sync` and internally synchronized):
//!
//! * **Local** (`-L`): bind a local TCP listener; every accepted client opens a
//!   `direct-tcpip` channel to `target_host:target_port` and bytes are pumped
//!   between the TCP socket and the channel.
//! * **Remote** (`-R`): ask the server to listen with `tcpip-forward`
//!   (`channel_forward_listen`); every `forwarded-tcpip` channel the server
//!   opens is accepted and connected to the local `target_host:target_port`.
//! * **Dynamic** (`-D`): bind a local TCP listener, speak SOCKS5 (RFC 1928)
//!   and forward each `CONNECT` request through `direct-tcpip`. When the
//!   config carries `socks5_auth`, the RFC 1929 username/password method is
//!   required and no-auth clients are rejected. `BIND` binds a local listener
//!   on the SOCKS host, returns it in the first reply, relays the accepted
//!   peer connection to the waiting client and reports the peer in the second
//!   reply. `UDP ASSOCIATE` and unknown commands are answered with the real
//!   SOCKS reply `0x07` (command not supported): SSH port forwarding has no
//!   UDP channel, so no datagram relay is fabricated.
//!
//! Nothing here fabricates a listener or progress: every status event is
//! emitted from a real bind / real SSH global request / real channel open.
//! All calls are made against a non-blocking libssh2 session, so the manager
//! can share the connection with the interactive shell poll loop without
//! blocking it. `libssh2` keeps one open-request state per session for
//! `direct-tcpip` and one for `tcpip-forward`, therefore channel opens and
//! forward-listens are serialized (one in flight at a time), while the data
//! pumps are fully non-blocking.

use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::net::{IpAddr, Ipv6Addr, Shutdown, SocketAddr, TcpListener, TcpStream, ToSocketAddrs};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::thread;
use std::time::Duration;

use ssh2::{Channel, Listener, Session};

use crate::forwarding::{ForwardingKind, Socks5Auth, TunnelConfig};

/// `libssh2`'s `LIBSSH2_ERROR_EAGAIN` value. `ssh2::Error` exposes it only as
/// the payload of `ErrorCode::Session`; its `io::ErrorKind::WouldBlock`
/// mapping lives in `From<Error> for io::Error` (consuming conversion).
const LIBSSH2_EAGAIN: i32 = -37;

/// True when a libssh2 call returned `LIBSSH2_ERROR_EAGAIN` (non-blocking
/// "would block"; the call must be retried).
fn is_ssh_would_block(error: &ssh2::Error) -> bool {
    matches!(error.code(), ssh2::ErrorCode::Session(code) if code == LIBSSH2_EAGAIN)
}

/// Maximum bytes buffered per direction, per connection.
const TCP_TO_CHANNEL_BUFFER: usize = 128 * 1024;
const CHANNEL_TO_TCP_BUFFER: usize = 256 * 1024;
/// Upper bound of newly accepted sockets served per listener per tick.
const ACCEPT_PER_TICK: usize = 16;
/// Upper bound of in-flight remote-forward connection attempts per remote
/// forward (the local target connect happens on a helper thread).
const REMOTE_CONNECT_TIMEOUT: Duration = Duration::from_secs(5);

/// Stable prefix of the `TunnelPhase::Failed` message emitted when the SSH
/// server rejects a `tcpip-forward` request (`-R`). The Host maps this prefix
/// to the dedicated, localized `tunnel-remote-forward-refused` status kind:
/// SSH has no protocol-level fallback for a refused remote forward, so the
/// failure is reported as-is instead of silently trying something else.
pub const REMOTE_FORWARD_REFUSED_PREFIX: &str = "the server refused the remote forward";

/// Lifecycle phase reported for one configured tunnel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TunnelPhase {
    /// Start was requested; the listener is not bound yet.
    Starting,
    /// The listener is bound (local bind or remote `tcpip-forward` accepted).
    Listening,
    /// The listener is bound and at least one real connection was forwarded.
    Active,
    /// Start or a listener operation failed; `message` carries the reason.
    Failed,
    /// Stopped by request (listener and all connections released).
    Stopped,
}

impl TunnelPhase {
    /// Wire / projection id: `starting` / `listening` / `active` / `failed` /
    /// `stopped`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Starting => "starting",
            Self::Listening => "listening",
            Self::Active => "active",
            Self::Failed => "failed",
            Self::Stopped => "stopped",
        }
    }
}

/// One status event / snapshot for a tunnel id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TunnelStatus {
    pub tunnel_id: String,
    pub phase: TunnelPhase,
    /// `host:port` the listener is actually bound to (local socket address or
    /// the server-assigned remote bind address).
    pub bound_address: Option<String>,
    /// Error detail for [`TunnelPhase::Failed`].
    pub message: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ClientPhase {
    /// Local forward: waiting for the `direct-tcpip` channel open.
    LocalOpen,
    /// SOCKS5: waiting for the greeting `VER NMETHODS METHODS`.
    SocksGreeting,
    /// SOCKS5: waiting for the RFC 1929 `VER ULEN UNAME PLEN PASSWD` request.
    SocksAuth,
    /// SOCKS5: waiting for the `CONNECT` request.
    SocksRequest,
    /// SOCKS5: opening `direct-tcpip` to the parsed target.
    SocksOpen,
    /// SOCKS5: error reply queued in `to_tcp`; close once flushed.
    SocksReject,
    /// SOCKS5 `BIND`: local listener bound (first reply sent); waiting for the
    /// peer connection.
    SocksBindWaiting,
    /// SOCKS5 `BIND`: peer connected (second reply queued); pumping bytes
    /// between the waiting SOCKS client socket and the peer socket.
    SocksBindPumping,
    /// Remote forward: waiting for the local target TCP connect result.
    RemoteConnecting,
    /// Channel and TCP socket are connected; bytes are pumped both ways.
    Pumping,
}

struct Client {
    id: u64,
    /// Local TCP socket for local-forward clients and for the local target of
    /// remote-forward connections.
    tcp: Option<TcpStream>,
    channel: Option<Channel>,
    phase: ClientPhase,
    /// Target requested through `direct-tcpip` (local target or SOCKS target).
    open_host: String,
    open_port: u16,
    /// Dynamic (`-D`) only: required SOCKS5 username/password credentials.
    /// `None` keeps the no-auth behaviour.
    socks5_auth: Option<Socks5Auth>,
    /// Dynamic (`-D`) only: local address the SOCKS5 `BIND` listener binds on.
    socks_bind_host: String,
    /// SOCKS5 `BIND`: the local listener (until the peer connects).
    bind_listener: Option<TcpListener>,
    /// SOCKS5 `BIND`: the accepted peer socket; replaces `channel` as the
    /// far side of the pump.
    bind_peer: Option<TcpStream>,
    tcp_read_eof: bool,
    /// Channel EOF (or, for `BIND`, peer EOF).
    channel_eof: bool,
    channel_eof_sent: bool,
    /// Bytes read from the local TCP socket, waiting to be written to the
    /// channel (or to the BIND peer). Before `Pumping` this is the SOCKS
    /// handshake input buffer.
    to_channel: Vec<u8>,
    /// Bytes waiting to be written to the local TCP socket (SOCKS replies plus
    /// channel output).
    to_tcp: Vec<u8>,
    /// Ticks spent draining a rejected SOCKS client after its error reply was
    /// flushed and our write side was half-closed.
    reject_ticks: u16,
}

impl Client {
    fn new(
        id: u64,
        tcp: Option<TcpStream>,
        channel: Option<Channel>,
        phase: ClientPhase,
        open_host: String,
        open_port: u16,
    ) -> Self {
        Self {
            id,
            tcp,
            channel,
            phase,
            open_host,
            open_port,
            socks5_auth: None,
            socks_bind_host: String::new(),
            bind_listener: None,
            bind_peer: None,
            tcp_read_eof: false,
            channel_eof: false,
            channel_eof_sent: false,
            to_channel: Vec::new(),
            to_tcp: Vec::new(),
            reject_ticks: 0,
        }
    }

    /// Dynamic SOCKS5 client: carries the configured auth / BIND bind host.
    fn new_socks(
        id: u64,
        tcp: TcpStream,
        socks5_auth: Option<Socks5Auth>,
        socks_bind_host: String,
    ) -> Self {
        let mut client = Self::new(
            id,
            Some(tcp),
            None,
            ClientPhase::SocksGreeting,
            String::new(),
            0,
        );
        client.socks5_auth = socks5_auth;
        client.socks_bind_host = socks_bind_host;
        client
    }
}

/// Drops a client's channel and socket. `Channel::close` is best-effort: in
/// non-blocking mode it may return `WouldBlock`, and the following drop frees
/// the channel (libssh2 sends the close on free).
fn close_client(mut client: Client) {
    if let Some(mut channel) = client.channel.take() {
        let _ = channel.close();
    }
    if let Some(tcp) = client.tcp.take() {
        let _ = tcp.shutdown(Shutdown::Both);
    }
}

struct TcpListenerState {
    listener: TcpListener,
    bound: String,
    target_host: String,
    target_port: u16,
    dynamic: bool,
    /// Dynamic only: required SOCKS5 username/password (None = no-auth).
    socks5_auth: Option<Socks5Auth>,
    /// Dynamic only: effective local host the SOCKS5 `BIND` listener binds.
    socks_bind_host: String,
    clients: Vec<Client>,
    active: bool,
    fatal: bool,
}

struct RemoteState {
    listener: Option<Listener>,
    bound: Option<String>,
    /// Address/port requested through `tcpip-forward` (port 0 = server picks).
    bind_host: String,
    bind_port: u16,
    target_host: String,
    target_port: u16,
    clients: Vec<Client>,
    connect_tx: Sender<(u64, io::Result<TcpStream>)>,
    connect_rx: Receiver<(u64, io::Result<TcpStream>)>,
    active: bool,
}

enum TunnelRun {
    Tcp(TcpListenerState),
    Remote(RemoteState),
    Failed { message: String },
}

struct TunnelEntry {
    state: TunnelRun,
}

/// Real tunnel engine for one SSH session.
pub struct TunnelManager {
    session: Session,
    tunnels: HashMap<String, TunnelEntry>,
    events: Vec<TunnelStatus>,
    next_client_id: u64,
    /// Client whose non-blocking `direct-tcpip` open returned `WouldBlock`
    /// and must be resumed before any other channel open is started.
    direct_owner: Option<u64>,
    /// Remote tunnel whose non-blocking `tcpip-forward` request is in flight.
    listen_owner: Option<String>,
}

impl TunnelManager {
    /// Creates an empty manager over `session`.
    ///
    /// The session must already be in non-blocking mode (`set_blocking(false)`)
    /// and shared with the shell poll loop; this manager never flips the
    /// session's blocking mode or timeout.
    #[must_use]
    pub fn new(session: Session) -> Self {
        Self {
            session,
            tunnels: HashMap::new(),
            events: Vec::new(),
            next_client_id: 1,
            direct_owner: None,
            listen_owner: None,
        }
    }

    /// Starts (or retries) one configured forward. Emits `Starting` and either
    /// `Listening` (local bind succeeded / remote listen pending) or `Failed`.
    pub fn start(&mut self, tunnel_id: &str, config: &TunnelConfig) {
        if let Some(entry) = self.tunnels.get(tunnel_id) {
            match &entry.state {
                TunnelRun::Failed { .. } => {
                    // A failed forward may be retried; drop the old entry below.
                }
                TunnelRun::Tcp(state) if state.fatal => {}
                _ => {
                    // Already running: re-emit the current state.
                    self.push_current_status(tunnel_id);
                    return;
                }
            }
            if let Some(old) = self.tunnels.remove(tunnel_id) {
                self.release_entry(old);
            }
        }
        self.events.push(TunnelStatus {
            tunnel_id: tunnel_id.to_owned(),
            phase: TunnelPhase::Starting,
            bound_address: None,
            message: None,
        });
        let mut config = config.clone();
        config.id = tunnel_id.to_owned();
        match config.kind {
            ForwardingKind::Local | ForwardingKind::Dynamic => {
                let dynamic = config.kind == ForwardingKind::Dynamic;
                if dynamic {
                    let invalid_auth = config.socks5_auth.as_ref().is_some_and(|auth| {
                        auth.username.is_empty()
                            || auth.username.len() > 255
                            || auth.password.len() > 255
                    });
                    if invalid_auth {
                        self.fail(
                            tunnel_id,
                            "SOCKS5 authentication needs a username of 1-255 bytes and a password of at most 255 bytes".to_owned(),
                        );
                        return;
                    }
                }
                let bind_host = effective_bind_host(&config.listen_host);
                match TcpListener::bind((bind_host.as_str(), config.listen_port)) {
                    Ok(listener) => {
                        if let Err(error) = listener.set_nonblocking(true) {
                            self.fail(
                                tunnel_id,
                                format!("cannot switch the tunnel listener to non-blocking mode: {error}"),
                            );
                            return;
                        }
                        let bound = listener
                            .local_addr()
                            .map(|address| address.to_string())
                            .unwrap_or_else(|_| format!("{bind_host}:{}", config.listen_port));
                        self.tunnels.insert(
                            tunnel_id.to_owned(),
                            TunnelEntry {
                                state: TunnelRun::Tcp(TcpListenerState {
                                    listener,
                                    bound: bound.clone(),
                                    target_host: config.target_host.clone(),
                                    target_port: config.target_port,
                                    dynamic,
                                    socks5_auth: if dynamic {
                                        config.socks5_auth.clone()
                                    } else {
                                        None
                                    },
                                    socks_bind_host: if dynamic {
                                        bind_host.clone()
                                    } else {
                                        String::new()
                                    },
                                    clients: Vec::new(),
                                    active: false,
                                    fatal: false,
                                }),
                            },
                        );
                        self.events.push(TunnelStatus {
                            tunnel_id: tunnel_id.to_owned(),
                            phase: TunnelPhase::Listening,
                            bound_address: Some(bound),
                            message: None,
                        });
                    }
                    Err(error) => {
                        self.fail(
                            tunnel_id,
                            format!("cannot bind {}:{}: {error}", bind_host, config.listen_port),
                        );
                    }
                }
            }
            ForwardingKind::Remote => {
                let (connect_tx, connect_rx) = mpsc::channel();
                self.tunnels.insert(
                    tunnel_id.to_owned(),
                    TunnelEntry {
                        state: TunnelRun::Remote(RemoteState {
                            listener: None,
                            bound: None,
                            bind_host: config.listen_host.clone(),
                            bind_port: config.listen_port,
                            target_host: config.target_host.clone(),
                            target_port: config.target_port,
                            clients: Vec::new(),
                            connect_tx,
                            connect_rx,
                            active: false,
                        }),
                    },
                );
                attempt_remote_listen(
                    &self.session,
                    &mut self.tunnels,
                    &mut self.events,
                    &mut self.listen_owner,
                    tunnel_id,
                );
            }
        }
    }

    /// Stops one tunnel (idempotent): listener, remote bind and all client
    /// connections are released before `Stopped` is emitted.
    pub fn stop(&mut self, tunnel_id: &str) {
        if let Some(entry) = self.tunnels.remove(tunnel_id) {
            self.release_entry(entry);
            if self.listen_owner.as_deref() == Some(tunnel_id) {
                self.listen_owner = None;
            }
            if let Some(owner) = self.direct_owner {
                // The owner client belonged to the removed tunnel; the libssh2
                // direct state is reset once the next open returns non-EAGAIN.
                let still_present = self.tunnels.values().any(|entry| match &entry.state {
                    TunnelRun::Tcp(state) => state.clients.iter().any(|c| c.id == owner),
                    TunnelRun::Remote(state) => state.clients.iter().any(|c| c.id == owner),
                    TunnelRun::Failed { .. } => false,
                });
                if !still_present {
                    self.direct_owner = None;
                }
            }
        }
        self.events.push(TunnelStatus {
            tunnel_id: tunnel_id.to_owned(),
            phase: TunnelPhase::Stopped,
            bound_address: None,
            message: None,
        });
    }

    /// Stops every tunnel (worker shutdown / session disconnect).
    pub fn shutdown(&mut self) {
        let ids: Vec<String> = self.tunnels.keys().cloned().collect();
        for id in ids {
            if let Some(entry) = self.tunnels.remove(&id) {
                self.release_entry(entry);
            }
        }
        self.direct_owner = None;
        self.listen_owner = None;
    }

    /// Advances every tunnel by one non-blocking step. Call every few
    /// milliseconds from a dedicated thread (or the worker loop).
    pub fn tick(&mut self) {
        let Self {
            session,
            tunnels,
            events,
            next_client_id,
            direct_owner,
            listen_owner,
        } = self;
        let ids: Vec<String> = tunnels.keys().cloned().collect();
        for id in &ids {
            // Remote forwards first: resume one pending tcpip-forward request.
            let pending_remote = matches!(
                tunnels.get(id),
                Some(TunnelEntry {
                    state: TunnelRun::Remote(RemoteState { listener: None, .. }),
                })
            );
            if pending_remote {
                attempt_remote_listen(session, tunnels, events, listen_owner, id);
            }
            let Some(entry) = tunnels.get_mut(id) else {
                continue;
            };
            let tunnel_id = id.clone();
            match &mut entry.state {
                TunnelRun::Tcp(state) => tick_tcp_listener(
                    session,
                    &tunnel_id,
                    state,
                    next_client_id,
                    direct_owner,
                    events,
                ),
                TunnelRun::Remote(state) => tick_remote(
                    session,
                    &tunnel_id,
                    state,
                    next_client_id,
                    direct_owner,
                    events,
                ),
                TunnelRun::Failed { .. } => {}
            }
        }
    }

    /// Drains events collected since the last call (start/stop/tick).
    pub fn drain_events(&mut self) -> Vec<TunnelStatus> {
        std::mem::take(&mut self.events)
    }

    /// Current status for every known tunnel, in insertion order independent
    /// form (only used by tests / diagnostics).
    pub fn statuses(&self) -> Vec<TunnelStatus> {
        self.tunnels
            .iter()
            .map(|(id, entry)| {
                let (phase, bound_address, message) = match &entry.state {
                    TunnelRun::Tcp(state) => {
                        let phase = if state.fatal {
                            TunnelPhase::Failed
                        } else if state.active {
                            TunnelPhase::Active
                        } else {
                            TunnelPhase::Listening
                        };
                        (phase, Some(state.bound.clone()), None)
                    }
                    TunnelRun::Remote(state) => match &state.listener {
                        Some(_) => {
                            let phase = if state.active {
                                TunnelPhase::Active
                            } else {
                                TunnelPhase::Listening
                            };
                            (phase, state.bound.clone(), None)
                        }
                        None => (TunnelPhase::Starting, None, None),
                    },
                    TunnelRun::Failed { message } => {
                        (TunnelPhase::Failed, None, Some(message.clone()))
                    }
                };
                TunnelStatus {
                    tunnel_id: id.clone(),
                    phase,
                    bound_address,
                    message,
                }
            })
            .collect()
    }

    fn fail(&mut self, tunnel_id: &str, message: String) {
        self.events.push(TunnelStatus {
            tunnel_id: tunnel_id.to_owned(),
            phase: TunnelPhase::Failed,
            bound_address: None,
            message: Some(message.clone()),
        });
        self.tunnels.insert(
            tunnel_id.to_owned(),
            TunnelEntry {
                state: TunnelRun::Failed { message },
            },
        );
    }

    fn push_current_status(&mut self, tunnel_id: &str) {
        if let Some(status) = self
            .statuses()
            .into_iter()
            .find(|status| status.tunnel_id == tunnel_id)
        {
            self.events.push(status);
        }
    }

    fn release_entry(&mut self, entry: TunnelEntry) {
        match entry.state {
            TunnelRun::Tcp(state) => {
                for client in state.clients {
                    close_client(client);
                }
                // Dropping the listener releases the local port.
                drop(state.listener);
            }
            TunnelRun::Remote(state) => {
                for client in state.clients {
                    close_client(client);
                }
                // `Listener::drop` sends `cancel-tcpip-forward` (best effort).
                drop(state.listener);
            }
            TunnelRun::Failed { .. } => {}
        }
    }
}

fn effective_bind_host(host: &str) -> String {
    let trimmed = host.trim();
    if trimmed.is_empty() {
        "127.0.0.1".to_owned()
    } else {
        trimmed.to_owned()
    }
}

/// Issues (or resumes) the non-blocking `tcpip-forward` request for one remote
/// tunnel. libssh2 keeps a single `fwdLstn_state` per session, so at most one
/// request is in flight; other pending remote forwards wait for their turn.
fn attempt_remote_listen(
    session: &Session,
    tunnels: &mut HashMap<String, TunnelEntry>,
    events: &mut Vec<TunnelStatus>,
    listen_owner: &mut Option<String>,
    tunnel_id: &str,
) {
    let Some(TunnelEntry {
        state: TunnelRun::Remote(state),
    }) = tunnels.get_mut(tunnel_id)
    else {
        return;
    };
    if state.listener.is_some() {
        return;
    }
    if let Some(owner) = listen_owner.as_deref() {
        if owner != tunnel_id {
            return;
        }
    }
    let host = state.bind_host.clone();
    let port = state.bind_port;
    let host_option = if host.is_empty() {
        None
    } else {
        Some(host.as_str())
    };
    match session.channel_forward_listen(port, host_option, Some(4)) {
        Ok((listener, bound_port)) => {
            *listen_owner = None;
            let shown_host = if host.is_empty() {
                "0.0.0.0".to_owned()
            } else {
                host.clone()
            };
            let actual_port = if bound_port == 0 { port } else { bound_port };
            let bound = format!("{shown_host}:{actual_port}");
            if let Some(TunnelEntry {
                state: TunnelRun::Remote(state),
            }) = tunnels.get_mut(tunnel_id)
            {
                state.listener = Some(listener);
                state.bound = Some(bound.clone());
            }
            events.push(TunnelStatus {
                tunnel_id: tunnel_id.to_owned(),
                phase: TunnelPhase::Listening,
                bound_address: Some(bound),
                message: None,
            });
        }
        Err(error) if is_ssh_would_block(&error) => {
            *listen_owner = Some(tunnel_id.to_owned());
        }
        Err(error) => {
            *listen_owner = None;
            let message = format!("{REMOTE_FORWARD_REFUSED_PREFIX} {}:{}: {error}", host, port,);
            events.push(TunnelStatus {
                tunnel_id: tunnel_id.to_owned(),
                phase: TunnelPhase::Failed,
                bound_address: None,
                message: Some(message.clone()),
            });
            if let Some(entry) = tunnels.get_mut(tunnel_id) {
                entry.state = TunnelRun::Failed { message };
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ClientAction {
    Keep,
    Close,
}

// ---------------------------------------------------------------------------
// Listener ticks
// ---------------------------------------------------------------------------

fn tick_tcp_listener(
    session: &Session,
    tunnel_id: &str,
    state: &mut TcpListenerState,
    next_client_id: &mut u64,
    direct_owner: &mut Option<u64>,
    events: &mut Vec<TunnelStatus>,
) {
    if state.fatal {
        return;
    }
    // Accept real local clients (non-blocking).
    for _ in 0..ACCEPT_PER_TICK {
        match state.listener.accept() {
            Ok((tcp, _peer)) => {
                if tcp.set_nonblocking(true).is_err() {
                    continue;
                }
                let id = *next_client_id;
                *next_client_id += 1;
                let client = if state.dynamic {
                    Client::new_socks(
                        id,
                        tcp,
                        state.socks5_auth.clone(),
                        state.socks_bind_host.clone(),
                    )
                } else {
                    Client::new(
                        id,
                        Some(tcp),
                        None,
                        ClientPhase::LocalOpen,
                        state.target_host.clone(),
                        state.target_port,
                    )
                };
                state.clients.push(client);
            }
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => break,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => {
                // A listener error is a real failure of the forwarder; report
                // it once instead of spinning or pretending it is still up.
                state.fatal = true;
                events.push(TunnelStatus {
                    tunnel_id: tunnel_id.to_owned(),
                    phase: TunnelPhase::Failed,
                    bound_address: None,
                    message: Some(format!(
                        "local tunnel listener {} failed: {error}",
                        state.bound
                    )),
                });
                break;
            }
        }
    }
    let mut became_active = false;
    let mut index = 0;
    while index < state.clients.len() {
        let action = tick_client(session, &mut state.clients[index], direct_owner);
        match action {
            ClientAction::Keep => {
                if state.clients[index].phase == ClientPhase::Pumping && !state.active {
                    became_active = true;
                    state.active = true;
                }
                index += 1;
            }
            ClientAction::Close => {
                let client = state.clients.remove(index);
                close_client(client);
            }
        }
    }
    if became_active {
        events.push(TunnelStatus {
            tunnel_id: tunnel_id.to_owned(),
            phase: TunnelPhase::Active,
            bound_address: Some(state.bound.clone()),
            message: None,
        });
    }
}

fn tick_remote(
    session: &Session,
    tunnel_id: &str,
    state: &mut RemoteState,
    next_client_id: &mut u64,
    direct_owner: &mut Option<u64>,
    events: &mut Vec<TunnelStatus>,
) {
    // Local target connects completed on helper threads.
    loop {
        match state.connect_rx.try_recv() {
            Ok((client_id, result)) => {
                let Some(index) = state
                    .clients
                    .iter()
                    .position(|client| client.id == client_id)
                else {
                    if let Ok(tcp) = result {
                        let _ = tcp.shutdown(Shutdown::Both);
                    }
                    continue;
                };
                match result {
                    Ok(tcp) => {
                        if tcp.set_nonblocking(true).is_err() {
                            let client = state.clients.remove(index);
                            close_client(client);
                            continue;
                        }
                        let client = &mut state.clients[index];
                        client.tcp = Some(tcp);
                        client.phase = ClientPhase::Pumping;
                    }
                    Err(_error) => {
                        // The remote side asked us to reach a local target that
                        // is not reachable: close that forwarded channel only.
                        let client = state.clients.remove(index);
                        close_client(client);
                    }
                }
            }
            Err(TryRecvError::Empty) => break,
            Err(TryRecvError::Disconnected) => break,
        }
    }

    // Accept real forwarded-tcpip channels opened by the server.
    if let Some(listener) = state.listener.as_mut() {
        for _ in 0..ACCEPT_PER_TICK {
            match listener.accept() {
                Ok(channel) => {
                    let id = *next_client_id;
                    *next_client_id += 1;
                    let client = Client::new(
                        id,
                        None,
                        Some(channel),
                        ClientPhase::RemoteConnecting,
                        state.target_host.clone(),
                        state.target_port,
                    );
                    state.clients.push(client);
                    spawn_local_target_connect(
                        state.connect_tx.clone(),
                        id,
                        state.target_host.clone(),
                        state.target_port,
                    );
                }
                Err(error) if is_ssh_would_block(&error) => break,
                Err(_error) => {
                    // `libssh2_channel_forward_accept` also returns an error when
                    // the non-blocking transport read simply made no progress;
                    // never treat that as a dead listener.
                    break;
                }
            }
        }
    }

    let mut became_active = false;
    let mut index = 0;
    while index < state.clients.len() {
        // RemoteConnecting clients have no TCP socket yet; only pump once the
        // helper thread handed us the connected local target.
        let action = if state.clients[index].phase == ClientPhase::RemoteConnecting {
            ClientAction::Keep
        } else {
            tick_client(session, &mut state.clients[index], direct_owner)
        };
        match action {
            ClientAction::Keep => {
                if state.clients[index].phase == ClientPhase::Pumping && !state.active {
                    became_active = true;
                    state.active = true;
                }
                index += 1;
            }
            ClientAction::Close => {
                let client = state.clients.remove(index);
                close_client(client);
            }
        }
    }
    if became_active {
        if let Some(bound) = state.bound.clone() {
            events.push(TunnelStatus {
                tunnel_id: tunnel_id.to_owned(),
                phase: TunnelPhase::Active,
                bound_address: Some(bound),
                message: None,
            });
        }
    }
}

/// Total deadline of one remote target connect attempt.
fn spawn_local_target_connect(
    tx: Sender<(u64, io::Result<TcpStream>)>,
    client_id: u64,
    host: String,
    port: u16,
) {
    let _ = thread::Builder::new()
        .name("yshell-tunnel-connect".into())
        .spawn(move || {
            let result = connect_local_target(&host, port);
            // Receiver may be gone if the tunnel was stopped meanwhile.
            let _ = tx.send((client_id, result));
        });
}

fn connect_local_target(host: &str, port: u16) -> io::Result<TcpStream> {
    let mut last_error = None;
    for address in (host, port).to_socket_addrs()? {
        match TcpStream::connect_timeout(&address, REMOTE_CONNECT_TIMEOUT) {
            Ok(stream) => return Ok(stream),
            Err(error) => last_error = Some(error),
        }
    }
    Err(last_error.unwrap_or_else(|| {
        io::Error::new(
            io::ErrorKind::AddrNotAvailable,
            format!("no address resolved for {host}:{port}"),
        )
    }))
}

// ---------------------------------------------------------------------------
// Per-connection state machine
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DirectOpen {
    Pending,
    Opened,
    Failed,
}

/// Opens one `direct-tcpip` channel, serialized against other in-flight opens
/// on the same libssh2 session. The opened channel is stored on `client`.
fn try_open_direct(session: &Session, client: &mut Client, owner: &mut Option<u64>) -> DirectOpen {
    if let Some(current) = *owner {
        if current != client.id {
            return DirectOpen::Pending;
        }
    }
    match session.channel_direct_tcpip(&client.open_host, client.open_port, None) {
        Ok(channel) => {
            *owner = None;
            client.channel = Some(channel);
            DirectOpen::Opened
        }
        Err(error) if is_ssh_would_block(&error) => {
            *owner = Some(client.id);
            DirectOpen::Pending
        }
        Err(_error) => {
            *owner = None;
            DirectOpen::Failed
        }
    }
}

fn tick_client(session: &Session, client: &mut Client, owner: &mut Option<u64>) -> ClientAction {
    // Handshake / channel-open phases until the connection is pumping.
    loop {
        // Flush any queued reply (e.g. the SOCKS method selection) before we
        // wait for more client input, otherwise a SOCKS client that waits for
        // the method reply before sending its request would deadlock.
        if !client.to_tcp.is_empty() && flush_to_tcp(client).is_err() {
            return ClientAction::Close;
        }
        match client.phase {
            ClientPhase::LocalOpen => match try_open_direct(session, client, owner) {
                DirectOpen::Pending => return ClientAction::Keep,
                DirectOpen::Opened => client.phase = ClientPhase::Pumping,
                DirectOpen::Failed => return ClientAction::Close,
            },
            ClientPhase::SocksGreeting => {
                if read_tcp_into(client, 512).is_err() {
                    return ClientAction::Close;
                }
                let require_userpass = client.socks5_auth.is_some();
                match parse_socks5_greeting(&client.to_channel, require_userpass) {
                    SocksGreetingOutcome::NeedMore => return ClientAction::Keep,
                    SocksGreetingOutcome::Accepted {
                        consumed,
                        method,
                        reply,
                    } => {
                        client.to_channel.drain(..consumed);
                        client.to_tcp.extend_from_slice(&reply);
                        client.phase = if method == SOCKS5_USERPASS {
                            ClientPhase::SocksAuth
                        } else {
                            ClientPhase::SocksRequest
                        };
                    }
                    SocksGreetingOutcome::Rejected { consumed, reply } => {
                        client.to_channel.drain(..consumed);
                        client.to_tcp.extend_from_slice(&reply);
                        client.phase = ClientPhase::SocksReject;
                    }
                    SocksGreetingOutcome::Invalid => return ClientAction::Close,
                }
            }
            ClientPhase::SocksAuth => {
                if read_tcp_into(client, 512).is_err() {
                    return ClientAction::Close;
                }
                match parse_socks5_userpass(&client.to_channel) {
                    SocksAuthOutcome::NeedMore => {
                        if client.tcp_read_eof {
                            return ClientAction::Close;
                        }
                        return ClientAction::Keep;
                    }
                    SocksAuthOutcome::Credentials {
                        consumed,
                        username,
                        password,
                    } => {
                        client.to_channel.drain(..consumed);
                        let accepted = match client.socks5_auth.as_ref() {
                            Some(required) => {
                                constant_time_eq(required.username.as_bytes(), &username)
                                    & constant_time_eq(required.password.as_bytes(), &password)
                            }
                            // The server only selects method 0x02 when auth is
                            // configured; a missing config fails closed.
                            None => false,
                        };
                        if accepted {
                            client.to_tcp.extend_from_slice(&[0x01, 0x00]);
                            client.phase = ClientPhase::SocksRequest;
                        } else {
                            // RFC 1929: any non-zero status = authentication
                            // failure; no request is accepted after it.
                            client.to_tcp.extend_from_slice(&[0x01, 0x01]);
                            client.phase = ClientPhase::SocksReject;
                        }
                    }
                    SocksAuthOutcome::Invalid => return ClientAction::Close,
                }
            }
            ClientPhase::SocksRequest => {
                if read_tcp_into(client, 512).is_err() {
                    return ClientAction::Close;
                }
                match parse_socks5_request(&client.to_channel) {
                    SocksRequestOutcome::NeedMore => {
                        if client.tcp_read_eof {
                            return ClientAction::Close;
                        }
                        return ClientAction::Keep;
                    }
                    SocksRequestOutcome::Connect {
                        consumed,
                        host,
                        port,
                    } => {
                        client.to_channel.drain(..consumed);
                        client.open_host = host;
                        client.open_port = port;
                        client.phase = ClientPhase::SocksOpen;
                    }
                    SocksRequestOutcome::Bind { consumed, .. } => {
                        // SOCKS5 BIND binds a listener on the SOCKS host (the
                        // client's peer connects to it directly), sends the
                        // bound address in the first reply and relays the
                        // accepted peer connection back over this SOCKS socket.
                        // SSH has no "BIND" channel type, so this is a real
                        // local listener, not an SSH forward.
                        client.to_channel.drain(..consumed);
                        match TcpListener::bind((client.socks_bind_host.as_str(), 0)) {
                            Ok(listener) => {
                                if listener.set_nonblocking(true).is_err() {
                                    client.to_tcp.extend_from_slice(&socks5_reply(0x01));
                                    client.phase = ClientPhase::SocksReject;
                                    continue;
                                }
                                let bound = listener
                                    .local_addr()
                                    .map(connectable_socks_addr)
                                    .unwrap_or(SocketAddr::from(([127, 0, 0, 1], 0)));
                                client
                                    .to_tcp
                                    .extend_from_slice(&socks5_reply_addr(0x00, bound));
                                client.bind_listener = Some(listener);
                                client.phase = ClientPhase::SocksBindWaiting;
                            }
                            Err(_) => {
                                client.to_tcp.extend_from_slice(&socks5_reply(0x01));
                                client.phase = ClientPhase::SocksReject;
                            }
                        }
                    }
                    SocksRequestOutcome::UdpAssociate { consumed, .. } => {
                        // SSH port forwarding has no UDP channel: a SOCKS5 UDP
                        // association cannot carry datagrams over this session,
                        // so answer with the real "command not supported"
                        // reply instead of pretending to relay.
                        client.to_channel.drain(..consumed);
                        client.to_tcp.extend_from_slice(&socks5_reply(0x07));
                        client.phase = ClientPhase::SocksReject;
                    }
                    SocksRequestOutcome::UnsupportedCommand { consumed } => {
                        client.to_channel.drain(..consumed);
                        client.to_tcp.extend_from_slice(&socks5_reply(0x07));
                        client.phase = ClientPhase::SocksReject;
                    }
                    SocksRequestOutcome::Invalid => return ClientAction::Close,
                }
            }
            ClientPhase::SocksOpen => match try_open_direct(session, client, owner) {
                DirectOpen::Pending => return ClientAction::Keep,
                DirectOpen::Opened => {
                    client.to_tcp.extend_from_slice(&socks5_reply(0x00));
                    client.phase = ClientPhase::Pumping;
                }
                DirectOpen::Failed => {
                    client.to_tcp.extend_from_slice(&socks5_reply(0x05));
                    client.phase = ClientPhase::SocksReject;
                }
            },
            ClientPhase::SocksBindWaiting => {
                // Detect a client that goes away before the peer connects.
                if read_tcp_into(client, 64 * 1024).is_err() {
                    return ClientAction::Close;
                }
                if client.tcp_read_eof {
                    return ClientAction::Close;
                }
                let accept = client
                    .bind_listener
                    .as_ref()
                    .map(TcpListener::accept)
                    .unwrap_or(Err(io::Error::from(io::ErrorKind::WouldBlock)));
                match accept {
                    Ok((peer, peer_addr)) => {
                        if peer.set_nonblocking(true).is_err() {
                            return ClientAction::Close;
                        }
                        // Second reply: the address/port of the connecting
                        // peer; queued bytes are flushed on the next loop.
                        client
                            .to_tcp
                            .extend_from_slice(&socks5_reply_addr(0x00, peer_addr));
                        client.bind_peer = Some(peer);
                        client.bind_listener = None;
                        client.phase = ClientPhase::SocksBindPumping;
                    }
                    Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                        return ClientAction::Keep;
                    }
                    Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                    Err(_) => return ClientAction::Close,
                }
            }
            ClientPhase::SocksBindPumping => return tick_bind_pump(client),
            ClientPhase::SocksReject => {
                // Flush the error reply first. Then half-close our write side
                // (FIN) and let the client drain the reply and close: closing
                // the socket outright right after the write can turn into a
                // Windows RST that loses the SOCKS error reply.
                if flush_to_tcp(client).is_err() {
                    return ClientAction::Close;
                }
                if !client.to_tcp.is_empty() {
                    return ClientAction::Keep;
                }
                if let Some(tcp) = client.tcp.as_mut() {
                    let _ = tcp.shutdown(Shutdown::Write);
                }
                let _ = read_tcp_into(client, 64 * 1024);
                client.reject_ticks = client.reject_ticks.saturating_add(1);
                if client.tcp_read_eof || client.reject_ticks > 500 {
                    return ClientAction::Close;
                }
                return ClientAction::Keep;
            }
            ClientPhase::RemoteConnecting => return ClientAction::Keep,
            ClientPhase::Pumping => break,
        }
    }

    // Pumping: both directions are non-blocking.
    if !client.to_tcp.is_empty() && flush_to_tcp(client).is_err() {
        return ClientAction::Close;
    }
    // TCP -> channel.
    if !client.tcp_read_eof
        && client.to_channel.len() < TCP_TO_CHANNEL_BUFFER
        && read_tcp_into(client, TCP_TO_CHANNEL_BUFFER).is_err()
    {
        return ClientAction::Close;
    }
    if !client.to_channel.is_empty() && flush_to_channel(client).is_err() {
        return ClientAction::Close;
    }
    if client.tcp_read_eof && client.to_channel.is_empty() && !client.channel_eof_sent {
        if let Some(channel) = client.channel.as_mut() {
            match channel.send_eof() {
                Ok(()) => client.channel_eof_sent = true,
                Err(error) if is_ssh_would_block(&error) => {}
                Err(_) => client.channel_eof_sent = true,
            }
        }
    }
    // Channel -> TCP.
    if !client.channel_eof
        && client.to_tcp.len() < CHANNEL_TO_TCP_BUFFER
        && read_channel_into(client, CHANNEL_TO_TCP_BUFFER).is_err()
    {
        return ClientAction::Close;
    }
    if !client.to_tcp.is_empty() && flush_to_tcp(client).is_err() {
        return ClientAction::Close;
    }
    if client.channel_eof && client.to_tcp.is_empty() {
        if let Some(tcp) = client.tcp.as_mut() {
            let _ = tcp.shutdown(Shutdown::Write);
        }
    }
    if client.channel_eof
        && client.tcp_read_eof
        && client.to_channel.is_empty()
        && client.to_tcp.is_empty()
    {
        return ClientAction::Close;
    }
    ClientAction::Keep
}

/// Pumps one SOCKS5 `BIND` connection once the peer has connected: the SOCKS
/// client socket (`tcp`) takes the role the SSH channel has in the normal
/// pump, and `bind_peer` takes the role of `tcp`.
fn tick_bind_pump(client: &mut Client) -> ClientAction {
    if !client.to_tcp.is_empty() && flush_to_tcp(client).is_err() {
        return ClientAction::Close;
    }
    // SOCKS client -> peer.
    if !client.tcp_read_eof
        && client.to_channel.len() < TCP_TO_CHANNEL_BUFFER
        && read_tcp_into(client, TCP_TO_CHANNEL_BUFFER).is_err()
    {
        return ClientAction::Close;
    }
    if !client.to_channel.is_empty() && flush_to_bind_peer(client).is_err() {
        return ClientAction::Close;
    }
    if client.tcp_read_eof && client.to_channel.is_empty() && !client.channel_eof_sent {
        if let Some(peer) = client.bind_peer.as_mut() {
            let _ = peer.shutdown(Shutdown::Write);
            client.channel_eof_sent = true;
        }
    }
    // Peer -> SOCKS client.
    if !client.channel_eof
        && client.to_tcp.len() < CHANNEL_TO_TCP_BUFFER
        && read_bind_peer_into(client, CHANNEL_TO_TCP_BUFFER).is_err()
    {
        return ClientAction::Close;
    }
    if !client.to_tcp.is_empty() && flush_to_tcp(client).is_err() {
        return ClientAction::Close;
    }
    if client.channel_eof && client.to_tcp.is_empty() {
        if let Some(tcp) = client.tcp.as_mut() {
            let _ = tcp.shutdown(Shutdown::Write);
        }
    }
    if client.channel_eof
        && client.tcp_read_eof
        && client.to_channel.is_empty()
        && client.to_tcp.is_empty()
    {
        return ClientAction::Close;
    }
    ClientAction::Keep
}

fn read_tcp_into(client: &mut Client, limit: usize) -> io::Result<()> {
    let Some(tcp) = client.tcp.as_mut() else {
        return Ok(());
    };
    let mut buffer = [0u8; 16 * 1024];
    while client.to_channel.len() < limit {
        match tcp.read(&mut buffer) {
            Ok(0) => {
                client.tcp_read_eof = true;
                return Ok(());
            }
            Ok(read) => client.to_channel.extend_from_slice(&buffer[..read]),
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => return Ok(()),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

fn flush_to_channel(client: &mut Client) -> io::Result<()> {
    let Some(channel) = client.channel.as_mut() else {
        return Ok(());
    };
    while !client.to_channel.is_empty() {
        match channel.write(&client.to_channel) {
            Ok(0) => {
                return Err(io::Error::new(
                    io::ErrorKind::WriteZero,
                    "SSH tunnel channel accepted zero bytes",
                ))
            }
            Ok(written) => {
                client.to_channel.drain(..written);
            }
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => return Ok(()),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

fn read_channel_into(client: &mut Client, limit: usize) -> io::Result<()> {
    let Some(channel) = client.channel.as_mut() else {
        return Ok(());
    };
    let mut buffer = [0u8; 16 * 1024];
    while client.to_tcp.len() < limit {
        match channel.read(&mut buffer) {
            Ok(0) => {
                client.channel_eof = true;
                return Ok(());
            }
            Ok(read) => client.to_tcp.extend_from_slice(&buffer[..read]),
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => return Ok(()),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

/// Writes buffered bytes to the accepted SOCKS5 `BIND` peer socket.
fn flush_to_bind_peer(client: &mut Client) -> io::Result<()> {
    let Some(peer) = client.bind_peer.as_mut() else {
        return Ok(());
    };
    while !client.to_channel.is_empty() {
        match peer.write(&client.to_channel) {
            Ok(0) => {
                return Err(io::Error::new(
                    io::ErrorKind::WriteZero,
                    "SOCKS5 BIND peer accepted zero bytes",
                ))
            }
            Ok(written) => {
                client.to_channel.drain(..written);
            }
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => return Ok(()),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

/// Reads bytes from the accepted SOCKS5 `BIND` peer socket.
fn read_bind_peer_into(client: &mut Client, limit: usize) -> io::Result<()> {
    let Some(peer) = client.bind_peer.as_mut() else {
        return Ok(());
    };
    let mut buffer = [0u8; 16 * 1024];
    while client.to_tcp.len() < limit {
        match peer.read(&mut buffer) {
            Ok(0) => {
                client.channel_eof = true;
                return Ok(());
            }
            Ok(read) => client.to_tcp.extend_from_slice(&buffer[..read]),
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => return Ok(()),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

fn flush_to_tcp(client: &mut Client) -> io::Result<()> {
    let Some(tcp) = client.tcp.as_mut() else {
        return Ok(());
    };
    while !client.to_tcp.is_empty() {
        match tcp.write(&client.to_tcp) {
            Ok(0) => {
                return Err(io::Error::new(
                    io::ErrorKind::WriteZero,
                    "local tunnel socket accepted zero bytes",
                ))
            }
            Ok(written) => {
                client.to_tcp.drain(..written);
            }
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => return Ok(()),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// SOCKS5 (RFC 1928) handshake parser — pure, unit-tested.
// ---------------------------------------------------------------------------

/// Result of parsing the client greeting `VER NMETHODS METHODS...`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SocksGreetingOutcome {
    NeedMore,
    /// A method was selected: reply `05 <method>`. `method` is `0x00` (no
    /// auth, next phase is the request) or `0x02` (RFC 1929 username/password,
    /// next phase is the auth sub-negotiation).
    Accepted {
        consumed: usize,
        method: u8,
        reply: Vec<u8>,
    },
    /// Client offered only other methods; reply `05 FF` and close.
    Rejected {
        consumed: usize,
        reply: Vec<u8>,
    },
    /// Not a SOCKS5 greeting; close without a reply.
    Invalid,
}

/// Result of parsing the RFC 1929 username/password sub-negotiation
/// `VER(0x01) ULEN UNAME PLEN PASSWD`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SocksAuthOutcome {
    NeedMore,
    Credentials {
        consumed: usize,
        username: Vec<u8>,
        password: Vec<u8>,
    },
    /// Not a version-1 username/password request (or empty username).
    Invalid,
}

/// Result of parsing a SOCKS5 request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SocksRequestOutcome {
    NeedMore,
    /// `CONNECT host:port`; `consumed` covers the full request.
    Connect {
        consumed: usize,
        host: String,
        port: u16,
    },
    /// `BIND host:port`; `consumed` covers the full request. `host`/`port`
    /// are the expected peer endpoint advertised by the client.
    Bind {
        consumed: usize,
        host: String,
        port: u16,
    },
    /// `UDP ASSOCIATE host:port`; SSH port forwarding has no UDP channel, so
    /// the caller answers with the real `0x07` command-not-supported reply.
    UdpAssociate {
        consumed: usize,
        host: String,
        port: u16,
    },
    /// A syntactically complete request with an unknown command byte.
    UnsupportedCommand {
        consumed: usize,
    },
    /// Malformed / unsupported address type.
    Invalid,
}

const SOCKS5_VERSION: u8 = 0x05;
const SOCKS5_NO_AUTH: u8 = 0x00;
const SOCKS5_USERPASS: u8 = 0x02;
const SOCKS5_NO_ACCEPTABLE_METHODS: u8 = 0xFF;
const SOCKS5_AUTH_VERSION: u8 = 0x01;
const SOCKS5_CMD_CONNECT: u8 = 0x01;
const SOCKS5_CMD_BIND: u8 = 0x02;
const SOCKS5_CMD_UDP_ASSOCIATE: u8 = 0x03;

/// Parses a SOCKS5 greeting from the start of `buffer`.
///
/// With `require_userpass == true` (a Dynamic tunnel configured with
/// credentials) the server only selects `0x02`; a client that offers only
/// no-auth gets `05 FF` and is closed. With `false` only no-auth is selected;
/// a client offering only username/password is rejected too (the server has
/// no credentials to verify).
pub fn parse_socks5_greeting(buffer: &[u8], require_userpass: bool) -> SocksGreetingOutcome {
    if buffer.len() < 2 {
        return SocksGreetingOutcome::NeedMore;
    }
    if buffer[0] != SOCKS5_VERSION {
        return SocksGreetingOutcome::Invalid;
    }
    let method_count = buffer[1] as usize;
    if method_count == 0 {
        return SocksGreetingOutcome::Invalid;
    }
    let total = 2 + method_count;
    if buffer.len() < total {
        return SocksGreetingOutcome::NeedMore;
    }
    let methods = &buffer[2..total];
    let selected = if require_userpass {
        methods
            .contains(&SOCKS5_USERPASS)
            .then_some(SOCKS5_USERPASS)
    } else {
        methods.contains(&SOCKS5_NO_AUTH).then_some(SOCKS5_NO_AUTH)
    };
    if let Some(method) = selected {
        SocksGreetingOutcome::Accepted {
            consumed: total,
            method,
            reply: vec![SOCKS5_VERSION, method],
        }
    } else {
        SocksGreetingOutcome::Rejected {
            consumed: total,
            reply: vec![SOCKS5_VERSION, SOCKS5_NO_ACCEPTABLE_METHODS],
        }
    }
}

/// Parses the RFC 1929 username/password request from the start of `buffer`.
pub fn parse_socks5_userpass(buffer: &[u8]) -> SocksAuthOutcome {
    if buffer.len() < 2 {
        return SocksAuthOutcome::NeedMore;
    }
    if buffer[0] != SOCKS5_AUTH_VERSION {
        return SocksAuthOutcome::Invalid;
    }
    let username_len = buffer[1] as usize;
    if username_len == 0 {
        return SocksAuthOutcome::Invalid;
    }
    let password_len_offset = 2 + username_len;
    if buffer.len() < password_len_offset + 1 {
        return SocksAuthOutcome::NeedMore;
    }
    let password_len = buffer[password_len_offset] as usize;
    let total = password_len_offset + 1 + password_len;
    if buffer.len() < total {
        return SocksAuthOutcome::NeedMore;
    }
    SocksAuthOutcome::Credentials {
        consumed: total,
        username: buffer[2..2 + username_len].to_vec(),
        password: buffer[password_len_offset + 1..total].to_vec(),
    }
}

/// Parses a SOCKS5 request from the start of `buffer` (greeting already
/// consumed). IPv4 / domain / IPv6 addresses are accepted for `CONNECT`,
/// `BIND` and `UDP ASSOCIATE`; the caller decides what each command does.
pub fn parse_socks5_request(buffer: &[u8]) -> SocksRequestOutcome {
    if buffer.len() < 4 {
        return SocksRequestOutcome::NeedMore;
    }
    if buffer[0] != SOCKS5_VERSION || buffer[2] != 0x00 {
        return SocksRequestOutcome::Invalid;
    }
    let command = buffer[1];
    let (host, address_len) = match buffer[3] {
        0x01 => {
            if buffer.len() < 4 + 4 + 2 {
                return SocksRequestOutcome::NeedMore;
            }
            let host = format!("{}.{}.{}.{}", buffer[4], buffer[5], buffer[6], buffer[7]);
            (host, 4 + 4)
        }
        0x03 => {
            if buffer.len() < 5 {
                return SocksRequestOutcome::NeedMore;
            }
            let name_len = buffer[4] as usize;
            let address_len = 4 + 1 + name_len;
            if buffer.len() < address_len + 2 {
                return SocksRequestOutcome::NeedMore;
            }
            let name = &buffer[5..5 + name_len];
            if name.is_empty() {
                return SocksRequestOutcome::Invalid;
            }
            let Ok(host) = std::str::from_utf8(name) else {
                return SocksRequestOutcome::Invalid;
            };
            if host.contains('\0') {
                return SocksRequestOutcome::Invalid;
            }
            (host.to_owned(), address_len)
        }
        0x04 => {
            if buffer.len() < 4 + 16 + 2 {
                return SocksRequestOutcome::NeedMore;
            }
            let mut octets = [0u8; 16];
            octets.copy_from_slice(&buffer[4..20]);
            let host = Ipv6Addr::from(octets).to_string();
            (host, 4 + 16)
        }
        _ => {
            // Unknown address type: cannot know the request length; reject.
            return SocksRequestOutcome::Invalid;
        }
    };
    let port_offset = address_len;
    let port = u16::from_be_bytes([buffer[port_offset], buffer[port_offset + 1]]);
    let consumed = port_offset + 2;
    match command {
        SOCKS5_CMD_CONNECT => {
            if port == 0 {
                return SocksRequestOutcome::Invalid;
            }
            SocksRequestOutcome::Connect {
                consumed,
                host,
                port,
            }
        }
        SOCKS5_CMD_BIND => SocksRequestOutcome::Bind {
            consumed,
            host,
            port,
        },
        SOCKS5_CMD_UDP_ASSOCIATE => SocksRequestOutcome::UdpAssociate {
            consumed,
            host,
            port,
        },
        _ => SocksRequestOutcome::UnsupportedCommand { consumed },
    }
}

/// SOCKS5 reply: `VER REP RSV ATYP BND.ADDR BND.PORT` (0.0.0.0:0).
fn socks5_reply(reply_code: u8) -> [u8; 10] {
    [SOCKS5_VERSION, reply_code, 0x00, 0x01, 0, 0, 0, 0, 0, 0]
}

/// SOCKS5 reply carrying a real bound / peer address (`BIND` replies).
fn socks5_reply_addr(reply_code: u8, address: SocketAddr) -> Vec<u8> {
    let mut reply = vec![SOCKS5_VERSION, reply_code, 0x00];
    match address.ip() {
        IpAddr::V4(ip) => {
            reply.push(0x01);
            reply.extend_from_slice(&ip.octets());
        }
        IpAddr::V6(ip) => {
            reply.push(0x04);
            reply.extend_from_slice(&ip.octets());
        }
    }
    reply.extend_from_slice(&address.port().to_be_bytes());
    reply
}

/// A wildcard bind (`0.0.0.0` / `::`) is reported to the local SOCKS client as
/// loopback so the first reply is connectable.
fn connectable_socks_addr(address: SocketAddr) -> SocketAddr {
    if address.ip().is_unspecified() {
        let loopback = if address.is_ipv4() {
            IpAddr::from([127, 0, 0, 1])
        } else {
            IpAddr::from([0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1])
        };
        SocketAddr::new(loopback, address.port())
    } else {
        address
    }
}

/// Compares two secrets without an early return on the first differing byte.
fn constant_time_eq(left: &[u8], right: &[u8]) -> bool {
    if left.len() != right.len() {
        return false;
    }
    let mut difference = 0u8;
    for (a, b) in left.iter().zip(right) {
        difference |= a ^ b;
    }
    difference == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn socks_greeting_waits_for_the_full_method_list_and_chooses_no_auth() {
        assert_eq!(
            parse_socks5_greeting(&[], false),
            SocksGreetingOutcome::NeedMore
        );
        assert_eq!(
            parse_socks5_greeting(&[5], false),
            SocksGreetingOutcome::NeedMore
        );
        assert_eq!(
            parse_socks5_greeting(&[5, 2, 0], false),
            SocksGreetingOutcome::NeedMore
        );
        assert_eq!(
            parse_socks5_greeting(&[5, 2, 0x02, 0x00], false),
            SocksGreetingOutcome::Accepted {
                consumed: 4,
                method: 0,
                reply: vec![5, 0],
            }
        );
        assert_eq!(
            parse_socks5_greeting(&[5, 1, 0x02], false),
            SocksGreetingOutcome::Rejected {
                consumed: 3,
                reply: vec![5, 0xFF],
            }
        );
        assert_eq!(
            parse_socks5_greeting(&[4, 1, 0], false),
            SocksGreetingOutcome::Invalid
        );
        assert_eq!(
            parse_socks5_greeting(&[5, 0], false),
            SocksGreetingOutcome::Invalid
        );
    }

    #[test]
    fn socks_greeting_requires_username_password_when_credentials_are_configured() {
        // Auth configured: only 0x02 is selected, even if no-auth is offered.
        assert_eq!(
            parse_socks5_greeting(&[5, 2, 0x00, 0x02], true),
            SocksGreetingOutcome::Accepted {
                consumed: 4,
                method: 0x02,
                reply: vec![5, 0x02],
            }
        );
        // No-auth-only client is rejected with "no acceptable methods".
        assert_eq!(
            parse_socks5_greeting(&[5, 1, 0x00], true),
            SocksGreetingOutcome::Rejected {
                consumed: 3,
                reply: vec![5, 0xFF],
            }
        );
        // Without configured credentials a username/password-only offer is
        // rejected too: the server cannot verify it.
        assert_eq!(
            parse_socks5_greeting(&[5, 1, 0x02], false),
            SocksGreetingOutcome::Rejected {
                consumed: 3,
                reply: vec![5, 0xFF],
            }
        );
    }

    #[test]
    fn socks_userpass_parses_rfc1929_frames_and_rejects_bad_version_or_empty_user() {
        assert_eq!(parse_socks5_userpass(&[]), SocksAuthOutcome::NeedMore);
        assert_eq!(parse_socks5_userpass(&[1]), SocksAuthOutcome::NeedMore);
        assert_eq!(
            parse_socks5_userpass(&[1, 4, b'a']),
            SocksAuthOutcome::NeedMore
        );
        let frame = [
            1, 5, b'a', b'l', b'i', b'c', b'e', 6, b's', b'e', b'c', b'r', b'e', b't',
        ];
        assert_eq!(
            parse_socks5_userpass(&frame[..9]),
            SocksAuthOutcome::NeedMore
        );
        assert_eq!(
            parse_socks5_userpass(&frame),
            SocksAuthOutcome::Credentials {
                consumed: 14,
                username: b"alice".to_vec(),
                password: b"secret".to_vec(),
            }
        );
        // Trailing bytes (pipelined CONNECT) stay for the next phase.
        let mut pipelined = frame.to_vec();
        pipelined.extend_from_slice(&[5, 1, 0, 1, 1, 2, 3, 4, 0, 80]);
        assert_eq!(
            parse_socks5_userpass(&pipelined),
            SocksAuthOutcome::Credentials {
                consumed: 14,
                username: b"alice".to_vec(),
                password: b"secret".to_vec(),
            }
        );
        // Wrong sub-negotiation version / empty username.
        assert_eq!(
            parse_socks5_userpass(&[0x05, 1, b'a', 1, b'b']),
            SocksAuthOutcome::Invalid
        );
        assert_eq!(
            parse_socks5_userpass(&[1, 0, 1, b'b']),
            SocksAuthOutcome::Invalid
        );
    }

    #[test]
    fn socks_request_parses_ipv4_domain_and_ipv6_connect() {
        // CONNECT 10.0.0.5:8080
        let ipv4 = [5, 1, 0, 1, 10, 0, 0, 5, 0x1F, 0x90];
        assert_eq!(
            parse_socks5_request(&ipv4[..3]),
            SocksRequestOutcome::NeedMore
        );
        assert_eq!(
            parse_socks5_request(&ipv4[..9]),
            SocksRequestOutcome::NeedMore
        );
        assert_eq!(
            parse_socks5_request(&ipv4),
            SocksRequestOutcome::Connect {
                consumed: 10,
                host: "10.0.0.5".to_owned(),
                port: 8080,
            }
        );
        // CONNECT echo.internal:22
        let mut domain = vec![5, 1, 0, 3, 13];
        domain.extend_from_slice(b"echo.internal");
        domain.extend_from_slice(&[0, 22]);
        assert_eq!(
            parse_socks5_request(&domain[..5]),
            SocksRequestOutcome::NeedMore
        );
        assert_eq!(
            parse_socks5_request(&domain),
            SocksRequestOutcome::Connect {
                consumed: 7 + 13,
                host: "echo.internal".to_owned(),
                port: 22,
            }
        );
        // CONNECT [::1]:443
        let mut ipv6 = vec![5, 1, 0, 4];
        ipv6.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1]);
        ipv6.extend_from_slice(&[0x01, 0xBB]);
        assert_eq!(
            parse_socks5_request(&ipv6),
            SocksRequestOutcome::Connect {
                consumed: 22,
                host: "::1".to_owned(),
                port: 443,
            }
        );
    }

    #[test]
    fn socks_request_rejects_other_commands_and_bad_frames() {
        // BIND 10.0.0.5:80 -> parsed with its expected peer endpoint.
        let bind = [5, 2, 0, 1, 10, 0, 0, 5, 0, 80];
        assert_eq!(
            parse_socks5_request(&bind),
            SocksRequestOutcome::Bind {
                consumed: 10,
                host: "10.0.0.5".to_owned(),
                port: 80,
            }
        );
        // A BIND request may carry port 0 (peer port unknown).
        assert_eq!(
            parse_socks5_request(&[5, 2, 0, 1, 10, 0, 0, 5, 0, 0]),
            SocksRequestOutcome::Bind {
                consumed: 10,
                host: "10.0.0.5".to_owned(),
                port: 0,
            }
        );
        // UDP ASSOCIATE is parsed; the tunnel answers 0x07 (no UDP over SSH).
        let udp = [5, 3, 0, 1, 0, 0, 0, 0, 0, 53];
        assert_eq!(
            parse_socks5_request(&udp),
            SocksRequestOutcome::UdpAssociate {
                consumed: 10,
                host: "0.0.0.0".to_owned(),
                port: 53,
            }
        );
        // An unknown command byte is still a complete frame.
        assert_eq!(
            parse_socks5_request(&[5, 9, 0, 1, 10, 0, 0, 5, 0, 80]),
            SocksRequestOutcome::UnsupportedCommand { consumed: 10 }
        );
        // Wrong version / reserved byte / address type / port zero.
        assert_eq!(
            parse_socks5_request(&[4, 1, 0, 1, 1, 2, 3, 4, 0, 80]),
            SocksRequestOutcome::Invalid
        );
        assert_eq!(
            parse_socks5_request(&[5, 1, 1, 1, 1, 2, 3, 4, 0, 80]),
            SocksRequestOutcome::Invalid
        );
        assert_eq!(
            parse_socks5_request(&[5, 1, 0, 9, 1, 2, 3, 4, 0, 80]),
            SocksRequestOutcome::Invalid
        );
        assert_eq!(
            parse_socks5_request(&[5, 1, 0, 1, 1, 2, 3, 4, 0, 0]),
            SocksRequestOutcome::Invalid
        );
        // Empty domain name.
        assert_eq!(
            parse_socks5_request(&[5, 1, 0, 3, 0, 0, 80]),
            SocksRequestOutcome::Invalid
        );
        // Non-UTF-8 domain.
        assert_eq!(
            parse_socks5_request(&[5, 1, 0, 3, 2, 0xFF, 0xFE, 0, 80]),
            SocksRequestOutcome::Invalid
        );
    }

    #[test]
    fn socks_replies_carry_the_requested_code() {
        assert_eq!(socks5_reply(0x00), [5, 0, 0, 1, 0, 0, 0, 0, 0, 0]);
        assert_eq!(socks5_reply(0x05), [5, 5, 0, 1, 0, 0, 0, 0, 0, 0]);
        assert_eq!(socks5_reply(0x07), [5, 7, 0, 1, 0, 0, 0, 0, 0, 0]);
        assert_eq!(
            socks5_reply_addr(0x00, "127.0.0.1:4660".parse().expect("addr")),
            vec![5, 0, 0, 1, 127, 0, 0, 1, 0x12, 0x34]
        );
        assert_eq!(
            socks5_reply_addr(0x00, "[::1]:80".parse().expect("addr")),
            vec![5, 0, 0, 4, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 80]
        );
        // A wildcard bind is reported as loopback so the reply is connectable.
        assert_eq!(
            connectable_socks_addr("0.0.0.0:8080".parse().expect("addr")),
            "127.0.0.1:8080".parse::<SocketAddr>().expect("addr")
        );
    }

    #[test]
    fn local_forward_start_binds_a_real_listener_and_reports_the_bound_address() {
        let session = Session::new().expect("ssh2 session for bind-only test");
        let probe = TcpListener::bind(("127.0.0.1", 0)).expect("probe port");
        let port = probe.local_addr().expect("probe addr").port();
        drop(probe);
        let config = TunnelConfig {
            id: String::new(),
            kind: ForwardingKind::Local,
            listen_host: "127.0.0.1".to_owned(),
            listen_port: port,
            target_host: "127.0.0.1".to_owned(),
            target_port: 9,
            socks5_auth: None,
            auto_start: false,
        };
        let mut manager = TunnelManager::new(session);
        manager.start("t-local", &config);
        let events = manager.drain_events();
        assert_eq!(events.len(), 2, "Starting + Listening: {events:?}");
        assert_eq!(events[0].phase, TunnelPhase::Starting);
        assert_eq!(events[1].phase, TunnelPhase::Listening);
        assert_eq!(
            events[1].bound_address.as_deref(),
            Some(format!("127.0.0.1:{port}").as_str())
        );
        // The port is really bound now: a second bind must fail while running.
        assert!(TcpListener::bind(("127.0.0.1", port)).is_err());
        manager.stop("t-local");
        let events = manager.drain_events();
        assert_eq!(
            events.last().map(|event| event.phase),
            Some(TunnelPhase::Stopped)
        );
        // Stop released the port: it can be bound again.
        let rebound = TcpListener::bind(("127.0.0.1", port)).expect("port released after stop");
        drop(rebound);
    }

    #[test]
    fn starting_a_local_forward_on_an_occupied_port_fails_honestly_and_can_retry() {
        let occupied = TcpListener::bind(("127.0.0.1", 0)).expect("occupied listener");
        let port = occupied.local_addr().expect("occupied addr").port();
        let session = Session::new().expect("ssh2 session for bind-only test");
        let config = TunnelConfig {
            id: String::new(),
            kind: ForwardingKind::Dynamic,
            listen_host: "127.0.0.1".to_owned(),
            listen_port: port,
            target_host: String::new(),
            target_port: 0,
            socks5_auth: None,
            auto_start: false,
        };
        let mut manager = TunnelManager::new(session);
        manager.start("t-busy", &config);
        let events = manager.drain_events();
        assert_eq!(events.len(), 2, "Starting + Failed: {events:?}");
        assert_eq!(events[0].phase, TunnelPhase::Starting);
        assert_eq!(events[1].phase, TunnelPhase::Failed);
        assert!(events[1]
            .message
            .as_deref()
            .is_some_and(|message| message.contains("cannot bind")));
        assert_eq!(
            manager.statuses().first().map(|status| status.phase),
            Some(TunnelPhase::Failed)
        );
        // Release the unrelated listener; a retry now binds for real.
        drop(occupied);
        manager.start("t-busy", &config);
        let events = manager.drain_events();
        assert_eq!(events[0].phase, TunnelPhase::Starting);
        assert_eq!(
            events.last().map(|event| event.phase),
            Some(TunnelPhase::Listening)
        );
        manager.stop("t-busy");
        manager.drain_events();
    }

    #[test]
    fn stop_is_idempotent_and_releases_every_client() {
        let session = Session::new().expect("ssh2 session for bind-only test");
        let config = TunnelConfig {
            id: String::new(),
            kind: ForwardingKind::Local,
            listen_host: "127.0.0.1".to_owned(),
            listen_port: 0,
            target_host: "127.0.0.1".to_owned(),
            target_port: 1,
            socks5_auth: None,
            auto_start: false,
        };
        let mut manager = TunnelManager::new(session);
        manager.start("t-zero", &config);
        let events = manager.drain_events();
        let bound = events[1]
            .bound_address
            .clone()
            .expect("OS-assigned bind port shown");
        let port: u16 = bound.rsplit(':').next().unwrap().parse().expect("port");
        assert_ne!(port, 0);
        // Connect a real local client; it is accepted and queued for a channel
        // open (no SSH server is attached to this bare session).
        let client = TcpStream::connect(("127.0.0.1", port)).expect("connect to listener");
        manager.tick();
        let events = manager.drain_events();
        assert!(
            events
                .iter()
                .all(|event| event.phase != TunnelPhase::Active),
            "no Active without a channel: {events:?}"
        );
        manager.stop("t-zero");
        let events = manager.drain_events();
        assert_eq!(
            events.last().map(|event| event.phase),
            Some(TunnelPhase::Stopped)
        );
        drop(client);
        // Stopping again is harmless and still reports Stopped.
        manager.stop("t-zero");
        let events = manager.drain_events();
        assert_eq!(
            events.last().map(|event| event.phase),
            Some(TunnelPhase::Stopped)
        );
        assert!(manager.statuses().is_empty());
        let rebound = TcpListener::bind(("127.0.0.1", port)).expect("released");
        drop(rebound);
    }

    /// Reads exactly `buffer.len()` bytes from a non-blocking SOCKS client
    /// while ticking the tunnel manager (which drives the server side).
    fn pump_read_exact(
        manager: &mut TunnelManager,
        stream: &mut TcpStream,
        buffer: &mut [u8],
        label: &str,
    ) {
        use std::io::Read;
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        let mut filled = 0;
        while filled < buffer.len() {
            assert!(
                std::time::Instant::now() < deadline,
                "timed out reading {label} ({filled}/{} bytes)",
                buffer.len()
            );
            manager.tick();
            match stream.read(&mut buffer[filled..]) {
                Ok(0) => panic!(
                    "EOF while reading {label} ({filled}/{} bytes)",
                    buffer.len()
                ),
                Ok(read) => filled += read,
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(2));
                }
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) => panic!("read {label}: {error}"),
            }
        }
    }

    /// Pumps the manager until the peer closes the SOCKS client socket.
    fn pump_until_eof(manager: &mut TunnelManager, stream: &mut TcpStream, label: &str) {
        use std::io::Read;
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        let mut buffer = [0u8; 64];
        loop {
            assert!(
                std::time::Instant::now() < deadline,
                "timed out waiting for EOF on {label}"
            );
            manager.tick();
            match stream.read(&mut buffer) {
                Ok(0) => return,
                Ok(_) => {}
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(2));
                }
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) => panic!("read {label}: {error}"),
            }
        }
    }

    /// Reads one SOCKS5 reply and returns `(reply_code, bound_address)`.
    fn read_socks5_reply(
        manager: &mut TunnelManager,
        stream: &mut TcpStream,
        label: &str,
    ) -> (u8, SocketAddr) {
        let mut header = [0u8; 4];
        pump_read_exact(manager, stream, &mut header, label);
        assert_eq!(header[0], 5, "{label}: version");
        let mut address = [0u8; 18];
        let port = match header[3] {
            0x01 => {
                pump_read_exact(manager, stream, &mut address[..6], label);
                u16::from_be_bytes([address[4], address[5]])
            }
            0x04 => {
                pump_read_exact(manager, stream, &mut address[..18], label);
                u16::from_be_bytes([address[16], address[17]])
            }
            other => panic!("{label}: unexpected reply address type {other}"),
        };
        let ip = match header[3] {
            0x01 => IpAddr::from([address[0], address[1], address[2], address[3]]),
            _ => {
                let mut octets = [0u8; 16];
                octets.copy_from_slice(&address[..16]);
                IpAddr::from(octets)
            }
        };
        (header[1], SocketAddr::new(ip, port))
    }

    fn dynamic_config(port: u16, auth: Option<Socks5Auth>) -> TunnelConfig {
        TunnelConfig {
            id: String::new(),
            kind: ForwardingKind::Dynamic,
            listen_host: "127.0.0.1".to_owned(),
            listen_port: port,
            target_host: String::new(),
            target_port: 0,
            socks5_auth: auth,
            auto_start: false,
        }
    }

    fn socks_client(port: u16) -> TcpStream {
        let stream = TcpStream::connect(("127.0.0.1", port)).expect("connect dynamic listener");
        stream
            .set_nonblocking(true)
            .expect("non-blocking SOCKS client");
        stream
    }

    #[test]
    fn socks_auth_rejects_wrong_method_wrong_password_and_accepts_configured_credentials() {
        use std::io::Write;

        let probe = TcpListener::bind(("127.0.0.1", 0)).expect("probe port");
        let port = probe.local_addr().expect("probe addr").port();
        drop(probe);
        let mut manager = TunnelManager::new(Session::new().expect("ssh2 session"));
        manager.start(
            "dynamic-auth",
            &dynamic_config(
                port,
                Some(Socks5Auth {
                    username: "alice".to_owned(),
                    password: "secret".to_owned(),
                }),
            ),
        );
        manager.drain_events();

        // 1. A no-auth-only client is refused at method selection and closed.
        let mut no_auth = socks_client(port);
        no_auth.write_all(&[5, 1, 0]).expect("greeting");
        let mut method = [0u8; 2];
        pump_read_exact(
            &mut manager,
            &mut no_auth,
            &mut method,
            "no-auth method reply",
        );
        assert_eq!(
            method,
            [5, 0xFF],
            "auth is required; no-auth must be refused"
        );
        pump_until_eof(&mut manager, &mut no_auth, "no-auth client");

        // 2. Username/password offered, wrong password -> RFC 1929 failure.
        let mut wrong = socks_client(port);
        wrong.write_all(&[5, 1, 0x02]).expect("greeting");
        pump_read_exact(
            &mut manager,
            &mut wrong,
            &mut method,
            "userpass method reply",
        );
        assert_eq!(method, [5, 0x02], "username/password must be selected");
        let mut bad_auth = vec![1, 5];
        bad_auth.extend_from_slice(b"alice");
        bad_auth.push(3);
        bad_auth.extend_from_slice(b"bad");
        wrong.write_all(&bad_auth).expect("wrong auth");
        let mut auth_reply = [0u8; 2];
        pump_read_exact(
            &mut manager,
            &mut wrong,
            &mut auth_reply,
            "wrong auth reply",
        );
        assert_eq!(auth_reply, [1, 0x01], "wrong password must fail");
        pump_until_eof(&mut manager, &mut wrong, "wrong-auth client");

        // 3. Correct credentials are accepted and the CONNECT phase is reached.
        let mut good = socks_client(port);
        good.write_all(&[5, 2, 0x00, 0x02]).expect("greeting");
        pump_read_exact(&mut manager, &mut good, &mut method, "good method reply");
        assert_eq!(method, [5, 0x02]);
        let mut auth = vec![1, 5];
        auth.extend_from_slice(b"alice");
        auth.push(6);
        auth.extend_from_slice(b"secret");
        good.write_all(&auth).expect("correct auth");
        let mut auth_reply = [0u8; 2];
        pump_read_exact(&mut manager, &mut good, &mut auth_reply, "good auth reply");
        assert_eq!(
            auth_reply,
            [1, 0x00],
            "configured credentials must be accepted"
        );
        // A CONNECT on this bare (server-less) session cannot open a real
        // channel, so the honest SOCKS reply is "connection refused" (0x05).
        good.write_all(&[5, 1, 0, 1, 127, 0, 0, 1, 0, 80])
            .expect("CONNECT request");
        let mut reply = [0u8; 10];
        pump_read_exact(&mut manager, &mut good, &mut reply, "CONNECT reply");
        assert_eq!(&reply[..2], &[5, 0x05], "no fabricated CONNECT success");
        pump_until_eof(&mut manager, &mut good, "authenticated client");

        manager.stop("dynamic-auth");
        manager.drain_events();
    }

    #[test]
    fn socks_bind_binds_a_real_local_listener_and_relays_peer_bytes() {
        use std::io::{Read, Write};

        let probe = TcpListener::bind(("127.0.0.1", 0)).expect("probe port");
        let port = probe.local_addr().expect("probe addr").port();
        drop(probe);
        let mut manager = TunnelManager::new(Session::new().expect("ssh2 session"));
        manager.start("dynamic-bind", &dynamic_config(port, None));
        manager.drain_events();

        let mut client = socks_client(port);
        client.write_all(&[5, 1, 0]).expect("greeting");
        let mut method = [0u8; 2];
        pump_read_exact(&mut manager, &mut client, &mut method, "method reply");
        assert_eq!(method, [5, 0]);
        // BIND: expected peer 127.0.0.1:0 (port unknown).
        client
            .write_all(&[5, 2, 0, 1, 127, 0, 0, 1, 0, 0])
            .expect("BIND request");
        let (code, bound) = read_socks5_reply(&mut manager, &mut client, "BIND first reply");
        assert_eq!(code, 0x00, "BIND first reply must succeed");
        assert_ne!(bound.port(), 0, "first reply carries the real bound port");
        assert_eq!(
            bound.ip(),
            IpAddr::from([127, 0, 0, 1]),
            "loopback is reported as the bound address"
        );

        // The reported port is a REAL listener: connect the expected peer.
        let mut peer = TcpStream::connect(bound).expect("peer connects to BIND listener");
        peer.set_nonblocking(true).expect("non-blocking peer");
        let (code, peer_addr) = read_socks5_reply(&mut manager, &mut client, "BIND second reply");
        assert_eq!(code, 0x00, "BIND second reply must succeed");
        let peer_local = peer.local_addr().expect("peer local addr");
        assert_eq!(
            peer_addr.port(),
            peer_local.port(),
            "second reply names the peer port"
        );

        // Peer -> SOCKS client bytes are relayed for real.
        peer.write_all(b"bind-from-peer").expect("peer write");
        let mut received = [0u8; 14];
        pump_read_exact(&mut manager, &mut client, &mut received, "peer bytes");
        assert_eq!(&received, b"bind-from-peer");

        // SOCKS client -> peer bytes are relayed too.
        client.write_all(b"bind-from-client").expect("client write");
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        let mut from_client = Vec::new();
        while from_client.len() < 16 {
            assert!(
                std::time::Instant::now() < deadline,
                "timed out waiting for peer bytes"
            );
            manager.tick();
            let mut chunk = [0u8; 32];
            match peer.read(&mut chunk) {
                Ok(0) => panic!("peer EOF after {} bytes", from_client.len()),
                Ok(read) => from_client.extend_from_slice(&chunk[..read]),
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(2));
                }
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) => panic!("peer read: {error}"),
            }
        }
        assert_eq!(&from_client[..16], b"bind-from-client");

        drop(peer);
        drop(client);
        manager.stop("dynamic-bind");
        manager.drain_events();
        let rebound = TcpListener::bind(("127.0.0.1", port)).expect("SOCKS port released");
        drop(rebound);
    }

    #[test]
    fn socks_udp_associate_gets_the_real_command_not_supported_reply() {
        use std::io::Write;

        let probe = TcpListener::bind(("127.0.0.1", 0)).expect("probe port");
        let port = probe.local_addr().expect("probe addr").port();
        drop(probe);
        let mut manager = TunnelManager::new(Session::new().expect("ssh2 session"));
        manager.start("dynamic-udp", &dynamic_config(port, None));
        manager.drain_events();

        let mut client = socks_client(port);
        client.write_all(&[5, 1, 0]).expect("greeting");
        let mut method = [0u8; 2];
        pump_read_exact(&mut manager, &mut client, &mut method, "method reply");
        assert_eq!(method, [5, 0]);
        // UDP ASSOCIATE 0.0.0.0:53. SSH forwarding has no UDP channel, so the
        // only honest answer is 0x07 (command not supported); nothing is bound
        // or relayed.
        client
            .write_all(&[5, 3, 0, 1, 0, 0, 0, 0, 0, 53])
            .expect("UDP ASSOCIATE request");
        let mut reply = [0u8; 10];
        pump_read_exact(&mut manager, &mut client, &mut reply, "UDP reply");
        assert_eq!(
            reply,
            [5, 7, 0, 1, 0, 0, 0, 0, 0, 0],
            "UDP ASSOCIATE must be answered with command-not-supported, not a fake relay"
        );
        pump_until_eof(&mut manager, &mut client, "UDP client");

        // Unknown command byte: also 0x07, never a silent drop.
        let mut unknown = socks_client(port);
        unknown.write_all(&[5, 1, 0]).expect("greeting");
        pump_read_exact(&mut manager, &mut unknown, &mut method, "method reply 2");
        unknown
            .write_all(&[5, 9, 0, 1, 127, 0, 0, 1, 0, 80])
            .expect("unknown command");
        pump_read_exact(&mut manager, &mut unknown, &mut reply, "unknown reply");
        assert_eq!(reply[1], 0x07);
        pump_until_eof(&mut manager, &mut unknown, "unknown-command client");

        manager.stop("dynamic-udp");
        manager.drain_events();
    }

    /// Real end-to-end proof of the forwarding engine against the external Go
    /// x/crypto/ssh fixture (`%TEMP%\tunnel-20\fx\bin\tunnel-fixture.exe`):
    /// local `-L`, remote `-R` and dynamic SOCKS5 `-D` all carry real TCP bytes
    /// to the fixture's echo target, and Stop releases the ports.
    ///
    /// Ignored by default: requires a running real SSH fixture. Set
    /// `YSHELL_TEST_TUNNEL_FIXTURE_PORT` / `YSHELL_TEST_TUNNEL_FIXTURE_ECHO_PORT` and run
    /// `cargo test --offline -p yshell-ssh --lib -- --ignored real_local_remote_dynamic`.
    #[test]
    #[ignore = "requires the real Go tunnel fixture on YSHELL_TEST_TUNNEL_FIXTURE_PORT / YSHELL_TEST_TUNNEL_FIXTURE_ECHO_PORT"]
    fn real_local_remote_dynamic_forwards_against_go_fixture() {
        use std::io::{Read, Write};
        use std::net::TcpStream;
        use std::time::Instant;

        use crate::auth::AuthMethod;
        use crate::client::SshConnectionConfig;
        use crate::host_key::HostKeyPolicy;
        use crate::real::SshTransport;

        let Ok(port_text) = std::env::var("YSHELL_TEST_TUNNEL_FIXTURE_PORT") else {
            return;
        };
        let port: u16 = port_text.trim().parse().expect("fixture ssh port");
        let echo_port: u16 = std::env::var("YSHELL_TEST_TUNNEL_FIXTURE_ECHO_PORT")
            .expect("fixture echo port")
            .trim()
            .parse()
            .expect("echo port");

        let mut config = SshConnectionConfig::new(
            "127.0.0.1",
            port,
            AuthMethod::Password {
                username: "gpui-test".to_owned(),
                password: "hunter2".to_owned(),
            },
        );
        config.host_key_policy = HostKeyPolicy::AcceptAnyForTesting;
        let transport = SshTransport::connect(&config).expect("connect real Go fixture");
        // Like the SessionWorker: open the shell (puts the shared session in
        // non-blocking mode) and keep polling it while tunnels run.
        let mut shell = transport
            .open_shell(&config.pty)
            .expect("open fixture shell");
        let mut manager = TunnelManager::new(transport.session_handle());

        fn free_port() -> u16 {
            TcpListener::bind(("127.0.0.1", 0))
                .expect("probe free port")
                .local_addr()
                .expect("probe addr")
                .port()
        }
        fn read_until(stream: &mut TcpStream, needle: &[u8]) -> Vec<u8> {
            let mut received = Vec::new();
            let mut buffer = [0u8; 1024];
            loop {
                match stream.read(&mut buffer) {
                    Ok(0) => break,
                    Ok(read) => {
                        received.extend_from_slice(&buffer[..read]);
                        if received
                            .windows(needle.len())
                            .any(|window| window == needle)
                        {
                            break;
                        }
                    }
                    Err(error) => panic!(
                        "read failed while waiting for {:?}: {error}; got {:?}",
                        String::from_utf8_lossy(needle),
                        String::from_utf8_lossy(&received)
                    ),
                }
            }
            received
        }
        fn pump_until<F: Fn() -> bool>(
            manager: &mut TunnelManager,
            shell: &mut Box<dyn crate::channel::ShellSession>,
            deadline: Instant,
            done: F,
            collected: &mut Vec<TunnelStatus>,
            label: &str,
        ) {
            while !done() {
                assert!(
                    Instant::now() < deadline,
                    "{label} timed out; events: {collected:?}"
                );
                manager.tick();
                let _ = shell.poll_output();
                collected.extend(manager.drain_events());
                thread::sleep(Duration::from_millis(3));
            }
        }

        // ---- Local forward (-L) ------------------------------------------
        let local_port = free_port();
        manager.start(
            "local-e2e",
            &TunnelConfig {
                id: String::new(),
                kind: ForwardingKind::Local,
                listen_host: "127.0.0.1".to_owned(),
                listen_port: local_port,
                target_host: "127.0.0.1".to_owned(),
                target_port: echo_port,
                socks5_auth: None,
                auto_start: false,
            },
        );
        let mut collected = manager.drain_events();
        assert_eq!(
            collected.last().map(|event| event.phase),
            Some(TunnelPhase::Listening),
            "local forward must bind for real: {collected:?}"
        );
        let local_client = thread::spawn(move || {
            let mut stream =
                TcpStream::connect(("127.0.0.1", local_port)).expect("connect local forward");
            stream
                .set_read_timeout(Some(Duration::from_secs(10)))
                .expect("read timeout");
            stream
                .write_all(b"local-forward-ping-20")
                .expect("write local ping");
            stream.flush().ok();
            read_until(&mut stream, b"local-forward-ping-20")
        });
        pump_until(
            &mut manager,
            &mut shell,
            Instant::now() + Duration::from_secs(20),
            || local_client.is_finished(),
            &mut collected,
            "local forward",
        );
        let echoed = local_client.join().expect("local client thread");
        assert!(
            echoed
                .windows(21)
                .any(|window| window == b"local-forward-ping-20"),
            "real local forward must return the echo target's bytes; got {:?}",
            String::from_utf8_lossy(&echoed)
        );
        for _ in 0..5 {
            manager.tick();
            collected.extend(manager.drain_events());
            thread::sleep(Duration::from_millis(3));
        }
        assert!(
            collected
                .iter()
                .any(|event| event.phase == TunnelPhase::Active && event.tunnel_id == "local-e2e"),
            "local forward must report Active from a real forwarded connection: {collected:?}"
        );
        manager.stop("local-e2e");
        collected = manager.drain_events();
        assert!(collected
            .iter()
            .any(|event| event.phase == TunnelPhase::Stopped));
        // The local listener is really released after Stop.
        let released = TcpListener::bind(("127.0.0.1", local_port))
            .expect("local forward port must be released after stop");
        drop(released);

        // ---- Dynamic SOCKS5 forward (-D) ---------------------------------
        let dynamic_port = free_port();
        manager.start(
            "dynamic-e2e",
            &TunnelConfig {
                id: String::new(),
                kind: ForwardingKind::Dynamic,
                listen_host: "127.0.0.1".to_owned(),
                listen_port: dynamic_port,
                target_host: String::new(),
                target_port: 0,
                socks5_auth: None,
                auto_start: false,
            },
        );
        let mut collected = manager.drain_events();
        assert_eq!(
            collected.last().map(|event| event.phase),
            Some(TunnelPhase::Listening),
            "dynamic forward must bind for real: {collected:?}"
        );
        let dynamic_client = thread::spawn(move || {
            let mut stream =
                TcpStream::connect(("127.0.0.1", dynamic_port)).expect("connect SOCKS5 forward");
            stream
                .set_read_timeout(Some(Duration::from_secs(10)))
                .expect("read timeout");
            // Greeting: VER=5, NMETHODS=1, NO AUTH.
            stream.write_all(&[5, 1, 0]).expect("write SOCKS5 greeting");
            let mut method_reply = [0u8; 2];
            stream
                .read_exact(&mut method_reply)
                .expect("SOCKS5 method reply");
            assert_eq!(
                method_reply,
                [5, 0],
                "SOCKS5 no-auth method must be selected"
            );
            // CONNECT 127.0.0.1:echo_port.
            let request = [
                5,
                1,
                0,
                1,
                127,
                0,
                0,
                1,
                (echo_port >> 8) as u8,
                (echo_port & 0xff) as u8,
            ];
            stream.write_all(&request).expect("write SOCKS5 CONNECT");
            let mut connect_reply = [0u8; 10];
            stream
                .read_exact(&mut connect_reply)
                .expect("SOCKS5 connect reply");
            assert_eq!(
                &connect_reply[..2],
                &[5, 0],
                "SOCKS5 CONNECT must succeed; reply={connect_reply:?}"
            );
            stream
                .write_all(b"dynamic-forward-ping-20")
                .expect("write dynamic ping");
            read_until(&mut stream, b"dynamic-forward-ping-20")
        });
        pump_until(
            &mut manager,
            &mut shell,
            Instant::now() + Duration::from_secs(20),
            || dynamic_client.is_finished(),
            &mut collected,
            "dynamic SOCKS5 forward",
        );
        let echoed = dynamic_client.join().expect("dynamic client thread");
        assert!(
            echoed
                .windows(23)
                .any(|window| window == b"dynamic-forward-ping-20"),
            "real SOCKS5 forward must return echo bytes; got {:?}",
            String::from_utf8_lossy(&echoed)
        );
        for _ in 0..5 {
            manager.tick();
            collected.extend(manager.drain_events());
            thread::sleep(Duration::from_millis(3));
        }
        assert!(
            collected.iter().any(|event| {
                event.phase == TunnelPhase::Active && event.tunnel_id == "dynamic-e2e"
            }),
            "dynamic forward must report Active: {collected:?}"
        );
        manager.stop("dynamic-e2e");
        manager.drain_events();
        let released = TcpListener::bind(("127.0.0.1", dynamic_port))
            .expect("dynamic forward port must be released after stop");
        drop(released);

        // ---- Remote forward (-R) -----------------------------------------
        let remote_port = free_port();
        manager.start(
            "remote-e2e",
            &TunnelConfig {
                id: String::new(),
                kind: ForwardingKind::Remote,
                listen_host: "127.0.0.1".to_owned(),
                listen_port: remote_port,
                target_host: "127.0.0.1".to_owned(),
                target_port: echo_port,
                socks5_auth: None,
                auto_start: false,
            },
        );
        let mut collected = manager.drain_events();
        let mut remote_listening = false;
        let deadline = Instant::now() + Duration::from_secs(20);
        while !remote_listening {
            assert!(
                Instant::now() < deadline,
                "remote forward never reported Listening: {collected:?}"
            );
            manager.tick();
            let _ = shell.poll_output();
            for event in manager.drain_events() {
                if event.tunnel_id == "remote-e2e" && event.phase == TunnelPhase::Listening {
                    remote_listening = true;
                    assert_eq!(
                        event.bound_address.as_deref(),
                        Some(format!("127.0.0.1:{remote_port}").as_str())
                    );
                }
                collected.push(event);
            }
            thread::sleep(Duration::from_millis(3));
        }
        let remote_client = thread::spawn(move || {
            let mut stream =
                TcpStream::connect(("127.0.0.1", remote_port)).expect("connect remote forward");
            stream
                .set_read_timeout(Some(Duration::from_secs(10)))
                .expect("read timeout");
            stream
                .write_all(b"remote-forward-ping-20")
                .expect("write remote ping");
            stream.flush().ok();
            read_until(&mut stream, b"remote-forward-ping-20")
        });
        pump_until(
            &mut manager,
            &mut shell,
            Instant::now() + Duration::from_secs(20),
            || remote_client.is_finished(),
            &mut collected,
            "remote forward",
        );
        let echoed = remote_client.join().expect("remote client thread");
        assert!(
            echoed
                .windows(22)
                .any(|window| window == b"remote-forward-ping-20"),
            "real remote forward must return echo target bytes; got {:?}",
            String::from_utf8_lossy(&echoed)
        );
        for _ in 0..5 {
            manager.tick();
            collected.extend(manager.drain_events());
            thread::sleep(Duration::from_millis(3));
        }
        assert!(
            collected
                .iter()
                .any(|event| event.phase == TunnelPhase::Active && event.tunnel_id == "remote-e2e"),
            "remote forward must report Active: {collected:?}"
        );
        manager.stop("remote-e2e");
        collected = manager.drain_events();
        assert!(collected
            .iter()
            .any(|event| event.phase == TunnelPhase::Stopped));
        // The server-side listener is released by the real cancel-tcpip-forward.
        let mut released_remote = false;
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            manager.tick();
            let _ = shell.poll_output();
            if TcpListener::bind(("127.0.0.1", remote_port)).is_ok() {
                released_remote = true;
                break;
            }
            thread::sleep(Duration::from_millis(20));
        }
        assert!(
            released_remote,
            "remote forward port {remote_port} must be released after stop"
        );

        // ---- Cleanup / close ---------------------------------------------
        manager.shutdown();
        let _ = shell.disconnect();
        transport.close();
    }
}
