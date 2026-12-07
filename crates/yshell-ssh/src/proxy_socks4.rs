//! SOCKS4 and SOCKS4a proxy connector.

use std::{
    net::{Ipv4Addr, SocketAddr, TcpStream, ToSocketAddrs},
    time::Duration,
};

use crate::{
    error::{SshError, SshErrorKind, SshResult},
    proxy::{proxy_protocol_error, read_proxy, write_proxy},
};

#[derive(Debug, Clone, Default)]
pub struct Socks4ProxyConnector;

impl Socks4ProxyConnector {
    /// Performs a SOCKS4 or SOCKS4a CONNECT handshake over an already-connected
    /// TCP stream to the proxy server.
    ///
    /// * When `socks4a` is `false`, `target_host` must either be an IPv4
    ///   literal or resolve locally to an IPv4 address.
    /// * When `socks4a` is `true`, non-IPv4 hostnames are forwarded to the
    ///   proxy for remote DNS resolution using the `0.0.0.1` sentinel IP.
    pub fn handshake(
        stream: &mut TcpStream,
        target_host: &str,
        target_port: u16,
        username: Option<&str>,
        socks4a: bool,
        timeout: Duration,
    ) -> SshResult<()> {
        let userid = username.unwrap_or_default();
        if userid.as_bytes().contains(&0) {
            return Err(proxy_protocol_error(
                "the SOCKS4 username must not contain NUL bytes",
            ));
        }

        let trimmed_host = target_host.trim();
        let (ip_octets, domain_suffix): ([u8; 4], Option<&[u8]>) =
            if let Ok(ipv4) = trimmed_host.parse::<Ipv4Addr>() {
                (ipv4.octets(), None)
            } else if socks4a {
                if trimmed_host.as_bytes().contains(&0) {
                    return Err(proxy_protocol_error(
                        "the SOCKS4a target host must not contain NUL bytes",
                    ));
                }
                ([0, 0, 0, 1], Some(trimmed_host.as_bytes()))
            } else {
                let ipv4 = resolve_target_ipv4(trimmed_host, target_port)?;
                (ipv4.octets(), None)
            };

        let mut request = Vec::with_capacity(
            9 + userid.len() + domain_suffix.map_or(0, |domain| domain.len() + 1),
        );
        request.push(0x04); // VN = 4
        request.push(0x01); // CD = CONNECT
        request.extend_from_slice(&target_port.to_be_bytes());
        request.extend_from_slice(&ip_octets);
        request.extend_from_slice(userid.as_bytes());
        request.push(0x00);
        if let Some(domain) = domain_suffix {
            request.extend_from_slice(domain);
            request.push(0x00);
        }

        let protocol_name = if socks4a { "SOCKS4a" } else { "SOCKS4" };
        write_proxy(
            stream,
            &request,
            &format!("sending the {protocol_name} CONNECT request"),
            timeout,
        )?;

        let mut reply = [0u8; 8];
        read_proxy(
            stream,
            &mut reply,
            &format!("reading the {protocol_name} CONNECT reply"),
            timeout,
        )?;

        if reply[0] != 0x00 {
            return Err(proxy_protocol_error(format!(
                "unexpected {protocol_name} reply version byte {:#04x}",
                reply[0]
            )));
        }

        match reply[1] {
            0x5a => Ok(()),
            0x5b => Err(proxy_protocol_error(format!(
                "the {protocol_name} proxy rejected or failed the connection to `{trimmed_host}:{target_port}`"
            ))),
            0x5c => Err(proxy_protocol_error(format!(
                "the {protocol_name} proxy could not reach identd for `{trimmed_host}:{target_port}`"
            ))),
            0x5d => Err(proxy_protocol_error(format!(
                "the {protocol_name} proxy rejected the user ID for `{trimmed_host}:{target_port}`"
            ))),
            code => Err(proxy_protocol_error(format!(
                "the {protocol_name} proxy returned unexpected status {code:#04x}"
            ))),
        }
    }
}

fn resolve_target_ipv4(host: &str, port: u16) -> SshResult<Ipv4Addr> {
    let resolved = (host, port).to_socket_addrs().map_err(|error| {
        SshError::new(
            SshErrorKind::Dns,
            format!("failed to resolve `{host}:{port}` for SOCKS4 proxy: {error}"),
        )
        .with_connection_stage("proxy-negotiation")
    })?;
    for address in resolved {
        if let SocketAddr::V4(v4) = address {
            return Ok(*v4.ip());
        }
    }
    Err(SshError::new(
        SshErrorKind::Dns,
        format!(
            "target `{host}` did not resolve to an IPv4 address; SOCKS4 only supports IPv4 (use SOCKS4a or SOCKS5 instead)"
        ),
    )
    .with_connection_stage("proxy-negotiation"))
}
