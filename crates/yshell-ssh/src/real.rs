//! Real SSH transport via libssh2 (`ssh2`).

use std::cell::RefCell;
use std::collections::VecDeque;
use std::io;
use std::io::Read;
use std::io::Write;
use std::net::{TcpStream, ToSocketAddrs};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ssh2::{Channel, KeyboardInteractivePrompt, MethodType, Session};

use crate::{
    algorithms::{apply_algorithm_preferences, SshAlgorithmCategory, SshAlgorithmPolicy},
    auth::{
        AuthAttempt, AuthAttemptKind, AuthMethods, AuthProblemKind, KeyboardInteractiveChallenge,
        KeyboardInteractivePrompter, KeyboardInteractiveResponse, Prompt, ScriptedPrompter,
        SingleSecretPrompter,
    },
    channel::ShellSession,
    client::{ExecOutput, ShellAdapter, SshAdapter, SshConnectionConfig},
    error::{SshError, SshErrorKind, SshResult},
    forwarding::TunnelConfig,
    host_key::{HostKeyPolicy, KnownHosts},
    proxy::{connect_via_proxy, ProxyConfig},
    pty::PtySize,
    signer::{ExternalPublicKey, ExternalSigner, SignerError},
    AuthMethod, PtyConfig,
};

#[derive(Debug, Clone, Default)]
pub struct RealSshAdapter;

type ConnectionStageHook = RefCell<Option<Box<dyn FnMut(RealConnectionStage)>>>;

thread_local! {
    /// Optional stage progress hook installed by the app connect-job worker so
    /// UI overlays can show TCP → handshake → host-key → auth → shell without
    /// polling the attempt struct across threads.
    static CONNECTION_STAGE_HOOK: ConnectionStageHook = const { RefCell::new(None) };
}

/// Runs `f` while forwarding [`RealConnectionAttempt::advance_to`] updates to `hook`.
pub fn with_connection_stage_hook<R>(
    hook: impl FnMut(RealConnectionStage) + 'static,
    f: impl FnOnce() -> R,
) -> R {
    CONNECTION_STAGE_HOOK.with(|cell| {
        *cell.borrow_mut() = Some(Box::new(hook));
    });
    let result = f();
    CONNECTION_STAGE_HOOK.with(|cell| {
        *cell.borrow_mut() = None;
    });
    result
}

fn notify_connection_stage(stage: RealConnectionStage) {
    CONNECTION_STAGE_HOOK.with(|cell| {
        if let Some(hook) = cell.borrow_mut().as_mut() {
            hook(stage);
        }
    });
}

/// Compatibility wrapper that applies the modern default [`SshAlgorithmPolicy`]
/// (all five categories, including KEX) to `session` before the handshake.
///
/// It uses the same strict [`apply_algorithm_preferences`] path as real
/// connections: no shorter preference list is ever tried and no libssh2 default
/// is substituted by this function. Keep `ext-info-c` /
/// `kex-strict-c-v00@openssh.com` out of the allowlist — libssh2 1.11.1+
/// re-appends them inside `method_pref`.
///
/// The original `-> ()` signature is kept for existing callers. On failure the
/// error is logged and the caller should abort before `handshake`; new code
/// should call [`apply_algorithm_preferences`] with
/// `SshConnectionConfig::algorithms` directly and propagate the error.
pub fn apply_preferred_kex_methods(session: &Session) {
    let policy = SshAlgorithmPolicy::default();
    match apply_algorithm_preferences(session, &policy) {
        Ok(()) => tracing::debug!(
            target: "yshell::ssh",
            "applied the default ordered SSH algorithm allowlists before handshake"
        ),
        Err(error) => tracing::error!(
            target: "yshell::ssh",
            kind = ?error.kind,
            error = %error.message,
            "failed to apply the default SSH algorithm allowlists before handshake; \
             no shorter fallback list will be applied"
        ),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RealAuthStrategy {
    Password,
    PrivateKey {
        key_path: String,
        has_passphrase: bool,
    },
    Agent,
    KeyboardInteractive,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RealConnectionPlan {
    pub host: String,
    pub port: u16,
    pub username: String,
    pub auth: AuthMethod,
    pub auth_strategy: RealAuthStrategy,
    pub host_key_policy: HostKeyPolicy,
    pub known_hosts: KnownHosts,
    pub proxy: ProxyConfig,
    pub tunnels: Vec<TunnelConfig>,
    pub pty: PtyConfig,
    pub connect_timeout: Duration,
    /// Ordered algorithm allowlists captured from the connection config.
    pub algorithms: SshAlgorithmPolicy,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RealConnectionStage {
    Prepared,
    ProxyNegotiation,
    TcpConnect,
    SshHandshake,
    HostKeyVerification,
    Authentication,
    PtyRequest,
    ShellOpen,
    Connected,
    Disconnected,
    Failed,
}

impl RealConnectionStage {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Prepared => "prepared",
            Self::ProxyNegotiation => "proxy-negotiation",
            Self::TcpConnect => "tcp-connect",
            Self::SshHandshake => "ssh-handshake",
            Self::HostKeyVerification => "host-key-verification",
            Self::Authentication => "authentication",
            Self::PtyRequest => "pty-request",
            Self::ShellOpen => "shell-open",
            Self::Connected => "connected",
            Self::Disconnected => "disconnected",
            Self::Failed => "failed",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RealTransportAction {
    NegotiateProxy {
        protocol: &'static str,
        address: String,
    },
    OpenTcpSocket {
        address: String,
    },
    PerformSshHandshake {
        server: String,
    },
    VerifyHostKey {
        server: String,
        policy: HostKeyPolicy,
    },
    Authenticate {
        username: String,
        strategy: RealAuthStrategy,
    },
    RequestPty {
        term: String,
        columns: u16,
        rows: u16,
    },
    OpenShell,
    None,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RealTransportActionOutcome {
    Pending,
    Blocked,
    Completed,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RealTransportActionRecord {
    pub action: RealTransportAction,
    pub outcome: RealTransportActionOutcome,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RealTransportExecutionReport {
    pub stage: RealConnectionStage,
    pub action: RealTransportAction,
    pub record: Option<RealTransportActionRecord>,
    pub summary: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RealConnectionSnapshot {
    pub stage: RealConnectionStage,
    pub note: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RealConnectionAttempt {
    pub plan: RealConnectionPlan,
    pub stage: RealConnectionStage,
    pub history: Vec<RealConnectionSnapshot>,
    pub action_log: Vec<RealTransportActionRecord>,
    /// Server advertised authentication methods learned after the handshake
    /// (`None` = not queried yet or the server did not return a list).
    pub auth_methods: Option<AuthMethods>,
    /// Wall clock anchor for per-stage timings in the connection log.
    started_at: Instant,
}

#[derive(Debug)]
pub struct RealShellSessionPlaceholder {
    pub attempt: RealConnectionAttempt,
    pending_output: VecDeque<Vec<u8>>,
    transport: RealShellTransport,
}

#[derive(Debug)]
enum RealShellTransport {
    Scaffold,
    Native(RealNativeShellSession),
}

struct RealNativeShellSession {
    session: Session,
    channel: Channel,
    closed: bool,
    disconnect_reported: bool,
    opened_at: Instant,
    last_activity: Instant,
    first_output_logged: bool,
    pending_error: Option<SshError>,
}

impl RealSshAdapter {
    pub fn plan_connection(&self, config: &SshConnectionConfig) -> SshResult<RealConnectionPlan> {
        config.validate()?;
        Ok(RealConnectionPlan {
            host: config.host.clone(),
            port: config.port,
            username: config.username().to_owned(),
            auth: config.auth.clone(),
            auth_strategy: RealAuthStrategy::from_auth_method(&config.auth),
            host_key_policy: config.host_key_policy.clone(),
            known_hosts: config.known_hosts.clone(),
            proxy: config.proxy.clone(),
            tunnels: config.tunnels.clone(),
            pty: config.pty.clone(),
            connect_timeout: config.connect_timeout,
            algorithms: config.algorithms.clone(),
        })
    }

    pub fn scaffold_shell_session(
        &self,
        config: &SshConnectionConfig,
    ) -> SshResult<RealShellSessionPlaceholder> {
        Ok(RealShellSessionPlaceholder {
            attempt: RealConnectionAttempt::prepared(self.plan_connection(config)?),
            pending_output: VecDeque::new(),
            transport: RealShellTransport::Scaffold,
        })
    }
}

impl RealAuthStrategy {
    fn from_auth_method(auth: &AuthMethod) -> Self {
        match auth {
            AuthMethod::Password { .. } => Self::Password,
            AuthMethod::PrivateKey {
                key_path,
                passphrase,
                ..
            } => Self::PrivateKey {
                key_path: key_path.clone(),
                has_passphrase: passphrase.is_some(),
            },
            AuthMethod::Agent { .. } => Self::Agent,
            AuthMethod::KeyboardInteractive { .. } => Self::KeyboardInteractive,
        }
    }
}

/// Bridges the public [`KeyboardInteractivePrompter`] to the ssh2 callback.
///
/// libssh2 calls this once per `SSH_MSG_USERAUTH_INFO_REQUEST` round within a
/// single `userauth_keyboard_interactive` call, so multi-round challenges work
/// through repeated `respond` calls.
struct Ssh2KeyboardInteractivePrompter<'a> {
    inner: &'a mut dyn KeyboardInteractivePrompter,
    cancelled: bool,
    challenges: Vec<KeyboardInteractiveChallenge>,
}

impl<'a> Ssh2KeyboardInteractivePrompter<'a> {
    fn new(inner: &'a mut dyn KeyboardInteractivePrompter) -> Self {
        Self {
            inner,
            cancelled: false,
            challenges: Vec::new(),
        }
    }

    fn was_cancelled(&self) -> bool {
        self.cancelled
    }

    fn challenges(&self) -> &[KeyboardInteractiveChallenge] {
        &self.challenges
    }
}

impl KeyboardInteractivePrompt for Ssh2KeyboardInteractivePrompter<'_> {
    fn prompt<'a>(
        &mut self,
        name: &str,
        instructions: &str,
        prompts: &[ssh2::Prompt<'a>],
    ) -> Vec<String> {
        let challenge = KeyboardInteractiveChallenge::new(
            name,
            instructions,
            prompts
                .iter()
                .map(|prompt| Prompt {
                    text: prompt.text.to_string(),
                    echo: prompt.echo,
                })
                .collect(),
        );
        let prompt_count = challenge.prompt_count();
        match self.inner.respond(&challenge) {
            KeyboardInteractiveResponse::Answers(answers) => {
                self.challenges.push(challenge);
                normalize_prompt_answers(answers, prompt_count)
            }
            KeyboardInteractiveResponse::Cancelled => {
                self.challenges.push(challenge);
                self.cancelled = true;
                vec![String::new(); prompt_count]
            }
        }
    }
}

fn normalize_prompt_answers(answers: Vec<String>, prompt_count: usize) -> Vec<String> {
    let mut answers = answers;
    answers.truncate(prompt_count);
    answers.resize(prompt_count, String::new());
    answers
}

fn describe_challenges(challenges: &[KeyboardInteractiveChallenge]) -> String {
    if challenges.is_empty() {
        return "none".to_owned();
    }
    challenges
        .iter()
        .map(|challenge| {
            let name = challenge.name.trim();
            let instruction = challenge.instruction.trim();
            let prompts = challenge
                .prompts
                .iter()
                .map(|prompt| format!("`{}` echo={}", prompt.text.trim(), prompt.echo))
                .collect::<Vec<_>>()
                .join("; ");
            if name.is_empty() && instruction.is_empty() {
                format!("round[prompts={prompts}]")
            } else {
                format!("round[name={name} instruction={instruction} prompts={prompts}]")
            }
        })
        .collect::<Vec<_>>()
        .join(" | ")
}

/// Outcome of one raw native authentication call (before classification).
struct NativeAuthCall {
    outcome: Result<(), ssh2::Error>,
    cancelled: bool,
    prompt_log: Option<String>,
}

impl NativeAuthCall {
    fn new(outcome: Result<(), ssh2::Error>) -> Self {
        Self {
            outcome,
            cancelled: false,
            prompt_log: None,
        }
    }
}

fn native_keyboard_interactive_call(
    session: &Session,
    username: &str,
    prompter: &mut dyn KeyboardInteractivePrompter,
) -> NativeAuthCall {
    let mut adapter = Ssh2KeyboardInteractivePrompter::new(prompter);
    let outcome = session.userauth_keyboard_interactive(username, &mut adapter);
    NativeAuthCall {
        outcome,
        cancelled: adapter.was_cancelled(),
        prompt_log: Some(describe_challenges(adapter.challenges())),
    }
}

fn run_configured_native_auth(session: &Session, auth: &AuthMethod) -> NativeAuthCall {
    match auth {
        AuthMethod::Password { username, password } => {
            NativeAuthCall::new(session.userauth_password(username, password))
        }
        AuthMethod::PrivateKey {
            username,
            key_path,
            passphrase,
        } => NativeAuthCall::new(session.userauth_pubkey_file(
            username,
            None,
            Path::new(key_path),
            passphrase.as_deref(),
        )),
        AuthMethod::Agent { username } => NativeAuthCall::new(session.userauth_agent(username)),
        AuthMethod::KeyboardInteractive { username, secret } => native_keyboard_interactive_call(
            session,
            username,
            &mut SingleSecretPrompter::new(secret.clone()),
        ),
    }
}

fn run_native_auth_attempt(session: &Session, attempt: &AuthAttempt) -> NativeAuthCall {
    match attempt {
        AuthAttempt::Password { username, password } => {
            NativeAuthCall::new(session.userauth_password(username, password))
        }
        AuthAttempt::PublicKey {
            username,
            key_path,
            passphrase,
        } => NativeAuthCall::new(session.userauth_pubkey_file(
            username,
            None,
            Path::new(key_path),
            passphrase.as_deref(),
        )),
        AuthAttempt::Agent { username } => NativeAuthCall::new(session.userauth_agent(username)),
        AuthAttempt::KeyboardInteractive {
            username,
            responses,
        } => native_keyboard_interactive_call(
            session,
            username,
            &mut ScriptedPrompter::new(responses.clone()),
        ),
    }
}

fn strategy_from_attempt(attempt: &AuthAttempt) -> RealAuthStrategy {
    match attempt {
        AuthAttempt::Password { .. } => RealAuthStrategy::Password,
        AuthAttempt::PublicKey {
            key_path,
            passphrase,
            ..
        } => RealAuthStrategy::PrivateKey {
            key_path: key_path.clone(),
            has_passphrase: passphrase.is_some(),
        },
        AuthAttempt::Agent { .. } => RealAuthStrategy::Agent,
        AuthAttempt::KeyboardInteractive { .. } => RealAuthStrategy::KeyboardInteractive,
    }
}

/// libssh2 error codes relevant to authentication (`libssh2.h`).
const LIBSSH2_ERROR_PASSWORD_EXPIRED: i32 = -15;
const LIBSSH2_ERROR_METHOD_NONE: i32 = -17;
const LIBSSH2_ERROR_AUTHENTICATION_FAILED: i32 = -18;
const LIBSSH2_ERROR_PUBLICKEY_UNVERIFIED: i32 = -19;
const LIBSSH2_ERROR_METHOD_NOT_SUPPORTED: i32 = -33;
const LIBSSH2_ERROR_EAGAIN: i32 = -37;

/// Seconds of idle SSH I/O before libssh2 sends a keepalive probe.
/// Matches common client defaults (OpenSSH `ServerAliveInterval` style).
const NATIVE_SSH_KEEPALIVE_INTERVAL_SECS: u32 = 15;

/// Upper bound for graceful channel/session close during disconnect.
/// Interactive shells clear the session timeout to 0 (infinite), so switching
/// back to blocking mode without a finite timeout can hang indefinitely on a
/// dead or half-open TCP connection.
const NATIVE_SSH_DISCONNECT_TIMEOUT: Duration = Duration::from_secs(2);

/// Cap how many bytes a single `poll_output` drain buffers so a fast remote
/// producer cannot balloon memory or starve control writes like `Ctrl+C`.
const MAX_DRAIN_BYTES_PER_POLL: usize = 64 * 1024;

fn should_send_keepalive(last_activity: Instant, now: Instant, interval: Duration) -> bool {
    now.saturating_duration_since(last_activity) >= interval
}

fn describe_channel_read_failure(
    stream_name: &str,
    io_error: &io::Error,
    ssh2_detail: Option<&str>,
) -> String {
    match ssh2_detail {
        Some(detail) if !detail.is_empty() => {
            format!("failed while reading SSH {stream_name}: {io_error} ({detail})")
        }
        _ => format!("failed while reading SSH {stream_name}: {io_error}"),
    }
}

fn format_channel_read_error(
    session: &Session,
    channel: &Channel,
    stream_name: &str,
    io_error: &io::Error,
    opened_at: Instant,
) -> SshError {
    let last_error = ssh2::Error::last_session_error(session);
    let eof = channel.eof();
    let exit_status = channel.exit_status().ok();
    let elapsed_ms = opened_at.elapsed().as_millis();
    let ssh2_detail = last_error.as_ref().map(ToString::to_string);
    tracing::warn!(
        target: "yshell::ssh",
        stream = stream_name,
        io_kind = ?io_error.kind(),
        io_error = %io_error,
        ssh2_code = ?last_error.as_ref().map(ssh2::Error::code),
        ssh2_message = last_error.as_ref().map(ssh2::Error::message).unwrap_or(""),
        eof,
        exit_status,
        elapsed_ms,
        "ssh channel read failed"
    );
    SshError::new(
        SshErrorKind::Io,
        describe_channel_read_failure(stream_name, io_error, ssh2_detail.as_deref()),
    )
}

fn resize_nonblocking_pty(channel: &mut Channel, size: PtySize) -> SshResult<()> {
    let mut retries = 0u32;
    loop {
        match channel.request_pty_size(
            size.columns as u32,
            size.rows as u32,
            Some(size.pixel_width as u32),
            Some(size.pixel_height as u32),
        ) {
            Ok(()) => return Ok(()),
            Err(error) if error.code() == ssh2::ErrorCode::Session(LIBSSH2_ERROR_EAGAIN) => {
                retries += 1;
                if retries > 500 {
                    return Err(SshError::new(
                        SshErrorKind::Channel,
                        format!(
                            "SSH PTY resize to {}x{} stalled waiting for backpressure to clear",
                            size.columns, size.rows
                        ),
                    ));
                }
                std::thread::sleep(Duration::from_millis(2));
            }
            Err(error) => {
                return Err(SshError::new(
                    SshErrorKind::Channel,
                    format!(
                        "failed to resize SSH PTY to {}x{}: {error}",
                        size.columns, size.rows
                    ),
                ));
            }
        }
    }
}

fn ssh2_error_code(error: &ssh2::Error) -> Option<i32> {
    match error.code() {
        ssh2::ErrorCode::Session(code) => Some(code),
        ssh2::ErrorCode::SFTP(_) => None,
    }
}

/// Classify a failed native authentication call.
///
/// `method_allowed` is `Some(false)` when the server advertised a method list
/// that does not contain the attempted method; it wins over the error code.
fn classify_native_auth_problem(
    code: Option<i32>,
    method_allowed: Option<bool>,
) -> AuthProblemKind {
    if method_allowed == Some(false) {
        return AuthProblemKind::MethodNotAllowed;
    }
    match code {
        Some(LIBSSH2_ERROR_METHOD_NOT_SUPPORTED) => AuthProblemKind::MethodNotAllowed,
        Some(LIBSSH2_ERROR_METHOD_NONE) => AuthProblemKind::OtherMethodRequired,
        Some(LIBSSH2_ERROR_PASSWORD_EXPIRED)
        | Some(LIBSSH2_ERROR_AUTHENTICATION_FAILED)
        | Some(LIBSSH2_ERROR_PUBLICKEY_UNVERIFIED) => AuthProblemKind::InvalidCredentials,
        _ => AuthProblemKind::OtherMethodRequired,
    }
}

/// Best-effort query of the server advertised auth methods.
///
/// A missing list (empty result) or a query failure is reported as `None`, so
/// the caller falls back to "try the configured method + manual choice".
fn query_native_auth_methods(session: &Session, username: &str) -> Option<AuthMethods> {
    match session.auth_methods(username) {
        Ok(list) => AuthMethods::parse(list),
        Err(_) => None,
    }
}

/// Record the outcome of one native authentication call and classify failures.
fn finish_native_auth_call(
    session: &Session,
    attempt: &mut RealConnectionAttempt,
    action: RealTransportAction,
    kind: AuthAttemptKind,
    call: NativeAuthCall,
    success_detail: String,
) -> SshResult<()> {
    if session.authenticated() {
        attempt.record_action(
            action,
            RealTransportActionOutcome::Completed,
            success_detail,
        );
        return Ok(());
    }

    let NativeAuthCall {
        outcome,
        cancelled,
        prompt_log,
    } = call;
    // Log the server's actual answer (libssh2 code + message) next to the
    // method we offered. A bare "invalid credentials" in the UI cannot tell a
    // wrong password from a server that silently disallows password auth.
    if let Some(error) = outcome.as_ref().err() {
        tracing::warn!(
            target: "yshell::ssh",
            method = kind.label(),
            code = ?error.code(),
            error = %error,
            cancelled,
            server_auth_banner = %session.banner().unwrap_or(""),
            elapsed_ms = attempt.started_at.elapsed().as_millis(),
            "ssh authentication failed"
        );
    }
    let detail = if cancelled {
        "native keyboard-interactive authentication was cancelled by the user".to_owned()
    } else {
        let mut detail = match &outcome {
            Ok(()) => format!(
                "native `{}` authentication did not complete: the session is still unauthenticated",
                kind.label()
            ),
            Err(error) => format!("native `{}` authentication failed: {error}", kind.label()),
        };
        if let Some(prompts) = &prompt_log {
            detail.push_str(&format!("; prompts={prompts}"));
        }
        detail
    };
    let problem = if cancelled {
        AuthProblemKind::Cancelled
    } else {
        classify_native_auth_problem(
            outcome.as_ref().err().and_then(ssh2_error_code),
            attempt.auth_methods.map(|methods| methods.allows(kind)),
        )
    };
    let methods = attempt.auth_methods;
    attempt.record_action(action, RealTransportActionOutcome::Failed, detail.clone());
    attempt.mark_failed(detail.clone());
    Err(SshError::new(SshErrorKind::Authentication, detail).with_auth_context(methods, problem))
}

impl SshAdapter for RealSshAdapter {
    type Session = RealConnectionAttempt;

    fn connect(&self, config: &SshConnectionConfig) -> SshResult<Self::Session> {
        RealConnectionAttempt::begin(self.plan_connection(config)?)
    }

    fn exec(&self, session: &mut Self::Session, command: &str) -> SshResult<ExecOutput> {
        if command.trim().is_empty() {
            return Err(SshError::new(
                SshErrorKind::Configuration,
                "exec command must not be empty",
            ));
        }
        let native_session = connect_authenticated_native_session(session)?;
        execute_native_exec(native_session, session, command)
    }

    fn disconnect(&self, mut session: Self::Session) -> SshResult<()> {
        session.mark_disconnected("Connection attempt was closed before live transport existed.");
        Ok(())
    }

    fn auth_methods(&self, session: &Self::Session) -> SshResult<Option<AuthMethods>> {
        Ok(session.auth_methods)
    }

    /// Perform one authentication attempt against a freshly established native
    /// transport (TCP connect + handshake + host key verification), then
    /// release it.
    ///
    /// This is the per-attempt primitive for N4 retries: on failure the error
    /// carries [`SshError::auth_problem`] and [`SshError::auth_methods`]. The
    /// default `exec` / `open_shell` paths keep performing their own automatic
    /// authentication and are not affected.
    fn authenticate_with(
        &self,
        session: &mut Self::Session,
        attempt: AuthAttempt,
    ) -> SshResult<()> {
        if attempt.username().trim().is_empty() {
            return Err(SshError::configuration("ssh username must not be empty"));
        }
        let native_session = establish_native_session(session)?;
        if attempt.username() != session.plan.username {
            // The method list is per-username; refresh it when the attempt
            // targets a different account than the connection plan.
            session.auth_methods = query_native_auth_methods(&native_session, attempt.username());
        }
        let call = run_native_auth_attempt(&native_session, &attempt);
        let kind = attempt.kind();
        let username = attempt.username().to_owned();
        finish_native_auth_call(
            &native_session,
            session,
            RealTransportAction::Authenticate {
                username: username.clone(),
                strategy: strategy_from_attempt(&attempt),
            },
            kind,
            call,
            format!(
                "native `{}` authentication succeeded as `{username}`",
                kind.label()
            ),
        )?;
        session.mark_disconnected(
            "Single-attempt native authentication completed; the transport was released.",
        );
        Ok(())
    }

    /// Keyboard-interactive authentication with an interactive prompter
    /// (multi-round, cancellable) against a freshly established native
    /// transport, which is released after the attempt.
    fn authenticate_keyboard_interactive(
        &self,
        session: &mut Self::Session,
        username: &str,
        prompter: &mut dyn KeyboardInteractivePrompter,
    ) -> SshResult<()> {
        if username.trim().is_empty() {
            return Err(SshError::configuration("ssh username must not be empty"));
        }
        let native_session = establish_native_session(session)?;
        if username != session.plan.username {
            // The method list is per-username; refresh it for the prompted account.
            session.auth_methods = query_native_auth_methods(&native_session, username);
        }
        let call = native_keyboard_interactive_call(&native_session, username, prompter);
        finish_native_auth_call(
            &native_session,
            session,
            RealTransportAction::Authenticate {
                username: username.to_owned(),
                strategy: RealAuthStrategy::KeyboardInteractive,
            },
            AuthAttemptKind::KeyboardInteractive,
            call,
            format!("native keyboard-interactive authentication succeeded as `{username}`"),
        )?;
        session.mark_disconnected(
            "Single-attempt native authentication completed; the transport was released.",
        );
        Ok(())
    }
}

impl ShellAdapter for RealSshAdapter {
    type Shell = RealShellSessionPlaceholder;

    fn open_shell(&self, config: &SshConnectionConfig) -> SshResult<Self::Shell> {
        let mut shell = self.scaffold_shell_session(config)?;
        shell.begin_connection_attempt()?;
        Ok(shell)
    }
}

impl ShellSession for RealShellSessionPlaceholder {
    fn is_connected(&self) -> bool {
        match &self.transport {
            RealShellTransport::Scaffold => self.attempt.stage == RealConnectionStage::Connected,
            RealShellTransport::Native(session) => session.is_connected(),
        }
    }

    fn poll_output(&mut self) -> SshResult<Vec<u8>> {
        if let Some(chunk) = self.pending_output.pop_front() {
            return Ok(chunk);
        }
        match &mut self.transport {
            RealShellTransport::Scaffold => {
                self.refresh_transport_state();
                Ok(self.pending_output.pop_front().unwrap_or_default())
            }
            RealShellTransport::Native(session) => {
                session.drain_into(&mut self.pending_output)?;
                if self.pending_output.is_empty() {
                    self.refresh_transport_state();
                }
                Ok(self.pending_output.pop_front().unwrap_or_default())
            }
        }
    }

    fn write_input(&mut self, bytes: &[u8]) -> SshResult<()> {
        match &mut self.transport {
            RealShellTransport::Scaffold => {
                let printable = String::from_utf8_lossy(bytes).replace('\r', "\\r");
                // D1：脚手架回显只进日志，不再写终端网格（pending_output 只承载远端数据）。
                tracing::debug!(
                    target: "yshell::ssh",
                    stage = self.attempt.stage.label(),
                    input = %printable,
                    "real-shell scaffold buffered local input; no remote transport is wired yet"
                );
                Ok(())
            }
            RealShellTransport::Native(session) => session.write_input(bytes),
        }
    }

    fn resize_pty(&mut self, size: PtySize) -> SshResult<()> {
        self.attempt.plan.pty.size = size;
        match &mut self.transport {
            RealShellTransport::Scaffold => tracing::debug!(
                target: "yshell::ssh",
                stage = self.attempt.stage.label(),
                columns = size.columns,
                rows = size.rows,
                "real-shell scaffold updated the planned PTY"
            ),
            RealShellTransport::Native(session) => session.resize_pty(size)?,
        }
        Ok(())
    }

    fn disconnect(&mut self) -> SshResult<()> {
        match &mut self.transport {
            RealShellTransport::Scaffold => {
                self.attempt.mark_disconnected(
                    "Shell scaffold was closed before any live transport existed.",
                );
                tracing::debug!(
                    target: "yshell::ssh",
                    "real-shell scaffold marked the session as disconnected before any live transport existed"
                );
                Ok(())
            }
            RealShellTransport::Native(session) => {
                session.disconnect()?;
                self.attempt.mark_disconnected(
                    "SSH shell session was explicitly disconnected by the runtime.",
                );
                // D1：运行时诊断只进日志；真实会话状态由 refresh_transport_state 播报。
                tracing::debug!(
                    target: "yshell::ssh",
                    "SSH shell session was disconnected by the runtime"
                );
                Ok(())
            }
        }
    }
}

impl RealShellSessionPlaceholder {
    fn begin_connection_attempt(&mut self) -> SshResult<()> {
        // D1：连接计划/阶段推进属于内部诊断，只进日志，不写终端网格。
        for line in self.attempt.begin_transcript_lines() {
            tracing::debug!(target: "yshell::ssh", "real transport scaffold: {line}");
        }
        let report = self.attempt.execute_current_action()?;
        tracing::debug!(
            target: "yshell::ssh",
            action = %report.summary(),
            "real transport executed the current scaffold action"
        );
        if self.attempt.stage != report.stage {
            tracing::debug!(
                target: "yshell::ssh",
                stage = self.attempt.stage.label(),
                note = self.attempt.stage_note(self.attempt.stage),
                "real transport scaffold advanced"
            );
        }
        self.try_start_live_shell()?;
        Ok(())
    }

    fn try_start_live_shell(&mut self) -> SshResult<()> {
        // `ProxyNegotiation` / `TcpConnect` = the socket has not been opened
        // yet (the scaffold no longer dials), `SshHandshake` = a caller
        // advanced past the dial.
        if !matches!(
            self.attempt.stage,
            RealConnectionStage::ProxyNegotiation
                | RealConnectionStage::TcpConnect
                | RealConnectionStage::SshHandshake
        ) {
            return Ok(());
        }
        if !self.attempt.plan.tunnels.is_empty() {
            tracing::debug!(
                target: "yshell::ssh",
                "SSH shell startup does not provision tunnel forwards yet; the session stays on the scaffold path"
            );
            return Ok(());
        }

        tracing::info!(target: "yshell::ssh", "opening a SSH session inside yshell-ssh");
        let session = RealNativeShellSession::connect(&mut self.attempt)?;
        tracing::debug!(
            target: "yshell::ssh",
            stage = self.attempt.stage.label(),
            note = self.attempt.stage_note(self.attempt.stage),
            "transport is live"
        );
        self.transport = RealShellTransport::Native(session);
        Ok(())
    }

    fn refresh_transport_state(&mut self) {
        let native_disconnected = match &mut self.transport {
            RealShellTransport::Native(session) => {
                if session.is_connected() {
                    None
                } else {
                    session.take_disconnect_notice()
                }
            }
            _ => None,
        };
        if let Some(notice) = native_disconnected {
            self.pending_output.push_back(notice.clone().into_bytes());
            self.attempt.mark_disconnected("SSH shell session closed.");
        }
    }
}

impl RealAuthStrategy {
    pub const fn label(&self) -> &'static str {
        match self {
            Self::Password => "password",
            Self::PrivateKey { .. } => "private-key",
            Self::Agent => "agent",
            Self::KeyboardInteractive => "keyboard-interactive",
        }
    }
}

impl HostKeyPolicy {
    pub const fn label(&self) -> &'static str {
        match self {
            Self::Strict => "strict",
            Self::TrustOnFirstUse => "tofu",
            Self::AcceptAnyForTesting => "accept-any-for-testing",
        }
    }
}

impl ProxyConfig {
    pub const fn label(&self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Socks4 { .. } => "socks4",
            Self::Socks4a { .. } => "socks4a",
            Self::Socks5 { .. } => "socks5",
            Self::HttpConnect { .. } => "http-connect",
        }
    }
}

impl RealTransportAction {
    pub fn summary(&self) -> String {
        match self {
            Self::NegotiateProxy { protocol, address } => {
                format!("proxy:{protocol}@{address}")
            }
            Self::OpenTcpSocket { address } => format!("tcp-connect:{address}"),
            Self::PerformSshHandshake { server } => format!("ssh-handshake:{server}"),
            Self::VerifyHostKey { server, policy } => {
                format!("host-key:{}@{}", policy.label(), server)
            }
            Self::Authenticate { username, strategy } => {
                format!("auth:{}@{}", strategy.label(), username)
            }
            Self::RequestPty {
                term,
                columns,
                rows,
            } => format!("pty:{}:{}x{}", term, columns, rows),
            Self::OpenShell => "shell-open".to_owned(),
            Self::None => "none".to_owned(),
        }
    }
}

impl RealTransportActionOutcome {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Blocked => "blocked",
            Self::Completed => "completed",
            Self::Failed => "failed",
        }
    }
}

impl RealTransportActionRecord {
    pub fn summary(&self) -> String {
        format!(
            "{}:{} ({})",
            self.outcome.label(),
            self.action.summary(),
            self.detail
        )
    }
}

impl RealTransportExecutionReport {
    pub fn summary(&self) -> &str {
        &self.summary
    }
}

impl RealConnectionAttempt {
    pub fn prepared(plan: RealConnectionPlan) -> Self {
        let mut attempt = Self {
            plan,
            stage: RealConnectionStage::Prepared,
            history: Vec::new(),
            action_log: Vec::new(),
            auth_methods: None,
            started_at: Instant::now(),
        };
        attempt.record_snapshot(
            RealConnectionStage::Prepared,
            "Connection plan captured before any network activity.",
        );
        attempt
    }

    pub fn begin(plan: RealConnectionPlan) -> SshResult<Self> {
        let mut attempt = Self::prepared(plan);
        let next_stage = attempt.next_pending_stage();
        attempt.advance_to(next_stage, attempt.stage_note(next_stage));
        let _ = attempt.execute_current_action()?;
        Ok(attempt)
    }

    pub fn begin_transcript_lines(&mut self) -> Vec<String> {
        let mut lines = vec![
            format!(
                "Real SSH backend selected for {}@{}:{}",
                self.plan.username, self.plan.host, self.plan.port
            ),
            format!(
                "Connection plan: auth={} host-key={} proxy={} tunnels={} term={} size={}x{} timeout={}s",
                self.plan.auth_strategy.label(),
                self.plan.host_key_policy.label(),
                self.plan.proxy.label(),
                self.plan.tunnels.len(),
                self.plan.pty.term,
                self.plan.pty.size.columns,
                self.plan.pty.size.rows,
                self.plan.connect_timeout.as_secs()
            ),
        ];
        if self.stage == RealConnectionStage::Prepared {
            let next_stage = self.next_pending_stage();
            self.advance_to(next_stage, self.stage_note(next_stage));
        }
        lines.push(format!(
            "Real transport scaffold advanced to stage `{}`. {}",
            self.stage.label(),
            self.stage_note(self.stage)
        ));
        if let Some(record) = self.latest_action_record() {
            lines.push(format!("Current transport action: {}", record.summary()));
        }
        lines
    }

    pub fn advance_to(&mut self, stage: RealConnectionStage, note: impl Into<String>) {
        let note = note.into();
        // Per-stage timing in the debug log: "TCP waited forever / auth waited
        // forever" must be answerable from the log alone.
        tracing::debug!(
            target: "yshell::ssh",
            stage = stage.label(),
            server = %format!("{}:{}", self.plan.host, self.plan.port),
            elapsed_ms = self.started_at.elapsed().as_millis(),
            note = %note,
            "ssh connection stage"
        );
        self.stage = stage;
        self.record_snapshot(stage, note);
        notify_connection_stage(stage);
    }

    pub fn mark_failed(&mut self, note: impl Into<String>) {
        self.advance_to(RealConnectionStage::Failed, note);
    }

    pub fn mark_disconnected(&mut self, note: impl Into<String>) {
        self.advance_to(RealConnectionStage::Disconnected, note);
    }

    pub fn current_summary(&self) -> String {
        let note = self
            .history
            .last()
            .map(|snapshot| snapshot.note.as_str())
            .unwrap_or("no stage note recorded");
        let action = self
            .latest_action_record()
            .map(RealTransportActionRecord::summary)
            .unwrap_or_else(|| self.next_action().summary());
        format!("stage={} action={} note={note}", self.stage.label(), action)
    }

    pub fn history_transcript_lines(&self) -> Vec<String> {
        self.history
            .iter()
            .map(|snapshot| format!("{}: {}", snapshot.stage.label(), snapshot.note))
            .collect()
    }

    pub fn action_transcript_lines(&self) -> Vec<String> {
        self.action_log
            .iter()
            .map(RealTransportActionRecord::summary)
            .collect()
    }

    pub fn next_action(&self) -> RealTransportAction {
        match self.stage {
            RealConnectionStage::Prepared => RealTransportAction::None,
            RealConnectionStage::ProxyNegotiation => RealTransportAction::NegotiateProxy {
                protocol: self.plan.proxy.label(),
                address: self
                    .plan
                    .proxy
                    .address()
                    .unwrap_or("<missing-proxy-address>")
                    .to_owned(),
            },
            RealConnectionStage::TcpConnect => RealTransportAction::OpenTcpSocket {
                address: format!("{}:{}", self.plan.host, self.plan.port),
            },
            RealConnectionStage::SshHandshake => RealTransportAction::PerformSshHandshake {
                server: format!("{}:{}", self.plan.host, self.plan.port),
            },
            RealConnectionStage::HostKeyVerification => RealTransportAction::VerifyHostKey {
                server: format!("{}:{}", self.plan.host, self.plan.port),
                policy: self.plan.host_key_policy.clone(),
            },
            RealConnectionStage::Authentication => RealTransportAction::Authenticate {
                username: self.plan.username.clone(),
                strategy: self.plan.auth_strategy.clone(),
            },
            RealConnectionStage::PtyRequest => RealTransportAction::RequestPty {
                term: self.plan.pty.term.clone(),
                columns: self.plan.pty.size.columns,
                rows: self.plan.pty.size.rows,
            },
            RealConnectionStage::ShellOpen => RealTransportAction::OpenShell,
            RealConnectionStage::Connected
            | RealConnectionStage::Disconnected
            | RealConnectionStage::Failed => RealTransportAction::None,
        }
    }

    pub fn record_current_action_pending(&mut self, detail: impl Into<String>) {
        self.record_action(
            self.next_action(),
            RealTransportActionOutcome::Pending,
            detail,
        );
    }

    pub fn record_current_action_blocked(&mut self, detail: impl Into<String>) {
        self.record_action(
            self.next_action(),
            RealTransportActionOutcome::Blocked,
            detail,
        );
    }

    pub fn record_current_action_completed(&mut self, detail: impl Into<String>) {
        self.record_action(
            self.next_action(),
            RealTransportActionOutcome::Completed,
            detail,
        );
    }

    pub fn record_current_action_failed(&mut self, detail: impl Into<String>) {
        self.record_action(
            self.next_action(),
            RealTransportActionOutcome::Failed,
            detail,
        );
    }

    pub fn latest_action_record(&self) -> Option<&RealTransportActionRecord> {
        self.action_log.last()
    }

    pub fn execute_current_action_scaffold(&mut self) -> RealTransportExecutionReport {
        let action = self.next_action();
        let detail = self.scaffold_action_detail(&action);
        let record = RealTransportActionRecord {
            action: action.clone(),
            outcome: RealTransportActionOutcome::Blocked,
            detail,
        };
        let stored_record = if record.action != RealTransportAction::None {
            self.action_log.push(record.clone());
            Some(record)
        } else {
            None
        };
        let summary = match &stored_record {
            Some(record) => format!(
                "scaffold-execution stage={} {}",
                self.stage.label(),
                record.summary()
            ),
            None => format!(
                "scaffold-execution stage={} none (no transport action scheduled)",
                self.stage.label()
            ),
        };
        RealTransportExecutionReport {
            stage: self.stage,
            action,
            record: stored_record,
            summary,
        }
    }

    pub fn execute_current_action(&mut self) -> SshResult<RealTransportExecutionReport> {
        // No transport action opens a socket here: the live hand-off
        // (`try_start_live_shell` → `establish_native_session`) owns the single
        // TCP connection. The old scaffold dialled, reported, closed the socket
        // and let the live path dial again — two TCP connections per open, one
        // extra RTT, and two confusing records in the log.
        Ok(self.execute_current_action_scaffold())
    }

    fn record_action(
        &mut self,
        action: RealTransportAction,
        outcome: RealTransportActionOutcome,
        detail: impl Into<String>,
    ) {
        if action == RealTransportAction::None {
            return;
        }
        self.action_log.push(RealTransportActionRecord {
            action,
            outcome,
            detail: detail.into(),
        });
    }

    fn record_snapshot(&mut self, stage: RealConnectionStage, note: impl Into<String>) {
        self.history.push(RealConnectionSnapshot {
            stage,
            note: note.into(),
        });
    }

    fn scaffold_action_detail(&self, action: &RealTransportAction) -> String {
        match action {
            RealTransportAction::NegotiateProxy { protocol, address } => format!(
                "Proxy negotiation scaffold for `{protocol}` via `{address}` is defined, but no live proxy implementation is wired yet."
            ),
            RealTransportAction::OpenTcpSocket { address } => format!(
                "TCP connect to `{address}` is performed by the live transport hand-off."
            ),
            RealTransportAction::PerformSshHandshake { server } => format!(
                "SSH handshake scaffold for `{server}` is defined, but no live handshake implementation is wired yet."
            ),
            RealTransportAction::VerifyHostKey { server, policy } => format!(
                "Host-key verification scaffold for `{}` against `{server}` is defined, but no live verification implementation is wired yet.",
                policy.label()
            ),
            RealTransportAction::Authenticate { username, strategy } => format!(
                "Authentication scaffold for `{}` using `{username}` is defined, but no live authentication implementation is wired yet.",
                strategy.label()
            ),
            RealTransportAction::RequestPty {
                term,
                columns,
                rows,
            } => format!(
                "PTY request scaffold for `{term}` at {}x{} is defined, but no live PTY implementation is wired yet.",
                columns, rows
            ),
            RealTransportAction::OpenShell => {
                "Shell-open scaffold is defined, but no live shell-channel implementation is wired yet.".to_owned()
            }
            RealTransportAction::None => {
                "No further transport action is scheduled for the current scaffold stage.".to_owned()
            }
        }
    }

    fn stage_note(&self, stage: RealConnectionStage) -> &'static str {
        match stage {
            RealConnectionStage::Prepared => {
                "Connection plan captured before any network activity."
            }
            RealConnectionStage::ProxyNegotiation => {
                "Proxy negotiation must complete before TCP connect can begin."
            }
            RealConnectionStage::TcpConnect => {
                "TCP socket creation is the next missing transport step."
            }
            RealConnectionStage::SshHandshake => {
                "SSH identification exchange and key negotiation are pending."
            }
            RealConnectionStage::HostKeyVerification => {
                "Presented host key must be checked against the configured policy."
            }
            RealConnectionStage::Authentication => {
                "Authentication must run using the configured auth strategy."
            }
            RealConnectionStage::PtyRequest => {
                "Remote PTY allocation must complete before interactive shell open."
            }
            RealConnectionStage::ShellOpen => {
                "Shell channel open is the next step after transport and auth succeed."
            }
            RealConnectionStage::Connected => "Transport and shell are live.",
            RealConnectionStage::Disconnected => {
                "Connection attempt or shell was explicitly disconnected."
            }
            RealConnectionStage::Failed => "Connection attempt reached a failed terminal state.",
        }
    }

    fn next_pending_stage(&self) -> RealConnectionStage {
        match self.plan.proxy {
            ProxyConfig::None => RealConnectionStage::TcpConnect,
            _ => RealConnectionStage::ProxyNegotiation,
        }
    }
}

fn map_tcp_connect_error_kind(error: &io::Error) -> SshErrorKind {
    match error.kind() {
        io::ErrorKind::TimedOut => SshErrorKind::Timeout,
        _ => SshErrorKind::TcpConnect,
    }
}

impl std::fmt::Debug for RealNativeShellSession {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("RealNativeShellSession")
            .field("connected", &self.is_connected())
            .finish()
    }
}

impl RealNativeShellSession {
    fn connect(attempt: &mut RealConnectionAttempt) -> SshResult<Self> {
        let session = connect_authenticated_native_session(attempt)?;
        attempt.advance_to(
            RealConnectionStage::PtyRequest,
            "Authentication succeeded. Native PTY allocation is next.",
        );

        let mut channel = session.channel_session().map_err(|error| {
            native_stage_error(
                attempt,
                RealConnectionStage::ShellOpen,
                SshErrorKind::Channel,
                format!("failed to open SSH session channel: {error}"),
            )
        })?;
        channel
            .request_pty(
                &attempt.plan.pty.term,
                None,
                Some((
                    attempt.plan.pty.size.columns as u32,
                    attempt.plan.pty.size.rows as u32,
                    attempt.plan.pty.size.pixel_width as u32,
                    attempt.plan.pty.size.pixel_height as u32,
                )),
            )
            .map_err(|error| {
                native_stage_error(
                    attempt,
                    RealConnectionStage::PtyRequest,
                    SshErrorKind::Channel,
                    format!("failed to request PTY: {error}"),
                )
            })?;
        attempt.record_action(
            RealTransportAction::RequestPty {
                term: attempt.plan.pty.term.clone(),
                columns: attempt.plan.pty.size.columns,
                rows: attempt.plan.pty.size.rows,
            },
            RealTransportActionOutcome::Completed,
            format!(
                "PTY allocated for {} at {}x{}.",
                attempt.plan.pty.term, attempt.plan.pty.size.columns, attempt.plan.pty.size.rows
            ),
        );
        attempt.advance_to(
            RealConnectionStage::ShellOpen,
            "Native PTY allocated. Opening interactive shell channel.",
        );

        channel.shell().map_err(|error| {
            native_stage_error(
                attempt,
                RealConnectionStage::ShellOpen,
                SshErrorKind::Channel,
                format!("failed to start interactive shell: {error}"),
            )
        })?;
        // Interactive shell is polled from the UI tick: drop the connect-time
        // blocking timeout and enable SSH keepalives so NAT/firewalls (and
        // servers with ClientAlive) do not silently reset an otherwise healthy
        // session mid-use.
        session.set_timeout(0);
        // `want_reply = false`: OpenSSH replies to `want_reply = true` keepalives
        // with `SSH_MSG_REQUEST_FAILURE` that libssh2's channel read loop does not drain.
        session.set_keepalive(false, NATIVE_SSH_KEEPALIVE_INTERVAL_SECS);
        session.set_blocking(false);
        attempt.record_action(
            RealTransportAction::OpenShell,
            RealTransportActionOutcome::Completed,
            "interactive shell channel is open.".to_owned(),
        );
        attempt.advance_to(
            RealConnectionStage::Connected,
            "Interactive shell is live inside the embedded SSH transport.",
        );
        let now = Instant::now();
        Ok(Self {
            session,
            channel,
            closed: false,
            disconnect_reported: false,
            opened_at: now,
            last_activity: now,
            first_output_logged: false,
            pending_error: None,
        })
    }

    fn is_connected(&self) -> bool {
        !self.closed && !self.channel.eof()
    }

    /// Mark the native shell dead after a fatal transport/channel I/O error.
    ///
    /// Without this, `is_connected()` can stay true (no channel EOF yet) while
    /// every UI tick keeps re-reading and warn-spamming `transport read`.
    fn mark_closed_after_transport_error(&mut self) {
        self.closed = true;
    }

    fn drain_into(&mut self, queue: &mut VecDeque<Vec<u8>>) -> SshResult<()> {
        if let Some(error) = self.pending_error.take() {
            return Err(error);
        }
        if self.closed {
            return Ok(());
        }
        let now = Instant::now();
        let interval = Duration::from_secs(u64::from(NATIVE_SSH_KEEPALIVE_INTERVAL_SECS));
        // Only send keepalive after real idle time: libssh2 initializes
        // `keepalive_last_sent = 0`, so calling `keepalive_send()` unconditionally
        // fires a global request on the very first poll right after connect/resize.
        if should_send_keepalive(self.last_activity, now, interval) {
            self.last_activity = now;
            if let Err(error) = self.session.keepalive_send() {
                tracing::debug!(
                    target: "yshell::ssh",
                    "SSH keepalive probe failed (continuing): {error}"
                );
            }
        }
        let before_stdout = queue.len();
        let stdout_bytes = match drain_read_stream_raw(&mut self.channel, queue) {
            Ok(bytes) => bytes,
            Err(io_error) => {
                let error = format_channel_read_error(
                    &self.session,
                    &self.channel,
                    "stdout",
                    &io_error,
                    self.opened_at,
                );
                self.mark_closed_after_transport_error();
                if queue.len() > before_stdout {
                    self.last_activity = Instant::now();
                    self.pending_error = Some(error);
                    return Ok(());
                }
                return Err(error);
            }
        };
        let stderr_result = {
            let mut stderr = self.channel.stderr();
            drain_read_stream_raw(&mut stderr, queue)
        };
        let stderr_bytes = match stderr_result {
            Ok(bytes) => bytes,
            Err(io_error) => {
                let error = format_channel_read_error(
                    &self.session,
                    &self.channel,
                    "stderr",
                    &io_error,
                    self.opened_at,
                );
                self.mark_closed_after_transport_error();
                if !queue.is_empty() {
                    self.last_activity = Instant::now();
                    if stdout_bytes > 0 && !self.first_output_logged {
                        self.first_output_logged = true;
                        tracing::debug!(
                            target: "yshell::ssh",
                            bytes = stdout_bytes,
                            elapsed_ms = self.opened_at.elapsed().as_millis(),
                            "ssh shell received first output"
                        );
                    }
                    self.pending_error = Some(error);
                    return Ok(());
                }
                return Err(error);
            }
        };
        let total_bytes = stdout_bytes + stderr_bytes;
        if total_bytes > 0 {
            self.last_activity = Instant::now();
            if !self.first_output_logged {
                self.first_output_logged = true;
                tracing::debug!(
                    target: "yshell::ssh",
                    bytes = total_bytes,
                    elapsed_ms = self.opened_at.elapsed().as_millis(),
                    "ssh shell received first output"
                );
            }
        }
        Ok(())
    }

    fn write_input(&mut self, bytes: &[u8]) -> SshResult<()> {
        if self.closed {
            return Err(SshError::new(
                SshErrorKind::Io,
                "cannot write to a closed SSH shell".to_owned(),
            ));
        }
        // 会话始终是非阻塞的（`open_shell` 里 `set_blocking(false)`）。这里不要
        // 临时切到 `set_blocking(true)`：底层 socket 仍是非阻塞，libssh2 在"阻塞
        // 模式"下排空 incoming 时会直接失败（`Failure while draining incoming flow`）。
        // 也绝不要调用 `channel.flush()`：ssh2 的 `Write::flush` 映射到
        // libssh2 的 channel flush API（stream 0），它不是刷新发送缓冲，而是**丢弃**
        // 该通道尚未读取的 stdout 数据，并按 `packet->data_len - 13` 退还接收窗口；
        // 对小于 13 字节的短包（例如单字符回显）该减法下溢成一个约 4 GiB 的
        // window-adjust，服务端判为非法窗口更新并关闭连接，客户端随后看到
        // `transport read ([Session(-43)] transport read)`（写路径里则是
        // `Failure while draining incoming flow`）。`libssh2_channel_write_ex`
        // 已经同步送出数据，无需（也不应）flush。
        let mut remaining = bytes;
        let mut retries = 0u32;
        while !remaining.is_empty() {
            match self.channel.write(remaining) {
                Ok(0) => {
                    self.mark_closed_after_transport_error();
                    return Err(SshError::new(
                        SshErrorKind::Io,
                        "SSH shell accepted zero bytes while writing input".to_owned(),
                    ));
                }
                Ok(written) => {
                    remaining = &remaining[written..];
                    retries = 0;
                }
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                    retries += 1;
                    if retries > 500 {
                        return Err(SshError::new(
                            SshErrorKind::Io,
                            "SSH shell input stalled while waiting for backpressure to clear"
                                .to_owned(),
                        ));
                    }
                    std::thread::sleep(Duration::from_millis(2));
                }
                Err(error) => {
                    self.mark_closed_after_transport_error();
                    return Err(SshError::new(
                        SshErrorKind::Io,
                        format!("failed to write bytes into SSH shell: {error}"),
                    ));
                }
            }
        }
        self.last_activity = Instant::now();
        Ok(())
    }

    fn resize_pty(&mut self, size: PtySize) -> SshResult<()> {
        if self.closed {
            return Err(SshError::new(
                SshErrorKind::Channel,
                "cannot resize a closed SSH shell".to_owned(),
            ));
        }
        resize_nonblocking_pty(&mut self.channel, size)?;
        self.last_activity = Instant::now();
        Ok(())
    }

    fn disconnect(&mut self) -> SshResult<()> {
        if self.closed {
            return Ok(());
        }
        self.session
            .set_timeout(session_timeout_ms(NATIVE_SSH_DISCONNECT_TIMEOUT));
        self.session.set_blocking(true);
        let close_result = self.channel.close().map_err(|error| {
            SshError::new(
                SshErrorKind::Channel,
                format!("failed to close SSH channel: {error}"),
            )
        });
        if close_result.is_ok() {
            let _ = self.channel.wait_close();
        }
        self.closed = true;
        self.disconnect_reported = false;
        self.session.set_blocking(false);
        close_result
    }

    fn take_disconnect_notice(&mut self) -> Option<String> {
        if self.disconnect_reported {
            return None;
        }
        self.disconnect_reported = true;
        if self.closed {
            Some("SSH shell session was closed.\n".to_owned())
        } else if let Ok(status) = self.channel.exit_status() {
            self.closed = true;
            Some(format!("SSH shell session exited with status {status}.\n"))
        } else {
            self.closed = true;
            Some("SSH shell session reached EOF.\n".to_owned())
        }
    }
}

/// A live, authenticated SSH transport that can host one shell channel and/or
/// one SFTP channel over the same TCP/SSH connection.
///
/// `ssh2::Session` is internally synchronized and `Clone`; cloning this type
/// creates another handle to the same connection. The app uses this to convert
/// a terminal tab into an SFTP tab without reconnecting: the shell channel is
/// closed, the transport survives, and the SFTP subsystem is opened on it.
#[derive(Clone)]
pub struct SshTransport {
    session: Session,
    connect_timeout: Duration,
    closed: Arc<AtomicBool>,
    /// True while an interactive shell channel is attached to this transport.
    ///
    /// SFTP operations need the session in blocking mode; an attached shell
    /// needs it back in non-blocking mode afterwards. Without this flag the
    /// session stayed blocking and the terminal's polling read blocked until
    /// the libssh2 timeout fired — which surfaced as a "disconnected" session.
    shell_attached: Arc<AtomicBool>,
}

impl std::fmt::Debug for SshTransport {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("SshTransport")
            .field("authenticated", &self.session.authenticated())
            .field("closed", &self.closed.load(Ordering::SeqCst))
            .finish()
    }
}

impl SshTransport {
    /// Opens a TCP + SSH connection, verifies the host key and authenticates.
    ///
    /// Unlike [`ShellClient::open_shell`] this deliberately **does not** open a
    /// shell channel, so an SFTP-only tab can connect without allocating a PTY.
    pub fn connect(config: &SshConnectionConfig) -> SshResult<Self> {
        config.validate()?;
        let plan = RealSshAdapter.plan_connection(config)?;
        let mut attempt = RealConnectionAttempt::prepared(plan);
        let session = connect_authenticated_native_session(&mut attempt)?;
        session.set_timeout(session_timeout_ms(config.connect_timeout));
        Ok(Self {
            session,
            connect_timeout: config.connect_timeout,
            closed: Arc::new(AtomicBool::new(false)),
            shell_attached: Arc::new(AtomicBool::new(false)),
        })
    }

    /// Like [`Self::connect`], but a configured keyboard-interactive method is
    /// answered live through `prompter` (one `respond` call per server
    /// challenge round) instead of the single-secret prompter.
    ///
    /// This is the connect primitive behind per-round interactive
    /// keyboard-interactive prompts: the server's `SSH_MSG_USERAUTH_INFO_REQUEST`
    /// rounds arrive sequentially on the connecting thread, each `respond` call
    /// may block until the user submits that round, and cancelling aborts the
    /// authentication flow. Other authentication methods behave exactly like
    /// [`Self::connect`] (the prompter is only consulted for
    /// `AuthMethod::KeyboardInteractive`).
    pub fn connect_with_interactive_keyboard(
        config: &SshConnectionConfig,
        prompter: &mut dyn KeyboardInteractivePrompter,
    ) -> SshResult<Self> {
        config.validate()?;
        let plan = RealSshAdapter.plan_connection(config)?;
        let mut attempt = RealConnectionAttempt::prepared(plan);
        let session = connect_authenticated_native_session_with_prompter(&mut attempt, prompter)?;
        session.set_timeout(session_timeout_ms(config.connect_timeout));
        Ok(Self {
            session,
            connect_timeout: config.connect_timeout,
            closed: Arc::new(AtomicBool::new(false)),
            shell_attached: Arc::new(AtomicBool::new(false)),
        })
    }

    /// Like [`Self::connect`], but authenticates with a public key whose
    /// private half is held by an external signer (for example a plugin).
    ///
    /// `config.auth` supplies only the username; the real authentication is
    /// the SSH `publickey` method with `public_key`. TCP connect, the SSH
    /// handshake and the configured host-key verification all complete before
    /// the signer is asked for a signature. `public_key.algorithm` must be
    /// `ssh-ed25519`.
    ///
    /// The signer receives the raw SSH challenge and returns the bare
    /// signature (no SSH string wrapper). Signer cancellation and signer
    /// failures surface as `SshErrorKind::Configuration` errors, never as
    /// `AuthProblemKind::InvalidCredentials`.
    pub fn connect_with_external_signer(
        config: &SshConnectionConfig,
        public_key: &ExternalPublicKey,
        signer: &mut dyn ExternalSigner,
    ) -> SshResult<Self> {
        Self::connect_with_external_signer_cancellable(config, public_key, signer, &|| false)
    }

    /// Like [`Self::connect_with_external_signer`], with a cancellation probe
    /// consulted before each signature request. Once it returns `true` the
    /// signer is not called and the connection fails with the same
    /// non-credential error as [`SignerError::Cancelled`].
    pub fn connect_with_external_signer_cancellable(
        config: &SshConnectionConfig,
        public_key: &ExternalPublicKey,
        signer: &mut dyn ExternalSigner,
        cancel: &dyn Fn() -> bool,
    ) -> SshResult<Self> {
        config.validate()?;
        public_key.validate().map_err(|error| {
            SshError::configuration(format!("invalid external SSH public key: {error}"))
        })?;
        let plan = RealSshAdapter.plan_connection(config)?;
        let mut attempt = RealConnectionAttempt::prepared(plan);
        let session = connect_authenticated_native_session_with_external_signer(
            &mut attempt,
            public_key,
            signer,
            cancel,
        )?;
        session.set_timeout(session_timeout_ms(config.connect_timeout));
        Ok(Self {
            session,
            connect_timeout: config.connect_timeout,
            closed: Arc::new(AtomicBool::new(false)),
            shell_attached: Arc::new(AtomicBool::new(false)),
        })
    }

    /// Wraps an already-authenticated session (tests / future connection sharing).
    pub fn from_session(session: Session, connect_timeout: Duration) -> Self {
        Self {
            session,
            connect_timeout,
            closed: Arc::new(AtomicBool::new(false)),
            shell_attached: Arc::new(AtomicBool::new(false)),
        }
    }

    #[must_use]
    pub fn session(&self) -> &Session {
        &self.session
    }

    /// A cloned handle to the same live SSH session (`ssh2::Session` is
    /// `Clone + Send + Sync` and internally synchronized). Used by the real
    /// tunnel engine, which runs over the same connection as the shell.
    #[must_use]
    pub fn session_handle(&self) -> Session {
        self.session.clone()
    }

    #[must_use]
    pub fn is_connected(&self) -> bool {
        !self.closed.load(Ordering::SeqCst) && self.session.authenticated()
    }

    /// Marks the transport dead after a fatal channel/transport error.
    pub fn mark_closed(&self) {
        self.closed.store(true, Ordering::SeqCst);
    }

    /// Puts the session in the blocking/timeout mode expected by the SFTP
    /// backend. SFTP operations are synchronous and may wait on the network.
    pub fn configure_sftp(&self) -> SshResult<()> {
        if self.closed.load(Ordering::SeqCst) {
            return Err(SshError::new(
                SshErrorKind::Io,
                "SSH transport is closed".to_owned(),
            ));
        }
        self.session
            .set_timeout(session_timeout_ms(self.connect_timeout));
        self.session.set_blocking(true);
        Ok(())
    }

    /// Restores the interactive (non-blocking) session mode.
    ///
    /// SFTP operations put the session into blocking mode. When the same
    /// transport also carries an interactive shell, the shell must get the
    /// non-blocking mode back — otherwise its polling read blocks until the
    /// libssh2 timeout expires and the session is reported as disconnected.
    pub fn restore_interactive_mode(&self) {
        if self.closed.load(Ordering::SeqCst) {
            return;
        }
        if !self.shell_attached.load(Ordering::SeqCst) {
            return;
        }
        self.session.set_timeout(0);
        // `want_reply = false`: avoid accumulating unhandled `REQUEST_FAILURE` packets.
        self.session
            .set_keepalive(false, NATIVE_SSH_KEEPALIVE_INTERVAL_SECS);
        self.session.set_blocking(false);
    }

    /// Whether an interactive shell channel is currently attached.
    #[must_use]
    pub fn has_shell(&self) -> bool {
        self.shell_attached.load(Ordering::SeqCst)
    }

    /// Overrides the I/O timeout of the underlying session.
    ///
    /// Used by short-lived probes (the SFTP liveness check) so a dead
    /// connection is noticed in seconds instead of the full connect timeout.
    pub fn set_io_timeout(&self, timeout: Duration) {
        if self.closed.load(Ordering::SeqCst) {
            return;
        }
        self.session.set_timeout(session_timeout_ms(timeout));
    }

    /// Opens a shell channel on this transport.
    ///
    /// The terminal shell runs non-blocking after setup (the UI polls it); the
    /// transport remains alive when the shell is closed so SFTP can take over.
    pub fn open_shell(&self, pty: &PtyConfig) -> SshResult<Box<dyn ShellSession>> {
        if self.closed.load(Ordering::SeqCst) {
            return Err(SshError::new(
                SshErrorKind::Io,
                "SSH transport is closed".to_owned(),
            ));
        }
        self.session
            .set_timeout(session_timeout_ms(self.connect_timeout));
        self.session.set_blocking(true);
        notify_connection_stage(RealConnectionStage::PtyRequest);
        let mut channel = self.session.channel_session().map_err(|error| {
            SshError::new(
                SshErrorKind::Channel,
                format!("failed to open SSH session channel: {error}"),
            )
        })?;
        channel
            .request_pty(
                &pty.term,
                None,
                Some((
                    pty.size.columns as u32,
                    pty.size.rows as u32,
                    pty.size.pixel_width as u32,
                    pty.size.pixel_height as u32,
                )),
            )
            .map_err(|error| {
                SshError::new(
                    SshErrorKind::Channel,
                    format!("failed to request PTY: {error}"),
                )
            })?;
        notify_connection_stage(RealConnectionStage::ShellOpen);
        channel.shell().map_err(|error| {
            SshError::new(
                SshErrorKind::Channel,
                format!("failed to start interactive shell: {error}"),
            )
        })?;
        self.session.set_timeout(0);
        // `want_reply = false`: avoid accumulating unhandled `REQUEST_FAILURE` packets.
        self.session
            .set_keepalive(false, NATIVE_SSH_KEEPALIVE_INTERVAL_SECS);
        self.session.set_blocking(false);
        self.shell_attached.store(true, Ordering::SeqCst);
        notify_connection_stage(RealConnectionStage::Connected);
        let now = Instant::now();
        Ok(Box::new(SshTransportShellSession {
            transport: self.clone(),
            channel,
            closed: false,
            pending_output: VecDeque::new(),
            opened_at: now,
            last_activity: now,
            first_output_logged: false,
            pending_error: None,
        }))
    }

    /// Sends a disconnect message and marks the transport unusable.
    pub fn close(&self) {
        self.closed.store(true, Ordering::SeqCst);
        self.session
            .set_timeout(session_timeout_ms(NATIVE_SSH_DISCONNECT_TIMEOUT));
        let _ = self.session.disconnect(None, "closed by yshell", None);
    }
}

/// Interactive shell channel backed by [`SshTransport`].
///
/// Compared with [`RealNativeShellSession`] this type does not own the SSH
/// session: closing the shell only closes the channel, while the underlying
/// transport stays available for an SFTP switch.
struct SshTransportShellSession {
    transport: SshTransport,
    channel: Channel,
    closed: bool,
    pending_output: VecDeque<Vec<u8>>,
    opened_at: Instant,
    last_activity: Instant,
    first_output_logged: bool,
    pending_error: Option<SshError>,
}

impl std::fmt::Debug for SshTransportShellSession {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("SshTransportShellSession")
            .field("connected", &self.is_connected())
            .finish()
    }
}

impl ShellSession for SshTransportShellSession {
    fn is_connected(&self) -> bool {
        !self.closed && !self.channel.eof()
    }

    fn poll_output(&mut self) -> SshResult<Vec<u8>> {
        if let Some(chunk) = self.pending_output.pop_front() {
            self.last_activity = Instant::now();
            return Ok(chunk);
        }
        if let Some(error) = self.pending_error.take() {
            return Err(error);
        }
        if self.closed {
            return Ok(Vec::new());
        }
        let now = Instant::now();
        let interval = Duration::from_secs(u64::from(NATIVE_SSH_KEEPALIVE_INTERVAL_SECS));
        // Only send keepalive after real idle time (see `RealNativeShellSession`).
        if should_send_keepalive(self.last_activity, now, interval) {
            self.last_activity = now;
            if let Err(error) = self.transport.session().keepalive_send() {
                tracing::debug!(
                    target: "yshell::ssh",
                    "SSH keepalive probe failed (continuing): {error}"
                );
            }
        }
        let stdout_bytes = match drain_read_stream_raw(&mut self.channel, &mut self.pending_output)
        {
            Ok(bytes) => bytes,
            Err(io_error) => {
                let error = format_channel_read_error(
                    self.transport.session(),
                    &self.channel,
                    "stdout",
                    &io_error,
                    self.opened_at,
                );
                self.closed = true;
                self.transport.mark_closed();
                if let Some(chunk) = self.pending_output.pop_front() {
                    self.last_activity = Instant::now();
                    self.pending_error = Some(error);
                    return Ok(chunk);
                }
                return Err(error);
            }
        };
        let stderr_result = {
            let mut stderr = self.channel.stderr();
            drain_read_stream_raw(&mut stderr, &mut self.pending_output)
        };
        let stderr_bytes = match stderr_result {
            Ok(bytes) => bytes,
            Err(io_error) => {
                let error = format_channel_read_error(
                    self.transport.session(),
                    &self.channel,
                    "stderr",
                    &io_error,
                    self.opened_at,
                );
                self.closed = true;
                self.transport.mark_closed();
                if let Some(chunk) = self.pending_output.pop_front() {
                    self.last_activity = Instant::now();
                    if stdout_bytes > 0 && !self.first_output_logged {
                        self.first_output_logged = true;
                        tracing::debug!(
                            target: "yshell::ssh",
                            bytes = stdout_bytes,
                            elapsed_ms = self.opened_at.elapsed().as_millis(),
                            "ssh shell received first output"
                        );
                    }
                    self.pending_error = Some(error);
                    return Ok(chunk);
                }
                return Err(error);
            }
        };
        let total_bytes = stdout_bytes + stderr_bytes;
        if total_bytes > 0 {
            self.last_activity = Instant::now();
            if !self.first_output_logged {
                self.first_output_logged = true;
                tracing::debug!(
                    target: "yshell::ssh",
                    bytes = total_bytes,
                    elapsed_ms = self.opened_at.elapsed().as_millis(),
                    "ssh shell received first output"
                );
            }
        }
        Ok(self.pending_output.pop_front().unwrap_or_default())
    }

    fn write_input(&mut self, bytes: &[u8]) -> SshResult<()> {
        if self.closed {
            return Err(SshError::new(
                SshErrorKind::Io,
                "cannot write to a closed SSH shell".to_owned(),
            ));
        }
        let mut remaining = bytes;
        let mut retries = 0u32;
        while !remaining.is_empty() {
            match self.channel.write(remaining) {
                Ok(0) => {
                    self.closed = true;
                    self.transport.mark_closed();
                    return Err(SshError::new(
                        SshErrorKind::Io,
                        "SSH shell accepted zero bytes while writing input".to_owned(),
                    ));
                }
                Ok(written) => {
                    remaining = &remaining[written..];
                    retries = 0;
                }
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                    retries += 1;
                    if retries > 500 {
                        return Err(SshError::new(
                            SshErrorKind::Io,
                            "SSH shell input stalled while waiting for backpressure to clear"
                                .to_owned(),
                        ));
                    }
                    std::thread::sleep(Duration::from_millis(2));
                }
                Err(error) => {
                    self.closed = true;
                    self.transport.mark_closed();
                    return Err(SshError::new(
                        SshErrorKind::Io,
                        format!("failed to write bytes into SSH shell: {error}"),
                    ));
                }
            }
        }
        // Do NOT call `channel.flush()` here: see the note in
        // `RealNativeShellSession::write_input`. ssh2 maps `Write::flush` to
        // libssh2's channel flush API, which discards unread stdout and emits a
        // corrupt ~4 GiB receive-window refund for short echo packets, making
        // the server drop the connection (`transport read [Session(-43)]`).
        // `channel.write` already transmits synchronously; WouldBlock is
        // retried above while staying non-blocking.
        self.last_activity = Instant::now();
        Ok(())
    }

    fn resize_pty(&mut self, size: PtySize) -> SshResult<()> {
        if self.closed {
            return Err(SshError::new(
                SshErrorKind::Channel,
                "cannot resize a closed SSH shell".to_owned(),
            ));
        }
        resize_nonblocking_pty(&mut self.channel, size)?;
        self.last_activity = Instant::now();
        Ok(())
    }

    fn disconnect(&mut self) -> SshResult<()> {
        if self.closed {
            return Ok(());
        }
        self.transport
            .session()
            .set_timeout(session_timeout_ms(NATIVE_SSH_DISCONNECT_TIMEOUT));
        self.transport.session().set_blocking(true);
        let close_result = self.channel.close().map_err(|error| {
            SshError::new(
                SshErrorKind::Channel,
                format!("failed to close SSH channel: {error}"),
            )
        });
        if close_result.is_ok() {
            let _ = self.channel.wait_close();
        }
        self.closed = true;
        self.transport.shell_attached.store(false, Ordering::SeqCst);
        self.transport.session().set_blocking(false);
        close_result
    }
}

fn connect_authenticated_native_session(attempt: &mut RealConnectionAttempt) -> SshResult<Session> {
    let session = establish_native_session(attempt)?;
    authenticate_native_session(&session, attempt)?;
    Ok(session)
}

fn connect_authenticated_native_session_with_prompter(
    attempt: &mut RealConnectionAttempt,
    prompter: &mut dyn KeyboardInteractivePrompter,
) -> SshResult<Session> {
    let session = establish_native_session(attempt)?;
    authenticate_native_session_with_prompter(&session, attempt, prompter)?;
    Ok(session)
}

fn connect_authenticated_native_session_with_external_signer(
    attempt: &mut RealConnectionAttempt,
    public_key: &ExternalPublicKey,
    signer: &mut dyn ExternalSigner,
    cancel: &dyn Fn() -> bool,
) -> SshResult<Session> {
    // Handshake + host-key verification happen here, before any signing.
    let session = establish_native_session(attempt)?;
    authenticate_native_session_with_external_signer(
        &session, attempt, public_key, signer, cancel,
    )?;
    Ok(session)
}

fn authenticate_native_session_with_external_signer(
    session: &Session,
    attempt: &mut RealConnectionAttempt,
    public_key: &ExternalPublicKey,
    signer: &mut dyn ExternalSigner,
    cancel: &dyn Fn() -> bool,
) -> SshResult<()> {
    let username = attempt.plan.username.clone();
    let action = RealTransportAction::Authenticate {
        username: username.clone(),
        strategy: attempt.plan.auth_strategy.clone(),
    };
    let (return_code, signer_error) = crate::signer::userauth_publickey_with_external_signer(
        session, &username, public_key, signer, cancel,
    );
    let outcome = if return_code == 0 {
        Ok(())
    } else {
        Err(ssh2::Error::from_errno(ssh2::ErrorCode::Session(
            return_code,
        )))
    };
    if let Some(signer_error) = signer_error.as_ref() {
        if !session.authenticated() {
            let message = external_signer_failure_message(&username, signer_error);
            return Err(external_signer_auth_error(attempt, message));
        }
    }
    // No signer failure: the server or transport rejected the request. Use the
    // normal libssh2 classification for that case (a key the server refuses is
    // still a credential rejection, not a signer failure).
    finish_native_auth_call(
        session,
        attempt,
        action,
        AuthAttemptKind::PublicKey,
        NativeAuthCall {
            outcome,
            cancelled: false,
            prompt_log: None,
        },
        format!(
            "external signer public-key authentication succeeded as `{username}` using `{}`",
            public_key.algorithm
        ),
    )
}

/// Human readable message for a failure produced by the external signer itself.
fn external_signer_failure_message(username: &str, error: &SignerError) -> String {
    match error {
        SignerError::Cancelled => format!(
            "external signer cancelled SSH public-key authentication as `{username}`"
        ),
        SignerError::UnsupportedAlgorithm(algorithm) => format!(
            "external signer failed: SSH public key algorithm `{algorithm}` is not supported for `{username}`"
        ),
        SignerError::Failed(detail) => format!(
            "external signer failed while signing the SSH authentication challenge for `{username}`: {detail}"
        ),
    }
}

/// Records a signer-side failure without classifying it as invalid credentials.
fn external_signer_auth_error(attempt: &mut RealConnectionAttempt, message: String) -> SshError {
    tracing::warn!(
        target: "yshell::ssh",
        username = %attempt.plan.username,
        error = %message,
        elapsed_ms = attempt.started_at.elapsed().as_millis(),
        "external signer SSH authentication failed"
    );
    let action = RealTransportAction::Authenticate {
        username: attempt.plan.username.clone(),
        strategy: attempt.plan.auth_strategy.clone(),
    };
    attempt.record_action(action, RealTransportActionOutcome::Failed, message.clone());
    attempt.mark_failed(message.clone());
    SshError::configuration(message)
        .with_connection_stage(RealConnectionStage::Authentication.label())
        .with_auth_methods(attempt.auth_methods)
}

/// Logs the negotiated transport parameters once the handshake succeeded.
///
/// This is the line to look at when a server "should work" but does not: the
/// server version (OpenSSH release / vendor patch level) plus the actual KEX /
/// host-key / cipher / MAC choices make an algorithm-compatibility problem
/// distinguishable from authentication or host-key trouble.
fn log_native_negotiation(
    session: &Session,
    attempt: &RealConnectionAttempt,
    server_version: Option<&str>,
) {
    let method = |kind: MethodType| session.methods(kind).unwrap_or("");
    tracing::info!(
        target: "yshell::ssh",
        server = %format!("{}:{}", attempt.plan.host, attempt.plan.port),
        server_version = server_version.unwrap_or(""),
        server_auth_banner = %session.banner().unwrap_or(""),
        kex = method(MethodType::Kex),
        host_key_algorithm = method(MethodType::HostKey),
        crypt_cs = method(MethodType::CryptCs),
        crypt_sc = method(MethodType::CryptSc),
        mac_cs = method(MethodType::MacCs),
        mac_sc = method(MethodType::MacSc),
        comp_cs = method(MethodType::CompCs),
        comp_sc = method(MethodType::CompSc),
        elapsed_ms = attempt.started_at.elapsed().as_millis(),
        "ssh transport negotiated"
    );
}

/// Formats the configured allowlists for handshake diagnostics.
fn describe_configured_algorithm_allowlists(policy: &SshAlgorithmPolicy) -> String {
    SshAlgorithmCategory::ALL
        .iter()
        .map(|category| {
            format!(
                "{}={}",
                category.label(),
                policy.preference_string(*category)
            )
        })
        .collect::<Vec<_>>()
        .join("; ")
}

/// Whether a libssh2 handshake error is an algorithm negotiation/exchange
/// failure: -5 `LIBSSH2_ERROR_KEX_FAILURE`, -8
/// `LIBSSH2_ERROR_KEY_EXCHANGE_FAILURE`, -33 `LIBSSH2_ERROR_METHOD_NOT_SUPPORTED`.
///
/// libssh2 does not expose the server's KEXINIT offer lists on failure, so this
/// only classifies the client-side error code; it never claims to know which
/// algorithms the server offered.
fn is_algorithm_negotiation_error(error: &ssh2::Error) -> bool {
    matches!(error.code(), ssh2::ErrorCode::Session(-5 | -8 | -33))
}

/// TCP connect + SSH handshake + host key verification + auth-method discovery.
fn establish_native_session(attempt: &mut RealConnectionAttempt) -> SshResult<Session> {
    // Compatibility context first: which server, which auth method, which host
    // key policy and timeout the attempt runs with. Without this a "cannot
    // connect" report has no way to tell a policy problem from an algorithm or
    // credential problem.
    tracing::info!(
        target: "yshell::ssh",
        server = %format!("{}:{}", attempt.plan.host, attempt.plan.port),
        username = %attempt.plan.username,
        auth = attempt.plan.auth_strategy.label(),
        host_key_policy = attempt.plan.host_key_policy.label(),
        proxy = attempt.plan.proxy.label(),
        connect_timeout_s = attempt.plan.connect_timeout.as_secs(),
        "ssh connection attempt starting"
    );
    let stream = if matches!(attempt.plan.proxy, ProxyConfig::None) {
        attempt.advance_to(
            RealConnectionStage::TcpConnect,
            "Opening a TCP socket for the SSH session.",
        );
        connect_native_stream(&attempt.plan).map_err(|error| {
            attempt.mark_failed(error.message.clone());
            error.with_connection_stage(RealConnectionStage::TcpConnect.label())
        })?
    } else {
        let protocol = attempt.plan.proxy.label();
        let proxy_address = attempt
            .plan
            .proxy
            .address()
            .unwrap_or("<missing-proxy-address>")
            .to_owned();
        attempt.advance_to(
            RealConnectionStage::ProxyNegotiation,
            format!("Connecting through `{protocol}` proxy `{proxy_address}`."),
        );
        let stream = connect_via_proxy(
            &attempt.plan.proxy,
            &attempt.plan.host,
            attempt.plan.port,
            attempt.plan.connect_timeout,
        )
        .map_err(|error| {
            attempt.mark_failed(error.message.clone());
            error.with_connection_stage(RealConnectionStage::ProxyNegotiation.label())
        })?;
        attempt.record_action(
            RealTransportAction::NegotiateProxy {
                protocol,
                address: proxy_address.clone(),
            },
            RealTransportActionOutcome::Completed,
            format!(
                "Established `{protocol}` proxy tunnel via `{proxy_address}` to `{}:{}`.",
                attempt.plan.host, attempt.plan.port
            ),
        );
        stream
    };
    // Peek the server's version line before libssh2 swallows it: "which server
    // rejected us" is the first thing a compatibility report needs.
    let server_version = peek_server_version(&stream);
    match server_version.as_deref() {
        Some(version) => tracing::info!(
            target: "yshell::ssh",
            server = %format!("{}:{}", attempt.plan.host, attempt.plan.port),
            server_version = %version,
            "ssh server version"
        ),
        None => tracing::debug!(
            target: "yshell::ssh",
            server = %format!("{}:{}", attempt.plan.host, attempt.plan.port),
            "ssh server did not send a version line before the handshake"
        ),
    }
    attempt.advance_to(
        RealConnectionStage::SshHandshake,
        "TCP socket is open. Performing the SSH handshake.",
    );
    let mut session = Session::new().map_err(|error| {
        native_stage_error(
            attempt,
            RealConnectionStage::SshHandshake,
            SshErrorKind::Io,
            format!("failed to allocate SSH session: {error}"),
        )
    })?;
    session.set_tcp_stream(stream);
    session.set_timeout(session_timeout_ms(attempt.plan.connect_timeout));
    // Apply the per-connection allowlists strictly before any handshake bytes
    // are exchanged. Failure must abort the connection; never retry a shorter
    // list or fall back to libssh2's own defaults.
    if let Err(error) = apply_algorithm_preferences(&session, &attempt.plan.algorithms) {
        tracing::warn!(
            target: "yshell::ssh",
            server = %format!("{}:{}", attempt.plan.host, attempt.plan.port),
            kind = ?error.kind,
            error = %error.message,
            "refusing to start SSH handshake because the configured algorithm allowlist could not be applied"
        );
        return Err(native_stage_error(
            attempt,
            RealConnectionStage::SshHandshake,
            error.kind,
            format!(
                "failed to apply the configured SSH algorithm allowlist before handshake: {}",
                error.message
            ),
        ));
    }
    if let Err(error) = session.handshake() {
        let auth_banner = session.banner().unwrap_or("");
        // Record what the server said and what we support: an algorithm
        // mismatch is only diagnosable with both lists.
        tracing::warn!(
            target: "yshell::ssh",
            server = %format!("{}:{}", attempt.plan.host, attempt.plan.port),
            server_version = server_version.as_deref().unwrap_or(""),
            server_auth_banner = %auth_banner,
            code = ?error.code(),
            error = %error,
            client_kex = ?session.supported_algs(MethodType::Kex).ok(),
            client_host_key = ?session.supported_algs(MethodType::HostKey).ok(),
            configured_kex = %attempt.plan.algorithms.preference_string(SshAlgorithmCategory::Kex),
            configured_host_key = %attempt.plan.algorithms.preference_string(SshAlgorithmCategory::HostKey),
            configured_cipher = %attempt.plan.algorithms.preference_string(SshAlgorithmCategory::Cipher),
            configured_mac = %attempt.plan.algorithms.preference_string(SshAlgorithmCategory::Mac),
            configured_compression = %attempt.plan.algorithms.preference_string(SshAlgorithmCategory::Compression),
            elapsed_ms = attempt.started_at.elapsed().as_millis(),
            "ssh handshake failed"
        );
        let message = match server_version.as_deref() {
            Some(version) => format!("SSH handshake failed: {error} (server: {version})"),
            None => format!("SSH handshake failed: {error}"),
        };
        let configured_allowlists =
            describe_configured_algorithm_allowlists(&attempt.plan.algorithms);
        // We can classify the client-side libssh2 error code, but libssh2 does
        // not expose the server's offer lists on failure: never pretend we
        // know which side lacked a match. No fallback algorithms are tried.
        let message = if is_algorithm_negotiation_error(&error) {
            format!(
                "{message}. SSH algorithm negotiation failed with the configured allowlist ({configured_allowlists}); no fallback algorithms were attempted"
            )
        } else {
            format!("{message}. Configured SSH algorithm allowlist: {configured_allowlists}")
        };
        return Err(native_stage_error(
            attempt,
            RealConnectionStage::SshHandshake,
            SshErrorKind::Handshake,
            message,
        ));
    }
    log_native_negotiation(&session, attempt, server_version.as_deref());
    attempt.record_action(
        RealTransportAction::PerformSshHandshake {
            server: format!("{}:{}", attempt.plan.host, attempt.plan.port),
        },
        RealTransportActionOutcome::Completed,
        "SSH handshake completed through the embedded ssh2 transport.".to_owned(),
    );
    attempt.advance_to(
        RealConnectionStage::HostKeyVerification,
        "SSH handshake completed. Host-key verification is next.",
    );

    verify_native_host_key(&session, attempt)?;

    // A0: query the server advertised auth methods right after the handshake
    // (before any credential is sent) so the runtime can present the auth
    // window; the query is best effort and never fails the connection.
    let methods = query_native_auth_methods(&session, &attempt.plan.username);
    // The advertised method list is what decides whether our configured method
    // can ever succeed; keep it in the log even for successful connections.
    tracing::debug!(
        target: "yshell::ssh",
        server = %format!("{}:{}", attempt.plan.host, attempt.plan.port),
        auth_methods = methods.map(|methods| methods.describe()).unwrap_or_default(),
        configured_auth = attempt.plan.auth_strategy.label(),
        "ssh server auth methods"
    );
    let auth_note = match methods {
        Some(methods) => format!(
            "Host key accepted. SSH authentication is next. Server auth methods: {}.",
            methods.describe()
        ),
        None => "Host key accepted. SSH authentication is next. The server did not return an auth-method list.".to_owned(),
    };
    attempt.auth_methods = methods;
    attempt.advance_to(RealConnectionStage::Authentication, auth_note);
    Ok(session)
}

fn execute_native_exec(
    session: Session,
    attempt: &mut RealConnectionAttempt,
    command: &str,
) -> SshResult<ExecOutput> {
    attempt.advance_to(
        RealConnectionStage::Connected,
        format!("Running native exec command `{command}` through the embedded SSH transport."),
    );
    let mut channel = session.channel_session().map_err(|error| {
        native_stage_error(
            attempt,
            RealConnectionStage::Connected,
            SshErrorKind::Channel,
            format!("failed to open native exec channel: {error}"),
        )
    })?;
    channel.exec(command).map_err(|error| {
        native_stage_error(
            attempt,
            RealConnectionStage::Connected,
            SshErrorKind::Channel,
            format!("failed to execute native command `{command}`: {error}"),
        )
    })?;

    let mut stdout = Vec::new();
    channel.read_to_end(&mut stdout).map_err(|error| {
        native_stage_error(
            attempt,
            RealConnectionStage::Connected,
            SshErrorKind::Io,
            format!("failed to read stdout for native exec `{command}`: {error}"),
        )
    })?;

    let mut stderr = Vec::new();
    channel.stderr().read_to_end(&mut stderr).map_err(|error| {
        native_stage_error(
            attempt,
            RealConnectionStage::Connected,
            SshErrorKind::Io,
            format!("failed to read stderr for native exec `{command}`: {error}"),
        )
    })?;

    channel.wait_close().map_err(|error| {
        native_stage_error(
            attempt,
            RealConnectionStage::Connected,
            SshErrorKind::Channel,
            format!("failed while waiting for native exec channel close: {error}"),
        )
    })?;
    let exit_status = channel.exit_status().map_err(|error| {
        native_stage_error(
            attempt,
            RealConnectionStage::Connected,
            SshErrorKind::Channel,
            format!("failed to fetch native exec exit status: {error}"),
        )
    })?;
    attempt.mark_disconnected(format!(
        "Native exec command `{command}` completed with exit status {exit_status}."
    ));
    Ok(ExecOutput {
        stdout,
        stderr,
        exit_status,
    })
}

fn connect_native_stream(plan: &RealConnectionPlan) -> SshResult<TcpStream> {
    let target = format!("{}:{}", plan.host, plan.port);
    let resolved = (plan.host.as_str(), plan.port)
        .to_socket_addrs()
        .map_err(|error| {
            SshError::new(
                SshErrorKind::Dns,
                format!("failed to resolve `{target}` for SSH session: {error}"),
            )
        })?;
    let addresses = resolved.collect::<Vec<_>>();
    if addresses.is_empty() {
        return Err(SshError::new(
            SshErrorKind::Dns,
            format!("failed to resolve `{target}` for SSH session: no socket addresses"),
        ));
    }
    let mut last_error = None;
    for address in addresses {
        match TcpStream::connect_timeout(&address, plan.connect_timeout) {
            Ok(stream) => {
                // 交互式按键是极小写：关掉 Nagle，避免与未 flush 的 SSH 包叠出
                // 额外 RTT 延迟（Xshell 等客户端默认也是 TCP_NODELAY）。
                if let Err(error) = stream.set_nodelay(true) {
                    tracing::warn!(
                        target: "yshell::ssh",
                        %error,
                        "failed to enable TCP_NODELAY on SSH stream; interactive typing may feel laggy"
                    );
                }
                return Ok(stream);
            }
            Err(error) => last_error = Some((address, error)),
        }
    }
    let (address, error) = last_error.expect("native connect attempted at least one address");
    tracing::warn!(
        target: "yshell::ssh",
        target = %target,
        address = %address,
        kind = ?error.kind(),
        %error,
        "ssh tcp connect failed"
    );
    Err(SshError::new(
        map_tcp_connect_error_kind(&error),
        format!("failed to open SSH TCP stream to `{address}`: {error}"),
    ))
}

fn session_timeout_ms(timeout: Duration) -> u32 {
    timeout.as_millis().clamp(1, u32::MAX as u128) as u32
}

/// Reads (without consuming) the server's `SSH-2.0-…` version line.
///
/// `libssh2` consumes the version exchange itself and the Rust `ssh2` wrapper
/// does not expose the peer version, but "which server rejected us" is the
/// first thing a compatibility report needs. `peek` leaves the bytes in the
/// socket so libssh2 can still parse them right afterwards.
fn peek_server_version(stream: &TcpStream) -> Option<String> {
    // Real SSH servers send the version line immediately after accept; a
    // non-SSH listener sends nothing, so a short bound costs one RTT at most.
    stream
        .set_read_timeout(Some(Duration::from_millis(200)))
        .ok()?;
    let mut buffer = [0u8; 256];
    let version = match stream.peek(&mut buffer) {
        Ok(count) if count > 0 => {
            let text = String::from_utf8_lossy(&buffer[..count]);
            text.lines()
                .next()
                .map(str::trim)
                .filter(|line| line.starts_with("SSH-"))
                .map(str::to_owned)
        }
        _ => None,
    };
    // Restore blocking reads: libssh2 owns this socket from here on.
    let _ = stream.set_read_timeout(None);
    version
}

fn verify_native_host_key(session: &Session, attempt: &mut RealConnectionAttempt) -> SshResult<()> {
    let (key, key_type) = session.host_key().ok_or_else(|| {
        native_stage_error(
            attempt,
            RealConnectionStage::HostKeyVerification,
            SshErrorKind::Handshake,
            "SSH session did not expose a server host key".to_owned(),
        )
    })?;
    let presented = crate::host_key::HostKeyFingerprint {
        algorithm: native_host_key_algorithm_label(key_type).to_owned(),
        fingerprint: crate::host_key::openssh_sha256_fingerprint(key),
    };
    let server = format!("{}:{}", attempt.plan.host, attempt.plan.port);
    let policy = attempt.plan.host_key_policy.clone();
    // Always log what the server presented, even when it is trusted: it is the
    // only record of the key a TOFU/Strict decision is about.
    tracing::debug!(
        target: "yshell::ssh",
        server = %server,
        algorithm = %presented.algorithm,
        fingerprint = %presented.fingerprint,
        known = attempt
            .plan
            .known_hosts
            .get(&attempt.plan.host, attempt.plan.port, &presented.algorithm)
            .is_some(),
        policy = attempt.plan.host_key_policy.label(),
        elapsed_ms = attempt.started_at.elapsed().as_millis(),
        "ssh host key presented"
    );

    // 唯一静默信任的分支：显式测试策略 accept-any-for-testing。
    if matches!(
        attempt.plan.host_key_policy,
        HostKeyPolicy::AcceptAnyForTesting
    ) {
        attempt.record_action(
            RealTransportAction::VerifyHostKey { server, policy },
            RealTransportActionOutcome::Completed,
            format!(
                "native host key accepted by the accept-any-for-testing policy: {} {}",
                presented.algorithm, presented.fingerprint
            ),
        );
        return Ok(());
    }

    // 产品决定（2026-09-27）：TOFU 首次连接也必须弹窗确认，所以未知主机与 Strict
    // 走同一条错误路径（`HostKeyProblem::Unknown`），由 App 层呈现三选一。
    let Some(problem) = native_host_key_problem(
        &attempt.plan.known_hosts,
        &attempt.plan.host,
        attempt.plan.port,
        &presented,
    ) else {
        attempt.record_action(
            RealTransportAction::VerifyHostKey { server, policy },
            RealTransportActionOutcome::Completed,
            format!(
                "native host key trusted: {} {}",
                presented.algorithm, presented.fingerprint
            ),
        );
        return Ok(());
    };

    let host = attempt.plan.host.clone();
    let port = attempt.plan.port;
    let error = match &problem {
        crate::error::HostKeyProblem::Changed { expected, .. } => native_stage_error(
            attempt,
            RealConnectionStage::HostKeyVerification,
            SshErrorKind::HostKeyRejected,
            format!(
                "native host key mismatch: expected {} {}, got {} {}",
                expected.algorithm,
                expected.fingerprint,
                presented.algorithm,
                presented.fingerprint
            ),
        ),
        crate::error::HostKeyProblem::Unknown { .. } => native_stage_error(
            attempt,
            RealConnectionStage::HostKeyVerification,
            SshErrorKind::HostKeyRejected,
            format!(
                "no known host key for {host}:{port}; presented {} {}",
                presented.algorithm, presented.fingerprint
            ),
        ),
    };
    Err(error.with_host_key_problem(problem))
}

/// 非测试策略下的主机密钥问题（`None` = 密钥可信）。
///
/// 产品决定（2026-09-27）：`TrustOnFirstUse` 不再静默 pin 新密钥；未知主机与
/// `Strict` 一样返回 `HostKeyProblem::Unknown`，由 App 层弹信任弹窗。
/// 唯一静默信任的路径是显式测试策略 `AcceptAnyForTesting`（在调用方短路）。
fn native_host_key_problem(
    known_hosts: &KnownHosts,
    host: &str,
    port: u16,
    presented: &crate::host_key::HostKeyFingerprint,
) -> Option<crate::error::HostKeyProblem> {
    match known_hosts.get(host, port, &presented.algorithm) {
        Some(expected) if expected.matches(presented) => None,
        Some(expected) => Some(crate::error::HostKeyProblem::Changed {
            host: host.to_owned(),
            port,
            presented: presented.clone(),
            expected: expected.clone(),
        }),
        None => Some(crate::error::HostKeyProblem::Unknown {
            host: host.to_owned(),
            port,
            presented: presented.clone(),
        }),
    }
}

fn authenticate_native_session(
    session: &Session,
    attempt: &mut RealConnectionAttempt,
) -> SshResult<()> {
    let detail = match &attempt.plan.auth_strategy {
        RealAuthStrategy::Password => "native password authentication succeeded".to_owned(),
        RealAuthStrategy::PrivateKey { key_path, .. } => {
            format!("native private-key authentication succeeded using `{key_path}`")
        }
        RealAuthStrategy::Agent => "native ssh-agent authentication succeeded".to_owned(),
        RealAuthStrategy::KeyboardInteractive => {
            "native keyboard-interactive authentication succeeded".to_owned()
        }
    };
    let auth = attempt.plan.auth.clone();
    let kind = auth.kind();
    let call = run_configured_native_auth(session, &auth);
    finish_native_auth_call(
        session,
        attempt,
        RealTransportAction::Authenticate {
            username: attempt.plan.username.clone(),
            strategy: attempt.plan.auth_strategy.clone(),
        },
        kind,
        call,
        detail,
    )
}

/// Configured auth, except that `keyboard-interactive` is driven by the live
/// per-round `prompter` instead of [`SingleSecretPrompter`].
fn authenticate_native_session_with_prompter(
    session: &Session,
    attempt: &mut RealConnectionAttempt,
    prompter: &mut dyn KeyboardInteractivePrompter,
) -> SshResult<()> {
    let AuthMethod::KeyboardInteractive { username, .. } = &attempt.plan.auth else {
        return authenticate_native_session(session, attempt);
    };
    let username = username.clone();
    // Interactive rounds are typed by a human, so a gap between two server
    // challenges can exceed the connect timeout. libssh2's socket timeout
    // would otherwise elapse while the prompter waits for the user (observed:
    // a >30 s pause before submitting round 2 made a server-accepted
    // keyboard-interactive auth return OtherMethodRequired). Disable the
    // timeout for the interactive auth call; the caller restores
    // `config.connect_timeout` once the transport is authenticated, and the
    // Host's connect-job watchdog / cancel path still bounds the attempt.
    session.set_timeout(0);
    let call = native_keyboard_interactive_call(session, &username, prompter);
    finish_native_auth_call(
        session,
        attempt,
        RealTransportAction::Authenticate {
            username: username.clone(),
            strategy: RealAuthStrategy::KeyboardInteractive,
        },
        AuthAttemptKind::KeyboardInteractive,
        call,
        format!("native keyboard-interactive authentication succeeded as `{username}`"),
    )
}

fn drain_read_stream_raw(
    reader: &mut impl Read,
    queue: &mut VecDeque<Vec<u8>>,
) -> Result<usize, io::Error> {
    let mut total = 0usize;
    while total < MAX_DRAIN_BYTES_PER_POLL {
        let mut buffer = [0u8; 4096];
        match reader.read(&mut buffer) {
            Ok(0) => break,
            Ok(count) => {
                total = total.saturating_add(count);
                queue.push_back(buffer[..count].to_vec());
            }
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => break,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        }
    }
    Ok(total)
}

fn native_host_key_algorithm_label(key_type: ssh2::HostKeyType) -> &'static str {
    match key_type {
        ssh2::HostKeyType::Unknown => "unknown",
        ssh2::HostKeyType::Rsa => "ssh-rsa",
        ssh2::HostKeyType::Dss => "ssh-dss",
        ssh2::HostKeyType::Ecdsa256 => "ecdsa-sha2-nistp256",
        ssh2::HostKeyType::Ecdsa384 => "ecdsa-sha2-nistp384",
        ssh2::HostKeyType::Ecdsa521 => "ecdsa-sha2-nistp521",
        ssh2::HostKeyType::Ed25519 => "ssh-ed25519",
    }
}

fn native_stage_error(
    attempt: &mut RealConnectionAttempt,
    stage: RealConnectionStage,
    kind: SshErrorKind,
    message: String,
) -> SshError {
    let action = match stage {
        RealConnectionStage::SshHandshake => RealTransportAction::PerformSshHandshake {
            server: format!("{}:{}", attempt.plan.host, attempt.plan.port),
        },
        RealConnectionStage::HostKeyVerification => RealTransportAction::VerifyHostKey {
            server: format!("{}:{}", attempt.plan.host, attempt.plan.port),
            policy: attempt.plan.host_key_policy.clone(),
        },
        RealConnectionStage::Authentication => RealTransportAction::Authenticate {
            username: attempt.plan.username.clone(),
            strategy: attempt.plan.auth_strategy.clone(),
        },
        RealConnectionStage::PtyRequest => RealTransportAction::RequestPty {
            term: attempt.plan.pty.term.clone(),
            columns: attempt.plan.pty.size.columns,
            rows: attempt.plan.pty.size.rows,
        },
        RealConnectionStage::ShellOpen => RealTransportAction::OpenShell,
        _ => attempt.next_action(),
    };
    attempt.record_action(action, RealTransportActionOutcome::Failed, message.clone());
    attempt.mark_failed(message.clone());
    let mut error = SshError::new(kind, message).with_connection_stage(stage.label());
    if matches!(stage, RealConnectionStage::Authentication) {
        // A0: authentication failures carry the server method list so the
        // runtime can open / update the auth window without reconnecting.
        error.auth_methods = attempt.auth_methods;
    }
    error
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::thread;
    use std::time::Duration;

    use crate::{
        AuthAttempt, AuthMethod, AuthMethods, AuthProblemKind, ForwardingKind,
        KeyboardInteractiveChallenge, Prompt, ProxyConfig, ShellClient, ShellSession, SshAdapter,
        SshClient, SshConnectionConfig, SshErrorKind, SshTransport, TunnelConfig,
    };

    use super::{
        classify_native_auth_problem, describe_challenges, describe_channel_read_failure,
        describe_configured_algorithm_allowlists, drain_read_stream_raw,
        is_algorithm_negotiation_error, native_host_key_problem, native_stage_error,
        session_timeout_ms, should_send_keepalive, ssh2_error_code, strategy_from_attempt,
        RealAuthStrategy, RealConnectionAttempt, RealConnectionStage, RealSshAdapter,
        RealTransportActionOutcome, MAX_DRAIN_BYTES_PER_POLL, NATIVE_SSH_DISCONNECT_TIMEOUT,
    };

    #[test]
    fn handshake_diagnostics_name_the_configured_allowlists() {
        let policy = crate::algorithms::SshAlgorithmPolicy::default();
        let described = describe_configured_algorithm_allowlists(&policy);
        for category in crate::algorithms::SshAlgorithmCategory::ALL {
            assert!(described.contains(&format!(
                "{}={}",
                category.label(),
                policy.preference_string(category)
            )));
        }
        assert!(described.contains("KEX=curve25519-sha256"));
        assert!(described.contains("Compression=none"));

        assert!(is_algorithm_negotiation_error(&ssh2::Error::new(
            ssh2::ErrorCode::Session(-5),
            "kex failure"
        )));
        assert!(is_algorithm_negotiation_error(&ssh2::Error::new(
            ssh2::ErrorCode::Session(-8),
            "key exchange failure"
        )));
        assert!(is_algorithm_negotiation_error(&ssh2::Error::new(
            ssh2::ErrorCode::Session(-33),
            "method not supported"
        )));
        assert!(!is_algorithm_negotiation_error(&ssh2::Error::new(
            ssh2::ErrorCode::Session(-9),
            "timeout"
        )));
    }

    #[test]
    fn real_backend_open_shell_reports_handshake_failure_for_non_ssh_listener() {
        // One accept: a shell open must dial the server exactly once.
        let (port, accept_handle) = start_tcp_probe_target(1);
        let client = ShellClient::with_real_backend();
        let config = localhost_agent_config(port);

        let error = client
            .open_shell(&config)
            .expect_err("non-ssh listener should fail during handshake handoff");
        accept_handle.join().expect("accept thread");
        assert_eq!(error.kind, SshErrorKind::Handshake);
        assert!(error.message.contains("SSH handshake failed"));
    }

    /// `peek` must see the version line without consuming it, otherwise libssh2
    /// would fail the version exchange.
    #[test]
    fn peek_server_version_reads_without_consuming() {
        use std::io::{Read as _, Write as _};
        use std::net::TcpStream;

        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind peek probe");
        let port = listener.local_addr().expect("listener addr").port();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept peek probe");
            stream
                .write_all(b"SSH-2.0-PeekTest\r\n")
                .expect("write version");
            stream.flush().expect("flush version");
            thread::sleep(Duration::from_millis(100));
        });

        let stream = TcpStream::connect(("127.0.0.1", port)).expect("connect");
        assert_eq!(
            super::peek_server_version(&stream).as_deref(),
            Some("SSH-2.0-PeekTest")
        );
        // The bytes stay in the socket for libssh2.
        let mut buffer = [0u8; 64];
        stream
            .set_read_timeout(Some(Duration::from_secs(1)))
            .expect("read timeout");
        let read = (&stream)
            .read(&mut buffer)
            .expect("read version after peek");
        server.join().expect("peek server thread");
        assert!(String::from_utf8_lossy(&buffer[..read]).starts_with("SSH-2.0-PeekTest"));
    }

    /// 兼容性诊断：握手失败时错误里必须带上服务器版本串，否则"连不上"只能靠猜。
    #[test]
    fn handshake_failure_reports_the_server_banner() {
        use std::io::Write as _;
        use std::net::TcpListener;

        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind banner probe");
        let port = listener.local_addr().expect("listener addr").port();
        let server = thread::spawn(move || {
            let Ok((mut stream, _)) = listener.accept() else {
                return;
            };
            let _ = stream.write_all(b"SSH-2.0-CompatProbe_9.9\r\n");
            let _ = stream.flush();
            // Closing right after the banner forces a handshake failure while
            // the client already knows the peer version.
            thread::sleep(Duration::from_millis(30));
        });

        let client = ShellClient::with_real_backend();
        let mut config = localhost_agent_config(port);
        config.connect_timeout = Duration::from_secs(5);
        let error = client
            .open_shell(&config)
            .expect_err("a peer that only greets must fail the handshake");
        server.join().expect("banner server thread");

        assert_eq!(error.kind, SshErrorKind::Handshake);
        assert!(
            error.message.contains("CompatProbe_9.9"),
            "handshake failures must name the server: {}",
            error.message
        );
    }

    #[test]
    fn tofu_unknown_host_produces_unknown_problem_for_user_confirmation() {
        // 产品决定（2026-09-27）：TrustOnFirstUse 不再静默 pin 新密钥；
        // 未知主机产生 Unknown 问题，由 App 层弹信任弹窗（Trust Once / Trust and Save）。
        let presented = crate::host_key::HostKeyFingerprint {
            algorithm: "ecdsa-sha2-nistp256".to_owned(),
            fingerprint: "aa:bb".to_owned(),
        };
        let problem = native_host_key_problem(
            &crate::host_key::KnownHosts::new(),
            "tofu.example.test",
            22,
            &presented,
        )
        .expect("unknown host must produce a problem instead of silent trust");
        assert_eq!(
            problem,
            crate::error::HostKeyProblem::Unknown {
                host: "tofu.example.test".to_owned(),
                port: 22,
                presented,
            }
        );
    }

    #[test]
    fn known_host_key_problem_reports_changed_key_and_accepts_matching_key() {
        let pinned = crate::host_key::HostKeyFingerprint {
            algorithm: "ssh-ed25519".to_owned(),
            fingerprint: "aa:bb".to_owned(),
        };
        let mut known_hosts = crate::host_key::KnownHosts::new();
        known_hosts.pin("known.example.test", 2222, pinned.clone());
        assert_eq!(
            native_host_key_problem(&known_hosts, "known.example.test", 2222, &pinned),
            None
        );

        let presented = crate::host_key::HostKeyFingerprint {
            algorithm: "ssh-ed25519".to_owned(),
            fingerprint: "cc:dd".to_owned(),
        };
        assert_eq!(
            native_host_key_problem(&known_hosts, "known.example.test", 2222, &presented),
            Some(crate::error::HostKeyProblem::Changed {
                host: "known.example.test".to_owned(),
                port: 2222,
                presented,
                expected: pinned,
            })
        );
    }

    #[test]
    fn known_host_key_problem_accepts_legacy_hex_pin_for_sha256_presentation() {
        let key_blob = b"0123456789abcdef0123456789abcdef";
        let legacy = crate::host_key::HostKeyFingerprint {
            algorithm: "ssh-ed25519".to_owned(),
            fingerprint: crate::host_key::legacy_key_blob_hex(key_blob),
        };
        let presented = crate::host_key::HostKeyFingerprint {
            algorithm: "ssh-ed25519".to_owned(),
            fingerprint: crate::host_key::openssh_sha256_fingerprint(key_blob),
        };
        let mut known_hosts = crate::host_key::KnownHosts::new();
        known_hosts.pin("legacy.example.test", 22, legacy);
        assert_eq!(
            native_host_key_problem(&known_hosts, "legacy.example.test", 22, &presented),
            None
        );
    }

    #[test]
    fn known_host_key_problem_treats_another_algorithm_as_unknown_not_changed() {
        let ed25519 = crate::host_key::HostKeyFingerprint {
            algorithm: "ssh-ed25519".to_owned(),
            fingerprint: "SHA256:ed25519".to_owned(),
        };
        let ecdsa = crate::host_key::HostKeyFingerprint {
            algorithm: "ecdsa-sha2-nistp256".to_owned(),
            fingerprint: "SHA256:ecdsa".to_owned(),
        };
        let mut known_hosts = crate::host_key::KnownHosts::new();
        known_hosts.pin("switch.example.test", 22, ed25519);

        assert_eq!(
            native_host_key_problem(&known_hosts, "switch.example.test", 22, &ecdsa),
            Some(crate::error::HostKeyProblem::Unknown {
                host: "switch.example.test".to_owned(),
                port: 22,
                presented: ecdsa,
            })
        );
        assert_eq!(
            known_hosts.get("switch.example.test", 22, "ssh-ed25519"),
            Some(&crate::host_key::HostKeyFingerprint {
                algorithm: "ssh-ed25519".to_owned(),
                fingerprint: "SHA256:ed25519".to_owned(),
            })
        );
    }

    #[test]
    fn real_adapter_can_build_connection_plan_before_transport_exists() {
        let adapter = RealSshAdapter;
        let config = SshConnectionConfig::new(
            "example.test",
            2222,
            AuthMethod::PrivateKey {
                username: "alice".to_owned(),
                key_path: "/tmp/id_ed25519".to_owned(),
                passphrase: Some("secret".to_owned()),
            },
        );

        let plan = adapter.plan_connection(&config).expect("plan connection");
        assert_eq!(plan.host, "example.test");
        assert_eq!(plan.port, 2222);
        assert_eq!(plan.username, "alice");
        assert_eq!(
            plan.auth_strategy,
            RealAuthStrategy::PrivateKey {
                key_path: "/tmp/id_ed25519".to_owned(),
                has_passphrase: true,
            }
        );
    }

    #[test]
    fn real_adapter_exposes_prepared_stage_scaffold() {
        let adapter = RealSshAdapter;
        let config = SshConnectionConfig::new(
            "example.test",
            22,
            AuthMethod::Agent {
                username: "alice".to_owned(),
            },
        );

        let mut shell = adapter
            .scaffold_shell_session(&config)
            .expect("scaffold shell session");
        assert_eq!(shell.attempt.stage, RealConnectionStage::Prepared);
        assert!(!shell.is_connected());

        assert!(shell.poll_output().expect("prepared output").is_empty());
    }

    #[test]
    fn real_scaffold_disconnects_without_transport_error() {
        let adapter = RealSshAdapter;
        let config = SshConnectionConfig::new(
            "example.test",
            22,
            AuthMethod::Agent {
                username: "alice".to_owned(),
            },
        );

        let mut shell = adapter
            .scaffold_shell_session(&config)
            .expect("real shell scaffold");
        shell.disconnect().expect("disconnect scaffold");
        assert_eq!(shell.attempt.stage, RealConnectionStage::Disconnected);
        // D1：脚手架诊断只进 tracing 日志，pending_output 不得再产生终端字节。
        let disconnect_bytes = shell.poll_output().expect("disconnect chunk");
        assert!(disconnect_bytes.is_empty());
    }

    #[test]
    fn real_backend_uses_proxy_negotiation_stage_when_proxy_is_configured() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind socks5 stub");
        let proxy_address = listener.local_addr().expect("proxy addr").to_string();
        let server = thread::spawn(move || {
            let (mut socket, _) = listener.accept().expect("accept proxy client");
            let mut hdr = [0u8; 2];
            socket.read_exact(&mut hdr).expect("greeting hdr");
            let mut methods = vec![0u8; usize::from(hdr[1])];
            socket.read_exact(&mut methods).expect("methods");
            socket.write_all(&[0x05, 0x00]).expect("method reply");
            let mut req_hdr = [0u8; 4];
            socket.read_exact(&mut req_hdr).expect("connect hdr");
            assert_eq!(req_hdr, [0x05, 0x01, 0x00, 0x03]);
            let mut dlen = [0u8; 1];
            socket.read_exact(&mut dlen).expect("dlen");
            let mut domain = vec![0u8; usize::from(dlen[0]) + 2];
            socket.read_exact(&mut domain).expect("domain+port");
            // Report tunnel open, then close immediately so libssh2 fails at
            // the SSH handshake stage (proving proxy negotiation succeeded).
            socket
                .write_all(&[0x05, 0x00, 0x00, 0x01, 127, 0, 0, 1, 0, 22])
                .expect("connect reply");
        });

        let client = ShellClient::with_real_backend();
        let mut config = SshConnectionConfig::new(
            "example.test",
            22,
            AuthMethod::Agent {
                username: "alice".to_owned(),
            },
        );
        config.proxy = ProxyConfig::Socks5 {
            address: proxy_address,
            username: None,
            password: None,
            resolve_dns_by_proxy: true,
        };

        let error = client
            .open_shell(&config)
            .expect_err("stub closes right after proxy tunnel opens");
        assert_eq!(error.kind, SshErrorKind::Handshake);
        assert_eq!(error.connection_stage, Some("ssh-handshake"));
        server.join().expect("socks5 stub");
    }

    #[test]
    fn real_connect_returns_stage_aware_connection_attempt() {
        // Connecting is bookkeeping only: no socket is opened until the live
        // transport hand-off. Regression guard for the old double dial.
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind no-dial probe");
        let port = listener.local_addr().expect("listener addr").port();
        listener
            .set_nonblocking(true)
            .expect("non-blocking listener");
        let adapter = RealSshAdapter;
        let config = localhost_agent_config(port);

        let attempt = adapter.connect(&config).expect("real connection attempt");
        assert_eq!(attempt.stage, RealConnectionStage::TcpConnect);
        assert_eq!(attempt.plan.username, "alice");
        assert_eq!(attempt.history.len(), 2);
        assert_eq!(attempt.action_log.len(), 1);
        assert_eq!(
            attempt
                .latest_action_record()
                .expect("action record")
                .outcome,
            RealTransportActionOutcome::Blocked
        );
        thread::sleep(Duration::from_millis(50));
        assert!(
            matches!(
                listener.accept(),
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock
            ),
            "connect() must not dial the server; the live transport owns the only socket"
        );
    }

    #[test]
    fn real_connect_uses_proxy_stage_when_proxy_exists() {
        let adapter = RealSshAdapter;
        let mut config = SshConnectionConfig::new(
            "example.test",
            22,
            AuthMethod::Agent {
                username: "alice".to_owned(),
            },
        );
        config.proxy = ProxyConfig::HttpConnect {
            address: "127.0.0.1:8080".to_owned(),
            username: None,
            password: None,
        };

        let attempt = adapter.connect(&config).expect("real connection attempt");
        assert_eq!(attempt.stage, RealConnectionStage::ProxyNegotiation);
        assert_eq!(attempt.plan.proxy.label(), "http-connect");
        assert_eq!(attempt.history.len(), 2);
        assert_eq!(attempt.action_log.len(), 1);
        assert!(attempt.history[1].note.contains("Proxy negotiation"));
    }

    #[test]
    fn real_connection_attempt_can_advance_fail_and_summarize() {
        let adapter = RealSshAdapter;
        let config = SshConnectionConfig::new(
            "example.test",
            22,
            AuthMethod::Agent {
                username: "alice".to_owned(),
            },
        );

        let mut attempt = RealConnectionAttempt::prepared(
            adapter.plan_connection(&config).expect("plan connection"),
        );
        attempt.advance_to(
            RealConnectionStage::TcpConnect,
            "Entering tcp-connect stage for summary testing.",
        );
        attempt.advance_to(
            RealConnectionStage::SshHandshake,
            "TCP socket placeholder completed; SSH handshake would start next.",
        );
        attempt.mark_failed("Synthetic handshake failure for scaffold testing.");

        assert_eq!(attempt.stage, RealConnectionStage::Failed);
        assert_eq!(attempt.history.len(), 4);
        assert!(attempt.current_summary().contains("stage=failed"));

        let transcript = attempt.history_transcript_lines();
        assert!(transcript[0].contains("prepared"));
        assert!(transcript[2].contains("ssh-handshake"));
        assert!(transcript[3].contains("Synthetic handshake failure"));
    }

    #[test]
    fn real_connection_attempt_can_mark_disconnected() {
        let adapter = RealSshAdapter;
        let config = SshConnectionConfig::new(
            "example.test",
            22,
            AuthMethod::Agent {
                username: "alice".to_owned(),
            },
        );

        let mut attempt = RealConnectionAttempt::prepared(
            adapter.plan_connection(&config).expect("plan connection"),
        );
        attempt.advance_to(
            RealConnectionStage::TcpConnect,
            "Entering tcp-connect stage before disconnect.",
        );
        attempt.mark_disconnected("User canceled before socket creation.");
        assert_eq!(attempt.stage, RealConnectionStage::Disconnected);
        assert!(attempt.current_summary().contains("disconnected"));
    }

    #[test]
    fn real_connection_attempt_reports_next_transport_action() {
        let adapter = RealSshAdapter;
        let config = SshConnectionConfig::new(
            "example.test",
            22,
            AuthMethod::Agent {
                username: "alice".to_owned(),
            },
        );

        let mut attempt = RealConnectionAttempt::prepared(
            adapter.plan_connection(&config).expect("plan connection"),
        );
        attempt.advance_to(
            RealConnectionStage::TcpConnect,
            "Entering tcp-connect stage for action-summary testing.",
        );
        assert_eq!(
            attempt.next_action().summary(),
            "tcp-connect:example.test:22"
        );

        attempt.advance_to(
            RealConnectionStage::Authentication,
            "Synthetic auth stage for action-summary testing.",
        );
        attempt.record_current_action_pending(
            "Authentication implementation will use the configured agent.",
        );
        assert_eq!(attempt.next_action().summary(), "auth:agent@alice");
        assert!(attempt
            .current_summary()
            .contains("pending:auth:agent@alice"));
    }

    #[test]
    fn proxy_stage_reports_proxy_action_summary() {
        let adapter = RealSshAdapter;
        let mut config = SshConnectionConfig::new(
            "example.test",
            22,
            AuthMethod::Agent {
                username: "alice".to_owned(),
            },
        );
        config.proxy = ProxyConfig::Socks5 {
            address: "127.0.0.1:1080".to_owned(),
            username: None,
            password: None,
            resolve_dns_by_proxy: true,
        };

        let attempt = adapter.connect(&config).expect("real connection attempt");
        assert_eq!(
            attempt.next_action().summary(),
            "proxy:socks5@127.0.0.1:1080"
        );
    }

    #[test]
    fn real_connection_plan_carries_tunnel_configuration() {
        let adapter = RealSshAdapter;
        let mut config = SshConnectionConfig::new(
            "example.test",
            22,
            AuthMethod::Agent {
                username: "alice".to_owned(),
            },
        );
        config.tunnels = vec![
            TunnelConfig {
                id: "local-db".to_owned(),
                kind: ForwardingKind::Local,
                listen_host: "127.0.0.1".to_owned(),
                listen_port: 15432,
                target_host: "db.internal".to_owned(),
                target_port: 5432,
                socks5_auth: None,
                auto_start: false,
            },
            TunnelConfig {
                id: "dynamic-socks".to_owned(),
                kind: ForwardingKind::Dynamic,
                listen_host: "127.0.0.1".to_owned(),
                listen_port: 19050,
                target_host: String::new(),
                target_port: 0,
                socks5_auth: None,
                auto_start: false,
            },
        ];

        let plan = adapter.plan_connection(&config).expect("plan connection");

        assert_eq!(plan.tunnels.len(), 2);
        assert_eq!(plan.tunnels[0].kind, ForwardingKind::Local);
        assert_eq!(plan.tunnels[1].kind, ForwardingKind::Dynamic);
    }

    #[test]
    fn real_connection_attempt_records_action_outcomes() {
        let adapter = RealSshAdapter;
        let config = SshConnectionConfig::new(
            "example.test",
            22,
            AuthMethod::Agent {
                username: "alice".to_owned(),
            },
        );

        let mut attempt = RealConnectionAttempt::prepared(
            adapter.plan_connection(&config).expect("plan connection"),
        );
        attempt.advance_to(
            RealConnectionStage::TcpConnect,
            "Entering tcp-connect stage for action-outcome testing.",
        );
        let _ = attempt.execute_current_action_scaffold();
        assert_eq!(attempt.action_log.len(), 1);

        attempt.record_current_action_pending("TCP socket open has been scheduled.");
        attempt.record_current_action_failed("Synthetic socket failure for scaffold testing.");

        let lines = attempt.action_transcript_lines();
        assert!(lines[0].contains("blocked:tcp-connect:example.test:22"));
        assert!(lines[1].contains("pending:tcp-connect:example.test:22"));
        assert!(lines[2].contains("failed:tcp-connect:example.test:22"));
    }

    #[test]
    fn real_connection_attempt_can_execute_canonical_scaffold_action() {
        let adapter = RealSshAdapter;
        let config = SshConnectionConfig::new(
            "example.test",
            22,
            AuthMethod::Agent {
                username: "alice".to_owned(),
            },
        );

        let mut attempt = RealConnectionAttempt::prepared(
            adapter.plan_connection(&config).expect("plan connection"),
        );
        attempt.advance_to(
            RealConnectionStage::TcpConnect,
            "Entering tcp-connect stage for scaffold execution testing.",
        );

        let report = attempt.execute_current_action_scaffold();
        let record = report.record.as_ref().expect("scaffold record");
        assert_eq!(report.stage, RealConnectionStage::TcpConnect);
        assert_eq!(report.action.summary(), "tcp-connect:example.test:22");
        assert!(report.summary().contains("scaffold-execution"));
        assert_eq!(record.outcome, RealTransportActionOutcome::Blocked);
        assert_eq!(record.action.summary(), "tcp-connect:example.test:22");
        assert_eq!(
            record.detail,
            "TCP connect to `example.test:22` is performed by the live transport hand-off."
        );
        assert_eq!(attempt.action_log.len(), 1);
    }

    #[test]
    fn live_native_ssh_shell_smoke_when_env_target_is_set() {
        let Some(target) = std::env::var("YSHELL_LIVE_SSH_TARGET").ok() else {
            return;
        };
        let (username, host, port) = parse_live_ssh_target(&target);
        let client = ShellClient::with_real_backend();
        let mut config = SshConnectionConfig::new(host, port, AuthMethod::Agent { username });
        config.host_key_policy = crate::host_key::HostKeyPolicy::AcceptAnyForTesting;

        let mut shell = client.open_shell(&config).expect("live ssh shell");
        assert!(shell.is_connected());
        shell
            .write_input(b"printf '__YSHELL_LIVE_OK__\\n'\n")
            .expect("write live command");
        shell.write_input(b"exit\n").expect("write exit");

        let mut transcript = String::new();
        for _ in 0..80 {
            let bytes = shell.poll_output().expect("poll live output");
            if !bytes.is_empty() {
                transcript.push_str(&String::from_utf8_lossy(&bytes));
                if transcript.contains("__YSHELL_LIVE_OK__") {
                    break;
                }
            }
            thread::sleep(Duration::from_millis(50));
        }
        assert!(transcript.contains("__YSHELL_LIVE_OK__"));
    }

    #[test]
    fn real_connection_attempt_marks_failed_when_tcp_probe_cannot_connect() {
        // The TCP dial now happens in the live transport path; a closed port
        // must still surface as a TcpConnect failure there.
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind closed-port probe");
        let port = listener.local_addr().expect("listener addr").port();
        drop(listener);

        let client = SshClient::with_real_backend();
        let mut config = localhost_agent_config(port);
        config.connect_timeout = Duration::from_secs(2);
        let mut attempt = client.connect(&config).expect("connection bookkeeping");

        let error = client
            .exec(&mut attempt, "true")
            .expect_err("tcp connect should fail once listener is gone");
        // Windows reports a closed loopback port either as "refused" or as a
        // connect timeout depending on timing; both must be attributed to the
        // TCP stage instead of being swallowed.
        assert!(
            matches!(
                error.kind,
                crate::error::SshErrorKind::TcpConnect | crate::error::SshErrorKind::Timeout
            ),
            "unexpected error: {error}"
        );
        assert_eq!(error.connection_stage, Some("tcp-connect"));
        assert_eq!(attempt.stage, RealConnectionStage::Failed);
        assert!(attempt.current_summary().contains("failed"));
    }

    #[test]
    fn keyboard_interactive_auth_strategy_is_selected_from_config() {
        let adapter = RealSshAdapter;
        let config = SshConnectionConfig::new(
            "127.0.0.1",
            22,
            AuthMethod::KeyboardInteractive {
                username: "alice".to_owned(),
                secret: "otp-secret".to_owned(),
            },
        );

        let plan = adapter.plan_connection(&config).expect("plan connection");

        assert_eq!(plan.username, "alice");
        assert_eq!(plan.auth_strategy, RealAuthStrategy::KeyboardInteractive);
    }

    #[test]
    fn real_exec_rejects_empty_command() {
        let adapter = RealSshAdapter;
        let config = localhost_agent_config(22);
        let mut attempt =
            RealConnectionAttempt::prepared(adapter.plan_connection(&config).expect("plan"));

        let error = adapter
            .exec(&mut attempt, "   ")
            .expect_err("empty command should fail");

        assert_eq!(error.kind, SshErrorKind::Configuration);
    }

    #[test]
    fn live_native_ssh_exec_smoke_when_env_target_is_set() {
        let Some(target) = std::env::var("YSHELL_LIVE_SSH_TARGET").ok() else {
            return;
        };
        let (username, host, port) = parse_live_ssh_target(&target);
        let client = SshClient::with_real_backend();
        let mut config = SshConnectionConfig::new(host, port, AuthMethod::Agent { username });
        config.host_key_policy = crate::host_key::HostKeyPolicy::AcceptAnyForTesting;

        let mut attempt = client.connect(&config).expect("real connect");
        let output = client
            .exec(&mut attempt, "printf '__YSHELL_EXEC_OK__\\n'")
            .expect("real exec");

        assert_eq!(output.exit_status, 0);
        assert!(String::from_utf8_lossy(&output.stdout).contains("__YSHELL_EXEC_OK__"));
        assert!(output.stderr.is_empty());
    }

    #[test]
    fn native_auth_problem_classification_covers_credentials_and_methods() {
        assert_eq!(
            classify_native_auth_problem(Some(-18), None),
            AuthProblemKind::InvalidCredentials
        );
        assert_eq!(
            classify_native_auth_problem(Some(-19), Some(true)),
            AuthProblemKind::InvalidCredentials
        );
        assert_eq!(
            classify_native_auth_problem(Some(-15), Some(true)),
            AuthProblemKind::InvalidCredentials
        );
        assert_eq!(
            classify_native_auth_problem(Some(-18), Some(false)),
            AuthProblemKind::MethodNotAllowed,
            "a method missing from the server list wins over the error code"
        );
        assert_eq!(
            classify_native_auth_problem(Some(-33), None),
            AuthProblemKind::MethodNotAllowed
        );
        assert_eq!(
            classify_native_auth_problem(Some(-17), None),
            AuthProblemKind::OtherMethodRequired
        );
        assert_eq!(
            classify_native_auth_problem(None, Some(true)),
            AuthProblemKind::OtherMethodRequired
        );
        assert_eq!(
            classify_native_auth_problem(Some(-2), None),
            AuthProblemKind::OtherMethodRequired
        );
    }

    #[test]
    fn parses_ssh2_error_codes() {
        let session_error = ssh2::Error::from_errno(ssh2::ErrorCode::Session(-18));
        assert_eq!(ssh2_error_code(&session_error), Some(-18));
        let sftp_error = ssh2::Error::from_errno(ssh2::ErrorCode::SFTP(-1));
        assert_eq!(ssh2_error_code(&sftp_error), None);
    }

    #[test]
    fn authentication_stage_errors_carry_server_auth_methods() {
        let adapter = RealSshAdapter;
        let config = localhost_agent_config(22);
        let mut attempt =
            RealConnectionAttempt::prepared(adapter.plan_connection(&config).expect("plan"));
        attempt.auth_methods = AuthMethods::parse("publickey,keyboard-interactive");

        let error = native_stage_error(
            &mut attempt,
            RealConnectionStage::Authentication,
            SshErrorKind::Authentication,
            "synthetic auth failure".to_owned(),
        );

        assert_eq!(
            error.auth_methods,
            AuthMethods::parse("publickey,keyboard-interactive"),
            "auth failures must carry the server method list for the runtime"
        );
        assert_eq!(attempt.stage, RealConnectionStage::Failed);
    }

    #[test]
    fn single_attempt_authentication_connects_through_configured_proxy() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind rejecting proxy");
        let proxy_address = listener.local_addr().expect("proxy addr").to_string();
        let server = thread::spawn(move || {
            let (mut socket, _) = listener.accept().expect("accept");
            let mut hdr = [0u8; 2];
            socket.read_exact(&mut hdr).expect("greeting hdr");
            let mut methods = vec![0u8; usize::from(hdr[1])];
            socket.read_exact(&mut methods).expect("methods");
            socket.write_all(&[0x05, 0xff]).expect("reject methods");
        });

        let adapter = RealSshAdapter;
        let mut config = localhost_agent_config(22);
        config.proxy = ProxyConfig::Socks5 {
            address: proxy_address,
            username: None,
            password: None,
            resolve_dns_by_proxy: true,
        };
        let mut attempt =
            RealConnectionAttempt::prepared(adapter.plan_connection(&config).expect("plan"));

        let error = adapter
            .authenticate_with(
                &mut attempt,
                AuthAttempt::Agent {
                    username: "alice".to_owned(),
                },
            )
            .expect_err("proxy rejected auth methods");

        assert_eq!(error.kind, SshErrorKind::Proxy);
        assert_eq!(error.connection_stage, Some("proxy-negotiation"));
        assert_eq!(attempt.stage, RealConnectionStage::Failed);
        server.join().expect("proxy server");
    }

    #[test]
    fn ssh_transport_connect_negotiates_through_http_connect_proxy() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind http proxy");
        let proxy_address = listener.local_addr().expect("proxy addr").to_string();
        let server = thread::spawn(move || {
            let (mut socket, _) = listener.accept().expect("accept");
            let mut buf = [0u8; 512];
            let read = socket.read(&mut buf).expect("read CONNECT");
            let request = String::from_utf8_lossy(&buf[..read]);
            assert!(request.starts_with("CONNECT 127.0.0.1:22 HTTP/1.1\r\n"));
            socket
                .write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n")
                .expect("write 200");
        });

        let mut config = localhost_agent_config(22);
        config.proxy = ProxyConfig::HttpConnect {
            address: proxy_address,
            username: None,
            password: None,
        };
        let error = SshTransport::connect(&config)
            .expect_err("stub closes right after HTTP 200 so handshake fails");
        assert_eq!(error.kind, SshErrorKind::Handshake);
        assert_eq!(error.connection_stage, Some("ssh-handshake"));
        server.join().expect("http proxy");
    }

    #[test]
    fn single_attempt_authentication_rejects_empty_username_before_transport() {
        let adapter = RealSshAdapter;
        let config = localhost_agent_config(22);
        let mut attempt =
            RealConnectionAttempt::prepared(adapter.plan_connection(&config).expect("plan"));

        let error = adapter
            .authenticate_with(
                &mut attempt,
                AuthAttempt::Password {
                    username: "   ".to_owned(),
                    password: "secret".to_owned(),
                },
            )
            .expect_err("empty username is a configuration error");

        assert_eq!(error.kind, SshErrorKind::Configuration);
    }

    #[test]
    fn real_auth_strategy_is_derived_from_the_attempt() {
        assert_eq!(
            strategy_from_attempt(&AuthAttempt::Password {
                username: "alice".to_owned(),
                password: "secret".to_owned(),
            }),
            RealAuthStrategy::Password
        );
        assert_eq!(
            strategy_from_attempt(&AuthAttempt::PublicKey {
                username: "alice".to_owned(),
                key_path: "/tmp/id_ed25519".to_owned(),
                passphrase: Some("secret".to_owned()),
            }),
            RealAuthStrategy::PrivateKey {
                key_path: "/tmp/id_ed25519".to_owned(),
                has_passphrase: true,
            }
        );
        assert_eq!(
            strategy_from_attempt(&AuthAttempt::Agent {
                username: "alice".to_owned(),
            }),
            RealAuthStrategy::Agent
        );
        assert_eq!(
            strategy_from_attempt(&AuthAttempt::KeyboardInteractive {
                username: "alice".to_owned(),
                responses: vec!["otp".to_owned()],
            }),
            RealAuthStrategy::KeyboardInteractive
        );
    }

    #[test]
    fn describes_keyboard_interactive_rounds_for_error_messages() {
        assert_eq!(describe_challenges(&[]), "none");

        let challenges = vec![KeyboardInteractiveChallenge::new(
            "SSH Server",
            "Two factor",
            vec![
                Prompt::new("Verification code: ", false),
                Prompt::new("Trust this device? ", true),
            ],
        )];
        let description = describe_challenges(&challenges);
        assert!(description.contains("name=SSH Server"));
        assert!(description.contains("instruction=Two factor"));
        assert!(description.contains("`Verification code:` echo=false"));
        assert!(description.contains("`Trust this device?` echo=true"));
    }

    #[test]
    fn live_native_single_attempt_auth_smoke_when_env_target_is_set() {
        let Some(target) = std::env::var("YSHELL_LIVE_SSH_TARGET").ok() else {
            return;
        };
        let (username, host, port) = parse_live_ssh_target(&target);
        let client = SshClient::with_real_backend();
        let mut config = SshConnectionConfig::new(
            host,
            port,
            AuthMethod::Agent {
                username: username.clone(),
            },
        );
        config.host_key_policy = crate::host_key::HostKeyPolicy::AcceptAnyForTesting;

        let mut attempt = client.connect(&config).expect("real connect");
        client
            .authenticate_with(
                &mut attempt,
                AuthAttempt::Agent {
                    username: username.clone(),
                },
            )
            .expect("single native auth attempt");
        assert_eq!(attempt.stage, RealConnectionStage::Disconnected);
        assert!(
            attempt.history.iter().any(|snapshot| {
                snapshot.note.contains("Server auth methods")
                    || snapshot.note.contains("did not return an auth-method list")
            }),
            "the auth-method query must run during the single-attempt flow"
        );
    }

    fn localhost_agent_config(port: u16) -> SshConnectionConfig {
        SshConnectionConfig::new(
            "127.0.0.1",
            port,
            AuthMethod::Agent {
                username: "alice".to_owned(),
            },
        )
    }

    fn start_tcp_probe_target(expected_accepts: usize) -> (u16, thread::JoinHandle<()>) {
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind tcp probe target");
        let port = listener.local_addr().expect("listener addr").port();
        let handle = thread::spawn(move || {
            for _ in 0..expected_accepts {
                let _ = listener.accept();
            }
        });
        (port, handle)
    }

    fn parse_live_ssh_target(target: &str) -> (String, String, u16) {
        let (username, host_port) = target
            .split_once('@')
            .unwrap_or_else(|| panic!("YSHELL_LIVE_SSH_TARGET must be user@host:port"));
        let (host, port) = host_port
            .rsplit_once(':')
            .unwrap_or_else(|| panic!("YSHELL_LIVE_SSH_TARGET must include :port"));
        let port = port.parse::<u16>().expect("live ssh port");
        (username.to_owned(), host.to_owned(), port)
    }

    #[test]
    fn should_send_keepalive_waits_for_full_idle_interval() {
        let base = std::time::Instant::now();
        let interval = Duration::from_secs(15);

        assert!(!should_send_keepalive(base, base, interval));
        assert!(!should_send_keepalive(
            base,
            base + Duration::from_secs(14),
            interval
        ));
        assert!(should_send_keepalive(
            base,
            base + Duration::from_secs(15),
            interval
        ));
        assert!(should_send_keepalive(
            base,
            base + Duration::from_secs(30),
            interval
        ));
    }

    #[test]
    fn describe_channel_read_failure_includes_ssh2_error_detail() {
        let io_err = std::io::Error::other("transport read");
        assert_eq!(
            describe_channel_read_failure("stdout", &io_err, Some("[Session(-43)] transport read")),
            "failed while reading SSH stdout: transport read ([Session(-43)] transport read)"
        );
        assert_eq!(
            describe_channel_read_failure("stderr", &io_err, None),
            "failed while reading SSH stderr: transport read"
        );
        assert_eq!(
            describe_channel_read_failure("stdout", &io_err, Some("")),
            "failed while reading SSH stdout: transport read"
        );
    }

    #[test]
    fn disconnect_timeout_is_bounded_and_nonzero() {
        let timeout_ms = session_timeout_ms(NATIVE_SSH_DISCONNECT_TIMEOUT);
        assert!(timeout_ms > 0);
        assert!(timeout_ms <= 5_000);
    }

    #[test]
    fn drain_read_stream_raw_caps_bytes_per_poll() {
        use std::collections::VecDeque;
        use std::io::Cursor;

        let payload = vec![b'x'; MAX_DRAIN_BYTES_PER_POLL * 4];
        let mut cursor = Cursor::new(payload);
        let mut queue = VecDeque::new();

        let first = drain_read_stream_raw(&mut cursor, &mut queue).expect("first drain");
        assert_eq!(first, MAX_DRAIN_BYTES_PER_POLL);
        let drained_bytes: usize = queue.iter().map(Vec::len).sum();
        assert_eq!(drained_bytes, MAX_DRAIN_BYTES_PER_POLL);
        assert_eq!(cursor.position() as usize, MAX_DRAIN_BYTES_PER_POLL);
    }

    #[test]
    fn drain_read_stream_raw_keeps_partial_chunks_before_error() {
        use std::collections::VecDeque;
        use std::io::{self, Read};

        struct ChunkThenErrorReader {
            sent: bool,
        }

        impl Read for ChunkThenErrorReader {
            fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
                if !self.sent {
                    self.sent = true;
                    let chunk = b"fatal message\n";
                    buf[..chunk.len()].copy_from_slice(chunk);
                    return Ok(chunk.len());
                }
                Err(io::Error::other("transport read"))
            }
        }

        let mut reader = ChunkThenErrorReader { sent: false };
        let mut queue = VecDeque::new();
        let error = drain_read_stream_raw(&mut reader, &mut queue)
            .expect_err("second read should return transport read");
        assert_eq!(error.to_string(), "transport read");
        assert_eq!(queue.len(), 1);
        assert_eq!(
            queue.pop_front().as_deref(),
            Some(b"fatal message\n".as_slice())
        );
    }

    /// Regression (Stage E / P2 -43): `write_input` must never call
    /// `channel.flush()` on an interactive shell channel.
    ///
    /// ssh2's `Write::flush` maps to `libssh2_channel_flush_ex(stream 0)`,
    /// which is not a send-buffer flush: it discards unread stdout packets
    /// and refunds the receive window with `packet->data_len - 13`. For short
    /// echo packets (< 13 bytes) that subtracts below zero, wraps to a ~4 GiB
    /// window adjustment, and the peer closes the connection with an invalid
    /// window update -- surfacing as `transport read ([Session(-43)])` or
    /// `Failure while draining incoming flow` during rapid per-key typing.
    ///
    /// Both shell implementations are guarded: `RealNativeShellSession`
    /// (in-process) and `SshTransportShellSession` (SessionWorker). The
    /// production half of this source file (everything before `mod tests`)
    /// must not reference `self.channel.flush()` or `libssh2_channel_flush_ex`.
    #[test]
    fn shell_write_input_never_flushes_the_received_stream() {
        let source = include_str!("real.rs");
        let production = source
            .split_once("#[cfg(test)]")
            .map_or(source, |(production, _)| production);
        assert!(
            !production.contains("self.channel.flush()"),
            "channel.flush() discards received stdout and corrupts the receive window"
        );
        assert!(
            !production.contains("libssh2_channel_flush"),
            "libssh2_channel_flush_ex is not a send-buffer flush; never call it on the shell channel"
        );
        // Sanity: the guard really is looking at production code, which must
        // contain both write_input implementations.
        assert!(production.contains("impl ShellSession for RealShellSessionPlaceholder"));
        assert!(production.contains("impl ShellSession for SshTransportShellSession"));
    }
}
