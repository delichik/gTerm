//! SOCKS5 proxy connector (RFC 1928 + RFC 1929).

use std::{
    net::{IpAddr, TcpStream, ToSocketAddrs},
    time::Duration,
};

use crate::{
    error::{SshError, SshErrorKind, SshResult},
    proxy::{proxy_protocol_error, read_proxy, write_proxy},
};

#[derive(Debug, Clone, Default)]
pub struct Socks5ProxyConnector;

impl Socks5ProxyConnector {
    /// Performs the SOCKS5 method negotiation and optional RFC 1929
    /// username/password authentication without sending a CONNECT request.
    ///
    /// Used both by [`crate::proxy::probe_proxy_connectivity`] and as the first
    /// phase of [`Self::handshake`].
    pub fn negotiate_auth(
        stream: &mut TcpStream,
        username: Option<&str>,
        password: Option<&str>,
        timeout: Duration,
    ) -> SshResult<String> {
        let username = username.filter(|value| !value.is_empty());
        let mut methods: Vec<u8> = vec![0x00];
        if username.is_some() {
            methods.push(0x02);
        }
        let mut greeting = Vec::with_capacity(2 + methods.len());
        greeting.push(0x05);
        greeting.push(u8::try_from(methods.len()).unwrap_or(u8::MAX));
        greeting.extend_from_slice(&methods);
        write_proxy(stream, &greeting, "sending the SOCKS5 greeting", timeout)?;

        let mut method_reply = [0u8; 2];
        read_proxy(
            stream,
            &mut method_reply,
            "reading the SOCKS5 method reply",
            timeout,
        )?;
        if method_reply[0] != 0x05 {
            return Err(proxy_protocol_error(format!(
                "unexpected SOCKS5 version byte {:#04x}",
                method_reply[0]
            )));
        }
        match method_reply[1] {
            0x00 => Ok("SOCKS5 negotiation succeeded (no authentication)".to_owned()),
            0x02 => {
                let username = username.ok_or_else(|| {
                    proxy_protocol_error(
                        "the proxy requires username/password authentication but the profile has no username",
                    )
                })?;
                let password = password.unwrap_or_default();
                let username_bytes = username.as_bytes();
                if username_bytes.len() > usize::from(u8::MAX) {
                    return Err(proxy_protocol_error(
                        "the proxy username is longer than 255 bytes",
                    ));
                }
                if password.len() > usize::from(u8::MAX) {
                    return Err(proxy_protocol_error(
                        "the proxy password is longer than 255 bytes",
                    ));
                }
                let mut auth = Vec::with_capacity(3 + username_bytes.len() + password.len());
                auth.push(0x01);
                auth.push(u8::try_from(username_bytes.len()).unwrap_or(u8::MAX));
                auth.extend_from_slice(username_bytes);
                auth.push(u8::try_from(password.len()).unwrap_or(u8::MAX));
                auth.extend_from_slice(password.as_bytes());
                write_proxy(
                    stream,
                    &auth,
                    "sending the SOCKS5 username/password request",
                    timeout,
                )?;
                let mut auth_reply = [0u8; 2];
                read_proxy(
                    stream,
                    &mut auth_reply,
                    "reading the SOCKS5 authentication reply",
                    timeout,
                )?;
                if auth_reply[1] != 0x00 {
                    return Err(proxy_protocol_error(format!(
                        "the proxy rejected username/password authentication (status {:#04x})",
                        auth_reply[1]
                    )));
                }
                Ok("SOCKS5 negotiation and username/password authentication succeeded".to_owned())
            }
            0xff => Err(proxy_protocol_error(
                "the proxy accepted none of the offered SOCKS5 authentication methods",
            )),
            method => Err(proxy_protocol_error(format!(
                "the proxy selected unsupported SOCKS5 authentication method {method:#04x}"
            ))),
        }
    }

    /// Performs the full SOCKS5 handshake (method negotiation, optional
    /// username/password auth, and CONNECT request) over an already-connected
    /// TCP stream to the proxy server.
    pub fn handshake(
        stream: &mut TcpStream,
        target_host: &str,
        target_port: u16,
        username: Option<&str>,
        password: Option<&str>,
        resolve_dns_by_proxy: bool,
        timeout: Duration,
    ) -> SshResult<()> {
        Self::negotiate_auth(stream, username, password, timeout)?;

        let trimmed_host = target_host.trim();
        let unbracketed = trimmed_host
            .strip_prefix('[')
            .and_then(|s| s.strip_suffix(']'))
            .unwrap_or(trimmed_host);

        let mut request = Vec::with_capacity(7 + unbracketed.len());
        request.push(0x05); // VER
        request.push(0x01); // CMD = CONNECT
        request.push(0x00); // RSV

        if let Ok(ip) = unbracketed.parse::<IpAddr>() {
            append_ip_address(&mut request, ip);
        } else if resolve_dns_by_proxy {
            let domain_bytes = unbracketed.as_bytes();
            if domain_bytes.is_empty() || domain_bytes.len() > usize::from(u8::MAX) {
                return Err(proxy_protocol_error(
                    "the SOCKS5 target hostname must be between 1 and 255 bytes",
                ));
            }
            request.push(0x03); // ATYP = DOMAINNAME
            request.push(u8::try_from(domain_bytes.len()).unwrap_or(u8::MAX));
            request.extend_from_slice(domain_bytes);
        } else {
            let resolved_ip = resolve_target_ip(unbracketed, target_port)?;
            append_ip_address(&mut request, resolved_ip);
        }
        request.extend_from_slice(&target_port.to_be_bytes());

        write_proxy(
            stream,
            &request,
            "sending the SOCKS5 CONNECT request",
            timeout,
        )?;

        let mut header = [0u8; 4];
        read_proxy(
            stream,
            &mut header,
            "reading the SOCKS5 CONNECT reply header",
            timeout,
        )?;
        if header[0] != 0x05 {
            return Err(proxy_protocol_error(format!(
                "unexpected SOCKS5 CONNECT reply version byte {:#04x}",
                header[0]
            )));
        }
        if header[1] != 0x00 {
            return Err(proxy_protocol_error(format!(
                "the SOCKS5 proxy rejected the connection to `{trimmed_host}:{target_port}`: {}",
                describe_socks5_reply(header[1])
            )));
        }

        // Consume BND.ADDR + BND.PORT completely so no trailing bytes leak into
        // the subsequent SSH version exchange.
        match header[3] {
            0x01 => {
                let mut rest = [0u8; 4 + 2];
                read_proxy(
                    stream,
                    &mut rest,
                    "reading the SOCKS5 IPv4 bound address",
                    timeout,
                )?;
            }
            0x03 => {
                let mut len = [0u8; 1];
                read_proxy(
                    stream,
                    &mut len,
                    "reading the SOCKS5 domain bound address length",
                    timeout,
                )?;
                let mut rest = vec![0u8; usize::from(len[0]) + 2];
                read_proxy(
                    stream,
                    &mut rest,
                    "reading the SOCKS5 domain bound address",
                    timeout,
                )?;
            }
            0x04 => {
                let mut rest = [0u8; 16 + 2];
                read_proxy(
                    stream,
                    &mut rest,
                    "reading the SOCKS5 IPv6 bound address",
                    timeout,
                )?;
            }
            atyp => {
                return Err(proxy_protocol_error(format!(
                    "the SOCKS5 proxy returned unsupported address type {atyp:#04x}"
                )));
            }
        }

        Ok(())
    }
}

fn append_ip_address(buffer: &mut Vec<u8>, ip: IpAddr) {
    match ip {
        IpAddr::V4(v4) => {
            buffer.push(0x01);
            buffer.extend_from_slice(&v4.octets());
        }
        IpAddr::V6(v6) => {
            buffer.push(0x04);
            buffer.extend_from_slice(&v6.octets());
        }
    }
}

fn resolve_target_ip(host: &str, port: u16) -> SshResult<IpAddr> {
    let mut resolved = (host, port).to_socket_addrs().map_err(|error| {
        SshError::new(
            SshErrorKind::Dns,
            format!("failed to resolve `{host}:{port}` for SOCKS5 proxy: {error}"),
        )
        .with_connection_stage("proxy-negotiation")
    })?;
    resolved.next().map(|addr| addr.ip()).ok_or_else(|| {
        SshError::new(
            SshErrorKind::Dns,
            format!("failed to resolve `{host}:{port}` for SOCKS5 proxy: no socket addresses"),
        )
        .with_connection_stage("proxy-negotiation")
    })
}

fn describe_socks5_reply(code: u8) -> String {
    match code {
        0x01 => "general SOCKS server failure (0x01)".to_owned(),
        0x02 => "connection not allowed by ruleset (0x02)".to_owned(),
        0x03 => "network unreachable (0x03)".to_owned(),
        0x04 => "host unreachable (0x04)".to_owned(),
        0x05 => "connection refused (0x05)".to_owned(),
        0x06 => "TTL expired (0x06)".to_owned(),
        0x07 => "command not supported (0x07)".to_owned(),
        0x08 => "address type not supported (0x08)".to_owned(),
        other => format!("unknown SOCKS5 reply code {other:#04x}"),
    }
}
