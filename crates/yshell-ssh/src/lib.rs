//! SSH protocol adapter for YShell.

pub mod algorithms;
pub mod auth;
pub mod channel;
pub mod client;
pub mod error;
pub mod forwarding;
pub mod host_key;
pub mod proxy;
pub mod proxy_http_connect;
pub mod proxy_socks4;
pub mod proxy_socks5;
pub mod pty;
pub mod real;
pub mod signer;
pub mod tunnel;

pub use algorithms::{
    apply_algorithm_preferences, default_algorithms, inspect_runtime_supported,
    supported_algorithm_catalog, SshAlgorithmCatalog, SshAlgorithmCategory, SshAlgorithmError,
    SshAlgorithmInfo, SshAlgorithmPolicy, DEFAULT_CIPHER_ALGORITHMS,
    DEFAULT_COMPRESSION_ALGORITHMS, DEFAULT_HOST_KEY_ALGORITHMS, DEFAULT_KEX_ALGORITHMS,
    DEFAULT_MAC_ALGORITHMS,
};
pub use auth::{
    AuthAttempt, AuthAttemptKind, AuthMethod, AuthMethods, AuthProblemKind,
    KeyboardInteractiveChallenge, KeyboardInteractivePrompter, KeyboardInteractiveResponse, Prompt,
    ScriptedPrompter, SingleSecretPrompter,
};
pub use channel::{ChannelKind, ShellSession};
pub use client::{
    ExecOutput, ExternalSignerConfig, ProxyProviderConfig, ShellAdapter, ShellClient, SshAdapter,
    SshClient, SshConnectionConfig,
};
pub use error::{HostKeyProblem, SshError, SshErrorKind, SshResult};
pub use forwarding::{ForwardingKind, Socks5Auth, TunnelConfig, TunnelState};
pub use host_key::{
    legacy_key_blob_hex, normalize_host_key_fingerprint, openssh_sha256_fingerprint,
    HostKeyDecision, HostKeyFingerprint, HostKeyPolicy, KnownHostId, KnownHosts,
};
pub use proxy::{
    connect_via_proxy, format_host_port, probe_proxy_connectivity, ProxyConfig, ProxyProbeReport,
    ProxyState,
};
pub use pty::{PtyConfig, PtySize};
pub use real::{
    with_connection_stage_hook, RealAuthStrategy, RealConnectionAttempt, RealConnectionPlan,
    RealConnectionSnapshot, RealConnectionStage, RealShellSessionPlaceholder, RealSshAdapter,
    RealTransportAction, RealTransportActionOutcome, RealTransportActionRecord,
    RealTransportExecutionReport, SshTransport,
};
pub use signer::{
    ExternalPublicKey, ExternalSigner, SignerError, SUPPORTED_EXTERNAL_KEY_ALGORITHM,
};
pub use ssh2::Session as SshSession;
pub use tunnel::{
    parse_socks5_greeting, parse_socks5_request, parse_socks5_userpass, SocksAuthOutcome,
    SocksGreetingOutcome, SocksRequestOutcome, TunnelManager, TunnelPhase, TunnelStatus,
    REMOTE_FORWARD_REFUSED_PREFIX,
};
