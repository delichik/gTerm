//! Proxy configuration, state, live tunnel establishment, and connectivity probe.
//!
//! Supports SOCKS4, SOCKS4a, SOCKS5 (RFC 1928 / RFC 1929), and HTTP CONNECT
//! (RFC 9110 §9.3.6). [`connect_via_proxy`] returns a connected [`TcpStream`]
//! tunneled to the destination SSH/SFTP host, ready for `ssh2::Session`.
//! [`probe_proxy_connectivity`] is used by the Proxy Manager "Test" action to
//! validate a saved profile without opening a destination target.

use std::{
    io::{self, Read, Write},
    net::{SocketAddr, TcpStream, ToSocketAddrs},
    time::{Duration, Instant},
};

use crate::{
    error::{SshError, SshErrorKind, SshResult},
    proxy_http_connect::HttpConnectProxyConnector,
    proxy_socks4::Socks4ProxyConnector,
    proxy_socks5::Socks5ProxyConnector,
};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum ProxyConfig {
    #[default]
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProxyState {
    Disabled,
    Connecting { address: String },
    Connected { address: String },
    Failed { address: String, reason: String },
}

impl ProxyConfig {
    pub fn address(&self) -> Option<&str> {
        match self {
            Self::None => None,
            Self::Socks4 { address, .. }
            | Self::Socks4a { address, .. }
            | Self::Socks5 { address, .. }
            | Self::HttpConnect { address, .. } => Some(address),
        }
    }

    /// Stable protocol id used by status strings and the UI (`socks5`, …).
    #[must_use]
    pub const fn protocol_id(&self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Socks4 { .. } => "socks4",
            Self::Socks4a { .. } => "socks4a",
            Self::Socks5 { .. } => "socks5",
            Self::HttpConnect { .. } => "http-connect",
        }
    }
}

/// Successful outcome of [`probe_proxy_connectivity`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProxyProbeReport {
    /// Protocol id (`socks4`, `socks4a`, `socks5`, `http-connect`).
    pub protocol: &'static str,
    /// Configured `host:port`.
    pub address: String,
    /// Resolved socket that accepted the TCP connection.
    pub remote: String,
    /// Wall-clock duration of the probe.
    pub elapsed_ms: u128,
    /// Human-readable description of how far the handshake got.
    pub detail: String,
}

/// Formats `host` and `port` into `host:port`, bracketing bare IPv6 literals.
#[must_use]
pub fn format_host_port(host: &str, port: u16) -> String {
    let trimmed = host.trim();
    if trimmed.contains(':') && !trimmed.starts_with('[') {
        format!("[{trimmed}]:{port}")
    } else {
        format!("{trimmed}:{port}")
    }
}

/// Opens a TCP tunnel to `target_host:target_port` through the configured proxy.
///
/// The returned [`TcpStream`] has `TCP_NODELAY` enabled and its read/write
/// timeouts cleared so `ssh2::Session` (or an SFTP client) can manage timeouts
/// and non-blocking mode itself.
pub fn connect_via_proxy(
    config: &ProxyConfig,
    target_host: &str,
    target_port: u16,
    timeout: Duration,
) -> SshResult<TcpStream> {
    let address = config
        .address()
        .ok_or_else(|| SshError::configuration("no proxy is configured"))?;
    let (mut stream, remote) = connect_proxy(address, timeout)?;
    tracing::debug!(
        target: "yshell::ssh",
        protocol = config.protocol_id(),
        proxy = %address,
        proxy_remote = %remote,
        target = %format_host_port(target_host, target_port),
        "connected to proxy server; starting tunnel handshake"
    );

    match config {
        ProxyConfig::None => unreachable!("address() rejected None"),
        ProxyConfig::Socks4 { username, .. } => Socks4ProxyConnector::handshake(
            &mut stream,
            target_host,
            target_port,
            username.as_deref(),
            false,
            timeout,
        )?,
        ProxyConfig::Socks4a { username, .. } => Socks4ProxyConnector::handshake(
            &mut stream,
            target_host,
            target_port,
            username.as_deref(),
            true,
            timeout,
        )?,
        ProxyConfig::Socks5 {
            username,
            password,
            resolve_dns_by_proxy,
            ..
        } => Socks5ProxyConnector::handshake(
            &mut stream,
            target_host,
            target_port,
            username.as_deref(),
            password.as_deref(),
            *resolve_dns_by_proxy,
            timeout,
        )?,
        ProxyConfig::HttpConnect {
            username, password, ..
        } => HttpConnectProxyConnector::handshake(
            &mut stream,
            target_host,
            target_port,
            username.as_deref(),
            password.as_deref(),
            timeout,
        )?,
    }

    // Clear the handshake timeouts so subsequent SSH/SFTP layers own socket
    // timeout and non-blocking configuration cleanly.
    let _ = stream.set_read_timeout(None);
    let _ = stream.set_write_timeout(None);
    tracing::info!(
        target: "yshell::ssh",
        protocol = config.protocol_id(),
        proxy = %address,
        target = %format_host_port(target_host, target_port),
        "proxy tunnel established"
    );
    Ok(stream)
}

/// Probes a proxy for reachability without connecting to a destination.
///
/// * SOCKS5: TCP connect + method negotiation (+ RFC 1929 username/password
///   authentication when the server selects it).
/// * SOCKS4/SOCKS4a/HTTP CONNECT: TCP connect. Their request needs a target
///   host, so the probe cannot go further by design.
///
/// `timeout` bounds the TCP connect and every read/write. The call is blocking
/// and must run off the UI thread.
pub fn probe_proxy_connectivity(
    config: &ProxyConfig,
    timeout: Duration,
) -> SshResult<ProxyProbeReport> {
    let started = Instant::now();
    let address = config
        .address()
        .ok_or_else(|| SshError::configuration("no proxy is configured"))?
        .to_owned();
    let (mut stream, remote) = connect_proxy(&address, timeout)?;
    let detail = match config {
        ProxyConfig::None => unreachable!("address() rejected None"),
        ProxyConfig::Socks5 {
            username, password, ..
        } => Socks5ProxyConnector::negotiate_auth(
            &mut stream,
            username.as_deref(),
            password.as_deref(),
            timeout,
        )?,
        ProxyConfig::Socks4 { .. }
        | ProxyConfig::Socks4a { .. }
        | ProxyConfig::HttpConnect { .. } => {
            "TCP connection established (the protocol handshake needs a target host)".to_owned()
        }
    };
    Ok(ProxyProbeReport {
        protocol: config.protocol_id(),
        address,
        remote: remote.to_string(),
        elapsed_ms: started.elapsed().as_millis(),
        detail,
    })
}

fn connect_proxy(address: &str, timeout: Duration) -> SshResult<(TcpStream, SocketAddr)> {
    let candidates = address.to_socket_addrs().map_err(|error| {
        SshError::new(
            SshErrorKind::Dns,
            format!("cannot resolve proxy address `{address}`: {error}"),
        )
        .with_connection_stage("proxy-negotiation")
    })?;
    let mut last_error: Option<io::Error> = None;
    for candidate in candidates {
        match TcpStream::connect_timeout(&candidate, timeout) {
            Ok(stream) => {
                let _ = stream.set_nodelay(true);
                stream.set_read_timeout(Some(timeout)).map_err(|error| {
                    probe_io_error("setting the proxy read timeout", error, timeout)
                })?;
                stream.set_write_timeout(Some(timeout)).map_err(|error| {
                    probe_io_error("setting the proxy write timeout", error, timeout)
                })?;
                return Ok((stream, candidate));
            }
            Err(error) => last_error = Some(error),
        }
    }
    let reason = match last_error {
        Some(error) => error.to_string(),
        None => "the proxy address resolved to no socket address".to_owned(),
    };
    Err(SshError::new(
        SshErrorKind::TcpConnect,
        format!("cannot connect to proxy `{address}`: {reason}"),
    )
    .with_connection_stage("proxy-negotiation"))
}

pub(crate) fn write_proxy(
    stream: &mut TcpStream,
    bytes: &[u8],
    action: &str,
    timeout: Duration,
) -> SshResult<()> {
    stream
        .write_all(bytes)
        .map_err(|error| probe_io_error(action, error, timeout))
}

pub(crate) fn read_proxy(
    stream: &mut TcpStream,
    buffer: &mut [u8],
    action: &str,
    timeout: Duration,
) -> SshResult<()> {
    stream
        .read_exact(buffer)
        .map_err(|error| probe_io_error(action, error, timeout))
}

fn probe_io_error(action: &str, error: io::Error, timeout: Duration) -> SshError {
    let kind = match error.kind() {
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock => SshErrorKind::Timeout,
        _ => SshErrorKind::Proxy,
    };
    let message = if kind == SshErrorKind::Timeout {
        format!("{action} timed out after {} ms", timeout.as_millis())
    } else {
        format!("{action} failed: {error}")
    };
    SshError::new(kind, message).with_connection_stage("proxy-negotiation")
}

pub(crate) fn proxy_protocol_error(message: impl Into<String>) -> SshError {
    SshError::new(SshErrorKind::Proxy, message).with_connection_stage("proxy-negotiation")
}

#[cfg(test)]
mod tests {
    use std::{
        io::{BufRead, BufReader},
        net::TcpListener,
        thread::{self, JoinHandle},
    };

    use super::*;

    fn socks5_server(method: u8, auth_status: u8) -> (String, JoinHandle<()>) {
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind socks5 test server");
        let address = listener.local_addr().expect("local addr").to_string();
        let handle = thread::spawn(move || {
            let (mut socket, _) = listener.accept().expect("accept probe");
            let mut header = [0u8; 2];
            socket.read_exact(&mut header).expect("greeting header");
            let mut methods = vec![0u8; usize::from(header[1])];
            socket.read_exact(&mut methods).expect("greeting methods");
            socket
                .write_all(&[0x05, method])
                .expect("write method reply");
            if method == 0x02 {
                let mut auth_header = [0u8; 2];
                socket.read_exact(&mut auth_header).expect("auth header");
                let mut username = vec![0u8; usize::from(auth_header[1])];
                socket.read_exact(&mut username).expect("auth username");
                let mut password_len = [0u8; 1];
                socket
                    .read_exact(&mut password_len)
                    .expect("auth password len");
                let mut password = vec![0u8; usize::from(password_len[0])];
                socket.read_exact(&mut password).expect("auth password");
                socket
                    .write_all(&[0x01, auth_status])
                    .expect("write auth reply");
            }
        });
        (address, handle)
    }

    fn http_proxy_stub() -> (String, JoinHandle<()>) {
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind http test server");
        let address = listener.local_addr().expect("local addr").to_string();
        let handle = thread::spawn(move || {
            let _ = listener.accept();
        });
        (address, handle)
    }

    #[test]
    fn socks5_probe_succeeds_without_authentication() {
        let (address, server) = socks5_server(0x00, 0x00);
        let config = ProxyConfig::Socks5 {
            address,
            username: None,
            password: None,
            resolve_dns_by_proxy: true,
        };
        let report = probe_proxy_connectivity(&config, Duration::from_secs(2)).expect("probe");
        assert_eq!(report.protocol, "socks5");
        assert!(report.detail.contains("no authentication"));
        assert!(report.remote.starts_with("127.0.0.1:"));
        server.join().expect("server");
    }

    #[test]
    fn socks5_probe_authenticates_with_username_and_password() {
        let (address, server) = socks5_server(0x02, 0x00);
        let config = ProxyConfig::Socks5 {
            address,
            username: Some("proxy-user".to_owned()),
            password: Some("proxy-secret".to_owned()),
            resolve_dns_by_proxy: true,
        };
        let report = probe_proxy_connectivity(&config, Duration::from_secs(2)).expect("probe");
        assert!(report.detail.contains("authentication succeeded"));
        server.join().expect("server");
    }

    #[test]
    fn socks5_probe_rejects_when_the_server_offers_no_method() {
        let (address, server) = socks5_server(0xff, 0x00);
        let config = ProxyConfig::Socks5 {
            address,
            username: None,
            password: None,
            resolve_dns_by_proxy: true,
        };
        let error = probe_proxy_connectivity(&config, Duration::from_secs(2)).expect_err("probe");
        assert_eq!(error.kind, SshErrorKind::Proxy);
        assert!(error.message.contains("authentication methods"));
        server.join().expect("server");
    }

    #[test]
    fn http_connect_probe_reports_tcp_reachability() {
        let (address, server) = http_proxy_stub();
        let config = ProxyConfig::HttpConnect {
            address,
            username: None,
            password: None,
        };
        let report = probe_proxy_connectivity(&config, Duration::from_secs(2)).expect("probe");
        assert_eq!(report.protocol, "http-connect");
        assert!(report.detail.contains("TCP connection established"));
        server.join().expect("server");
    }

    #[test]
    fn probe_reports_unreachable_ports() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind ephemeral");
        let address = listener.local_addr().expect("local addr").to_string();
        drop(listener);
        let config = ProxyConfig::Socks4 {
            address,
            username: None,
        };
        let error =
            probe_proxy_connectivity(&config, Duration::from_millis(500)).expect_err("probe");
        assert_eq!(error.kind, SshErrorKind::TcpConnect);
        assert!(error.message.contains("cannot connect to proxy"));
    }

    #[test]
    fn probing_none_is_a_configuration_error() {
        let error = probe_proxy_connectivity(&ProxyConfig::None, Duration::from_millis(50))
            .expect_err("probe");
        assert_eq!(error.kind, SshErrorKind::Configuration);
    }

    #[test]
    fn socks5_connect_tunnels_domain_with_auth_and_preserves_banner() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind socks5");
        let address = listener.local_addr().expect("local addr").to_string();
        let server = thread::spawn(move || {
            let (mut socket, _) = listener.accept().expect("accept");
            // Greeting
            let mut hdr = [0u8; 2];
            socket.read_exact(&mut hdr).expect("greeting hdr");
            let mut methods = vec![0u8; usize::from(hdr[1])];
            socket.read_exact(&mut methods).expect("methods");
            assert_eq!(hdr[0], 0x05);
            assert!(methods.contains(&0x02));
            socket.write_all(&[0x05, 0x02]).expect("method reply");

            // RFC 1929 auth
            let mut auth_hdr = [0u8; 2];
            socket.read_exact(&mut auth_hdr).expect("auth hdr");
            let mut user = vec![0u8; usize::from(auth_hdr[1])];
            socket.read_exact(&mut user).expect("user");
            let mut plen = [0u8; 1];
            socket.read_exact(&mut plen).expect("plen");
            let mut pass = vec![0u8; usize::from(plen[0])];
            socket.read_exact(&mut pass).expect("pass");
            assert_eq!(user, b"alice");
            assert_eq!(pass, b"secret");
            socket.write_all(&[0x01, 0x00]).expect("auth ok");

            // CONNECT request
            let mut req_hdr = [0u8; 4];
            socket.read_exact(&mut req_hdr).expect("connect hdr");
            assert_eq!(req_hdr, [0x05, 0x01, 0x00, 0x03]);
            let mut dlen = [0u8; 1];
            socket.read_exact(&mut dlen).expect("dlen");
            let mut domain = vec![0u8; usize::from(dlen[0])];
            socket.read_exact(&mut domain).expect("domain");
            let mut port = [0u8; 2];
            socket.read_exact(&mut port).expect("port");
            assert_eq!(domain, b"ssh.internal.test");
            assert_eq!(u16::from_be_bytes(port), 2222);

            // Reply + immediate SSH banner
            socket
                .write_all(&[0x05, 0x00, 0x00, 0x01, 127, 0, 0, 1, 0x08, 0xae])
                .expect("connect reply");
            socket
                .write_all(b"SSH-2.0-OpenSSH_9.9\r\n")
                .expect("ssh banner");
        });

        let config = ProxyConfig::Socks5 {
            address,
            username: Some("alice".to_owned()),
            password: Some("secret".to_owned()),
            resolve_dns_by_proxy: true,
        };
        let mut stream =
            connect_via_proxy(&config, "ssh.internal.test", 2222, Duration::from_secs(2))
                .expect("socks5 connect");
        assert!(stream.read_timeout().expect("read timeout").is_none());
        let mut banner = [0u8; 21];
        stream.read_exact(&mut banner).expect("read ssh banner");
        assert_eq!(&banner, b"SSH-2.0-OpenSSH_9.9\r\n");
        server.join().expect("server");
    }

    #[test]
    fn socks5_connect_resolves_locally_when_remote_dns_disabled() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind socks5");
        let address = listener.local_addr().expect("local addr").to_string();
        let server = thread::spawn(move || {
            let (mut socket, _) = listener.accept().expect("accept");
            let mut hdr = [0u8; 2];
            socket.read_exact(&mut hdr).expect("greeting hdr");
            let mut methods = vec![0u8; usize::from(hdr[1])];
            socket.read_exact(&mut methods).expect("methods");
            socket.write_all(&[0x05, 0x00]).expect("method reply");

            let mut req_hdr = [0u8; 4];
            socket.read_exact(&mut req_hdr).expect("connect hdr");
            assert_eq!(req_hdr[0..3], [0x05, 0x01, 0x00]);
            // localhost resolves to IPv4 or IPv6, not ATYP 0x03 domain
            assert!(req_hdr[3] == 0x01 || req_hdr[3] == 0x04);
            let addr_len = if req_hdr[3] == 0x01 { 4 } else { 16 };
            let mut rest = vec![0u8; addr_len + 2];
            socket.read_exact(&mut rest).expect("addr+port");
            assert_eq!(u16::from_be_bytes([rest[addr_len], rest[addr_len + 1]]), 22);
            socket
                .write_all(&[0x05, 0x00, 0x00, 0x01, 127, 0, 0, 1, 0, 22])
                .expect("connect reply");
        });

        let config = ProxyConfig::Socks5 {
            address,
            username: None,
            password: None,
            resolve_dns_by_proxy: false,
        };
        let _stream = connect_via_proxy(&config, "localhost", 22, Duration::from_secs(2))
            .expect("socks5 local dns connect");
        server.join().expect("server");
    }

    #[test]
    fn socks5_connect_reports_server_rejection_reason() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind socks5");
        let address = listener.local_addr().expect("local addr").to_string();
        let server = thread::spawn(move || {
            let (mut socket, _) = listener.accept().expect("accept");
            let mut hdr = [0u8; 2];
            socket.read_exact(&mut hdr).expect("greeting hdr");
            let mut methods = vec![0u8; usize::from(hdr[1])];
            socket.read_exact(&mut methods).expect("methods");
            socket.write_all(&[0x05, 0x00]).expect("method reply");

            let mut req_hdr = [0u8; 4];
            socket.read_exact(&mut req_hdr).expect("connect hdr");
            let mut rest = [0u8; 6];
            socket.read_exact(&mut rest).expect("ipv4+port");
            socket
                .write_all(&[0x05, 0x05, 0x00, 0x01, 0, 0, 0, 0, 0, 0])
                .expect("reject reply");
        });

        let config = ProxyConfig::Socks5 {
            address,
            username: None,
            password: None,
            resolve_dns_by_proxy: true,
        };
        let error = connect_via_proxy(&config, "10.0.0.1", 22, Duration::from_secs(2))
            .expect_err("socks5 rejected");
        assert_eq!(error.kind, SshErrorKind::Proxy);
        assert!(error.message.contains("connection refused"));
        server.join().expect("server");
    }

    #[test]
    fn socks4_and_socks4a_connect_handshakes_succeed() {
        // SOCKS4 with IPv4 + userid
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind socks4");
        let address = listener.local_addr().expect("local addr").to_string();
        let server = thread::spawn(move || {
            let (mut socket, _) = listener.accept().expect("accept");
            let mut buf = [0u8; 15]; // 8 + "alice\0" (6) + 1? actually 8 + 6 = 14
            socket.read_exact(&mut buf[..14]).expect("socks4 req");
            assert_eq!(&buf[..8], &[0x04, 0x01, 0x00, 0x16, 127, 0, 0, 1]);
            assert_eq!(&buf[8..14], b"alice\0");
            socket
                .write_all(&[0x00, 0x5a, 0x00, 0x16, 127, 0, 0, 1])
                .expect("socks4 reply");
        });
        let config = ProxyConfig::Socks4 {
            address,
            username: Some("alice".to_owned()),
        };
        connect_via_proxy(&config, "127.0.0.1", 22, Duration::from_secs(2)).expect("socks4");
        server.join().expect("server");

        // SOCKS4a with domain
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind socks4a");
        let address = listener.local_addr().expect("local addr").to_string();
        let server = thread::spawn(move || {
            let (mut socket, _) = listener.accept().expect("accept");
            // 8 bytes header + "\0" userid + "remote.test\0" (12) = 21 bytes
            let mut buf = [0u8; 21];
            socket.read_exact(&mut buf).expect("socks4a req");
            assert_eq!(&buf[..8], &[0x04, 0x01, 0x08, 0xae, 0, 0, 0, 1]);
            assert_eq!(buf[8], 0x00);
            assert_eq!(&buf[9..21], b"remote.test\0");
            socket
                .write_all(&[0x00, 0x5a, 0x08, 0xae, 127, 0, 0, 1])
                .expect("socks4a reply");
        });
        let config = ProxyConfig::Socks4a {
            address,
            username: None,
        };
        connect_via_proxy(&config, "remote.test", 2222, Duration::from_secs(2)).expect("socks4a");
        server.join().expect("server");
    }

    #[test]
    fn http_connect_sends_basic_auth_and_preserves_following_ssh_banner() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind http connect");
        let address = listener.local_addr().expect("local addr").to_string();
        let server = thread::spawn(move || {
            let (socket, _) = listener.accept().expect("accept");
            let mut reader = BufReader::new(socket.try_clone().expect("clone"));
            let mut lines = Vec::new();
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).expect("read header line");
                if line == "\r\n" || line.is_empty() {
                    break;
                }
                lines.push(line);
            }
            assert_eq!(lines[0], "CONNECT ssh.corp.test:22 HTTP/1.1\r\n");
            assert!(lines
                .iter()
                .any(|line| line == "Proxy-Authorization: Basic dXNlcjpwYXNz\r\n"));
            let mut writer = socket;
            // Send HTTP 200 and immediately follow with SSH banner in one write
            // to prove the HTTP header reader does not over-read into the SSH stream.
            writer
                .write_all(
                    b"HTTP/1.1 200 Connection Established\r\nProxy-Agent: test\r\n\r\nSSH-2.0-OpenSSH_10.0\r\n",
                )
                .expect("write response + banner");
        });

        let config = ProxyConfig::HttpConnect {
            address,
            username: Some("user".to_owned()),
            password: Some("pass".to_owned()),
        };
        let mut stream = connect_via_proxy(&config, "ssh.corp.test", 22, Duration::from_secs(2))
            .expect("http connect");
        let mut banner = [0u8; 22];
        stream.read_exact(&mut banner).expect("read ssh banner");
        assert_eq!(&banner, b"SSH-2.0-OpenSSH_10.0\r\n");
        server.join().expect("server");
    }

    #[test]
    fn http_connect_reports_407_authentication_required() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind http 407");
        let address = listener.local_addr().expect("local addr").to_string();
        let server = thread::spawn(move || {
            let (mut socket, _) = listener.accept().expect("accept");
            let mut reader = BufReader::new(socket.try_clone().expect("clone"));
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).expect("read header line");
                if line == "\r\n" || line.is_empty() {
                    break;
                }
            }
            socket
                .write_all(b"HTTP/1.1 407 Proxy Authentication Required\r\n\r\n")
                .expect("write 407");
        });

        let config = ProxyConfig::HttpConnect {
            address,
            username: None,
            password: None,
        };
        let error = connect_via_proxy(&config, "ssh.corp.test", 22, Duration::from_secs(2))
            .expect_err("407 rejected");
        assert_eq!(error.kind, SshErrorKind::Proxy);
        assert!(error.message.contains("407"));
        server.join().expect("server");
    }

    #[test]
    fn format_host_port_brackets_bare_ipv6() {
        assert_eq!(format_host_port("::1", 1080), "[::1]:1080");
        assert_eq!(format_host_port("[::1]", 1080), "[::1]:1080");
        assert_eq!(format_host_port("127.0.0.1", 1080), "127.0.0.1:1080");
        assert_eq!(format_host_port("proxy.corp", 8080), "proxy.corp:8080");
    }
}
