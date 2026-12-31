//! Port-forwarding and tunnel configuration.

/// Optional RFC 1929 username/password credentials for a Dynamic (`-D`)
/// SOCKS5 listener. When present the SOCKS5 server requires the
/// username/password method (`0x02`) and rejects no-auth clients.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Socks5Auth {
    pub username: String,
    pub password: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TunnelConfig {
    pub id: String,
    pub kind: ForwardingKind,
    pub listen_host: String,
    pub listen_port: u16,
    pub target_host: String,
    pub target_port: u16,
    /// Dynamic (`-D`) only: require SOCKS5 username/password authentication.
    /// `None` keeps the Stage E no-auth behaviour.
    pub socks5_auth: Option<Socks5Auth>,
    /// Configured "On connect": the Host starts this forward automatically
    /// after the session (re)connects. The forwarder itself ignores this flag;
    /// an explicit `start`/`stop` is always accepted.
    pub auto_start: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ForwardingKind {
    Local,
    Remote,
    Dynamic,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TunnelState {
    Stopped,
    Starting,
    Running { bound_address: String },
    Failed { reason: String },
}
