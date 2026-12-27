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

use yshell_ssh::{
    with_connection_stage_hook, KeyboardInteractiveChallenge, KeyboardInteractivePrompter,
    KeyboardInteractiveResponse, RealConnectionStage, ShellSession, SshConnectionConfig, SshError,
    SshTransport,
};

use crate::host::session_ipc::{self, SessionWorkerChild, WorkerTunnelHandle};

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
    },
    Failed {
        error: SshError,
    },
    Cancelled,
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
    let result = with_connection_stage_hook(
        move |stage| {
            let _ = progress_tx.send(ConnectJobMessage::Progress {
                session_key: progress_key.clone(),
                stage: overlay_stage_id(stage).to_owned(),
            });
        },
        || connect_for_job(&job.spec, &mut prompter),
    );

    if job.cancel.load(Ordering::SeqCst) {
        if let Ok((transport, _)) = result {
            transport.close();
        }
        return ConnectJobOutcome::Cancelled;
    }

    match result {
        Ok((transport, shell)) => ConnectJobOutcome::Succeeded {
            transport: Some(transport),
            shell,
            worker: None,
            tunnel: None,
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
        },
        Err(error) => ConnectJobOutcome::Failed { error },
    }
}

fn connect_for_job(
    spec: &ConnectJobSpec,
    prompter: &mut BridgeKeyboardPrompter,
) -> Result<(SshTransport, Option<Box<dyn ShellSession>>), SshError> {
    let transport = if spec.interactive_keyboard {
        SshTransport::connect_with_interactive_keyboard(&spec.ssh_config, prompter)?
    } else {
        SshTransport::connect(&spec.ssh_config)?
    };
    if !spec.open_shell {
        return Ok((transport, None));
    }
    match transport.open_shell(&spec.ssh_config.pty) {
        Ok(shell) => Ok((transport, Some(shell))),
        Err(error) => {
            transport.close();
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
