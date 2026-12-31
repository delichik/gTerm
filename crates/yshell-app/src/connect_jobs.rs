//! Async SSH connect jobs (WP1): run the handshake on a worker thread.
//!
//! Pattern mirrors [`crate::sftp_jobs`]: the UI thread submits a job and drains
//! [`ConnectJobMessage`]s from the app Timer. Stage progress comes from
//! [`yshell_ssh::with_connection_stage_hook`] hooked into `RealConnectionAttempt`.
//!
//! Terminal connects (`open_shell`) run in an out-of-process SessionWorker by
//! default (D38). SFTP-only connects stay in-process. Set `YSHELL_INPROCESS_SSH=1`
//! to force the legacy in-process path (tests / debugging).

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{
    atomic::{AtomicBool, AtomicU64, Ordering},
    mpsc::{Receiver, Sender},
    Arc, Mutex,
};
use std::time::Duration;

use base64::engine::general_purpose::{STANDARD as B64, STANDARD_NO_PAD};
use base64::Engine as _;
use yshell_plugin_wire::{
    ProxyCloseRequest, ProxyOpenRequest, SignRequest, CAPABILITY_KEY_PROVIDER,
    CAPABILITY_PROXY_PROVIDER, CAPABILITY_VERSION,
};
use yshell_ssh::{
    with_connection_stage_hook, ExternalPublicKey, ExternalSigner, ExternalSignerConfig,
    KeyboardInteractiveChallenge, KeyboardInteractivePrompter, KeyboardInteractiveResponse,
    RealConnectionStage, ShellSession, SignerError, SshConnectionConfig, SshError, SshErrorKind,
    SshTransport, SUPPORTED_EXTERNAL_KEY_ALGORITHM,
};

use crate::host::plugins::{proxy_config_from_endpoint, PluginCallError, PluginHost};
use crate::host::session_ipc::{self, SessionWorkerChild, WorkerTunnelHandle};

const PLUGIN_KEY_LIST_TIMEOUT: Duration = Duration::from_secs(15);
const PLUGIN_KEY_SIGN_TIMEOUT: Duration = Duration::from_secs(30);
const PLUGIN_PROXY_OPEN_TIMEOUT: Duration = Duration::from_secs(20);
const PLUGIN_PROXY_CLOSE_TIMEOUT: Duration = Duration::from_secs(5);

static PROXY_REQUEST_SEQ: AtomicU64 = AtomicU64::new(0);

/// Work item for the connect worker.
#[derive(Debug, Clone)]
pub struct ConnectJobSpec {
    pub session_key: String,
    pub ssh_config: SshConnectionConfig,
    /// When true, Finished failure uses the password-retry status kind.
    pub password_retry: bool,
    /// When true, success status uses the reconnect wording.
    pub is_reconnect: bool,
    /// Open a shell channel after authentication (terminal tabs). SFTP tabs
    /// connect the transport only and open the SFTP subsystem lazily.
    pub open_shell: bool,
    /// Config dir + Host generation for SessionWorker spawn / run-state.
    pub config_dir: PathBuf,
    pub generation: u64,
    /// Answer a keyboard-interactive authentication live, one server challenge
    /// at a time, through [`ConnectJobMessage::KeyboardChallenge`] instead of
    /// the single-secret prompter. Set when the effective auth method is
    /// `KeyboardInteractive` with an empty pre-collected secret.
    pub interactive_keyboard: bool,
    /// Host plugin hub used by `key.provider` / `proxy.provider` connections.
    /// Such connections always stay in-process (see `should_use_session_worker`).
    pub plugin_hub: Option<PluginHost>,
}

/// Transport parameters for a non-SSH interactive connection (Telnet/serial).
#[derive(Debug, Clone)]
pub enum ProtocolConnectSpec {
    Telnet(yshell_transport::telnet::TelnetConfig),
    Serial(yshell_transport::serial::SerialConfig),
}

/// Work item for a background Telnet/serial connect. These run on their own
/// thread (never on the UI thread and never behind the sequential SSH queue).
#[derive(Debug, Clone)]
pub struct ProtocolConnectJobSpec {
    pub session_key: String,
    /// When true, success status uses the reconnect wording.
    pub is_reconnect: bool,
    pub transport: ProtocolConnectSpec,
}

/// Messages the worker sends back to the UI thread.
#[derive(Debug)]
pub enum ConnectJobMessage {
    Progress {
        session_key: String,
        /// Overlay stage id: `tcp` / `handshake` / `host-key` / `auth` / `shell`.
        stage: String,
    },
    Finished {
        session_key: String,
        password_retry: bool,
        is_reconnect: bool,
        outcome: ConnectJobOutcome,
    },
    /// A real server `SSH_MSG_USERAUTH_INFO_REQUEST` round is waiting for the
    /// user's answers. The connection worker is blocked until the UI responds
    /// through [`ConnectJobHandle::answer_keyboard`] (or cancels the job).
    KeyboardChallenge {
        session_key: String,
        challenge_id: u64,
        challenge: KeyboardInteractiveChallenge,
    },
    /// Real tunnel lifecycle from the out-of-process SessionWorker, routed
    /// through this channel so the existing Host tick (`apply_connect_job_message`)
    /// updates tunnel rows. Emitted only from the worker's real forwarder.
    TunnelStatus {
        session_key: String,
        tunnel_id: String,
        /// `starting` / `listening` / `active` / `failed` / `stopped`.
        state: String,
        bound_address: Option<String>,
        message: Option<String>,
    },
    /// A background Telnet/serial connect attempt finished.
    TransportFinished {
        session_key: String,
        is_reconnect: bool,
        outcome: ProtocolConnectOutcome,
    },
}

/// How a Telnet/serial connect job ended.
#[derive(Debug)]
pub enum ProtocolConnectOutcome {
    Succeeded { shell: Box<dyn ShellSession> },
    Failed { message: String },
    Cancelled,
}

/// How a connect job ended.
#[derive(Debug)]
pub enum ConnectJobOutcome {
    Succeeded {
        /// Present for in-process connects (SFTP-only or `YSHELL_INPROCESS_SSH`).
        /// Out-of-process SessionWorker keeps the transport in the child.
        transport: Option<SshTransport>,
        /// `None` for SFTP-only tabs (the transport is connected but no shell
        /// channel was opened).
        shell: Option<Box<dyn ShellSession>>,
        /// Out-of-process worker child for Host Job / run-state tracking.
        worker: Option<SessionWorkerChild>,
        /// Out-of-process worker tunnel control handle (`None` for in-process
        /// connects, which have no SessionWorker to forward on).
        tunnel: Option<WorkerTunnelHandle>,
        /// Plugin proxy lease owned by the live connection. Dropped/closed on
        /// disconnect, failed attach, session removal or app exit.
        proxy_lease: Option<PluginProxyLease>,
    },
    Failed {
        error: SshError,
    },
    Cancelled,
}

/// Owns one plugin `proxy.open` lease. Closing sends `proxy.close` on a
/// background thread so dropping it from the Host main loop never blocks; the
/// close is idempotent and also runs from [`Drop`].
pub struct PluginProxyLease {
    hub: PluginHost,
    plugin_id: String,
    request_id: String,
    closed: AtomicBool,
}

impl PluginProxyLease {
    fn new(hub: PluginHost, plugin_id: String, request_id: String) -> Self {
        Self {
            hub,
            plugin_id,
            request_id,
            closed: AtomicBool::new(false),
        }
    }

    /// Sends `proxy.close` once. Safe to call from the Host main loop: the
    /// blocking plugin RPC runs on a short-lived background thread.
    pub fn close(&self) {
        if self.closed.swap(true, Ordering::SeqCst) {
            return;
        }
        let hub = self.hub.clone();
        let plugin_id = self.plugin_id.clone();
        let request_id = self.request_id.clone();
        let spawned = std::thread::Builder::new()
            .name("yshell-plugin-proxy-close".to_owned())
            .spawn(move || {
                let _ = hub.proxy_close(
                    &plugin_id,
                    &ProxyCloseRequest { request_id },
                    PLUGIN_PROXY_CLOSE_TIMEOUT,
                );
            });
        if spawned.is_err() {
            // Thread creation failed: fall back to a bounded direct close.
            let _ = self.hub.proxy_close(
                &self.plugin_id,
                &ProxyCloseRequest {
                    request_id: self.request_id.clone(),
                },
                PLUGIN_PROXY_CLOSE_TIMEOUT,
            );
        }
    }
}

impl Drop for PluginProxyLease {
    fn drop(&mut self) {
        self.close();
    }
}

impl std::fmt::Debug for PluginProxyLease {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("PluginProxyLease")
            .field("plugin_id", &self.plugin_id)
            .field("request_id", &self.request_id)
            .finish()
    }
}

/// [`ExternalSigner`] bridge that forwards raw SSH challenges to the plugin's
/// `key.sign`. The private key never leaves the plugin process.
struct PluginExternalSigner {
    hub: PluginHost,
    plugin_id: String,
    key_id: String,
}

impl ExternalSigner for PluginExternalSigner {
    fn sign(
        &mut self,
        algorithm: &str,
        data: &[u8],
        cancel: &dyn Fn() -> bool,
    ) -> Result<Vec<u8>, SignerError> {
        if cancel() {
            return Err(SignerError::Cancelled);
        }
        let request = SignRequest {
            key_id: self.key_id.clone(),
            algorithm: algorithm.to_owned(),
            data_base64: B64.encode(data),
        };
        let response = self
            .hub
            .key_sign(&self.plugin_id, &request, PLUGIN_KEY_SIGN_TIMEOUT)
            .map_err(signer_error_from_plugin)?;
        if cancel() {
            return Err(SignerError::Cancelled);
        }
        let signature = decode_plugin_base64(&response.signature_base64, "key.sign signature")
            .map_err(SignerError::failed)?;
        if signature.is_empty() {
            return Err(SignerError::failed(
                "plugin key.sign returned an empty signature",
            ));
        }
        Ok(signature)
    }
}

fn signer_error_from_plugin(error: PluginCallError) -> SignerError {
    match error {
        PluginCallError::Cancelled => SignerError::Cancelled,
        PluginCallError::Timeout => {
            SignerError::failed("plugin key.sign timed out while signing the SSH challenge")
        }
        other => SignerError::failed(other.to_string()),
    }
}

fn decode_plugin_base64(value: &str, field: &str) -> Result<Vec<u8>, String> {
    let text = value.trim();
    if text.is_empty() {
        return Err(format!("{field} is empty"));
    }
    B64.decode(text.as_bytes())
        .or_else(|_| STANDARD_NO_PAD.decode(text.as_bytes()))
        .map_err(|error| format!("invalid base64 in {field}: {error}"))
}

fn connect_cancelled_error() -> SshError {
    SshError::new(SshErrorKind::Timeout, "connect cancelled")
}

fn plugin_key_error(plugin_id: &str, stage: &str, detail: impl std::fmt::Display) -> SshError {
    SshError::configuration(format!("plugin `{plugin_id}` {stage} failed: {detail}"))
        .with_connection_stage(RealConnectionStage::Authentication.label())
}

fn plugin_proxy_error(plugin_id: &str, stage: &str, detail: impl std::fmt::Display) -> SshError {
    SshError::configuration(format!("plugin `{plugin_id}` {stage} failed: {detail}"))
        .with_connection_stage(RealConnectionStage::ProxyNegotiation.label())
}

fn resolve_plugin_public_key(
    hub: &PluginHost,
    signer: &ExternalSignerConfig,
    cancel: &AtomicBool,
) -> Result<ExternalPublicKey, SshError> {
    if cancel.load(Ordering::SeqCst) {
        return Err(connect_cancelled_error());
    }
    if !hub.supports_capability(
        &signer.plugin_id,
        CAPABILITY_KEY_PROVIDER,
        CAPABILITY_VERSION,
    ) {
        return Err(SshError::configuration(format!(
            "plugin `{}` does not provide SSH keys",
            signer.plugin_id
        ))
        .with_connection_stage(RealConnectionStage::Authentication.label()));
    }
    let keys = hub
        .key_list(&signer.plugin_id, PLUGIN_KEY_LIST_TIMEOUT)
        .map_err(|error| plugin_key_error(&signer.plugin_id, "key.list", error))?;
    if cancel.load(Ordering::SeqCst) {
        return Err(connect_cancelled_error());
    }
    let key = keys
        .iter()
        .find(|key| key.id == signer.key_id)
        .ok_or_else(|| {
            SshError::configuration(format!(
                "plugin `{}` does not offer the key `{}`",
                signer.plugin_id, signer.key_id
            ))
            .with_connection_stage(RealConnectionStage::Authentication.label())
        })?;
    if key.algorithm != SUPPORTED_EXTERNAL_KEY_ALGORITHM {
        return Err(SshError::configuration(format!(
            "plugin `{}` key `{}` uses unsupported algorithm `{}` (expected {SUPPORTED_EXTERNAL_KEY_ALGORITHM})",
            signer.plugin_id, signer.key_id, key.algorithm
        ))
        .with_connection_stage(RealConnectionStage::Authentication.label()));
    }
    let blob =
        decode_plugin_base64(&key.public_key_base64, "key.list public key").map_err(|error| {
            SshError::configuration(format!(
                "plugin `{}` key `{}` public key is invalid: {error}",
                signer.plugin_id, signer.key_id
            ))
            .with_connection_stage(RealConnectionStage::Authentication.label())
        })?;
    let public_key = ExternalPublicKey::ssh_ed25519(blob);
    public_key.validate().map_err(|error| {
        SshError::configuration(format!(
            "plugin `{}` key `{}` public key is invalid: {error}",
            signer.plugin_id, signer.key_id
        ))
        .with_connection_stage(RealConnectionStage::Authentication.label())
    })?;
    Ok(public_key)
}

fn next_proxy_request_id() -> String {
    let sequence = PROXY_REQUEST_SEQ
        .fetch_add(1, Ordering::Relaxed)
        .saturating_add(1);
    format!("yshell-plugin-proxy-{}-{sequence}", std::process::id())
}

fn open_plugin_proxy(
    hub: &PluginHost,
    plugin_id: &str,
    config: &SshConnectionConfig,
    cancel: &AtomicBool,
) -> Result<(yshell_ssh::ProxyConfig, PluginProxyLease), SshError> {
    if cancel.load(Ordering::SeqCst) {
        return Err(connect_cancelled_error());
    }
    if !hub.supports_capability(plugin_id, CAPABILITY_PROXY_PROVIDER, CAPABILITY_VERSION) {
        return Err(SshError::configuration(format!(
            "plugin `{plugin_id}` does not provide a proxy"
        ))
        .with_connection_stage(RealConnectionStage::ProxyNegotiation.label()));
    }
    let request_id = next_proxy_request_id();
    let request = ProxyOpenRequest {
        target_host: config.host.clone(),
        target_port: config.port,
        request_id: request_id.clone(),
    };
    let endpoint = hub
        .proxy_open(plugin_id, &request, PLUGIN_PROXY_OPEN_TIMEOUT)
        .map_err(|error| plugin_proxy_error(plugin_id, "proxy.open", error))?;
    if cancel.load(Ordering::SeqCst) {
        let _ = hub.proxy_close(
            plugin_id,
            &ProxyCloseRequest { request_id },
            PLUGIN_PROXY_CLOSE_TIMEOUT,
        );
        return Err(connect_cancelled_error()
            .with_connection_stage(RealConnectionStage::ProxyNegotiation.label()));
    }
    let lease = PluginProxyLease::new(hub.clone(), plugin_id.to_owned(), request_id);
    match proxy_config_from_endpoint(&endpoint) {
        Ok(proxy) => Ok((proxy, lease)),
        Err(error) => {
            lease.close();
            Err(plugin_proxy_error(plugin_id, "proxy.open endpoint", error))
        }
    }
}

/// UI-thread handle: submit / cancel / forget connect jobs.
#[derive(Debug)]
pub struct ConnectJobHandle {
    tx: Sender<ConnectJob>,
    cancels: HashMap<String, Arc<AtomicBool>>,
    keyboard: Arc<KeyboardRelay>,
    /// Sender half of the connect-job message channel. The in-process tunnel
    /// forwarder (SFTP-only / debug connections without a SessionWorker) sends
    /// its real `TunnelStatus` events here so the normal Host tick applies
    /// them just like SessionWorker tunnel events.
    messages: Sender<ConnectJobMessage>,
}

struct ConnectJob {
    spec: ConnectJobSpec,
    cancel: Arc<AtomicBool>,
}

impl ConnectJobHandle {
    fn new(
        tx: Sender<ConnectJob>,
        keyboard: Arc<KeyboardRelay>,
        messages: Sender<ConnectJobMessage>,
    ) -> Self {
        Self {
            tx,
            cancels: HashMap::new(),
            keyboard,
            messages,
        }
    }

    /// A cloneable sender for in-process tunnel lifecycle events.
    pub(crate) fn tunnel_events(&self) -> Sender<ConnectJobMessage> {
        self.messages.clone()
    }

    /// Submits a connect job. Replaces any in-flight cancel flag for the same session.
    pub fn submit(&mut self, spec: ConnectJobSpec) -> bool {
        let session_key = spec.session_key.clone();
        let cancel = Arc::new(AtomicBool::new(false));
        let job = ConnectJob {
            spec,
            cancel: cancel.clone(),
        };
        if self.tx.send(job).is_err() {
            return false;
        }
        self.cancels.insert(session_key, cancel);
        true
    }

    /// Submits a Telnet/serial connect on a dedicated background thread.
    /// Returns `false` when the worker thread could not be spawned.
    pub fn submit_protocol(&mut self, spec: ProtocolConnectJobSpec) -> bool {
        let session_key = spec.session_key.clone();
        let cancel = Arc::new(AtomicBool::new(false));
        let worker_cancel = Arc::clone(&cancel);
        let messages = self.messages.clone();
        let spawned = std::thread::Builder::new()
            .name("yshell-protocol-connect".to_owned())
            .spawn(move || {
                let outcome = run_protocol_connect(&spec, &worker_cancel);
                let _ = messages.send(ConnectJobMessage::TransportFinished {
                    session_key: spec.session_key.clone(),
                    is_reconnect: spec.is_reconnect,
                    outcome,
                });
            });
        if spawned.is_err() {
            return false;
        }
        self.cancels.insert(session_key, cancel);
        true
    }

    pub fn cancel(&mut self, session_key: &str) -> bool {
        match self.cancels.get(session_key) {
            Some(flag) => {
                flag.store(true, Ordering::SeqCst);
                true
            }
            None => false,
        }
    }

    pub fn forget(&mut self, session_key: &str) {
        self.cancels.remove(session_key);
    }

    /// Deliver the user's answer for the pending keyboard-interactive round
    /// `challenge_id` to the blocked connection worker. Returns `false` when
    /// that challenge is no longer waiting (stale or already cancelled).
    pub fn answer_keyboard(
        &self,
        challenge_id: u64,
        response: KeyboardInteractiveResponse,
    ) -> bool {
        self.keyboard.answer(challenge_id, response)
    }

    /// Test hook: register the worker-side receiver for `challenge_id` so the
    /// runtime's answer routing can be asserted without a live SSH server.
    #[cfg(test)]
    pub(crate) fn test_register_keyboard(
        &self,
        challenge_id: u64,
    ) -> Receiver<KeyboardInteractiveResponse> {
        self.keyboard.register(challenge_id)
    }
}

/// Relay between connection workers (in-process prompter or out-of-process
/// SessionWorker IPC thread) and the Host UI thread for one keyboard round.
#[derive(Debug, Default)]
struct KeyboardRelay {
    next_id: AtomicU64,
    pending: Mutex<HashMap<u64, Sender<KeyboardInteractiveResponse>>>,
}

impl KeyboardRelay {
    fn next_challenge_id(&self) -> u64 {
        // Start at 1 so ids are never confused with an empty/absent value.
        self.next_id.fetch_add(1, Ordering::SeqCst) + 1
    }

    fn register(&self, challenge_id: u64) -> Receiver<KeyboardInteractiveResponse> {
        let (tx, rx) = std::sync::mpsc::channel();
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

    fn answer(&self, challenge_id: u64, response: KeyboardInteractiveResponse) -> bool {
        let sender = self
            .pending
            .lock()
            .ok()
            .and_then(|mut pending| pending.remove(&challenge_id));
        sender.is_some_and(|sender| sender.send(response).is_ok())
    }
}

/// Emit one real server challenge to the Host UI and block the connecting
/// thread until the user submits that round, cancels, or the job is cancelled.
fn ask_keyboard_ui(
    relay: &KeyboardRelay,
    msg_tx: &Sender<ConnectJobMessage>,
    session_key: &str,
    cancel: &AtomicBool,
    challenge_id: u64,
    challenge: &KeyboardInteractiveChallenge,
) -> KeyboardInteractiveResponse {
    let rx = relay.register(challenge_id);
    let sent = msg_tx
        .send(ConnectJobMessage::KeyboardChallenge {
            session_key: session_key.to_owned(),
            challenge_id,
            challenge: challenge.clone(),
        })
        .is_ok();
    if !sent {
        relay.forget(challenge_id);
        return KeyboardInteractiveResponse::Cancelled;
    }
    loop {
        if cancel.load(Ordering::SeqCst) {
            relay.forget(challenge_id);
            return KeyboardInteractiveResponse::Cancelled;
        }
        match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(response) => return response,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                return KeyboardInteractiveResponse::Cancelled;
            }
        }
    }
}

/// In-process prompter: each server challenge round becomes a
/// [`ConnectJobMessage::KeyboardChallenge`] and the answer is awaited from the
/// UI thread through the shared [`KeyboardRelay`].
struct BridgeKeyboardPrompter {
    session_key: String,
    msg_tx: Sender<ConnectJobMessage>,
    relay: Arc<KeyboardRelay>,
    cancel: Arc<AtomicBool>,
}

impl KeyboardInteractivePrompter for BridgeKeyboardPrompter {
    fn respond(&mut self, challenge: &KeyboardInteractiveChallenge) -> KeyboardInteractiveResponse {
        let challenge_id = self.relay.next_challenge_id();
        ask_keyboard_ui(
            &self.relay,
            &self.msg_tx,
            &self.session_key,
            &self.cancel,
            challenge_id,
            challenge,
        )
    }
}

/// Spawns the connect worker and returns the UI handle plus drain receiver.
pub fn start_connect_job_worker() -> (ConnectJobHandle, Receiver<ConnectJobMessage>) {
    let (job_tx, job_rx) = std::sync::mpsc::channel::<ConnectJob>();
    let (msg_tx, msg_rx) = std::sync::mpsc::channel::<ConnectJobMessage>();
    let keyboard = Arc::new(KeyboardRelay::default());
    let worker_keyboard = Arc::clone(&keyboard);
    let handle_messages = msg_tx.clone();
    let spawned = std::thread::Builder::new()
        .name("yshell-connect-jobs".to_owned())
        .spawn(move || worker_loop(job_rx, msg_tx, worker_keyboard));
    if spawned.is_err() {
        // Channel still works; submissions fail when the receiver is gone.
    }
    (
        ConnectJobHandle::new(job_tx, keyboard, handle_messages),
        msg_rx,
    )
}

fn worker_loop(
    job_rx: Receiver<ConnectJob>,
    msg_tx: Sender<ConnectJobMessage>,
    keyboard: Arc<KeyboardRelay>,
) {
    while let Ok(job) = job_rx.recv() {
        let session_key = job.spec.session_key.clone();
        let password_retry = job.spec.password_retry;
        let is_reconnect = job.spec.is_reconnect;
        let outcome = run_connect(&job, &msg_tx, &keyboard);
        if msg_tx
            .send(ConnectJobMessage::Finished {
                session_key,
                password_retry,
                is_reconnect,
                outcome,
            })
            .is_err()
        {
            return;
        }
    }
}

fn run_connect(
    job: &ConnectJob,
    msg_tx: &Sender<ConnectJobMessage>,
    keyboard: &Arc<KeyboardRelay>,
) -> ConnectJobOutcome {
    if job.cancel.load(Ordering::SeqCst) {
        return ConnectJobOutcome::Cancelled;
    }

    let session_key = job.spec.session_key.clone();
    let _ = msg_tx.send(ConnectJobMessage::Progress {
        session_key: session_key.clone(),
        stage: overlay_stage_id(RealConnectionStage::TcpConnect).to_owned(),
    });

    if should_use_session_worker(&job.spec) {
        return run_connect_out_of_process(job, msg_tx, keyboard);
    }

    let progress_tx = msg_tx.clone();
    let progress_key = session_key.clone();
    let mut prompter = BridgeKeyboardPrompter {
        session_key: session_key.clone(),
        msg_tx: msg_tx.clone(),
        relay: Arc::clone(keyboard),
        cancel: Arc::clone(&job.cancel),
    };
    let ssh_config = job.spec.ssh_config.clone();
    let result = with_connection_stage_hook(
        move |stage| {
            let _ = progress_tx.send(ConnectJobMessage::Progress {
                session_key: progress_key.clone(),
                stage: overlay_stage_id(stage).to_owned(),
            });
        },
        || connect_for_job(&job.spec, &ssh_config, &mut prompter, &job.cancel),
    );

    if job.cancel.load(Ordering::SeqCst) {
        if let Ok((transport, _, lease)) = result {
            transport.close();
            if let Some(lease) = lease {
                lease.close();
            }
        }
        return ConnectJobOutcome::Cancelled;
    }

    match result {
        Ok((transport, shell, proxy_lease)) => ConnectJobOutcome::Succeeded {
            transport: Some(transport),
            shell,
            worker: None,
            tunnel: None,
            proxy_lease,
        },
        Err(error) => ConnectJobOutcome::Failed { error },
    }
}

/// Runs a blocking Telnet/serial connect off the UI thread. Cancellation is
/// checked before and after the blocking call; a shell that finished after the
/// user cancelled is disconnected instead of being handed to the Host.
fn run_protocol_connect(
    spec: &ProtocolConnectJobSpec,
    cancel: &Arc<AtomicBool>,
) -> ProtocolConnectOutcome {
    if cancel.load(Ordering::SeqCst) {
        return ProtocolConnectOutcome::Cancelled;
    }
    match &spec.transport {
        ProtocolConnectSpec::Telnet(config) => {
            match yshell_transport::telnet::TelnetSession::connect(config) {
                Ok(mut session) => {
                    if cancel.load(Ordering::SeqCst) {
                        let _ = session.disconnect();
                        ProtocolConnectOutcome::Cancelled
                    } else {
                        ProtocolConnectOutcome::Succeeded {
                            shell: Box::new(session),
                        }
                    }
                }
                Err(error) => {
                    if cancel.load(Ordering::SeqCst) {
                        ProtocolConnectOutcome::Cancelled
                    } else {
                        ProtocolConnectOutcome::Failed {
                            message: error.to_string(),
                        }
                    }
                }
            }
        }
        ProtocolConnectSpec::Serial(config) => {
            match yshell_transport::serial::SerialSession::open(config) {
                Ok(mut session) => {
                    if cancel.load(Ordering::SeqCst) {
                        let _ = session.disconnect();
                        ProtocolConnectOutcome::Cancelled
                    } else {
                        ProtocolConnectOutcome::Succeeded {
                            shell: Box::new(session),
                        }
                    }
                }
                Err(error) => {
                    if cancel.load(Ordering::SeqCst) {
                        ProtocolConnectOutcome::Cancelled
                    } else {
                        ProtocolConnectOutcome::Failed {
                            message: error.to_string(),
                        }
                    }
                }
            }
        }
    }
}

fn should_use_session_worker(spec: &ConnectJobSpec) -> bool {
    // Plugin-backed authentication/proxy needs the Host plugin hub on the
    // connecting thread. The out-of-process SessionWorker has no plugin RPC
    // channel, so these connections take the real in-process SSH path.
    if spec.ssh_config.uses_plugin_provider() {
        return false;
    }
    if !spec.open_shell {
        return false;
    }
    if crate::host::ensure::env_flag("YSHELL_TEST_INPROCESS_SSH") {
        return false;
    }
    // Tests that drive connect_jobs without a real binary should stay in-process.
    if cfg!(test) {
        return false;
    }
    true
}

fn run_connect_out_of_process(
    job: &ConnectJob,
    msg_tx: &Sender<ConnectJobMessage>,
    keyboard: &Arc<KeyboardRelay>,
) -> ConnectJobOutcome {
    let session_key = job.spec.session_key.clone();
    let progress_tx = msg_tx.clone();
    let progress_key = session_key.clone();
    let relay = Arc::clone(keyboard);
    let challenge_tx = msg_tx.clone();
    let challenge_key = session_key.clone();
    let challenge_cancel = Arc::clone(&job.cancel);
    let mut on_keyboard = move |challenge_id: u64,
                                challenge: &KeyboardInteractiveChallenge|
          -> KeyboardInteractiveResponse {
        ask_keyboard_ui(
            &relay,
            &challenge_tx,
            &challenge_key,
            &challenge_cancel,
            challenge_id,
            challenge,
        )
    };
    let result = session_ipc::connect_via_session_worker(
        &job.spec.config_dir,
        &job.spec.session_key,
        job.spec.generation,
        &job.spec.ssh_config,
        job.spec.open_shell,
        job.spec.interactive_keyboard,
        &job.cancel,
        Box::new(move |stage| {
            let _ = progress_tx.send(ConnectJobMessage::Progress {
                session_key: progress_key.clone(),
                stage,
            });
        }),
        Some(&mut on_keyboard),
        Some(msg_tx.clone()),
    );

    if job.cancel.load(Ordering::SeqCst) {
        if let Ok((mut shell, worker, _tunnel)) = result {
            let _ = shell.disconnect();
            let _ = crate::host::liveness::terminate_pid(worker.pid);
        }
        return ConnectJobOutcome::Cancelled;
    }

    match result {
        Ok((shell, worker, tunnel)) => ConnectJobOutcome::Succeeded {
            transport: None,
            shell: Some(Box::new(shell)),
            worker: Some(worker),
            tunnel: Some(tunnel),
            proxy_lease: None,
        },
        Err(error) => ConnectJobOutcome::Failed { error },
    }
}

/// Connects a real SSH transport, resolving plugin-provided keys and proxies on
/// the calling background thread. Shared by in-process connect jobs and the
/// Host-local tunnel forwarder.
///
/// `config.auth` must carry the placeholder username when
/// `config.external_signer` is set.
pub(crate) fn connect_transport(
    config: &SshConnectionConfig,
    hub: Option<&PluginHost>,
    interactive_keyboard: bool,
    prompter: Option<&mut dyn KeyboardInteractivePrompter>,
    cancel: &AtomicBool,
) -> Result<(SshTransport, Option<PluginProxyLease>), SshError> {
    let mut effective = config.clone();
    let lease = match effective.proxy_provider.clone() {
        Some(provider) => {
            let Some(hub) = hub else {
                return Err(SshError::configuration(
                    "plugin proxy connections require the Host plugin hub",
                )
                .with_connection_stage(RealConnectionStage::ProxyNegotiation.label()));
            };
            let (proxy, lease) = open_plugin_proxy(hub, &provider.plugin_id, config, cancel)?;
            effective.proxy = proxy;
            Some(lease)
        }
        None => None,
    };
    let connect_result = if let Some(external) = effective.external_signer.clone() {
        let Some(hub) = hub else {
            if let Some(lease) = lease {
                lease.close();
            }
            return Err(SshError::configuration(
                "plugin key authentication requires the Host plugin hub",
            )
            .with_connection_stage(RealConnectionStage::Authentication.label()));
        };
        if cancel.load(Ordering::SeqCst) {
            if let Some(lease) = lease {
                lease.close();
            }
            return Err(connect_cancelled_error()
                .with_connection_stage(RealConnectionStage::Authentication.label()));
        }
        let public_key = match resolve_plugin_public_key(hub, &external, cancel) {
            Ok(public_key) => public_key,
            Err(error) => {
                if let Some(lease) = lease {
                    lease.close();
                }
                return Err(error);
            }
        };
        let mut signer = PluginExternalSigner {
            hub: hub.clone(),
            plugin_id: external.plugin_id,
            key_id: external.key_id,
        };
        SshTransport::connect_with_external_signer_cancellable(
            &effective,
            &public_key,
            &mut signer,
            &|| cancel.load(Ordering::SeqCst),
        )
    } else if interactive_keyboard {
        let Some(prompter) = prompter else {
            if let Some(lease) = lease {
                lease.close();
            }
            return Err(SshError::configuration(
                "interactive keyboard authentication requires a prompter",
            )
            .with_connection_stage(RealConnectionStage::Authentication.label()));
        };
        SshTransport::connect_with_interactive_keyboard(&effective, prompter)
    } else {
        SshTransport::connect(&effective)
    };
    match connect_result {
        Ok(transport) => Ok((transport, lease)),
        Err(error) => {
            if let Some(lease) = lease {
                lease.close();
            }
            Err(error)
        }
    }
}

#[allow(clippy::type_complexity)]
fn connect_for_job(
    spec: &ConnectJobSpec,
    ssh_config: &SshConnectionConfig,
    prompter: &mut BridgeKeyboardPrompter,
    cancel: &AtomicBool,
) -> Result<
    (
        SshTransport,
        Option<Box<dyn ShellSession>>,
        Option<PluginProxyLease>,
    ),
    SshError,
> {
    let (transport, lease) = connect_transport(
        ssh_config,
        spec.plugin_hub.as_ref(),
        spec.interactive_keyboard,
        Some(prompter),
        cancel,
    )?;
    if !spec.open_shell {
        return Ok((transport, None, lease));
    }
    match transport.open_shell(&ssh_config.pty) {
        Ok(shell) => Ok((transport, Some(shell), lease)),
        Err(error) => {
            transport.close();
            if let Some(lease) = lease {
                lease.close();
            }
            Err(error)
        }
    }
}

/// Maps internal stages onto the five overlay stages the UI expects.
pub fn overlay_stage_id(stage: RealConnectionStage) -> &'static str {
    match stage {
        RealConnectionStage::Prepared
        | RealConnectionStage::ProxyNegotiation
        | RealConnectionStage::TcpConnect => "tcp",
        RealConnectionStage::SshHandshake => "handshake",
        RealConnectionStage::HostKeyVerification => "host-key",
        RealConnectionStage::Authentication => "auth",
        RealConnectionStage::PtyRequest | RealConnectionStage::ShellOpen => "shell",
        RealConnectionStage::Connected => "connected",
        RealConnectionStage::Disconnected | RealConnectionStage::Failed => "failed",
    }
}

/// Maps an [`SshError`] stage label (or kind) onto an overlay stage id.
pub fn overlay_stage_from_error(error: &SshError) -> &'static str {
    if let Some(stage) = error.connection_stage {
        return match stage {
            "prepared" | "proxy-negotiation" | "tcp-connect" => "tcp",
            "ssh-handshake" => "handshake",
            "host-key-verification" => "host-key",
            "authentication" => "auth",
            "pty-request" | "shell-open" => "shell",
            "connected" => "connected",
            _ => "failed",
        };
    }
    match error.kind {
        yshell_ssh::SshErrorKind::Dns | yshell_ssh::SshErrorKind::TcpConnect => "tcp",
        yshell_ssh::SshErrorKind::Proxy => "tcp",
        yshell_ssh::SshErrorKind::Handshake => "handshake",
        yshell_ssh::SshErrorKind::HostKeyRejected => "host-key",
        yshell_ssh::SshErrorKind::Authentication => "auth",
        yshell_ssh::SshErrorKind::Channel => "shell",
        _ => "failed",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keyboard_relay_answers_the_waiting_worker_for_the_exact_challenge_id() {
        let relay = KeyboardRelay::default();
        let first = relay.next_challenge_id();
        let second = relay.next_challenge_id();
        assert_ne!(first, second);
        assert_eq!(first, 1, "ids start at 1 so 0 can mean 'none'");

        let rx = relay.register(first);
        let rx2 = relay.register(second);
        // Only the waiting challenge id gets the answer; unknown ids fail.
        assert!(!relay.answer(first + 100, KeyboardInteractiveResponse::Cancelled));
        assert!(relay.answer(
            first,
            KeyboardInteractiveResponse::Answers(vec!["hunter2".to_owned(), String::new()])
        ));
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(1))
                .expect("round 1 reply"),
            KeyboardInteractiveResponse::Answers(vec!["hunter2".to_owned(), String::new()])
        );
        // A round is answered once: a duplicate submit is rejected.
        assert!(!relay.answer(first, KeyboardInteractiveResponse::Cancelled));

        assert!(relay.answer(second, KeyboardInteractiveResponse::Cancelled));
        assert_eq!(
            rx2.recv_timeout(Duration::from_secs(1))
                .expect("round 2 reply"),
            KeyboardInteractiveResponse::Cancelled
        );
    }

    #[test]
    fn ask_keyboard_ui_emits_the_real_challenge_and_blocks_until_the_ui_answers() {
        use yshell_ssh::Prompt;

        let relay = Arc::new(KeyboardRelay::default());
        let (msg_tx, msg_rx) = std::sync::mpsc::channel::<ConnectJobMessage>();
        let cancel = Arc::new(AtomicBool::new(false));
        let challenge = KeyboardInteractiveChallenge::new(
            "yshell-e2e",
            "Round 1 of 2: enter your password.",
            vec![
                Prompt::new("Password: ", false),
                Prompt::new("Login note (optional): ", true),
            ],
        );
        let worker_relay = Arc::clone(&relay);
        let worker_tx = msg_tx.clone();
        let worker_cancel = Arc::clone(&cancel);
        let worker_challenge = challenge.clone();
        let worker = std::thread::spawn(move || {
            ask_keyboard_ui(
                &worker_relay,
                &worker_tx,
                "session-a",
                &worker_cancel,
                11,
                &worker_challenge,
            )
        });
        let message = msg_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("challenge reaches the UI");
        let ConnectJobMessage::KeyboardChallenge {
            session_key,
            challenge_id,
            challenge: received,
        } = message
        else {
            panic!("expected a keyboard challenge, got {message:?}");
        };
        assert_eq!(session_key, "session-a");
        assert_eq!(challenge_id, 11);
        assert_eq!(received, challenge);
        assert!(
            !relay.answer(challenge_id + 1, KeyboardInteractiveResponse::Cancelled),
            "the wrong challenge id must not release the worker"
        );
        assert!(relay.answer(
            challenge_id,
            KeyboardInteractiveResponse::Answers(vec!["hunter2".to_owned(), String::new()])
        ));
        assert_eq!(
            worker.join().expect("worker thread"),
            KeyboardInteractiveResponse::Answers(vec!["hunter2".to_owned(), String::new()])
        );
    }

    #[test]
    fn ask_keyboard_ui_returns_cancelled_when_the_job_is_cancelled() {
        let relay = Arc::new(KeyboardRelay::default());
        let (msg_tx, msg_rx) = std::sync::mpsc::channel::<ConnectJobMessage>();
        let cancel = Arc::new(AtomicBool::new(true));
        let challenge = KeyboardInteractiveChallenge::new(
            "",
            "",
            vec![yshell_ssh::Prompt::new("OTP: ", false)],
        );
        let response = ask_keyboard_ui(&relay, &msg_tx, "session-a", &cancel, 21, &challenge);
        assert_eq!(response, KeyboardInteractiveResponse::Cancelled);
        let message = msg_rx.try_recv().expect("challenge still reached the UI");
        assert!(matches!(
            message,
            ConnectJobMessage::KeyboardChallenge {
                challenge_id: 21,
                ..
            }
        ));
    }
}
