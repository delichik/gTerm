//! SessionWorker IPC: Host ↔ out-of-process SSH/PTY worker.
//!
//! Protocol: newline-delimited JSON over loopback TCP. Host binds, spawns
//! `--session-worker`, accepts one connection, then drives Connect / Input /
//! Resize / Disconnect while the worker owns the live SSH session.

use std::collections::{BTreeMap, HashMap};
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine as _;
use serde::{Deserialize, Serialize};
use yshell_ssh::{
    with_connection_stage_hook, AuthMethod, AuthMethods, AuthProblemKind, ChannelKind,
    ForwardingKind, HostKeyFingerprint, HostKeyPolicy, HostKeyProblem,
    KeyboardInteractiveChallenge, KeyboardInteractivePrompter, KeyboardInteractiveResponse,
    KnownHostId, KnownHosts, Prompt, ProxyConfig, PtyConfig, PtySize, ShellSession,
    SshConnectionConfig, SshError, SshErrorKind, SshTransport, TunnelConfig, TunnelManager,
    TunnelStatus,
};

use crate::error::{AppError, AppResult};

use super::liveness::current_pid;

const CONNECT_ACCEPT_TIMEOUT: Duration = Duration::from_secs(15);
const CONNECT_HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(120);

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum HostToWorker {
    Connect {
        config: Box<WireSshConfig>,
        open_shell: bool,
        /// Answer a configured `keyboard-interactive` auth live through
        /// `WorkerToHost::KeyboardChallenge` / `HostToWorker::KeyboardAnswer`
        /// instead of the single-secret prompter.
        #[serde(default)]
        interactive_keyboard: bool,
    },
    Input {
        data_b64: String,
    },
    Resize {
        columns: u16,
        rows: u16,
        pixel_width: u16,
        pixel_height: u16,
    },
    Disconnect,
    /// The user's answers for the pending server challenge round.
    KeyboardAnswer {
        challenge_id: u64,
        answers: Vec<String>,
        #[serde(default)]
        cancelled: bool,
    },
    /// Start one configured SSH port forward on the live worker's session
    /// (`local` / `remote` / `dynamic`). The worker binds/listens for real and
    /// answers with [`WorkerToHost::TunnelStatus`].
    TunnelStart {
        tunnel_id: String,
        /// `local` / `remote` / `dynamic`.
        kind: String,
        listen_host: String,
        listen_port: u16,
        target_host: String,
        target_port: u16,
        /// Dynamic only: RFC 1929 SOCKS5 credentials. Absent = no-auth.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        socks5_username: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        socks5_password: Option<String>,
    },
    /// Stop one running forward and release its listener / remote bind.
    TunnelStop {
        tunnel_id: String,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum WorkerToHost {
    Progress {
        stage: String,
    },
    Connected,
    Output {
        data_b64: String,
    },
    Failed {
        message: String,
        stage: Option<String>,
        kind: Option<String>,
        /// Host-key details (presented/expected fingerprint) so the Host can
        /// raise the trust / changed-key prompt for an out-of-process worker.
        /// Dropping them turns "unknown host key" into a bare failure with no
        /// way to trust the key (the connection just errors out).
        ///
        /// Boxed: `Failed` is the largest variant and the wire payload is rare,
        /// so indirection keeps every queued `WorkerToHost` small.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        host_key: Option<Box<WireHostKeyProblem>>,
        /// Authentication classification + server method list, so the Host can
        /// open the auth prompt instead of showing a dead-end error.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        auth: Option<Box<WireAuthContext>>,
    },
    Exited {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<String>,
    },
    /// One real `SSH_MSG_USERAUTH_INFO_REQUEST` round from the SSH server,
    /// emitted while the worker's authentication call is blocked inside the
    /// keyboard-interactive prompter. The Host must answer with
    /// `HostToWorker::KeyboardAnswer { challenge_id, .. }`.
    KeyboardChallenge {
        challenge_id: u64,
        name: String,
        instruction: String,
        prompts: Vec<WireKeyboardPrompt>,
    },
    /// Lifecycle of one real tunnel started through
    /// [`HostToWorker::TunnelStart`]. `state` is `starting` / `listening` /
    /// `active` / `failed` / `stopped`; `bound_address` is the real local bind
    /// address or the server-assigned remote bind address; `message` carries
    /// the real error text for `failed`.
    TunnelStatus {
        tunnel_id: String,
        state: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bound_address: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        message: Option<String>,
    },
}

/// One prompt of a live keyboard-interactive round over the worker wire.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WireKeyboardPrompt {
    pub text: String,
    pub echo: bool,
}

impl WireKeyboardPrompt {
    fn from_prompt(prompt: &Prompt) -> Self {
        Self {
            text: prompt.text.clone(),
            echo: prompt.echo,
        }
    }

    fn into_prompt(self) -> Prompt {
        Prompt::new(self.text, self.echo)
    }
}

/// Host-key failure details carried from the worker to the Host.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WireHostKeyProblem {
    pub host: String,
    pub port: u16,
    pub presented_algorithm: String,
    pub presented_fingerprint: String,
    /// `Some` = the stored key changed; `None` = first trust.
    pub expected_algorithm: Option<String>,
    pub expected_fingerprint: Option<String>,
}

/// Authentication failure details carried from the worker to the Host.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WireAuthContext {
    /// [`yshell_ssh::AuthProblemKind::label`] value.
    pub problem: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub methods: Option<WireAuthMethods>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct WireAuthMethods {
    pub password: bool,
    pub publickey: bool,
    pub keyboard_interactive: bool,
    pub agent: bool,
}

impl From<&HostKeyProblem> for WireHostKeyProblem {
    fn from(problem: &HostKeyProblem) -> Self {
        match problem {
            HostKeyProblem::Unknown {
                host,
                port,
                presented,
            } => Self {
                host: host.clone(),
                port: *port,
                presented_algorithm: presented.algorithm.clone(),
                presented_fingerprint: presented.fingerprint.clone(),
                expected_algorithm: None,
                expected_fingerprint: None,
            },
            HostKeyProblem::Changed {
                host,
                port,
                presented,
                expected,
            } => Self {
                host: host.clone(),
                port: *port,
                presented_algorithm: presented.algorithm.clone(),
                presented_fingerprint: presented.fingerprint.clone(),
                expected_algorithm: Some(expected.algorithm.clone()),
                expected_fingerprint: Some(expected.fingerprint.clone()),
            },
        }
    }
}

impl WireHostKeyProblem {
    fn into_problem(self) -> HostKeyProblem {
        let presented = HostKeyFingerprint {
            algorithm: self.presented_algorithm,
            fingerprint: self.presented_fingerprint,
        };
        match (self.expected_algorithm, self.expected_fingerprint) {
            (Some(algorithm), Some(fingerprint)) => HostKeyProblem::Changed {
                host: self.host,
                port: self.port,
                presented,
                expected: HostKeyFingerprint {
                    algorithm,
                    fingerprint,
                },
            },
            _ => HostKeyProblem::Unknown {
                host: self.host,
                port: self.port,
                presented,
            },
        }
    }
}

impl From<&AuthMethods> for WireAuthMethods {
    fn from(methods: &AuthMethods) -> Self {
        Self {
            password: methods.password,
            publickey: methods.publickey,
            keyboard_interactive: methods.keyboard_interactive,
            agent: methods.agent,
        }
    }
}

impl From<WireAuthMethods> for AuthMethods {
    fn from(methods: WireAuthMethods) -> Self {
        Self {
            password: methods.password,
            publickey: methods.publickey,
            keyboard_interactive: methods.keyboard_interactive,
            agent: methods.agent,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WireSshConfig {
    pub host: String,
    pub port: u16,
    pub auth: WireAuth,
    pub host_key_policy: WireHostKeyPolicy,
    pub known_hosts: Vec<WireKnownHost>,
    pub proxy: WireProxy,
    pub pty: WirePty,
    pub tunnels: Vec<WireTunnel>,
    pub connect_timeout_ms: u64,
    /// Ordered per-category SSH algorithm allowlists. Defaults to the modern
    /// policy when absent, so older Host/worker messages keep decoding.
    #[serde(default)]
    pub algorithms: yshell_ssh::SshAlgorithmPolicy,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum WireAuth {
    Password {
        username: String,
        password: String,
    },
    PrivateKey {
        username: String,
        key_path: String,
        passphrase: Option<String>,
    },
    Agent {
        username: String,
    },
    KeyboardInteractive {
        username: String,
        secret: String,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WireHostKeyPolicy {
    Strict,
    TrustOnFirstUse,
    AcceptAnyForTesting,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WireKnownHost {
    pub host: String,
    pub port: u16,
    pub algorithm: String,
    pub fingerprint: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum WireProxy {
    None,
    Socks4 {
        address: String,
        username: Option<String>,
    },
    Socks4a {
        address: String,
        username: Option<String>,
    },
    Socks5 {
        address: String,
        username: Option<String>,
        password: Option<String>,
        resolve_dns_by_proxy: bool,
    },
    HttpConnect {
        address: String,
        username: Option<String>,
        password: Option<String>,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WirePty {
    pub term: String,
    pub columns: u16,
    pub rows: u16,
    pub pixel_width: u16,
    pub pixel_height: u16,
    pub modes: Vec<(String, u32)>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WireTunnel {
    pub id: String,
    pub kind: WireForwardingKind,
    pub listen_host: String,
    pub listen_port: u16,
    pub target_host: String,
    pub target_port: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub socks5_username: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub socks5_password: Option<String>,
    #[serde(default)]
    pub auto_start: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WireForwardingKind {
    Local,
    Remote,
    Dynamic,
}

impl From<&SshConnectionConfig> for WireSshConfig {
    fn from(config: &SshConnectionConfig) -> Self {
        Self {
            host: config.host.clone(),
            port: config.port,
            auth: WireAuth::from(&config.auth),
            host_key_policy: WireHostKeyPolicy::from(&config.host_key_policy),
            known_hosts: config
                .known_hosts
                .snapshot()
                .into_iter()
                .map(|(id, fp)| WireKnownHost {
                    host: id.host,
                    port: id.port,
                    algorithm: fp.algorithm,
                    fingerprint: fp.fingerprint,
                })
                .collect(),
            proxy: WireProxy::from(&config.proxy),
            pty: WirePty {
                term: config.pty.term.clone(),
                columns: config.pty.size.columns,
                rows: config.pty.size.rows,
                pixel_width: config.pty.size.pixel_width,
                pixel_height: config.pty.size.pixel_height,
                modes: config.pty.modes.clone(),
            },
            tunnels: config
                .tunnels
                .iter()
                .map(|tunnel| WireTunnel {
                    id: tunnel.id.clone(),
                    kind: match tunnel.kind {
                        ForwardingKind::Local => WireForwardingKind::Local,
                        ForwardingKind::Remote => WireForwardingKind::Remote,
                        ForwardingKind::Dynamic => WireForwardingKind::Dynamic,
                    },
                    listen_host: tunnel.listen_host.clone(),
                    listen_port: tunnel.listen_port,
                    target_host: tunnel.target_host.clone(),
                    target_port: tunnel.target_port,
                    socks5_username: tunnel
                        .socks5_auth
                        .as_ref()
                        .map(|auth| auth.username.clone()),
                    socks5_password: tunnel
                        .socks5_auth
                        .as_ref()
                        .map(|auth| auth.password.clone()),
                    auto_start: tunnel.auto_start,
                })
                .collect(),
            connect_timeout_ms: u64::try_from(config.connect_timeout.as_millis())
                .unwrap_or(u64::MAX),
            algorithms: config.algorithms.clone(),
        }
    }
}

impl From<&AuthMethod> for WireAuth {
    fn from(auth: &AuthMethod) -> Self {
        match auth {
            AuthMethod::Password { username, password } => Self::Password {
                username: username.clone(),
                password: password.clone(),
            },
            AuthMethod::PrivateKey {
                username,
                key_path,
                passphrase,
            } => Self::PrivateKey {
                username: username.clone(),
                key_path: key_path.clone(),
                passphrase: passphrase.clone(),
            },
            AuthMethod::Agent { username } => Self::Agent {
                username: username.clone(),
            },
            AuthMethod::KeyboardInteractive { username, secret } => Self::KeyboardInteractive {
                username: username.clone(),
                secret: secret.clone(),
            },
        }
    }
}

impl From<&HostKeyPolicy> for WireHostKeyPolicy {
    fn from(policy: &HostKeyPolicy) -> Self {
        match policy {
            HostKeyPolicy::Strict => Self::Strict,
            HostKeyPolicy::TrustOnFirstUse => Self::TrustOnFirstUse,
            HostKeyPolicy::AcceptAnyForTesting => Self::AcceptAnyForTesting,
        }
    }
}

impl From<&ProxyConfig> for WireProxy {
    fn from(proxy: &ProxyConfig) -> Self {
        match proxy {
            ProxyConfig::None => Self::None,
            ProxyConfig::Socks4 { address, username } => Self::Socks4 {
                address: address.clone(),
                username: username.clone(),
            },
            ProxyConfig::Socks4a { address, username } => Self::Socks4a {
                address: address.clone(),
                username: username.clone(),
            },
            ProxyConfig::Socks5 {
                address,
                username,
                password,
                resolve_dns_by_proxy,
            } => Self::Socks5 {
                address: address.clone(),
                username: username.clone(),
                password: password.clone(),
                resolve_dns_by_proxy: *resolve_dns_by_proxy,
            },
            ProxyConfig::HttpConnect {
                address,
                username,
                password,
            } => Self::HttpConnect {
                address: address.clone(),
                username: username.clone(),
                password: password.clone(),
            },
        }
    }
}

impl WireSshConfig {
    pub fn into_ssh(self) -> SshConnectionConfig {
        let mut config = SshConnectionConfig::new(self.host, self.port, self.auth.into_auth());
        config.host_key_policy = match self.host_key_policy {
            WireHostKeyPolicy::Strict => HostKeyPolicy::Strict,
            WireHostKeyPolicy::TrustOnFirstUse => HostKeyPolicy::TrustOnFirstUse,
            WireHostKeyPolicy::AcceptAnyForTesting => HostKeyPolicy::AcceptAnyForTesting,
        };
        let mut entries = BTreeMap::new();
        for entry in self.known_hosts {
            entries.insert(
                KnownHostId::new(&entry.host, entry.port, &entry.algorithm),
                HostKeyFingerprint {
                    algorithm: entry.algorithm,
                    fingerprint: entry.fingerprint,
                },
            );
        }
        config.known_hosts = KnownHosts::from_snapshot(entries);
        config.proxy = self.proxy.into_proxy();
        config.pty = PtyConfig {
            term: self.pty.term,
            size: PtySize {
                columns: self.pty.columns,
                rows: self.pty.rows,
                pixel_width: self.pty.pixel_width,
                pixel_height: self.pty.pixel_height,
            },
            modes: self.pty.modes,
        };
        config.tunnels = self
            .tunnels
            .into_iter()
            .map(|tunnel| TunnelConfig {
                id: tunnel.id,
                kind: match tunnel.kind {
                    WireForwardingKind::Local => ForwardingKind::Local,
                    WireForwardingKind::Remote => ForwardingKind::Remote,
                    WireForwardingKind::Dynamic => ForwardingKind::Dynamic,
                },
                listen_host: tunnel.listen_host,
                listen_port: tunnel.listen_port,
                target_host: tunnel.target_host,
                target_port: tunnel.target_port,
                socks5_auth: tunnel
                    .socks5_username
                    .map(|username| yshell_ssh::Socks5Auth {
                        username,
                        password: tunnel.socks5_password.unwrap_or_default(),
                    }),
                auto_start: tunnel.auto_start,
            })
            .collect();
        config.connect_timeout = Duration::from_millis(self.connect_timeout_ms);
        config.algorithms = self.algorithms;
        config
    }
}

impl WireAuth {
    fn into_auth(self) -> AuthMethod {
        match self {
            Self::Password { username, password } => AuthMethod::Password { username, password },
            Self::PrivateKey {
                username,
                key_path,
                passphrase,
            } => AuthMethod::PrivateKey {
                username,
                key_path,
                passphrase,
            },
            Self::Agent { username } => AuthMethod::Agent { username },
            Self::KeyboardInteractive { username, secret } => {
                AuthMethod::KeyboardInteractive { username, secret }
            }
        }
    }
}

impl WireProxy {
    fn into_proxy(self) -> ProxyConfig {
        match self {
            Self::None => ProxyConfig::None,
            Self::Socks4 { address, username } => ProxyConfig::Socks4 { address, username },
            Self::Socks4a { address, username } => ProxyConfig::Socks4a { address, username },
            Self::Socks5 {
                address,
                username,
                password,
                resolve_dns_by_proxy,
            } => ProxyConfig::Socks5 {
                address,
                username,
                password,
                resolve_dns_by_proxy,
            },
            Self::HttpConnect {
                address,
                username,
                password,
            } => ProxyConfig::HttpConnect {
                address,
                username,
                password,
            },
        }
    }
}

/// Owned child returned to Host for Job / run-state tracking.
#[derive(Debug)]
pub struct SessionWorkerChild {
    pub session_id: String,
    pub pid: u32,
    pub child: Child,
}

const UNEXPECTED_WORKER_EXIT_REASON: &str =
    "The session worker exited unexpectedly; the connection was dropped.";

#[derive(Debug, Clone, PartialEq, Eq)]
enum WorkerExitState {
    Running,
    CleanExit,
    Failed(String),
    UnexpectedEof,
}

/// Host-side shell that proxies I/O to a SessionWorker process.
pub struct WorkerShellSession {
    connected: Arc<AtomicBool>,
    disconnect_requested: Arc<AtomicBool>,
    /// Shared with [`WorkerTunnelHandle`]: the shell and tunnel commands write
    /// whole NDJSON lines on the same worker socket, serialized by this lock.
    writer: Arc<Mutex<TcpStream>>,
    output_rx: Mutex<Receiver<Vec<u8>>>,
    exit_state: Arc<(Mutex<WorkerExitState>, Condvar)>,
}

/// Host-side control handle for real SSH forwarding on one live SessionWorker.
///
/// Cloneable and `Send`: the Host runtime keeps it per session to send
/// `TunnelStart` / `TunnelStop` commands over the worker IPC socket, while
/// status events come back through the connect-job message channel.
#[derive(Clone)]
pub struct WorkerTunnelHandle {
    writer: Arc<Mutex<TcpStream>>,
    connected: Arc<AtomicBool>,
}

impl std::fmt::Debug for WorkerTunnelHandle {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("WorkerTunnelHandle")
            .field("alive", &self.is_alive())
            .finish()
    }
}

impl WorkerTunnelHandle {
    /// Whether the worker connection is still up. A dead worker means every
    /// tunnel it hosted is gone (listeners released by process exit).
    #[must_use]
    pub fn is_alive(&self) -> bool {
        self.connected.load(Ordering::SeqCst)
    }

    /// Ask the worker to bind/listen for one configured forward. Returns the
    /// IPC write result; the real lifecycle arrives later as status events.
    pub fn start(&self, config: &TunnelConfig) -> Result<(), String> {
        let kind = match config.kind {
            ForwardingKind::Local => "local",
            ForwardingKind::Remote => "remote",
            ForwardingKind::Dynamic => "dynamic",
        };
        self.send(&HostToWorker::TunnelStart {
            tunnel_id: config.id.clone(),
            kind: kind.to_owned(),
            listen_host: config.listen_host.clone(),
            listen_port: config.listen_port,
            target_host: config.target_host.clone(),
            target_port: config.target_port,
            socks5_username: config
                .socks5_auth
                .as_ref()
                .map(|auth| auth.username.clone()),
            socks5_password: config
                .socks5_auth
                .as_ref()
                .map(|auth| auth.password.clone()),
        })
    }

    /// Ask the worker to stop one tunnel and release its listener.
    pub fn stop(&self, tunnel_id: &str) -> Result<(), String> {
        self.send(&HostToWorker::TunnelStop {
            tunnel_id: tunnel_id.to_owned(),
        })
    }

    fn send(&self, message: &HostToWorker) -> Result<(), String> {
        if !self.is_alive() {
            return Err("the session worker is no longer connected".to_owned());
        }
        let mut writer = self
            .writer
            .lock()
            .map_err(|_| "session worker IPC write lock poisoned".to_owned())?;
        write_msg(&mut *writer, message).map_err(|error| error.to_string())
    }
}

/// Host-side control handle for a real **in-process** forwarder.
///
/// In-process SSH connections (SFTP-only tabs, and the `YSHELL_INPROCESS_SSH`
/// debug path) have no SessionWorker process. The Host runs the very same
/// [`TunnelManager`] on a dedicated `yshell-host-tunnels` thread over its
/// **own** authenticated SSH connection opened from the session's effective
/// config (host/port/auth/host-key policy/known hosts). A separate connection
/// is deliberate: SFTP operations switch the SFTP `SshTransport` to blocking
/// mode, which cannot be shared with the tunnel engine's non-blocking pump.
/// Password prompts resolved into `runtime.ssh_config` are reused; an
/// interactive keyboard-interactive session whose secret was never retained
/// cannot authenticate this second connection and gets an honest `failed`
/// status (see the live/KEY boundary in REPORT.md).
/// Commands go through a channel; real lifecycle events are sent as
/// [`crate::connect_jobs::ConnectJobMessage::TunnelStatus`] on the existing
/// connect-job message channel, so the normal Host tick updates tunnel rows
/// exactly like worker events. Nothing is faked: if the tunnel connection
/// cannot be opened, queued `Start` commands receive a real `failed` status
/// carrying the connection error.
#[derive(Clone)]
pub(crate) struct InProcessTunnelHandle {
    commands: Arc<Mutex<Sender<WorkerTunnelCommand>>>,
    alive: Arc<AtomicBool>,
}

impl std::fmt::Debug for InProcessTunnelHandle {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("InProcessTunnelHandle")
            .field("alive", &self.is_alive())
            .finish()
    }
}

impl InProcessTunnelHandle {
    pub(crate) fn is_alive(&self) -> bool {
        self.alive.load(Ordering::SeqCst)
    }

    pub(crate) fn start(&self, config: &TunnelConfig) -> Result<(), String> {
        self.send(WorkerTunnelCommand::Start {
            tunnel_id: config.id.clone(),
            config: config.clone(),
        })
    }

    pub(crate) fn stop(&self, tunnel_id: &str) -> Result<(), String> {
        self.send(WorkerTunnelCommand::Stop {
            tunnel_id: tunnel_id.to_owned(),
        })
    }

    fn send(&self, command: WorkerTunnelCommand) -> Result<(), String> {
        if !self.is_alive() {
            return Err("the in-process tunnel forwarder is no longer running".to_owned());
        }
        let sender = self
            .commands
            .lock()
            .map_err(|_| "in-process tunnel command lock poisoned".to_owned())?;
        sender
            .send(command)
            .map_err(|_| "the in-process tunnel forwarder is no longer running".to_owned())
    }
}

/// Spawns the Host-local real forwarder for an in-process SSH session.
///
/// The thread opens its **own** authenticated SSH connection with the same
/// effective session config (`ssh_config`: host/port/auth/host-key policy/known
/// hosts). A separate connection is required because SFTP operations switch
/// their `SshTransport` session to blocking mode, which cannot be shared with
/// the tunnel engine's non-blocking pump. If that connection cannot be opened,
/// queued `Start` commands get a real `failed` status with the connection
/// error; nothing is reported as listening.
pub(crate) fn spawn_in_process_tunnel_thread(
    ssh_config: SshConnectionConfig,
    session_key: String,
    events: Sender<crate::connect_jobs::ConnectJobMessage>,
    plugin_hub: Option<crate::host::plugins::PluginHost>,
) -> InProcessTunnelHandle {
    let (command_tx, command_rx) = mpsc::channel::<WorkerTunnelCommand>();
    let alive = Arc::new(AtomicBool::new(true));
    let thread_alive = Arc::clone(&alive);
    let spawned = thread::Builder::new()
        .name("yshell-host-tunnels".into())
        .spawn(move || {
            // Plugin-backed auth/proxy is resolved on this background thread;
            // the lease stays alive for the lifetime of the tunnel connection.
            let cancel = AtomicBool::new(false);
            let (transport, _proxy_lease) = match crate::connect_jobs::connect_transport(
                &ssh_config,
                plugin_hub.as_ref(),
                false,
                None,
                &cancel,
            ) {
                Ok(connection) => connection,
                Err(error) => {
                    let detail = format!(
                        "could not open the session's tunnel connection: {error}"
                    );
                    tracing::warn!(session = %session_key, %detail, "in-process tunnel connection failed");
                    while let Ok(command) = command_rx.recv() {
                        let reply = match command {
                            WorkerTunnelCommand::Start { tunnel_id, .. } => {
                                Some((tunnel_id, "failed", Some(detail.clone())))
                            }
                            WorkerTunnelCommand::Stop { tunnel_id } => {
                                Some((tunnel_id, "stopped", None))
                            }
                            WorkerTunnelCommand::Shutdown => None,
                        };
                        if let Some((tunnel_id, state, message)) = reply {
                            let _ = events.send(
                                crate::connect_jobs::ConnectJobMessage::TunnelStatus {
                                    session_key: session_key.clone(),
                                    tunnel_id,
                                    state: state.to_owned(),
                                    bound_address: None,
                                    message,
                                },
                            );
                        } else {
                            break;
                        }
                    }
                    thread_alive.store(false, Ordering::SeqCst);
                    return;
                }
            };
            // `TunnelManager` requires a non-blocking session: it pumps bytes
            // with WouldBlock and keeps a libssh2 forward-listen request in
            // flight across ticks. `SshTransport::connect` leaves libssh2 in
            // its default blocking mode (only `open_shell` switches to
            // non-blocking), so switch this dedicated tunnel connection here
            // and drop the connect timeout, exactly like the shell path does.
            let session = transport.session_handle();
            session.set_blocking(false);
            session.set_timeout(0);
            let mut manager = TunnelManager::new(session);
            let mut running = true;
            while running {
                match command_rx.recv_timeout(Duration::from_millis(3)) {
                    Ok(command) => running = apply_tunnel_command(&mut manager, command),
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                    Err(mpsc::RecvTimeoutError::Disconnected) => {
                        manager.shutdown();
                        running = false;
                    }
                }
                manager.tick();
                let pending = manager.drain_events();
                if !pending.is_empty()
                    && send_in_process_tunnel_events(&session_key, &events, pending).is_err()
                {
                    manager.shutdown();
                    break;
                }
            }
            // Flush the shutdown `Stopped` events before the thread exits.
            let pending = manager.drain_events();
            if !pending.is_empty() {
                let _ = send_in_process_tunnel_events(&session_key, &events, pending);
            }
            transport.close();
            thread_alive.store(false, Ordering::SeqCst);
        });
    if let Err(error) = spawned {
        tracing::error!(%error, "could not spawn the in-process tunnel thread");
        alive.store(false, Ordering::SeqCst);
    }
    InProcessTunnelHandle {
        commands: Arc::new(Mutex::new(command_tx)),
        alive,
    }
}

/// Applies one forwarder command; returns `false` when the manager should stop.
fn apply_tunnel_command(manager: &mut TunnelManager, command: WorkerTunnelCommand) -> bool {
    match command {
        WorkerTunnelCommand::Start { tunnel_id, config } => {
            manager.start(&tunnel_id, &config);
            true
        }
        WorkerTunnelCommand::Stop { tunnel_id } => {
            manager.stop(&tunnel_id);
            true
        }
        WorkerTunnelCommand::Shutdown => {
            manager.shutdown();
            false
        }
    }
}

fn send_in_process_tunnel_events(
    session_key: &str,
    events: &Sender<crate::connect_jobs::ConnectJobMessage>,
    pending: Vec<TunnelStatus>,
) -> AppResult<()> {
    for event in pending {
        events
            .send(crate::connect_jobs::ConnectJobMessage::TunnelStatus {
                session_key: session_key.to_owned(),
                tunnel_id: event.tunnel_id,
                state: event.phase.as_str().to_owned(),
                bound_address: event.bound_address,
                message: event.message,
            })
            .map_err(|_| AppError::new("connect job message channel closed"))?;
    }
    Ok(())
}

impl std::fmt::Debug for WorkerShellSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WorkerShellSession")
            .field("connected", &self.connected.load(Ordering::SeqCst))
            .finish()
    }
}

impl ShellSession for WorkerShellSession {
    fn kind(&self) -> ChannelKind {
        ChannelKind::Shell
    }

    fn is_connected(&self) -> bool {
        self.connected.load(Ordering::SeqCst)
    }

    fn poll_output(&mut self) -> Result<Vec<u8>, SshError> {
        let rx = self
            .output_rx
            .lock()
            .map_err(|_| SshError::new(SshErrorKind::Channel, "worker output lock poisoned"))?;
        let mut out = Vec::new();
        while let Ok(chunk) = rx.try_recv() {
            out.extend_from_slice(&chunk);
        }
        if out.is_empty() && !self.connected.load(Ordering::SeqCst) {
            // Drain finished; surface disconnect as empty poll (caller checks is_connected).
        }
        Ok(out)
    }

    fn write_input(&mut self, bytes: &[u8]) -> Result<(), SshError> {
        if !self.connected.load(Ordering::SeqCst) {
            return Err(SshError::new(
                SshErrorKind::Channel,
                "session worker disconnected",
            ));
        }
        let mut writer = self
            .writer
            .lock()
            .map_err(|_| SshError::new(SshErrorKind::Channel, "worker write lock poisoned"))?;
        write_msg(
            &mut *writer,
            &HostToWorker::Input {
                data_b64: B64.encode(bytes),
            },
        )
        .map_err(|error| SshError::new(SshErrorKind::Channel, error.to_string()))
    }

    fn resize_pty(&mut self, size: PtySize) -> Result<(), SshError> {
        if !self.connected.load(Ordering::SeqCst) {
            return Err(SshError::new(
                SshErrorKind::Channel,
                "session worker disconnected",
            ));
        }
        let mut writer = self
            .writer
            .lock()
            .map_err(|_| SshError::new(SshErrorKind::Channel, "worker write lock poisoned"))?;
        write_msg(
            &mut *writer,
            &HostToWorker::Resize {
                columns: size.columns,
                rows: size.rows,
                pixel_width: size.pixel_width,
                pixel_height: size.pixel_height,
            },
        )
        .map_err(|error| SshError::new(SshErrorKind::Channel, error.to_string()))
    }

    fn disconnect(&mut self) -> Result<(), SshError> {
        self.disconnect_requested.store(true, Ordering::SeqCst);
        self.connected.store(false, Ordering::SeqCst);
        if let Ok(mut writer) = self.writer.lock() {
            let _ = write_msg(&mut *writer, &HostToWorker::Disconnect);
        }
        Ok(())
    }

    fn disconnect_reason(&self) -> Option<String> {
        let Ok(guard) = self.exit_state.0.lock() else {
            return None;
        };
        match &*guard {
            WorkerExitState::Failed(reason) => Some(reason.clone()),
            WorkerExitState::UnexpectedEof => Some(UNEXPECTED_WORKER_EXIT_REASON.to_owned()),
            WorkerExitState::Running | WorkerExitState::CleanExit => None,
        }
    }

    fn wait_for_exit_drain(&self, timeout: Duration) {
        if let Ok(guard) = self.exit_state.0.lock() {
            let _ = self
                .exit_state
                .1
                .wait_timeout_while(guard, timeout, |state| *state == WorkerExitState::Running);
        }
    }
}

impl Drop for WorkerShellSession {
    fn drop(&mut self) {
        let _ = self.disconnect();
    }
}

/// Progress callback used while the worker is connecting.
pub type ProgressFn = Box<dyn FnMut(String) + Send>;

/// Relays one live keyboard-interactive server challenge to the Host UI thread
/// and blocks until it returns the user's answers (or cancel). Used by
/// [`connect_via_session_worker`] while the SessionWorker is blocked inside the
/// SSH server's `SSH_MSG_USERAUTH_INFO_REQUEST`.
pub type KeyboardRelayFn<'a> =
    &'a mut dyn FnMut(u64, &KeyboardInteractiveChallenge) -> KeyboardInteractiveResponse;

/// Spawn a SessionWorker, drive Connect, return a live [`WorkerShellSession`].
#[allow(clippy::too_many_arguments)]
pub fn connect_via_session_worker(
    config_dir: &Path,
    session_id: &str,
    generation: u64,
    ssh_config: &SshConnectionConfig,
    open_shell: bool,
    interactive_keyboard: bool,
    cancel: &AtomicBool,
    mut on_progress: ProgressFn,
    mut on_keyboard: Option<KeyboardRelayFn<'_>>,
    // Forward real tunnel status events to the Host's connect-job message
    // channel (drained by the existing Host tick), so the runtime updates
    // tunnel rows without any new polling hook.
    tunnel_events: Option<Sender<crate::connect_jobs::ConnectJobMessage>>,
) -> Result<(WorkerShellSession, SessionWorkerChild, WorkerTunnelHandle), SshError> {
    if ssh_config.uses_plugin_provider() {
        return Err(SshError::configuration(
            "plugin key/proxy connections must run in-process on the Host; the session worker has no plugin channel",
        ));
    }
    if !open_shell {
        return Err(SshError::configuration(
            "session worker requires open_shell (SFTP-only stays in-process)",
        ));
    }
    tracing::info!(
        session_id,
        host = %ssh_config.host,
        port = ssh_config.port,
        username = %ssh_config.username(),
        "starting out-of-process SSH connect"
    );

    let listener = TcpListener::bind(("127.0.0.1", 0)).map_err(|error| {
        SshError::new(
            SshErrorKind::Configuration,
            format!("cannot bind session-worker ipc: {error}"),
        )
    })?;
    let port = listener
        .local_addr()
        .map_err(|error| {
            SshError::new(
                SshErrorKind::Configuration,
                format!("session-worker ipc local_addr: {error}"),
            )
        })?
        .port();
    let token = format!(
        "sw-{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0)
    );

    let child = spawn_worker_process(config_dir, session_id, generation, port, &token)?;
    let pid = child.id();
    tracing::info!(
        session_id,
        worker_pid = pid,
        generation,
        "spawned session worker"
    );
    let worker_child = SessionWorkerChild {
        session_id: session_id.to_owned(),
        pid,
        child,
    };

    listener
        .set_nonblocking(true)
        .map_err(|error| SshError::new(SshErrorKind::Configuration, error.to_string()))?;

    let deadline = Instant::now() + CONNECT_ACCEPT_TIMEOUT;
    let stream = loop {
        if cancel.load(Ordering::SeqCst) {
            terminate_child_pid(pid);
            return Err(SshError::new(SshErrorKind::Timeout, "connect cancelled"));
        }
        match listener.accept() {
            Ok((stream, _)) => break stream,
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                if Instant::now() >= deadline {
                    terminate_child_pid(pid);
                    return Err(SshError::new(
                        SshErrorKind::Configuration,
                        "timed out waiting for session worker to connect",
                    ));
                }
                thread::sleep(Duration::from_millis(20));
            }
            Err(error) => {
                terminate_child_pid(pid);
                return Err(SshError::new(
                    SshErrorKind::Configuration,
                    format!("session worker accept failed: {error}"),
                ));
            }
        }
    };

    stream
        .set_nodelay(true)
        .map_err(|error| SshError::new(SshErrorKind::Configuration, error.to_string()))?;
    stream
        .set_read_timeout(Some(Duration::from_millis(500)))
        .map_err(|error| SshError::new(SshErrorKind::Configuration, error.to_string()))?;
    stream
        .set_write_timeout(Some(Duration::from_secs(30)))
        .map_err(|error| SshError::new(SshErrorKind::Configuration, error.to_string()))?;
    tracing::debug!(
        session_id,
        worker_pid = pid,
        "session worker connected to the Host IPC"
    );

    let mut reader = BufReader::new(
        stream
            .try_clone()
            .map_err(|error| SshError::new(SshErrorKind::Configuration, error.to_string()))?,
    );
    let mut writer = stream;

    // Auth line from worker.
    let mut auth = String::new();
    if let Err(error) = read_line_deadline(
        &mut reader,
        &mut auth,
        Instant::now() + CONNECT_ACCEPT_TIMEOUT,
        cancel,
    ) {
        terminate_child_pid(pid);
        return Err(error);
    }
    if auth.trim_end() != token {
        terminate_child_pid(pid);
        return Err(SshError::new(
            SshErrorKind::Configuration,
            "session worker auth token mismatch",
        ));
    }

    if let Err(error) = write_msg(
        &mut writer,
        &HostToWorker::Connect {
            config: Box::new(WireSshConfig::from(ssh_config)),
            open_shell,
            interactive_keyboard,
        },
    ) {
        terminate_child_pid(pid);
        return Err(SshError::new(
            SshErrorKind::Configuration,
            error.to_string(),
        ));
    }
    tracing::debug!(
        session_id,
        worker_pid = pid,
        "sent Connect to session worker"
    );

    let handshake_started = Instant::now();
    let mut handshake_deadline = handshake_started + CONNECT_HANDSHAKE_TIMEOUT;
    let mut last_stage = String::new();
    loop {
        if cancel.load(Ordering::SeqCst) {
            let _ = write_msg(&mut writer, &HostToWorker::Disconnect);
            terminate_child_pid(pid);
            tracing::warn!(
                session_id,
                worker_pid = pid,
                "connect cancelled by the user"
            );
            return Err(SshError::new(SshErrorKind::Timeout, "connect cancelled"));
        }
        let mut line = String::new();
        match read_line_deadline(&mut reader, &mut line, handshake_deadline, cancel) {
            Ok(()) => {}
            Err(error) => {
                terminate_child_pid(pid);
                tracing::error!(
                    session_id,
                    worker_pid = pid,
                    elapsed_ms = handshake_started.elapsed().as_millis(),
                    last_stage = %last_stage,
                    %error,
                    "session worker handshake read failed"
                );
                return Err(error);
            }
        }
        let msg: WorkerToHost = match serde_json::from_str(line.trim_end()) {
            Ok(msg) => msg,
            Err(error) => {
                // 协议损坏：不清理子进程会留下一个孤儿 worker（旧版本在 11-13
                // 的日志里就卡在这里）。
                terminate_child_pid(pid);
                tracing::error!(
                    session_id,
                    worker_pid = pid,
                    last_stage = %last_stage,
                    %error,
                    "invalid session worker message"
                );
                return Err(SshError::new(
                    SshErrorKind::Configuration,
                    format!("invalid session worker message: {error}"),
                ));
            }
        };
        match msg {
            WorkerToHost::Progress { stage } => {
                tracing::debug!(
                    session_id,
                    worker_pid = pid,
                    stage = %stage,
                    elapsed_ms = handshake_started.elapsed().as_millis(),
                    "session worker progress"
                );
                last_stage = stage.clone();
                on_progress(stage);
            }
            WorkerToHost::KeyboardChallenge {
                challenge_id,
                name,
                instruction,
                prompts,
            } => {
                // A real server challenge round is waiting for the user. Hand
                // it to the Host UI thread (blocking this connect job) and
                // return the submitted answers to the worker, which is blocked
                // inside libssh2's keyboard-interactive callback.
                let challenge = KeyboardInteractiveChallenge::new(
                    name,
                    instruction,
                    prompts
                        .into_iter()
                        .map(WireKeyboardPrompt::into_prompt)
                        .collect(),
                );
                let response = match on_keyboard.as_deref_mut() {
                    Some(relay) => relay(challenge_id, &challenge),
                    None => KeyboardInteractiveResponse::Cancelled,
                };
                let (answers, cancelled) = match response {
                    KeyboardInteractiveResponse::Answers(answers) => (answers, false),
                    KeyboardInteractiveResponse::Cancelled => (Vec::new(), true),
                };
                tracing::debug!(
                    session_id,
                    worker_pid = pid,
                    challenge_id,
                    prompts = challenge.prompts.len(),
                    cancelled,
                    "session worker keyboard-interactive round answered"
                );
                if let Err(error) = write_msg(
                    &mut writer,
                    &HostToWorker::KeyboardAnswer {
                        challenge_id,
                        answers,
                        cancelled,
                    },
                ) {
                    terminate_child_pid(pid);
                    return Err(SshError::new(
                        SshErrorKind::Configuration,
                        format!("cannot answer session worker keyboard round: {error}"),
                    ));
                }
                // Time spent waiting for the user must not eat the handshake deadline.
                handshake_deadline = Instant::now() + CONNECT_HANDSHAKE_TIMEOUT;
            }
            WorkerToHost::Connected => {
                tracing::info!(
                    session_id,
                    worker_pid = pid,
                    elapsed_ms = handshake_started.elapsed().as_millis(),
                    "session worker connected"
                );
                break;
            }
            WorkerToHost::Failed {
                message,
                stage,
                kind,
                host_key,
                auth,
            } => {
                terminate_child_pid(pid);
                tracing::error!(
                    session_id,
                    worker_pid = pid,
                    stage = stage.as_deref().unwrap_or(""),
                    kind = kind.as_deref().unwrap_or(""),
                    host_key = host_key.is_some(),
                    auth = auth.is_some(),
                    elapsed_ms = handshake_started.elapsed().as_millis(),
                    %message,
                    "session worker connect failed"
                );
                return Err(worker_failure_to_error(
                    message, stage, kind, host_key, auth,
                ));
            }
            WorkerToHost::Exited { reason } => {
                terminate_child_pid(pid);
                tracing::error!(
                    session_id,
                    worker_pid = pid,
                    last_stage = %last_stage,
                    reason = reason.as_deref().unwrap_or(""),
                    "session worker exited before connect finished"
                );
                let detail = match reason {
                    Some(reason) if !reason.trim().is_empty() => {
                        format!("session worker exited before connect finished: {reason}")
                    }
                    _ => "session worker exited before connect finished".to_owned(),
                };
                return Err(SshError::new(SshErrorKind::Channel, detail));
            }
            WorkerToHost::Output { .. } => {
                // Ignore premature output during handshake.
            }
            WorkerToHost::TunnelStatus { .. } => {
                // Tunnels only start after `Connected`; ignore any stray event
                // during the handshake instead of misreading it as output.
            }
        }
    }

    // The handshake deadline is over: from here on the socket must block.
    //
    // This has to happen *before* the reader thread starts. The socket still
    // carries the 500 ms handshake read timeout, and a read that starts with it
    // keeps that timeout even if the option is cleared afterwards. The reader
    // then gets `TimedOut` on the first silent half second, marks the session
    // disconnected, and the Host never applies `Connected` — the UI sits on
    // "TCP connect" forever.
    writer
        .set_read_timeout(None)
        .map_err(|error| SshError::new(SshErrorKind::Configuration, error.to_string()))?;

    let writer = Arc::new(Mutex::new(writer));
    let (output_tx, output_rx) = mpsc::channel();
    let connected = Arc::new(AtomicBool::new(true));
    let disconnect_requested = Arc::new(AtomicBool::new(false));
    let exit_state = Arc::new((Mutex::new(WorkerExitState::Running), Condvar::new()));
    let reader_connected = Arc::clone(&connected);
    let reader_disconnect_requested = Arc::clone(&disconnect_requested);
    let reader_exit_state = Arc::clone(&exit_state);
    let reader_session_key = session_id.to_owned();
    let reader_thread = thread::Builder::new()
        .name(format!("yshell-sw-read-{session_id}"))
        .spawn(move || {
            reader_loop_routed(
                reader,
                output_tx,
                reader_connected,
                reader_disconnect_requested,
                reader_exit_state,
                tunnel_events,
                reader_session_key,
            )
        });
    if reader_thread.is_err() {
        connected.store(false, Ordering::SeqCst);
        terminate_child_pid(pid);
        return Err(SshError::new(
            SshErrorKind::Configuration,
            "failed to start session worker reader thread",
        ));
    }

    let tunnel_handle = WorkerTunnelHandle {
        writer: Arc::clone(&writer),
        connected: Arc::clone(&connected),
    };
    Ok((
        WorkerShellSession {
            connected,
            disconnect_requested,
            writer,
            output_rx: Mutex::new(output_rx),
            exit_state,
        },
        worker_child,
        tunnel_handle,
    ))
}

/// Worker reader thread. Besides shell output/exit it forwards real tunnel
/// lifecycle events (`WorkerToHost::TunnelStatus`) into the Host's existing
/// connect-job message channel.
fn reader_loop_routed(
    mut reader: BufReader<TcpStream>,
    output_tx: Sender<Vec<u8>>,
    connected: Arc<AtomicBool>,
    disconnect_requested: Arc<AtomicBool>,
    exit_state: Arc<(Mutex<WorkerExitState>, Condvar)>,
    tunnel_events: Option<Sender<crate::connect_jobs::ConnectJobMessage>>,
    session_key: String,
) {
    let mut final_exit_state: Option<WorkerExitState> = None;
    let mut line = String::new();
    loop {
        match reader.read_line(&mut line) {
            Ok(0) => break,
            Ok(_) => {}
            // An idle socket is not a disconnect. Without this, any read timeout
            // that survived on the socket (or the 500 ms handshake timeout when
            // this thread won the race against `set_read_timeout(None)`) kills
            // the session on its first quiet moment. Keep partial bytes in `line`
            // across WouldBlock/TimedOut so split messages are not truncated.
            Err(error)
                if error.kind() == std::io::ErrorKind::WouldBlock
                    || error.kind() == std::io::ErrorKind::TimedOut =>
            {
                continue;
            }
            Err(_) => break,
        }
        let parsed = serde_json::from_str::<WorkerToHost>(line.trim_end());
        line.clear();
        let Ok(msg) = parsed else {
            continue;
        };
        match msg {
            WorkerToHost::Output { data_b64 } => {
                if let Ok(bytes) = B64.decode(data_b64.as_bytes()) {
                    if output_tx.send(bytes).is_err() {
                        break;
                    }
                }
            }
            WorkerToHost::Exited { reason } => {
                final_exit_state = Some(match reason {
                    Some(reason) if !reason.trim().is_empty() => WorkerExitState::Failed(reason),
                    _ => WorkerExitState::CleanExit,
                });
                break;
            }
            WorkerToHost::Failed { message, .. } => {
                final_exit_state = Some(WorkerExitState::Failed(message));
                break;
            }
            WorkerToHost::Progress { .. } | WorkerToHost::Connected => {}
            // Post-connect rounds cannot happen: authentication finished before
            // `Connected` was emitted.
            WorkerToHost::KeyboardChallenge { .. } => {}
            WorkerToHost::TunnelStatus {
                tunnel_id,
                state,
                bound_address,
                message,
            } => {
                if let Some(tunnel_events) = &tunnel_events {
                    let _ =
                        tunnel_events.send(crate::connect_jobs::ConnectJobMessage::TunnelStatus {
                            session_key: session_key.clone(),
                            tunnel_id,
                            state,
                            bound_address,
                            message,
                        });
                }
            }
        }
    }
    if let Ok(mut guard) = exit_state.0.lock() {
        if *guard == WorkerExitState::Running {
            *guard = final_exit_state.unwrap_or_else(|| {
                if disconnect_requested.load(Ordering::SeqCst) {
                    WorkerExitState::CleanExit
                } else {
                    WorkerExitState::UnexpectedEof
                }
            });
        }
    }
    connected.store(false, Ordering::SeqCst);
    exit_state.1.notify_all();
}

/// Test wrapper preserving the pre-tunnel 5-argument `reader_loop` shape (no
/// tunnel event routing). Production uses [`reader_loop_routed`].
#[cfg(test)]
fn reader_loop(
    reader: BufReader<TcpStream>,
    output_tx: Sender<Vec<u8>>,
    connected: Arc<AtomicBool>,
    disconnect_requested: Arc<AtomicBool>,
    exit_state: Arc<(Mutex<WorkerExitState>, Condvar)>,
) {
    reader_loop_routed(
        reader,
        output_tx,
        connected,
        disconnect_requested,
        exit_state,
        None,
        String::new(),
    );
}

fn spawn_worker_process(
    config_dir: &Path,
    session_id: &str,
    generation: u64,
    ipc_port: u16,
    ipc_token: &str,
) -> Result<Child, SshError> {
    let exe = super::roles::role_exe(super::api::ProcessRole::SessionWorker);
    // Rust panics / startup failures happen before the worker's tracing
    // subscriber exists (and the process has no console), so keep its stderr
    // on disk. This is the only way to see why a worker died before it could
    // write its debug log.
    let stderr = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(config_dir.join("session-worker-stderr.log"))
        .map(Stdio::from)
        .unwrap_or_else(|_| Stdio::null());
    let mut cmd = Command::new(&exe);
    cmd.arg("--config-dir")
        .arg(config_dir)
        .arg("--session-worker")
        .arg(session_id)
        .arg("--generation")
        .arg(generation.to_string())
        .arg("--parent-pid")
        .arg(current_pid().to_string())
        .arg("--ipc-port")
        .arg(ipc_port.to_string())
        .arg("--ipc-token")
        .arg(ipc_token)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(stderr);
    super::spawn::configure_child_spawn(&mut cmd);
    cmd.spawn().map_err(|error| {
        SshError::new(
            SshErrorKind::Configuration,
            format!(
                "failed to spawn session worker at {}: {error}",
                exe.display()
            ),
        )
    })
}

fn write_msg(writer: &mut impl Write, msg: &HostToWorker) -> AppResult<()> {
    serde_json::to_writer(&mut *writer, msg)
        .map_err(|error| AppError::new(format!("session ipc encode: {error}")))?;
    writer.write_all(b"\n").map_err(AppError::from_error)?;
    writer.flush().map_err(AppError::from_error)?;
    Ok(())
}

fn send_worker_msg(
    writer: &std::sync::Arc<std::sync::Mutex<TcpStream>>,
    msg: &WorkerToHost,
) -> AppResult<()> {
    let mut writer = writer
        .lock()
        .map_err(|_| AppError::new("session worker ipc lock poisoned"))?;
    write_worker_msg(&mut *writer, msg)
}

fn write_worker_msg(writer: &mut impl Write, msg: &WorkerToHost) -> AppResult<()> {
    serde_json::to_writer(&mut *writer, msg)
        .map_err(|error| AppError::new(format!("session ipc encode: {error}")))?;
    writer.write_all(b"\n").map_err(AppError::from_error)?;
    writer.flush().map_err(AppError::from_error)?;
    Ok(())
}

fn read_line_deadline(
    reader: &mut BufReader<TcpStream>,
    line: &mut String,
    deadline: Instant,
    cancel: &AtomicBool,
) -> Result<(), SshError> {
    let mut last_report = Instant::now();
    loop {
        if cancel.load(Ordering::SeqCst) {
            return Err(SshError::new(SshErrorKind::Timeout, "connect cancelled"));
        }
        if Instant::now() >= deadline {
            return Err(SshError::new(
                SshErrorKind::Configuration,
                "timed out reading from session worker",
            ));
        }
        // Never clear `line` on a retry: `read_line` appends, so a timeout in
        // the middle of a JSON message must keep the bytes already received.
        // Clearing them desynchronises the NDJSON stream and turns into
        // "invalid session worker message" / lost progress updates.
        match reader.read_line(line) {
            Ok(0) => {
                return Err(SshError::new(
                    SshErrorKind::Channel,
                    "session worker closed during handshake",
                ));
            }
            Ok(_) => return Ok(()),
            Err(error)
                if error.kind() == std::io::ErrorKind::WouldBlock
                    || error.kind() == std::io::ErrorKind::TimedOut =>
            {
                if last_report.elapsed() >= Duration::from_secs(5) {
                    last_report = Instant::now();
                    tracing::debug!(
                        partial_bytes = line.len(),
                        remaining_s = deadline.saturating_duration_since(Instant::now()).as_secs(),
                        "still waiting for a session worker message"
                    );
                }
                thread::sleep(Duration::from_millis(20));
            }
            Err(error) => {
                return Err(SshError::new(
                    SshErrorKind::Channel,
                    format!("session worker read failed: {error}"),
                ));
            }
        }
    }
}

fn parse_error_kind(kind: Option<&str>) -> SshErrorKind {
    match kind {
        Some("dns") => SshErrorKind::Dns,
        Some("tcp_connect") | Some("tcp-connect") => SshErrorKind::TcpConnect,
        Some("proxy") => SshErrorKind::Proxy,
        Some("handshake") => SshErrorKind::Handshake,
        Some("host_key_rejected") | Some("host-key-rejected") => SshErrorKind::HostKeyRejected,
        Some("authentication") => SshErrorKind::Authentication,
        Some("channel") => SshErrorKind::Channel,
        Some("cancelled") | Some("timeout") => SshErrorKind::Timeout,
        Some("configuration") => SshErrorKind::Configuration,
        Some("io") => SshErrorKind::Io,
        Some("unsupported") => SshErrorKind::Unsupported,
        _ => SshErrorKind::Channel,
    }
}

fn error_kind_wire(kind: SshErrorKind) -> &'static str {
    match kind {
        SshErrorKind::Dns => "dns",
        SshErrorKind::TcpConnect => "tcp_connect",
        SshErrorKind::Proxy => "proxy",
        SshErrorKind::Handshake => "handshake",
        SshErrorKind::HostKeyRejected => "host_key_rejected",
        SshErrorKind::Authentication => "authentication",
        SshErrorKind::Channel => "channel",
        SshErrorKind::Timeout => "timeout",
        SshErrorKind::Configuration => "configuration",
        SshErrorKind::Io => "io",
        SshErrorKind::Unsupported => "unsupported",
    }
}

fn wire_stage_static(stage: Option<&str>) -> Option<&'static str> {
    match stage? {
        "tcp" | "tcp-connect" | "prepared" | "proxy-negotiation" => Some("tcp-connect"),
        "handshake" | "ssh-handshake" => Some("ssh-handshake"),
        "host-key" | "host-key-verification" => Some("host-key-verification"),
        "auth" | "authentication" => Some("authentication"),
        "shell" | "pty-request" | "shell-open" => Some("shell-open"),
        "connected" => Some("connected"),
        "failed" => Some("failed"),
        _ => Some("failed"),
    }
}

/// Rebuilds the rich [`SshError`] from the worker's wire failure.
///
/// The Host must recover the host-key / auth payload here: the runtime decides
/// between "show the trust prompt" and "just fail" from `host_key_problem`, and
/// between "open the auth prompt" and "dead-end error" from `auth_problem`.
/// Losing them over the IPC boundary silently turns a prompt into an error.
pub(crate) fn worker_failure_to_error(
    message: String,
    stage: Option<String>,
    kind: Option<String>,
    host_key: Option<Box<WireHostKeyProblem>>,
    auth: Option<Box<WireAuthContext>>,
) -> SshError {
    let mut error = SshError::new(parse_error_kind(kind.as_deref()), message);
    if let Some(stage) = wire_stage_static(stage.as_deref()) {
        error = error.with_connection_stage(stage);
    }
    if let Some(host_key) = host_key {
        error = error.with_host_key_problem((*host_key).into_problem());
    }
    if let Some(auth) = auth {
        let auth = *auth;
        error = error.with_auth_context(
            auth.methods.map(AuthMethods::from),
            AuthProblemKind::from_label(&auth.problem)
                .unwrap_or(AuthProblemKind::OtherMethodRequired),
        );
    }
    error
}

fn terminate_child_pid(pid: u32) {
    let _ = super::liveness::terminate_pid(pid);
}

/// Session-worker process entry: dial Host IPC and own the SSH session.
/// Worker-side keyboard-interactive relay: the IPC reader thread delivers the
/// Host's `KeyboardAnswer` for a challenge id to the blocked prompter.
#[derive(Default)]
struct WorkerKeyboardBus {
    pending: Mutex<HashMap<u64, Sender<KeyboardInteractiveResponse>>>,
    closed: AtomicBool,
}

impl WorkerKeyboardBus {
    fn register(&self, challenge_id: u64) -> Receiver<KeyboardInteractiveResponse> {
        let (tx, rx) = mpsc::channel();
        if let Ok(mut pending) = self.pending.lock() {
            pending.insert(challenge_id, tx);
        }
        rx
    }

    fn forget(&self, challenge_id: u64) {
        if let Ok(mut pending) = self.pending.lock() {
            pending.remove(&challenge_id);
        }
    }

    fn deliver(&self, challenge_id: u64, response: KeyboardInteractiveResponse) {
        let sender = self
            .pending
            .lock()
            .ok()
            .and_then(|mut pending| pending.remove(&challenge_id));
        if let Some(sender) = sender {
            let _ = sender.send(response);
        }
    }

    fn close(&self) {
        self.closed.store(true, Ordering::SeqCst);
    }

    fn is_closed(&self) -> bool {
        self.closed.load(Ordering::SeqCst)
    }
}

/// Worker-side prompter: emits each real server round as
/// `WorkerToHost::KeyboardChallenge` and blocks until the Host answers (or the
/// IPC closes / the process is torn down).
struct WorkerKeyboardPrompter {
    writer: Arc<Mutex<TcpStream>>,
    bus: Arc<WorkerKeyboardBus>,
    next_id: AtomicU64,
}

impl KeyboardInteractivePrompter for WorkerKeyboardPrompter {
    fn respond(&mut self, challenge: &KeyboardInteractiveChallenge) -> KeyboardInteractiveResponse {
        let challenge_id = self.next_id.fetch_add(1, Ordering::SeqCst) + 1;
        let rx = self.bus.register(challenge_id);
        let sent = send_worker_msg(
            &self.writer,
            &WorkerToHost::KeyboardChallenge {
                challenge_id,
                name: challenge.name.clone(),
                instruction: challenge.instruction.clone(),
                prompts: challenge
                    .prompts
                    .iter()
                    .map(WireKeyboardPrompt::from_prompt)
                    .collect(),
            },
        )
        .is_ok();
        if !sent {
            self.bus.forget(challenge_id);
            return KeyboardInteractiveResponse::Cancelled;
        }
        loop {
            match rx.recv_timeout(Duration::from_millis(100)) {
                Ok(response) => return response,
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    if self.bus.is_closed() {
                        self.bus.forget(challenge_id);
                        return KeyboardInteractiveResponse::Cancelled;
                    }
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    return KeyboardInteractiveResponse::Cancelled;
                }
            }
        }
    }
}

pub fn run_session_worker_ipc(
    _config_dir: PathBuf,
    session_id: String,
    generation: u64,
    parent_pid: u32,
    ipc_port: u16,
    ipc_token: String,
) -> AppResult<()> {
    if ipc_port == 0 || ipc_token.is_empty() {
        return Err(AppError::new(
            "session-worker requires --ipc-port and --ipc-token",
        ));
    }

    tracing::info!(
        session_id = %session_id,
        generation,
        parent_pid,
        ipc_port,
        "session worker connecting to the Host IPC"
    );
    let stream = TcpStream::connect(("127.0.0.1", ipc_port)).map_err(|error| {
        tracing::error!(ipc_port, %error, "session worker could not reach the Host IPC");
        AppError::from_error(error)
    })?;
    stream.set_nodelay(true).map_err(AppError::from_error)?;
    let mut writer = stream.try_clone().map_err(AppError::from_error)?;
    writeln!(writer, "{ipc_token}").map_err(AppError::from_error)?;
    writer.flush().map_err(AppError::from_error)?;
    // One lock for every write: the progress thread and the main worker loop
    // share this socket clone, and interleaved writes would corrupt NDJSON.
    let writer = std::sync::Arc::new(std::sync::Mutex::new(writer));
    let mut reader = BufReader::new(stream);

    // First command must be Connect.
    let mut line = String::new();
    reader.read_line(&mut line).map_err(|error| {
        tracing::error!(session_id = %session_id, %error, "session worker lost the Host IPC");
        AppError::from_error(error)
    })?;
    let connect: HostToWorker = serde_json::from_str(line.trim_end()).map_err(|error| {
        tracing::error!(session_id = %session_id, %error, "session worker received an invalid connect command");
        AppError::new(format!("invalid host connect: {error}"))
    })?;
    let (config, open_shell, interactive_keyboard) = match connect {
        HostToWorker::Connect {
            config,
            open_shell,
            interactive_keyboard,
        } => (config.into_ssh(), open_shell, interactive_keyboard),
        other => {
            tracing::error!(session_id = %session_id, "session worker expected Connect, got an unsupported command");
            return Err(AppError::new(format!(
                "session worker expected Connect, got {other:?}"
            )));
        }
    };
    tracing::info!(
        session_id = %session_id,
        host = %config.host,
        port = config.port,
        username = %config.username(),
        open_shell,
        interactive_keyboard,
        "session worker starting the SSH connection"
    );

    // IPC command reader thread. It must be running *before* the connect call:
    // a live keyboard-interactive round blocks the main worker thread inside
    // libssh2 until the Host's `KeyboardAnswer` arrives, and only this thread
    // reads the Host socket. Non-keyboard commands are queued for the I/O loop
    // that takes over after connect.
    let keyboard_bus = Arc::new(WorkerKeyboardBus::default());
    let reader_bus = Arc::clone(&keyboard_bus);
    let (command_tx, command_rx) = mpsc::channel::<HostToWorker>();
    let reader_thread = thread::Builder::new()
        .name("yshell-sw-cmd-read".into())
        .spawn(move || {
            let mut reader = reader;
            let mut line = String::new();
            loop {
                line.clear();
                match reader.read_line(&mut line) {
                    Ok(0) => break,
                    Ok(_) => {
                        let Ok(cmd) = serde_json::from_str::<HostToWorker>(line.trim_end()) else {
                            continue;
                        };
                        match cmd {
                            HostToWorker::KeyboardAnswer {
                                challenge_id,
                                answers,
                                cancelled,
                            } => {
                                let response = if cancelled {
                                    KeyboardInteractiveResponse::Cancelled
                                } else {
                                    KeyboardInteractiveResponse::Answers(answers)
                                };
                                reader_bus.deliver(challenge_id, response);
                            }
                            other => {
                                if command_tx.send(other).is_err() {
                                    break;
                                }
                            }
                        }
                    }
                    Err(_) => break,
                }
            }
            reader_bus.close();
        })
        .map_err(AppError::from_error)?;

    let (progress_tx, progress_rx) = mpsc::channel::<String>();
    let writer_for_progress = std::sync::Arc::clone(&writer);
    let progress_thread = thread::Builder::new()
        .name("yshell-sw-progress".into())
        .spawn(move || {
            while let Ok(stage) = progress_rx.recv() {
                tracing::debug!(stage = %stage, "session worker progress");
                if send_worker_msg(&writer_for_progress, &WorkerToHost::Progress { stage }).is_err()
                {
                    break;
                }
            }
        });

    let mut keyboard_prompter = WorkerKeyboardPrompter {
        writer: Arc::clone(&writer),
        bus: Arc::clone(&keyboard_bus),
        next_id: AtomicU64::new(0),
    };
    let connect_result = with_connection_stage_hook(
        move |stage| {
            let _ = progress_tx.send(crate::connect_jobs::overlay_stage_id(stage).to_owned());
        },
        || {
            let transport = if interactive_keyboard {
                SshTransport::connect_with_interactive_keyboard(&config, &mut keyboard_prompter)?
            } else {
                SshTransport::connect(&config)?
            };
            if !open_shell {
                return Ok((transport, None));
            }
            match transport.open_shell(&config.pty) {
                Ok(shell) => Ok((transport, Some(shell))),
                Err(error) => {
                    transport.close();
                    Err(error)
                }
            }
        },
    );
    if let Ok(handle) = progress_thread {
        let _ = handle.join();
    }

    let (transport, mut shell) = match connect_result {
        Ok(pair) => {
            tracing::info!(session_id = %session_id, "session worker connected");
            send_worker_msg(&writer, &WorkerToHost::Connected)?;
            pair
        }
        Err(error) => {
            tracing::error!(
                session_id = %session_id,
                stage = error.connection_stage,
                kind = ?error.kind,
                %error,
                "session worker connection failed"
            );
            send_worker_msg(
                &writer,
                &WorkerToHost::Failed {
                    message: error.to_string(),
                    stage: error.connection_stage.map(str::to_owned),
                    kind: Some(error_kind_wire(error.kind).to_owned()),
                    host_key: error
                        .host_key_problem
                        .as_deref()
                        .map(WireHostKeyProblem::from)
                        .map(Box::new),
                    auth: error.auth_problem.map(|problem| {
                        Box::new(WireAuthContext {
                            problem: problem.label().to_owned(),
                            methods: error
                                .auth_methods
                                .map(|methods| WireAuthMethods::from(&methods)),
                        })
                    }),
                },
            )?;
            // The Host must read `Failed` before this process goes away. The
            // IPC command reader thread is still blocked in `read_line` on the
            // same socket; exiting while that read is pending makes Windows
            // close the connection abortively (RST) and the Host sees
            // "session worker read failed" instead of the auth/host-key context
            // carried by `Failed`. Give the Host a moment to consume the line
            // (it terminates this worker right after decoding it).
            thread::sleep(Duration::from_millis(300));
            return Ok(());
        }
    };

    let Some(mut shell) = shell.take() else {
        // SFTP-only should not use this path; close and exit.
        tracing::debug!(session_id = %session_id, "session worker has no PTY (SFTP-only); exiting");
        transport.close();
        send_worker_msg(&writer, &WorkerToHost::Exited { reason: None })?;
        return Ok(());
    };

    // Real port forwarding runs on a dedicated non-blocking thread over a
    // cloned handle to the same SSH session (`ssh2::Session` is internally
    // synchronized); the shell poll loop below is not blocked by it.
    let tunnel_cmd_tx = spawn_worker_tunnel_thread(&transport, Arc::clone(&writer));

    // I/O loop: Host commands arrive on `command_rx` from the reader thread;
    // shell output is polled.
    let _ = reader_thread;

    let mut exit_reason: Option<String> = None;
    let mut first_output_forwarded = false;

    'io: loop {
        // Parent liveness is a cheap secondary check; the Host IPC socket EOF
        // below is the authoritative "Host is gone" signal.
        if parent_pid != 0 && !super::liveness::process_is_alive(parent_pid) {
            tracing::info!(parent_pid, "session worker parent host is gone; exiting");
            break 'io;
        }
        let mut did_work = false;
        // Drain host commands queued by the IPC reader thread.
        loop {
            match command_rx.try_recv() {
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    tracing::info!("session worker Host IPC closed; disconnecting");
                    let _ = shell.disconnect();
                    transport.close();
                    let _ = send_worker_msg(&writer, &WorkerToHost::Exited { reason: None });
                    return Ok(());
                }
                Ok(cmd) => {
                    did_work = true;
                    match cmd {
                        HostToWorker::Input { data_b64 } => {
                            if let Ok(bytes) = B64.decode(data_b64.as_bytes()) {
                                tracing::trace!(bytes = bytes.len(), "session worker input");
                                if let Err(error) = shell.write_input(&bytes) {
                                    tracing::warn!(%error, "session worker could not write input to the remote shell");
                                    exit_reason = Some(error.to_string());
                                    break 'io;
                                }
                            } else {
                                tracing::debug!("session worker ignored invalid base64 input");
                            }
                        }
                        HostToWorker::Resize {
                            columns,
                            rows,
                            pixel_width,
                            pixel_height,
                        } => {
                            tracing::debug!(
                                columns,
                                rows,
                                pixel_width,
                                pixel_height,
                                "session worker resize"
                            );
                            if let Err(error) = shell.resize_pty(PtySize {
                                columns,
                                rows,
                                pixel_width,
                                pixel_height,
                            }) {
                                tracing::warn!(
                                    %error,
                                    columns,
                                    rows,
                                    "session worker could not resize remote PTY"
                                );
                            }
                        }
                        HostToWorker::Disconnect => {
                            tracing::info!("session worker disconnect requested by the Host");
                            let _ = tunnel_cmd_tx.send(WorkerTunnelCommand::Shutdown);
                            let _ = shell.disconnect();
                            transport.close();
                            let _ =
                                send_worker_msg(&writer, &WorkerToHost::Exited { reason: None });
                            return Ok(());
                        }
                        HostToWorker::TunnelStart {
                            tunnel_id,
                            kind,
                            listen_host,
                            listen_port,
                            target_host,
                            target_port,
                            socks5_username,
                            socks5_password,
                        } => {
                            let forwarding_kind = match kind.as_str() {
                                "local" => Some(ForwardingKind::Local),
                                "remote" => Some(ForwardingKind::Remote),
                                "dynamic" => Some(ForwardingKind::Dynamic),
                                _ => None,
                            };
                            match forwarding_kind {
                                Some(forwarding_kind) => {
                                    tracing::info!(
                                        session_id = %session_id,
                                        tunnel_id = %tunnel_id,
                                        kind = %kind,
                                        listen_host = %listen_host,
                                        listen_port,
                                        target_host = %target_host,
                                        target_port,
                                        "session worker starting tunnel"
                                    );
                                    let _ = tunnel_cmd_tx.send(WorkerTunnelCommand::Start {
                                        tunnel_id,
                                        config: TunnelConfig {
                                            id: String::new(),
                                            kind: forwarding_kind,
                                            listen_host,
                                            listen_port,
                                            target_host,
                                            target_port,
                                            socks5_auth: socks5_username.map(|username| {
                                                yshell_ssh::Socks5Auth {
                                                    username,
                                                    password: socks5_password.unwrap_or_default(),
                                                }
                                            }),
                                            auto_start: false,
                                        },
                                    });
                                }
                                None => {
                                    // Unknown kind: report a real failure instead
                                    // of silently forwarding with a wrong kind.
                                    let _ = send_worker_msg(
                                        &writer,
                                        &WorkerToHost::TunnelStatus {
                                            tunnel_id,
                                            state: "failed".to_owned(),
                                            bound_address: None,
                                            message: Some(format!(
                                                "unsupported tunnel kind `{kind}`"
                                            )),
                                        },
                                    );
                                }
                            }
                        }
                        HostToWorker::TunnelStop { tunnel_id } => {
                            tracing::info!(
                                session_id = %session_id,
                                tunnel_id = %tunnel_id,
                                "session worker stopping tunnel"
                            );
                            let _ = tunnel_cmd_tx.send(WorkerTunnelCommand::Stop { tunnel_id });
                        }
                        HostToWorker::Connect { .. } => {}
                        HostToWorker::KeyboardAnswer { .. } => {}
                    }
                }
            }
        }

        if !shell.is_connected() {
            tracing::info!("session worker remote shell is no longer connected");
            break 'io;
        }
        for _ in 0..64 {
            match shell.poll_output() {
                Ok(bytes) if !bytes.is_empty() => {
                    did_work = true;
                    if !first_output_forwarded {
                        first_output_forwarded = true;
                        tracing::debug!(
                            bytes = bytes.len(),
                            "session worker forwarded first output to the Host"
                        );
                    }
                    tracing::trace!(bytes = bytes.len(), "session worker output");
                    if send_worker_msg(
                        &writer,
                        &WorkerToHost::Output {
                            data_b64: B64.encode(&bytes),
                        },
                    )
                    .is_err()
                    {
                        tracing::warn!("session worker could not forward output to the Host");
                        break 'io;
                    }
                }
                Ok(_) => break,
                Err(error) => {
                    tracing::warn!(%error, "session worker output poll failed");
                    exit_reason = Some(error.to_string());
                    break 'io;
                }
            }
        }
        if !did_work {
            thread::sleep(Duration::from_millis(2));
        }
    }

    tracing::info!("session worker exiting");
    let _ = shell.disconnect();
    transport.close();
    let _ = send_worker_msg(
        &writer,
        &WorkerToHost::Exited {
            reason: exit_reason,
        },
    );
    Ok(())
}

/// Commands sent from the worker I/O loop to its tunnel thread.
enum WorkerTunnelCommand {
    Start {
        tunnel_id: String,
        /// `TunnelConfig.id` is filled from `tunnel_id` by the manager.
        config: TunnelConfig,
    },
    Stop {
        tunnel_id: String,
    },
    Shutdown,
}

/// Spawns the worker's real tunnel thread over a clone of the live SSH session.
///
/// The thread owns a [`TunnelManager`], ticks it every few milliseconds
/// (non-blocking libssh2 calls + non-blocking local sockets) and streams real
/// lifecycle events to the Host as `WorkerToHost::TunnelStatus`.
fn spawn_worker_tunnel_thread(
    transport: &SshTransport,
    writer: Arc<Mutex<TcpStream>>,
) -> Sender<WorkerTunnelCommand> {
    let (command_tx, command_rx) = mpsc::channel::<WorkerTunnelCommand>();
    let session = transport.session_handle();
    let spawned = thread::Builder::new()
        .name("yshell-sw-tunnels".into())
        .spawn(move || {
            let mut manager = TunnelManager::new(session);
            loop {
                loop {
                    match command_rx.try_recv() {
                        Ok(WorkerTunnelCommand::Start { tunnel_id, config }) => {
                            manager.start(&tunnel_id, &config);
                        }
                        Ok(WorkerTunnelCommand::Stop { tunnel_id }) => {
                            manager.stop(&tunnel_id);
                        }
                        Ok(WorkerTunnelCommand::Shutdown) => manager.shutdown(),
                        Err(mpsc::TryRecvError::Empty) => break,
                        Err(mpsc::TryRecvError::Disconnected) => {
                            manager.shutdown();
                            let _ = send_tunnel_events(&writer, manager.drain_events());
                            return;
                        }
                    }
                }
                manager.tick();
                let events = manager.drain_events();
                if !events.is_empty() && send_tunnel_events(&writer, events).is_err() {
                    manager.shutdown();
                    return;
                }
                thread::sleep(Duration::from_millis(3));
            }
        });
    if let Err(error) = spawned {
        tracing::error!(%error, "could not spawn the session worker tunnel thread");
    }
    command_tx
}

fn send_tunnel_events(writer: &Arc<Mutex<TcpStream>>, events: Vec<TunnelStatus>) -> AppResult<()> {
    for event in events {
        send_worker_msg(
            writer,
            &WorkerToHost::TunnelStatus {
                tunnel_id: event.tunnel_id,
                state: event.phase.as_str().to_owned(),
                bound_address: event.bound_address,
                message: event.message,
            },
        )?;
    }
    Ok(())
}

/// Test helper: a tunnel handle that writes into an in-memory loopback socket.
/// Returns the handle, the peer stream (to read the `HostToWorker` commands the
/// runtime sent) and the shared liveness flag (to simulate a worker exit).
#[cfg(test)]
pub(crate) fn test_tunnel_handle() -> (WorkerTunnelHandle, TcpStream, Arc<AtomicBool>) {
    let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind tunnel test ipc");
    let address = listener.local_addr().expect("tunnel test ipc address");
    let client = TcpStream::connect(address).expect("connect tunnel test ipc");
    let (peer, _) = listener.accept().expect("accept tunnel test ipc");
    let _ = client.set_nodelay(true);
    let connected = Arc::new(AtomicBool::new(true));
    let handle = WorkerTunnelHandle {
        writer: Arc::new(Mutex::new(client)),
        connected: Arc::clone(&connected),
    };
    (handle, peer, connected)
}

#[cfg(test)]
mod tests {
    use super::*;
    use yshell_ssh::AuthMethod;

    #[test]
    fn read_line_deadline_keeps_partial_json_across_read_timeouts() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind listener");
        let address = listener.local_addr().expect("listener address");
        let writer = thread::spawn(move || {
            let mut stream = TcpStream::connect(address).expect("connect");
            // First half of one NDJSON message, then a pause longer than the
            // read timeout, then the rest. A naive reader that clears its line
            // buffer on every timeout loses the prefix and desynchronises.
            stream
                .write_all(b"{\"type\":\"pro")
                .expect("write first half");
            stream.flush().expect("flush first half");
            thread::sleep(Duration::from_millis(350));
            stream
                .write_all(b"gress\",\"stage\":\"handshake\"}\n")
                .expect("write second half");
        });

        let (stream, _) = listener.accept().expect("accept worker");
        stream
            .set_read_timeout(Some(Duration::from_millis(50)))
            .expect("read timeout");
        let mut reader = BufReader::new(stream);
        let mut line = String::new();
        read_line_deadline(
            &mut reader,
            &mut line,
            Instant::now() + Duration::from_secs(5),
            &AtomicBool::new(false),
        )
        .expect("read the full line across timeouts");
        writer.join().expect("writer thread");

        assert_eq!(
            line.trim_end(),
            "{\"type\":\"progress\",\"stage\":\"handshake\"}"
        );
    }

    /// 回归（2026-11-23“一直停在 TCP 连接”）：socket 上的读超时只是“暂时没数据”，
    /// 不是断线。reader 线程若把它当成 EOF，会把 `connected` 置 false，Host 就永远
    /// 不会把会话设成 Connected，overlay 便停在默认阶段（tcp）。
    #[test]
    fn reader_loop_survives_idle_read_timeouts() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind reader probe");
        let address = listener.local_addr().expect("listener addr");
        let client = thread::spawn(move || TcpStream::connect(address).expect("connect"));
        let (server, _) = listener.accept().expect("accept reader probe");
        let mut writer = client.join().expect("client thread");
        // Same shape as the handshake phase: a short read timeout on the socket.
        server
            .set_read_timeout(Some(Duration::from_millis(50)))
            .expect("read timeout");

        let (tx, rx) = mpsc::channel();
        let connected = Arc::new(AtomicBool::new(true));
        let disconnect_requested = Arc::new(AtomicBool::new(false));
        let exit_state = Arc::new((Mutex::new(WorkerExitState::Running), Condvar::new()));
        let reader_flag = Arc::clone(&connected);
        let reader_disconnect = Arc::clone(&disconnect_requested);
        let reader_state = Arc::clone(&exit_state);
        let reader = thread::spawn(move || {
            reader_loop(
                BufReader::new(server),
                tx,
                reader_flag,
                reader_disconnect,
                reader_state,
            )
        });

        // Several idle timeouts must not end the loop.
        thread::sleep(Duration::from_millis(250));
        assert!(
            connected.load(Ordering::SeqCst),
            "an idle socket must not be reported as disconnected"
        );

        writeln!(writer, r#"{{"type":"output","data_b64":"aGk="}}"#).expect("write output");
        writer.flush().expect("flush output");
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(2)).expect("output"),
            b"hi"
        );

        drop(writer);
        reader.join().expect("reader thread");
        assert!(
            !connected.load(Ordering::SeqCst),
            "EOF really is a disconnect"
        );
    }

    #[test]
    fn wire_ssh_config_roundtrips_password() {
        let mut config = SshConnectionConfig::new(
            "example.com",
            22,
            AuthMethod::Password {
                username: "u".into(),
                password: "p".into(),
            },
        );
        config.host_key_policy = HostKeyPolicy::AcceptAnyForTesting;
        config.pty.size.columns = 120;
        let wire = WireSshConfig::from(&config);
        let back = wire.into_ssh();
        assert_eq!(back.host, "example.com");
        assert_eq!(back.port, 22);
        assert_eq!(back.pty.size.columns, 120);
        assert_eq!(back.username(), "u");
        assert_eq!(back.algorithms, yshell_ssh::SshAlgorithmPolicy::default());
    }

    /// Non-default allowlists (custom order, explicit legacy choices) must
    /// survive `WireSshConfig` -> JSON -> `into_ssh`, both on the bare wire
    /// struct and inside the real `HostToWorker::Connect` message that the
    /// out-of-process SessionWorker receives.
    #[test]
    fn wire_ssh_config_roundtrips_custom_algorithm_policy() {
        let policy = yshell_ssh::SshAlgorithmPolicy {
            kex: vec![
                "diffie-hellman-group14-sha1".to_owned(),
                "curve25519-sha256".to_owned(),
            ],
            host_key: vec!["ssh-rsa".to_owned(), "ssh-ed25519".to_owned()],
            cipher: vec!["aes256-cbc".to_owned(), "aes128-ctr".to_owned()],
            mac: vec!["hmac-sha1".to_owned(), "hmac-sha2-256".to_owned()],
            compression: vec!["zlib@openssh.com".to_owned(), "none".to_owned()],
        };
        assert_ne!(policy, yshell_ssh::SshAlgorithmPolicy::default());
        let mut config = SshConnectionConfig::new(
            "example.com",
            22,
            AuthMethod::Password {
                username: "u".into(),
                password: "p".into(),
            },
        );
        config.algorithms = policy.clone();

        // `From<&SshConnectionConfig>` copies the policy.
        let wire = WireSshConfig::from(&config);
        assert_eq!(wire.algorithms, policy);

        // Bare wire struct round-trips through JSON with the same order and
        // explicit legacy names.
        let encoded_wire = serde_json::to_string(&wire).expect("encode wire config");
        let decoded_wire: WireSshConfig =
            serde_json::from_str(&encoded_wire).expect("decode wire config");
        assert_eq!(decoded_wire.algorithms, policy);
        assert_eq!(decoded_wire.into_ssh().algorithms, policy);

        // The full Connect message the Host actually writes to the worker.
        let connect = HostToWorker::Connect {
            config: Box::new(wire),
            open_shell: true,
            interactive_keyboard: false,
        };
        let encoded = serde_json::to_string(&connect).expect("encode Connect");
        let decoded: HostToWorker = serde_json::from_str(&encoded).expect("decode Connect");
        let HostToWorker::Connect { config, .. } = decoded else {
            panic!("expected a Connect message");
        };
        assert_eq!(config.algorithms, policy);
        let back = config.into_ssh();
        assert_eq!(back.algorithms, policy);
    }

    /// Old Host/worker JSON without `algorithms` must decode to the modern
    /// default policy, never to an empty or partial allowlist.
    #[test]
    fn wire_ssh_config_without_algorithms_uses_modern_defaults() {
        let mut config = SshConnectionConfig::new(
            "example.com",
            22,
            AuthMethod::Agent {
                username: "u".into(),
            },
        );
        config.algorithms = yshell_ssh::SshAlgorithmPolicy {
            kex: vec!["diffie-hellman-group14-sha1".to_owned()],
            ..yshell_ssh::SshAlgorithmPolicy::default()
        };

        // Legacy bare WireSshConfig JSON.
        let mut value = serde_json::to_value(WireSshConfig::from(&config))
            .expect("encode wire config as value");
        let removed = value
            .as_object_mut()
            .expect("wire config object")
            .remove("algorithms");
        assert!(
            removed.is_some(),
            "algorithms must be serialized on the wire"
        );
        let legacy: WireSshConfig =
            serde_json::from_value(value).expect("decode legacy wire config");
        assert_eq!(legacy.algorithms, yshell_ssh::SshAlgorithmPolicy::default());
        assert_eq!(
            legacy.into_ssh().algorithms,
            yshell_ssh::SshAlgorithmPolicy::default()
        );

        // Legacy Connect message: `config` exists but has no `algorithms`.
        let connect = HostToWorker::Connect {
            config: Box::new(WireSshConfig::from(&config)),
            open_shell: true,
            interactive_keyboard: false,
        };
        let mut value = serde_json::to_value(&connect).expect("encode Connect as value");
        let config_value = value
            .get_mut("config")
            .and_then(|config| config.as_object_mut())
            .expect("Connect config object");
        assert!(
            config_value.remove("algorithms").is_some(),
            "Connect must carry algorithms"
        );
        let legacy_connect: HostToWorker =
            serde_json::from_value(value).expect("decode legacy Connect");
        let HostToWorker::Connect { config, .. } = legacy_connect else {
            panic!("expected a Connect message");
        };
        assert_eq!(config.algorithms, yshell_ssh::SshAlgorithmPolicy::default());
        let back = config.into_ssh();
        assert_eq!(back.algorithms, yshell_ssh::SshAlgorithmPolicy::default());
        assert!(back
            .algorithms
            .host_key
            .iter()
            .any(|name| name == "ssh-ed25519"));
        assert!(!back
            .algorithms
            .host_key
            .iter()
            .any(|name| name == "ssh-rsa"));
    }

    /// An explicit empty allowlist is a real user choice (later rejected by
    /// connection validation); the wire conversion must not replace it with
    /// the default just because the field happens to be empty.
    #[test]
    fn wire_ssh_config_keeps_explicit_empty_algorithm_lists() {
        let defaults = yshell_ssh::SshAlgorithmPolicy::default();
        let mut policy = defaults.clone();
        policy.kex.clear();
        policy.compression.clear();
        let mut config = SshConnectionConfig::new(
            "example.com",
            22,
            AuthMethod::Agent {
                username: "u".into(),
            },
        );
        config.algorithms = policy.clone();

        let encoded = serde_json::to_string(&WireSshConfig::from(&config))
            .expect("encode empty-list wire config");
        let decoded: WireSshConfig =
            serde_json::from_str(&encoded).expect("decode empty-list wire config");
        assert_eq!(decoded.algorithms, policy);
        assert!(decoded.algorithms.kex.is_empty());
        assert!(decoded.algorithms.compression.is_empty());
        assert_eq!(
            decoded.into_ssh().algorithms,
            yshell_ssh::SshAlgorithmPolicy {
                kex: Vec::new(),
                compression: Vec::new(),
                ..defaults
            }
        );
    }

    /// 回归：未知主机密钥跨进程传回 Host 时必须还带着指纹，否则 runtime
    /// 无法弹"是否信任"的窗，只能直接失败（logs2 的现象）。
    #[test]
    fn worker_failure_keeps_host_key_problem_for_the_trust_prompt() {
        let problem = HostKeyProblem::Unknown {
            host: "10.0.0.2".to_owned(),
            port: 22,
            presented: HostKeyFingerprint {
                algorithm: "ecdsa-sha2-nistp256".to_owned(),
                fingerprint: "SHA256:wm249I/oMRQaOmJYTKZvwx6nm8iCKkgtVt8exBwaXsg".to_owned(),
            },
        };
        let message = WorkerToHost::Failed {
            message: "no known host key for 10.0.0.2:22".to_owned(),
            stage: Some("host-key-verification".to_owned()),
            kind: Some("host_key_rejected".to_owned()),
            host_key: Some(Box::new(WireHostKeyProblem::from(&problem))),
            auth: None,
        };

        // Round-trip through the real wire format (NDJSON).
        let encoded = serde_json::to_string(&message).expect("encode failure");
        let decoded: WorkerToHost = serde_json::from_str(&encoded).expect("decode failure");
        let WorkerToHost::Failed {
            message,
            stage,
            kind,
            host_key,
            auth,
        } = decoded
        else {
            panic!("expected a Failed message");
        };
        assert!(auth.is_none());
        let error = worker_failure_to_error(message, stage, kind, host_key, auth);

        assert_eq!(error.kind, SshErrorKind::HostKeyRejected);
        assert_eq!(error.connection_stage, Some("host-key-verification"));
        assert_eq!(
            error.host_key_problem.as_deref(),
            Some(&problem),
            "the Host needs the presented fingerprint to show the trust prompt"
        );
    }

    /// 变更过的主机密钥也要能跨进程还原（弹窗要显示旧/新指纹）。
    #[test]
    fn wire_host_key_problem_roundtrips_a_changed_key() {
        let problem = HostKeyProblem::Changed {
            host: "10.0.0.2".to_owned(),
            port: 22,
            presented: HostKeyFingerprint {
                algorithm: "ssh-ed25519".to_owned(),
                fingerprint: "SHA256:new".to_owned(),
            },
            expected: HostKeyFingerprint {
                algorithm: "ssh-ed25519".to_owned(),
                fingerprint: "SHA256:old".to_owned(),
            },
        };
        let encoded = serde_json::to_string(&WireHostKeyProblem::from(&problem))
            .expect("encode host key problem");
        let decoded: WireHostKeyProblem =
            serde_json::from_str(&encoded).expect("decode host key problem");
        assert_eq!(decoded.into_problem(), problem);
    }

    /// 回归：认证失败跨进程传回 Host 时必须还带着分类与服务端方法表，
    /// 否则 runtime 不会弹认证窗，只会显示一条死错误。
    #[test]
    fn worker_failure_keeps_auth_context_for_the_auth_prompt() {
        let message = WorkerToHost::Failed {
            message: "Authentication failed".to_owned(),
            stage: Some("authentication".to_owned()),
            kind: Some("authentication".to_owned()),
            host_key: None,
            auth: Some(Box::new(WireAuthContext {
                problem: AuthProblemKind::InvalidCredentials.label().to_owned(),
                methods: Some(WireAuthMethods::from(
                    &AuthMethods::parse("password,publickey").expect("methods"),
                )),
            })),
        };

        let encoded = serde_json::to_string(&message).expect("encode failure");
        let decoded: WorkerToHost = serde_json::from_str(&encoded).expect("decode failure");
        let WorkerToHost::Failed {
            message,
            stage,
            kind,
            host_key,
            auth,
        } = decoded
        else {
            panic!("expected a Failed message");
        };
        assert!(host_key.is_none());
        let error = worker_failure_to_error(message, stage, kind, host_key, auth);

        assert_eq!(error.kind, SshErrorKind::Authentication);
        assert_eq!(
            error.auth_problem,
            Some(AuthProblemKind::InvalidCredentials)
        );
        let methods = error.auth_methods.expect("server method list");
        assert!(methods.password);
        assert!(methods.publickey);
        assert!(!methods.keyboard_interactive);
    }

    /// 旧 worker（不带新字段）发来的失败消息仍然可解析。
    #[test]
    fn worker_failure_without_details_still_decodes() {
        let decoded: WorkerToHost =
            serde_json::from_str(r#"{"type":"failed","message":"boom","stage":null,"kind":null}"#)
                .expect("decode legacy failure");
        let WorkerToHost::Failed {
            message,
            stage,
            kind,
            host_key,
            auth,
        } = decoded
        else {
            panic!("expected a Failed message");
        };
        let error = worker_failure_to_error(message, stage, kind, host_key, auth);
        assert_eq!(error.host_key_problem, None);
        assert_eq!(error.auth_problem, None);
        assert_eq!(error.auth_methods, None);
    }

    #[test]
    fn worker_exited_roundtrips_reason_and_decodes_legacy() {
        let with_reason = WorkerToHost::Exited {
            reason: Some("Io: transport read ([Session(-43)] transport read)".to_owned()),
        };
        let encoded = serde_json::to_string(&with_reason).expect("encode Exited");
        let decoded: WorkerToHost = serde_json::from_str(&encoded).expect("decode Exited");
        match decoded {
            WorkerToHost::Exited { reason } => {
                assert_eq!(
                    reason.as_deref(),
                    Some("Io: transport read ([Session(-43)] transport read)")
                );
            }
            other => panic!("expected Exited, got {other:?}"),
        }

        let legacy: WorkerToHost =
            serde_json::from_str(r#"{"type":"exited"}"#).expect("decode legacy Exited");
        match legacy {
            WorkerToHost::Exited { reason } => assert_eq!(reason, None),
            other => panic!("expected Exited, got {other:?}"),
        }
    }

    #[test]
    fn reader_loop_records_exit_reason_from_worker() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind reader probe");
        let address = listener.local_addr().expect("listener addr");
        let client = thread::spawn(move || TcpStream::connect(address).expect("connect"));
        let (server, _) = listener.accept().expect("accept reader probe");
        let mut writer = client.join().expect("client thread");

        let (tx, _rx) = mpsc::channel();
        let connected = Arc::new(AtomicBool::new(true));
        let disconnect_requested = Arc::new(AtomicBool::new(false));
        let exit_state = Arc::new((Mutex::new(WorkerExitState::Running), Condvar::new()));
        let reader_flag = Arc::clone(&connected);
        let reader_disconnect = Arc::clone(&disconnect_requested);
        let reader_state = Arc::clone(&exit_state);
        let reader = thread::spawn(move || {
            reader_loop(
                BufReader::new(server),
                tx,
                reader_flag,
                reader_disconnect,
                reader_state,
            )
        });

        let expected =
            "Io: failed while reading SSH stdout: transport read ([Session(-43)] transport read)";
        writeln!(
            writer,
            "{}",
            serde_json::to_string(&WorkerToHost::Exited {
                reason: Some(expected.to_owned()),
            })
            .expect("serialize")
        )
        .expect("write Exited");
        writer.flush().expect("flush");
        reader.join().expect("reader thread");

        assert!(!connected.load(Ordering::SeqCst));
        assert_eq!(
            *exit_state.0.lock().expect("lock"),
            WorkerExitState::Failed(expected.to_owned())
        );
    }

    #[test]
    fn reader_loop_distinguishes_clean_exit_from_unexpected_eof() {
        let spawn_session = |disconnect_requested_flag: bool| {
            let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind reader probe");
            let address = listener.local_addr().expect("listener addr");
            let client = thread::spawn(move || TcpStream::connect(address).expect("connect"));
            let (server, _) = listener.accept().expect("accept reader probe");
            let writer = client.join().expect("client thread");
            let session_writer = server.try_clone().expect("clone server");

            let (tx, rx) = mpsc::channel();
            let connected = Arc::new(AtomicBool::new(true));
            let disconnect_requested = Arc::new(AtomicBool::new(disconnect_requested_flag));
            let exit_state = Arc::new((Mutex::new(WorkerExitState::Running), Condvar::new()));
            let reader_flag = Arc::clone(&connected);
            let reader_disconnect = Arc::clone(&disconnect_requested);
            let reader_state = Arc::clone(&exit_state);
            let reader = thread::spawn(move || {
                reader_loop(
                    BufReader::new(server),
                    tx,
                    reader_flag,
                    reader_disconnect,
                    reader_state,
                )
            });

            let shell = WorkerShellSession {
                connected,
                disconnect_requested,
                writer: Arc::new(Mutex::new(session_writer)),
                output_rx: Mutex::new(rx),
                exit_state,
            };
            (shell, writer, reader)
        };

        // 1. Clean remote exit sends `Exited { reason: None }` -> CleanExit, no reason.
        let (shell, mut writer, reader) = spawn_session(false);
        writeln!(
            writer,
            "{}",
            serde_json::to_string(&WorkerToHost::Exited { reason: None }).expect("serialize")
        )
        .expect("write clean Exited");
        writer.flush().expect("flush");
        shell.wait_for_exit_drain(Duration::from_secs(1));
        reader.join().expect("reader clean");
        assert!(!shell.is_connected());
        assert_eq!(shell.disconnect_reason(), None);

        // 2. Dropping IPC without Exited and without disconnect_requested -> UnexpectedEof.
        let (shell, writer, reader) = spawn_session(false);
        drop(writer);
        shell.wait_for_exit_drain(Duration::from_secs(1));
        reader.join().expect("reader unexpected");
        assert!(!shell.is_connected());
        assert_eq!(
            shell.disconnect_reason().as_deref(),
            Some(UNEXPECTED_WORKER_EXIT_REASON)
        );

        // 3. Explicit disconnect -> EOF without Exited stays CleanExit.
        let (mut shell, writer, reader) = spawn_session(false);
        let _ = shell.disconnect();
        let _ = writer.shutdown(std::net::Shutdown::Both);
        drop(writer);
        shell.wait_for_exit_drain(Duration::from_secs(1));
        reader.join().expect("reader disconnected");
        assert!(!shell.is_connected());
        assert_eq!(shell.disconnect_reason(), None);
    }

    #[test]
    fn reader_loop_preserves_partial_json_across_read_timeouts() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind reader probe");
        let address = listener.local_addr().expect("listener addr");
        let client = thread::spawn(move || TcpStream::connect(address).expect("connect"));
        let (server, _) = listener.accept().expect("accept reader probe");
        let mut writer = client.join().expect("client thread");
        server
            .set_read_timeout(Some(Duration::from_millis(40)))
            .expect("read timeout");

        let (tx, rx) = mpsc::channel();
        let connected = Arc::new(AtomicBool::new(true));
        let disconnect_requested = Arc::new(AtomicBool::new(false));
        let exit_state = Arc::new((Mutex::new(WorkerExitState::Running), Condvar::new()));
        let reader_flag = Arc::clone(&connected);
        let reader_disconnect = Arc::clone(&disconnect_requested);
        let reader_state = Arc::clone(&exit_state);
        let reader = thread::spawn(move || {
            reader_loop(
                BufReader::new(server),
                tx,
                reader_flag,
                reader_disconnect,
                reader_state,
            )
        });

        writer
            .write_all(br#"{"type":"outp"#)
            .expect("write partial line");
        writer.flush().expect("flush partial line");
        thread::sleep(Duration::from_millis(120));
        writer
            .write_all(b"ut\",\"data_b64\":\"aGk=\"}\n")
            .expect("write remainder");
        writer.flush().expect("flush remainder");

        assert_eq!(
            rx.recv_timeout(Duration::from_secs(2)).expect("output"),
            b"hi"
        );
        drop(writer);
        reader.join().expect("reader thread");
    }

    #[test]
    fn live_keyboard_round_wire_messages_roundtrip() {
        let challenge = WorkerToHost::KeyboardChallenge {
            challenge_id: 7,
            name: "yshell-e2e".to_owned(),
            instruction: "Round 1 of 2: enter your password.".to_owned(),
            prompts: vec![
                WireKeyboardPrompt {
                    text: "Password: ".to_owned(),
                    echo: false,
                },
                WireKeyboardPrompt {
                    text: "Login note (optional): ".to_owned(),
                    echo: true,
                },
            ],
        };
        let line = serde_json::to_string(&challenge).expect("serialize challenge");
        assert!(line.contains(r#""type":"keyboard_challenge""#), "{line}");
        let decoded: WorkerToHost = serde_json::from_str(&line).expect("decode challenge");
        match decoded {
            WorkerToHost::KeyboardChallenge {
                challenge_id,
                name,
                instruction,
                prompts,
            } => {
                assert_eq!(challenge_id, 7);
                assert_eq!(name, "yshell-e2e");
                assert_eq!(instruction, "Round 1 of 2: enter your password.");
                assert_eq!(prompts.len(), 2);
                assert_eq!(prompts[0].text, "Password: ");
                assert!(!prompts[0].echo);
                assert!(prompts[1].echo);
            }
            other => panic!("unexpected message: {other:?}"),
        }

        let answer = HostToWorker::KeyboardAnswer {
            challenge_id: 7,
            answers: vec!["hunter2".to_owned(), String::new()],
            cancelled: false,
        };
        let line = serde_json::to_string(&answer).expect("serialize answer");
        assert!(line.contains(r#""type":"keyboard_answer""#), "{line}");
        let decoded: HostToWorker = serde_json::from_str(&line).expect("decode answer");
        match decoded {
            HostToWorker::KeyboardAnswer {
                challenge_id,
                answers,
                cancelled,
            } => {
                assert_eq!(challenge_id, 7);
                assert_eq!(answers, vec!["hunter2".to_owned(), String::new()]);
                assert!(!cancelled);
            }
            other => panic!("unexpected message: {other:?}"),
        }

        // Cancel reply: `cancelled: true`; old-style payload without the flag
        // decodes as a normal answer (serde default).
        let cancel = HostToWorker::KeyboardAnswer {
            challenge_id: 8,
            answers: Vec::new(),
            cancelled: true,
        };
        let decoded: HostToWorker =
            serde_json::from_str(&serde_json::to_string(&cancel).expect("serialize cancel"))
                .expect("decode cancel");
        assert!(matches!(
            decoded,
            HostToWorker::KeyboardAnswer {
                challenge_id: 8,
                cancelled: true,
                ..
            }
        ));
        let legacy: HostToWorker =
            serde_json::from_str(r#"{"type":"keyboard_answer","challenge_id":9,"answers":["x"]}"#)
                .expect("legacy answer without cancelled flag");
        assert!(matches!(
            legacy,
            HostToWorker::KeyboardAnswer {
                challenge_id: 9,
                cancelled: false,
                ..
            }
        ));
    }
}
