//! HTTP CONNECT proxy connector (RFC 9110 §9.3.6).

use std::{net::TcpStream, time::Duration};

use base64::{engine::general_purpose::STANDARD as BASE64_STANDARD, Engine as _};

use crate::{
    error::SshResult,
    proxy::{format_host_port, proxy_protocol_error, read_proxy, write_proxy},
};

/// Upper bound for the HTTP CONNECT response header block to prevent unbounded
/// buffering against misbehaving proxies.
const MAX_RESPONSE_HEADER_BYTES: usize = 16 * 1024;

#[derive(Debug, Clone, Default)]
pub struct HttpConnectProxyConnector;

impl HttpConnectProxyConnector {
    /// Performs an HTTP `CONNECT host:port HTTP/1.1` handshake over an
    /// already-connected TCP stream to the proxy server.
    ///
    /// Reads the HTTP response header byte-by-byte until `\r\n\r\n` so no
    /// subsequent SSH server banner bytes are over-read into a discarded buffer.
    pub fn handshake(
        stream: &mut TcpStream,
        target_host: &str,
        target_port: u16,
        username: Option<&str>,
        password: Option<&str>,
        timeout: Duration,
    ) -> SshResult<()> {
        let trimmed_host = target_host.trim();
        if trimmed_host.is_empty()
            || trimmed_host
                .bytes()
                .any(|byte| byte == b'\r' || byte == b'\n' || byte.is_ascii_whitespace())
        {
            return Err(proxy_protocol_error(
                "the HTTP CONNECT target host contains invalid characters",
            ));
        }

        let authority = format_host_port(trimmed_host, target_port);
        let mut request = format!(
            "CONNECT {authority} HTTP/1.1\r\nHost: {authority}\r\nProxy-Connection: Keep-Alive\r\n"
        );

        if let Some(username) = username.filter(|value| !value.is_empty()) {
            let password = password.unwrap_or_default();
            if username.contains(':')
                || username.contains('\r')
                || username.contains('\n')
                || password.contains('\r')
                || password.contains('\n')
            {
                return Err(proxy_protocol_error(
                    "HTTP CONNECT proxy credentials must not contain CR/LF (or ':' in username)",
                ));
            }
            let encoded = BASE64_STANDARD.encode(format!("{username}:{password}"));
            request.push_str("Proxy-Authorization: Basic ");
            request.push_str(&encoded);
            request.push_str("\r\n");
        }
        request.push_str("\r\n");

        write_proxy(
            stream,
            request.as_bytes(),
            "sending the HTTP CONNECT request",
            timeout,
        )?;

        let response = read_http_response_headers(stream, timeout)?;
        parse_connect_status_line(&response, &authority)
    }
}

fn read_http_response_headers(stream: &mut TcpStream, timeout: Duration) -> SshResult<String> {
    let mut buffer = Vec::with_capacity(256);
    let mut byte = [0u8; 1];
    loop {
        read_proxy(
            stream,
            &mut byte,
            "reading the HTTP CONNECT response",
            timeout,
        )?;
        buffer.push(byte[0]);
        if buffer.ends_with(b"\r\n\r\n") {
            break;
        }
        if buffer.len() >= MAX_RESPONSE_HEADER_BYTES {
            return Err(proxy_protocol_error(
                "the HTTP CONNECT proxy response headers exceeded the 16 KiB limit",
            ));
        }
    }
    Ok(String::from_utf8_lossy(&buffer).into_owned())
}

fn parse_connect_status_line(response: &str, authority: &str) -> SshResult<()> {
    let status_line = response
        .lines()
        .next()
        .map(str::trim_end)
        .unwrap_or_default();
    let mut parts = status_line.splitn(3, ' ');
    let version = parts.next().unwrap_or_default();
    let code_str = parts.next().unwrap_or_default();
    let reason = parts.next().unwrap_or_default().trim();

    if !version.starts_with("HTTP/1.") {
        return Err(proxy_protocol_error(format!(
            "unexpected HTTP CONNECT response `{status_line}`"
        )));
    }
    let status_code = code_str.parse::<u16>().map_err(|_| {
        proxy_protocol_error(format!(
            "invalid HTTP CONNECT status code in `{status_line}`"
        ))
    })?;

    if (200..300).contains(&status_code) {
        return Ok(());
    }
    if status_code == 407 {
        return Err(proxy_protocol_error(format!(
            "HTTP CONNECT proxy authentication required or rejected (407 {reason})"
        )));
    }
    Err(proxy_protocol_error(format!(
        "HTTP CONNECT proxy rejected tunnel to `{authority}` with status {status_code} {reason}"
    )))
}
