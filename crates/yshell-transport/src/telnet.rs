//! Plain-TCP Telnet (RFC 854) interactive transport.
//!
//! The session exposes the same [`ShellSession`] boundary as SSH/local shells.
//! Only the options an interactive terminal needs are implemented: binary
//! transmission, echo, suppress-go-ahead, terminal type and NAWS.

use std::collections::VecDeque;
use std::fmt;
use std::io::{self, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpStream, ToSocketAddrs};
use std::time::{Duration, Instant};

use yshell_ssh::{PtySize, ShellSession, SshError, SshErrorKind, SshResult};

// Telnet commands (RFC 854).
const IAC: u8 = 255;
const DONT: u8 = 254;
const DO: u8 = 253;
const WONT: u8 = 252;
const WILL: u8 = 251;
const SB: u8 = 250;
const SE: u8 = 240;

// Telnet options used by an interactive terminal.
const OPT_TRANSMIT_BINARY: u8 = 0;
const OPT_ECHO: u8 = 1;
const OPT_SUPPRESS_GO_AHEAD: u8 = 3;
const OPT_TERMINAL_TYPE: u8 = 24;
const OPT_NAWS: u8 = 31;

const TTYPE_IS: u8 = 0;
const TTYPE_SEND: u8 = 1;

const DEFAULT_TERMINAL_TYPE: &str = "xterm-256color";
/// Maximum bytes read from the socket in a single `poll_output` call.
const MAX_READ_BYTES_PER_POLL: usize = 64 * 1024;
/// Maximum bytes retained for one subnegotiation (SB ... IAC SE). Only a
/// terminal-type `SEND` (one byte) is acted on; anything beyond the cap is
/// discarded while still scanning for the closing `IAC SE`.
const MAX_SUBNEGOTIATION_BYTES: usize = 1024;
/// Maximum number of local echo bytes buffered for the terminal.
const MAX_LOCAL_ECHO_BYTES: usize = 64 * 1024;
/// Write timeout used while a blocking write waits for a stalled peer.
const WRITE_TIMEOUT: Duration = Duration::from_secs(3);

/// How a Telnet session echoes locally typed input.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TelnetLocalEcho {
    /// Echo locally until the server takes over with `WILL ECHO`.
    #[default]
    Auto,
    /// Always echo typed input locally and refuse server-side echo.
    ForceLocal,
    /// Never echo locally.
    Disabled,
}

/// Connection settings for [`TelnetSession::connect`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TelnetConfig {
    /// Host name or IP literal (no `host:port` suffix; put the port in `port`).
    pub host: String,
    /// TCP port in `1..=65535`.
    pub port: u16,
    /// Local echo policy.
    pub local_echo: TelnetLocalEcho,
    /// Upper bound for the TCP connect attempts; must be greater than zero.
    pub connect_timeout: Duration,
    /// Terminal type sent as TTYPE `IS` when the server sends `SEND`.
    pub terminal_type: String,
}

impl Default for TelnetConfig {
    fn default() -> Self {
        Self {
            host: String::new(),
            port: 23,
            local_echo: TelnetLocalEcho::Auto,
            connect_timeout: Duration::from_secs(10),
            terminal_type: DEFAULT_TERMINAL_TYPE.to_owned(),
        }
    }
}

/// A plain-TCP Telnet session implementing [`ShellSession`].
///
/// Reads are non-blocking. On platforms where cloned socket handles share the
/// non-blocking flag, writes temporarily switch the socket to blocking mode and
/// then back, so `poll_output` never stalls and `write_input` still waits for
/// the peer up to the write timeout.
pub struct TelnetSession {
    reader: TcpStream,
    writer: TcpStream,
    peer: String,
    protocol: TelnetProtocol,
    echo: LocalEcho,
    status: SessionStatus,
}

impl fmt::Debug for TelnetSession {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("TelnetSession")
            .field("peer", &self.peer)
            .field("connected", &self.status.is_connected())
            .field("local_echo", &self.protocol.local_echo_enabled())
            .field("echo_queue_bytes", &self.echo.len())
            .field("disconnect_reason", &self.status.reason())
            .finish_non_exhaustive()
    }
}

impl TelnetSession {
    /// Connects over plain TCP and sends the initial Telnet negotiation
    /// (`WILL NAWS`, `WILL TERMINAL-TYPE`, `WILL SUPPRESS-GO-AHEAD`). Per RFC
    /// 1143 the NAWS window size is only sent after the peer answers with
    /// `DO NAWS`.
    pub fn connect(config: &TelnetConfig) -> SshResult<Self> {
        let host = config.host.trim();
        if host.is_empty() {
            return Err(SshError::new(
                SshErrorKind::Configuration,
                "telnet host must not be empty",
            ));
        }
        if config.port == 0 {
            return Err(SshError::new(
                SshErrorKind::Configuration,
                "telnet port must not be 0",
            ));
        }
        if config.connect_timeout.is_zero() {
            return Err(SshError::new(
                SshErrorKind::Configuration,
                "telnet connect timeout must be greater than zero",
            ));
        }
        let terminal_type = if config.terminal_type.trim().is_empty() {
            DEFAULT_TERMINAL_TYPE.to_owned()
        } else {
            config.terminal_type.clone()
        };
        let addresses = resolve_addresses(host, config.port)?;
        let peer = format!("{host}:{}", config.port);
        let stream = connect_stream(&addresses, &peer, config.connect_timeout)?;
        let _ = stream.set_nodelay(true);
        let writer = stream.try_clone().map_err(|error| {
            SshError::new(
                SshErrorKind::Io,
                format!("failed to clone the telnet socket for writing: {error}"),
            )
        })?;
        let reader = stream;
        reader.set_nonblocking(true).map_err(|error| {
            SshError::new(
                SshErrorKind::Io,
                format!("failed to set the telnet socket non-blocking: {error}"),
            )
        })?;
        writer
            .set_write_timeout(Some(WRITE_TIMEOUT))
            .map_err(|error| {
                SshError::new(
                    SshErrorKind::Io,
                    format!("failed to set the telnet write timeout: {error}"),
                )
            })?;

        let mut protocol =
            TelnetProtocol::new(config.local_echo, &terminal_type, PtySize::default());
        let initial = protocol.initial_negotiation();
        let mut session = Self {
            reader,
            writer,
            peer,
            protocol,
            echo: LocalEcho::new(),
            status: SessionStatus::connected(),
        };
        if let Err(error) = session.write_wire(&initial) {
            let detail = format!("failed to send telnet negotiation: {error}");
            session.status.mark_disconnected(detail.clone());
            return Err(SshError::new(SshErrorKind::Io, detail));
        }
        Ok(session)
    }

    /// Returns true when locally typed input is currently echoed back to the
    /// terminal by this session. See [`TelnetLocalEcho`] for the per-mode rules.
    pub fn local_echo_enabled(&self) -> bool {
        self.protocol.local_echo_enabled()
    }

    /// Writes raw Telnet protocol bytes. Non-blocking mode is switched off for
    /// the duration of the write because cloned handles may share that flag.
    fn write_wire(&mut self, bytes: &[u8]) -> io::Result<()> {
        if bytes.is_empty() {
            return Ok(());
        }
        self.writer.set_nonblocking(false)?;
        let write_result = match self.writer.write_all(bytes) {
            Ok(()) => self.writer.flush(),
            Err(error) => Err(error),
        };
        // Cloned socket handles may share the non-blocking flag, so restore it
        // even when the write failed; otherwise a later `poll_output` could
        // block on read. If restoring fails we surface that error so callers
        // mark the session disconnected instead of silently spinning.
        let restore_result = self.writer.set_nonblocking(true);
        match (write_result, restore_result) {
            (Ok(()), Ok(())) => Ok(()),
            (Err(error), _) => Err(error),
            (Ok(()), Err(error)) => Err(error),
        }
    }

    fn closed_error(&self, operation: &str) -> SshError {
        let detail = self
            .status
            .reason()
            .unwrap_or_else(|| "the telnet session is closed".to_owned());
        SshError::new(
            SshErrorKind::Channel,
            format!("cannot {operation} the telnet session: {detail}"),
        )
    }
}

impl ShellSession for TelnetSession {
    fn is_connected(&self) -> bool {
        self.status.is_connected()
    }

    /// Returns only bytes actually received from the remote host, reading
    /// without blocking up to [`MAX_READ_BYTES_PER_POLL`]. Locally echoed input
    /// is kept on a separate display-only channel returned by
    /// [`Self::take_local_echo`]; it is never mixed into this payload. Normal
    /// idle polls return `Ok(Vec::new())`.
    ///
    /// A remote EOF is not an error: already received payload is returned, the
    /// session becomes disconnected with reason `"connection closed by remote host"`,
    /// and later polls return `Ok(Vec::new())`; the caller must observe
    /// [`Self::is_connected`] to notice the close. Read errors behave the same
    /// when they arrive together with payload; without payload they are
    /// returned as `Err(SshErrorKind::Io)` and the reason keeps the OS error text.
    fn poll_output(&mut self) -> SshResult<Vec<u8>> {
        if !self.status.is_connected() {
            return Ok(Vec::new());
        }

        let mut payload = Vec::new();
        let mut read_error: Option<io::Error> = None;
        let mut write_error: Option<io::Error> = None;
        let mut eof = false;
        let mut total_read = 0usize;
        let mut buffer = [0u8; 4096];
        loop {
            if total_read >= MAX_READ_BYTES_PER_POLL {
                break;
            }
            match self.reader.read(&mut buffer) {
                Ok(0) => {
                    eof = true;
                    break;
                }
                Ok(count) => {
                    total_read += count;
                    let mut replies = Vec::new();
                    self.protocol
                        .feed(&buffer[..count], &mut payload, &mut replies);
                    if let Err(error) = self.write_wire(&replies) {
                        write_error = Some(error);
                        break;
                    }
                }
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => break,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => {
                    read_error = Some(error);
                    break;
                }
            }
        }

        if let Some(error) = read_error {
            let detail = format!("telnet connection read failed: {error}");
            self.status.mark_disconnected(detail.clone());
            if payload.is_empty() {
                return Err(SshError::new(SshErrorKind::Io, detail));
            }
            return Ok(payload);
        }
        if let Some(error) = write_error {
            let detail = format!("failed to write telnet negotiation: {error}");
            self.status.mark_disconnected(detail.clone());
            if payload.is_empty() {
                return Err(SshError::new(SshErrorKind::Io, detail));
            }
            return Ok(payload);
        }
        if eof {
            self.status
                .mark_disconnected("connection closed by remote host");
        }
        Ok(payload)
    }

    /// Locally echoed input bytes (display-only, never RX data).
    fn take_local_echo(&mut self) -> Vec<u8> {
        self.echo.take()
    }

    /// Sends terminal input using NVT conventions: CRLF or a lone CR/LF become
    /// CRLF, backspace becomes NVT BS (0x08), and 0xFF is escaped as `IAC IAC`.
    /// Local echo (when enabled) is queued from the same encoded input bytes.
    ///
    /// When the peer has accepted our `WILL BINARY` (it sent `DO BINARY`),
    /// input is already binary: only `IAC` is doubled and NVT CR/LF/BS mapping
    /// is skipped so 8-bit/binary payloads are not rewritten. While BINARY is
    /// not negotiated the documented NVT mapping still applies.
    fn write_input(&mut self, bytes: &[u8]) -> SshResult<()> {
        if !self.status.is_connected() {
            return Err(self.closed_error("write to"));
        }
        let wire = if self.protocol.binary_local_enabled() {
            encode_binary_input(bytes)
        } else {
            encode_nvt_input(bytes)
        };
        if let Err(error) = self.write_wire(&wire) {
            let detail = format!("failed to write to the telnet connection: {error}");
            self.status.mark_disconnected(detail.clone());
            return Err(SshError::new(SshErrorKind::Io, detail));
        }
        let echo_enabled = self.protocol.local_echo_enabled();
        self.echo.process(bytes, echo_enabled);
        Ok(())
    }

    /// Stores the size and sends it to the peer as an NAWS subnegotiation only
    /// after the peer enabled NAWS with `DO NAWS`. Before that the stored size
    /// is kept and will be sent as the first size once negotiation completes.
    fn resize_pty(&mut self, size: PtySize) -> SshResult<()> {
        if !self.status.is_connected() {
            return Err(self.closed_error("resize"));
        }
        self.protocol.size = size;
        let Some(wire) = self.protocol.naws_frame_if_enabled() else {
            return Ok(());
        };
        if let Err(error) = self.write_wire(&wire) {
            let detail = format!("failed to send the telnet window size: {error}");
            self.status.mark_disconnected(detail.clone());
            return Err(SshError::new(SshErrorKind::Io, detail));
        }
        Ok(())
    }

    /// Closes both socket handles. Idempotent; an existing disconnect reason is
    /// preserved, otherwise the reason becomes `"disconnected by user"`.
    fn disconnect(&mut self) -> SshResult<()> {
        self.status.mark_disconnected("disconnected by user");
        let _ = self.writer.shutdown(Shutdown::Both);
        let _ = self.reader.shutdown(Shutdown::Both);
        Ok(())
    }

    fn disconnect_reason(&self) -> Option<String> {
        self.status.reason()
    }
}

/// Connection state and the first disconnect reason observed.
#[derive(Debug)]
struct SessionStatus {
    connected: bool,
    reason: Option<String>,
}

impl SessionStatus {
    fn connected() -> Self {
        Self {
            connected: true,
            reason: None,
        }
    }

    fn is_connected(&self) -> bool {
        self.connected
    }

    fn reason(&self) -> Option<String> {
        self.reason.clone()
    }

    fn mark_disconnected(&mut self, reason: impl Into<String>) {
        self.connected = false;
        if self.reason.is_none() {
            self.reason = Some(reason.into());
        }
    }
}

fn resolve_addresses(host: &str, port: u16) -> SshResult<Vec<SocketAddr>> {
    let lookup_host = host
        .strip_prefix('[')
        .and_then(|rest| rest.strip_suffix(']'))
        .unwrap_or(host);
    let resolved = (lookup_host, port).to_socket_addrs().map_err(|error| {
        SshError::new(
            SshErrorKind::Dns,
            format!("failed to resolve telnet host `{host}`: {error}"),
        )
    })?;
    let addresses: Vec<SocketAddr> = resolved.collect();
    if addresses.is_empty() {
        return Err(SshError::new(
            SshErrorKind::Dns,
            format!("telnet host `{host}` resolved to no addresses"),
        ));
    }
    Ok(addresses)
}

fn connect_stream(addresses: &[SocketAddr], peer: &str, timeout: Duration) -> SshResult<TcpStream> {
    let started = Instant::now();
    let mut last_error: Option<io::Error> = None;
    let mut timed_out = false;
    for address in addresses {
        let remaining = match timeout.checked_sub(started.elapsed()) {
            Some(remaining) if !remaining.is_zero() => remaining,
            _ => {
                timed_out = true;
                break;
            }
        };
        match TcpStream::connect_timeout(address, remaining) {
            Ok(stream) => return Ok(stream),
            Err(error) => {
                if error.kind() == io::ErrorKind::TimedOut {
                    timed_out = true;
                }
                last_error = Some(error);
            }
        }
    }
    if timed_out {
        return Err(SshError::new(
            SshErrorKind::Timeout,
            format!("timed out connecting to telnet host `{peer}` after {timeout:?}"),
        ));
    }
    match last_error {
        Some(error) => Err(SshError::new(
            SshErrorKind::TcpConnect,
            format!("failed to connect to telnet host `{peer}`: {error}"),
        )),
        None => Err(SshError::new(
            SshErrorKind::TcpConnect,
            format!("failed to connect to telnet host `{peer}`: no address was attempted"),
        )),
    }
}

/// Encodes input for the Telnet wire as NVT text. The encoding is deliberately
/// byte-oriented: CRLF and a lone CR/LF become CRLF, backspace (0x7F or 0x08)
/// becomes NVT BS (0x08), and 0xFF is doubled as `IAC IAC`.
fn encode_nvt_input(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len() + 8);
    let mut index = 0;
    while index < bytes.len() {
        let byte = bytes[index];
        index += 1;
        match byte {
            b'\r' => {
                if index < bytes.len() && bytes[index] == b'\n' {
                    index += 1;
                }
                out.extend_from_slice(b"\r\n");
            }
            b'\n' => out.extend_from_slice(b"\r\n"),
            0x7F | 0x08 => out.push(0x08),
            0xFF => out.extend_from_slice(&[IAC, IAC]),
            other => out.push(other),
        }
    }
    out
}

/// Encodes input after the peer accepted binary transmission (`DO BINARY`):
/// only the Telnet escape byte `IAC` is doubled; every other byte, including
/// CR/LF/BS/DEL and 8-bit payloads, is sent unchanged.
fn encode_binary_input(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len() + 4);
    for &byte in bytes {
        if byte == IAC {
            out.extend_from_slice(&[IAC, IAC]);
        } else {
            out.push(byte);
        }
    }
    out
}

fn reply(out: &mut Vec<u8>, command: u8, option: u8) {
    out.extend_from_slice(&[IAC, command, option]);
}

#[derive(Debug, Clone, Copy, Default)]
struct OptionState {
    local_enabled: bool,
    remote_enabled: bool,
    /// We already sent `WILL` for this local option and are waiting for the
    /// peer's `DO`/`DONT`. A `DO` then completes negotiation without another
    /// duplicate `WILL` (RFC 1143).
    local_requested: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum ParseState {
    Data,
    Iac,
    Will,
    Wont,
    Do,
    Dont,
    SubnegotiationOption,
    Subnegotiation { option: u8, data: Vec<u8> },
    SubnegotiationIac { option: u8, data: Vec<u8> },
}

/// Telnet parser, option state and subnegotiation responder.
///
/// Kept independent from sockets so every state transition can be unit tested.
struct TelnetProtocol {
    mode: TelnetLocalEcho,
    terminal_type: String,
    size: PtySize,
    options: [OptionState; 256],
    parse: ParseState,
    /// The previous payload byte was CR; a following NUL is folded into it.
    after_cr: bool,
}

impl fmt::Debug for TelnetProtocol {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("TelnetProtocol")
            .field("mode", &self.mode)
            .field("local_echo", &self.local_echo_enabled())
            .field(
                "remote_echo",
                &self.options[OPT_ECHO as usize].remote_enabled,
            )
            .field("size", &self.size)
            .field("parse", &self.parse)
            .finish_non_exhaustive()
    }
}

impl TelnetProtocol {
    fn new(mode: TelnetLocalEcho, terminal_type: &str, size: PtySize) -> Self {
        Self {
            mode,
            terminal_type: terminal_type.to_owned(),
            size,
            options: [OptionState::default(); 256],
            parse: ParseState::Data,
            after_cr: false,
        }
    }

    /// Local echo policy: Auto echoes until the server enables WILL ECHO;
    /// ForceLocal always echoes; Disabled never echoes.
    fn local_echo_enabled(&self) -> bool {
        match self.mode {
            TelnetLocalEcho::Auto => !self.options[OPT_ECHO as usize].remote_enabled,
            TelnetLocalEcho::ForceLocal => true,
            TelnetLocalEcho::Disabled => false,
        }
    }

    /// Whether the peer accepted our `WILL BINARY` (`DO BINARY`), so local
    /// input can be sent as binary with only `IAC` escaping.
    fn binary_local_enabled(&self) -> bool {
        self.options[OPT_TRANSMIT_BINARY as usize].local_enabled
    }

    /// Whether the peer accepted our `WILL NAWS` (`DO NAWS`). Window sizes are
    /// only sent after this becomes true.
    fn naws_enabled(&self) -> bool {
        self.options[OPT_NAWS as usize].local_enabled
    }

    /// The NAWS frame to send for the stored size, or `None` until the peer
    /// enabled NAWS.
    fn naws_frame_if_enabled(&self) -> Option<Vec<u8>> {
        if !self.naws_enabled() {
            return None;
        }
        let mut bytes = Vec::new();
        self.append_naws(&mut bytes);
        Some(bytes)
    }

    /// Initial negotiation offers our local options. Per RFC 1143 this is only
    /// `WILL`; window-size data (`SB NAWS`) waits for `DO NAWS`, and the first
    /// `DO` completes the pending `WILL` without a duplicate answer.
    fn initial_negotiation(&mut self) -> Vec<u8> {
        let mut bytes = Vec::new();
        reply(&mut bytes, WILL, OPT_NAWS);
        self.options[OPT_NAWS as usize].local_requested = true;
        reply(&mut bytes, WILL, OPT_TERMINAL_TYPE);
        self.options[OPT_TERMINAL_TYPE as usize].local_requested = true;
        reply(&mut bytes, WILL, OPT_SUPPRESS_GO_AHEAD);
        self.options[OPT_SUPPRESS_GO_AHEAD as usize].local_requested = true;
        bytes
    }

    fn append_naws(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&[IAC, SB, OPT_NAWS]);
        let columns = self.size.columns.to_be_bytes();
        let rows = self.size.rows.to_be_bytes();
        for byte in [columns[0], columns[1], rows[0], rows[1]] {
            if byte == IAC {
                out.push(IAC);
            }
            out.push(byte);
        }
        out.extend_from_slice(&[IAC, SE]);
    }

    fn append_terminal_type(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&[IAC, SB, OPT_TERMINAL_TYPE, TTYPE_IS]);
        for &byte in self.terminal_type.as_bytes() {
            if byte == IAC {
                out.push(IAC);
            }
            out.push(byte);
        }
        out.extend_from_slice(&[IAC, SE]);
    }

    /// Feeds received bytes. Terminal payload is appended to `payload`; any
    /// negotiation replies that must be sent back are appended to `replies`.
    fn feed(&mut self, bytes: &[u8], payload: &mut Vec<u8>, replies: &mut Vec<u8>) {
        for &byte in bytes {
            let state = std::mem::replace(&mut self.parse, ParseState::Data);
            match state {
                ParseState::Data => {
                    if byte == IAC {
                        self.parse = ParseState::Iac;
                    } else {
                        self.push_payload(byte, payload);
                    }
                }
                ParseState::Iac => match byte {
                    IAC => self.push_payload(IAC, payload),
                    WILL => self.parse = ParseState::Will,
                    WONT => self.parse = ParseState::Wont,
                    DO => self.parse = ParseState::Do,
                    DONT => self.parse = ParseState::Dont,
                    SB => self.parse = ParseState::SubnegotiationOption,
                    // NOP, GA, EOR, DM and other IAC commands are ignored.
                    _ => {}
                },
                ParseState::Will => self.handle_will(byte, replies),
                ParseState::Wont => self.handle_wont(byte, replies),
                ParseState::Do => self.handle_do(byte, replies),
                ParseState::Dont => self.handle_dont(byte, replies),
                ParseState::SubnegotiationOption => {
                    self.parse = ParseState::Subnegotiation {
                        option: byte,
                        data: Vec::new(),
                    };
                }
                ParseState::Subnegotiation { option, mut data } => {
                    if byte == IAC {
                        self.parse = ParseState::SubnegotiationIac { option, data };
                    } else {
                        // Only terminal-type subnegotiation is acted on, and
                        // only up to a hard cap. Other/oversized SB payloads
                        // are discarded while still scanning for IAC SE.
                        if option == OPT_TERMINAL_TYPE && data.len() < MAX_SUBNEGOTIATION_BYTES {
                            data.push(byte);
                        }
                        self.parse = ParseState::Subnegotiation { option, data };
                    }
                }
                ParseState::SubnegotiationIac { option, mut data } => match byte {
                    IAC => {
                        if option == OPT_TERMINAL_TYPE && data.len() < MAX_SUBNEGOTIATION_BYTES {
                            data.push(IAC);
                        }
                        self.parse = ParseState::Subnegotiation { option, data };
                    }
                    SE => self.finish_subnegotiation(option, &data, replies),
                    // A malformed sequence aborts the subnegotiation.
                    _ => {}
                },
            }
        }
    }

    /// Emits a payload byte, folding `CR NUL` into `CR` while preserving CRLF
    /// only while the peer has not negotiated BINARY transmission. Once the
    /// peer sent `WILL BINARY` (and we answered `DO BINARY`), data is 8-bit
    /// clean and must not be translated.
    fn push_payload(&mut self, byte: u8, payload: &mut Vec<u8>) {
        if self.options[OPT_TRANSMIT_BINARY as usize].remote_enabled {
            self.after_cr = false;
            payload.push(byte);
            return;
        }
        if self.after_cr && byte == 0x00 {
            self.after_cr = false;
            return;
        }
        self.after_cr = byte == b'\r';
        payload.push(byte);
    }

    fn finish_subnegotiation(&mut self, option: u8, data: &[u8], replies: &mut Vec<u8>) {
        if option == OPT_TERMINAL_TYPE && data.len() == 1 && data[0] == TTYPE_SEND {
            self.append_terminal_type(replies);
        }
    }

    /// Peer WILL option: accept options we want from the peer, refuse the rest.
    /// Per RFC 1143, WILL for an already enabled option is not answered again.
    fn handle_will(&mut self, option: u8, replies: &mut Vec<u8>) {
        let mode = self.mode;
        let mut state = self.options[option as usize];
        match option {
            OPT_TRANSMIT_BINARY | OPT_SUPPRESS_GO_AHEAD => {
                if !state.remote_enabled {
                    state.remote_enabled = true;
                    reply(replies, DO, option);
                }
            }
            OPT_ECHO => match mode {
                TelnetLocalEcho::Auto => {
                    if !state.remote_enabled {
                        state.remote_enabled = true;
                        reply(replies, DO, option);
                    }
                }
                TelnetLocalEcho::ForceLocal | TelnetLocalEcho::Disabled => {
                    reply(replies, DONT, option);
                }
            },
            // Terminal type and NAWS are only needed in the client-to-server
            // direction; unknown options are refused politely.
            _ => reply(replies, DONT, option),
        }
        self.options[option as usize] = state;
    }

    /// Peer WONT option: clear a remote option we previously accepted and
    /// acknowledge with DONT. Refusals for options we never enabled are ignored.
    fn handle_wont(&mut self, option: u8, replies: &mut Vec<u8>) {
        let mut state = self.options[option as usize];
        if matches!(
            option,
            OPT_TRANSMIT_BINARY | OPT_ECHO | OPT_SUPPRESS_GO_AHEAD
        ) && state.remote_enabled
        {
            state.remote_enabled = false;
            reply(replies, DONT, option);
        }
        self.options[option as usize] = state;
    }

    /// Peer DO option: accept options we are willing to perform locally;
    /// refuse everything else with WONT.
    fn handle_do(&mut self, option: u8, replies: &mut Vec<u8>) {
        let mode = self.mode;
        let mut state = self.options[option as usize];
        match option {
            OPT_TRANSMIT_BINARY | OPT_SUPPRESS_GO_AHEAD | OPT_TERMINAL_TYPE => {
                if !state.local_enabled {
                    state.local_enabled = true;
                    if state.local_requested {
                        // This DO answers the WILL we already sent.
                        state.local_requested = false;
                    } else {
                        reply(replies, WILL, option);
                    }
                }
            }
            OPT_NAWS => {
                if !state.local_enabled {
                    state.local_enabled = true;
                    if state.local_requested {
                        state.local_requested = false;
                    } else {
                        reply(replies, WILL, option);
                    }
                    self.append_naws(replies);
                }
            }
            OPT_ECHO => match mode {
                // Only ForceLocal lets the client perform ECHO.
                TelnetLocalEcho::ForceLocal => {
                    if !state.local_enabled {
                        state.local_enabled = true;
                        if state.local_requested {
                            state.local_requested = false;
                        } else {
                            reply(replies, WILL, option);
                        }
                    }
                }
                TelnetLocalEcho::Auto | TelnetLocalEcho::Disabled => {
                    reply(replies, WONT, option);
                }
            },
            _ => reply(replies, WONT, option),
        }
        self.options[option as usize] = state;
    }

    /// Peer DONT option: turn off a local option we had enabled and answer
    /// WONT. A DONT that refuses a still-pending WILL just cancels that offer
    /// (no reply, per RFC 1143).
    fn handle_dont(&mut self, option: u8, replies: &mut Vec<u8>) {
        let mut state = self.options[option as usize];
        if matches!(
            option,
            OPT_TRANSMIT_BINARY | OPT_ECHO | OPT_SUPPRESS_GO_AHEAD | OPT_TERMINAL_TYPE | OPT_NAWS
        ) {
            if state.local_enabled {
                state.local_enabled = false;
                reply(replies, WONT, option);
            }
            state.local_requested = false;
        }
        self.options[option as usize] = state;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum EchoState {
    #[default]
    Normal,
    Esc,
    Csi,
    Ss3,
    EscIntermediate,
    Osc,
    OscEsc,
    StringBody,
    StringEsc,
}

impl EchoState {
    /// Filters typed input for local echo. Escape sequences are never echoed:
    /// CSI, SS3, two-byte escapes, intermediate escapes, OSC and DCS/SOS/PM/APC
    /// strings are consumed until their terminator; the state is carried across
    /// calls so split sequences do not leak their tail into the terminal.
    fn filter(mut self, bytes: &[u8], out: &mut Vec<u8>) -> Self {
        let mut index = 0;
        while index < bytes.len() {
            let byte = bytes[index];
            index += 1;
            match self {
                EchoState::Normal => match byte {
                    0x1B => self = EchoState::Esc,
                    b'\r' => {
                        if index < bytes.len() && bytes[index] == b'\n' {
                            index += 1;
                        }
                        out.extend_from_slice(b"\r\n");
                    }
                    b'\n' => out.extend_from_slice(b"\r\n"),
                    0x7F | 0x08 => out.extend_from_slice(&[0x08, 0x20, 0x08]),
                    other => out.push(other),
                },
                EchoState::Esc => match byte {
                    0x1B => self = EchoState::Esc,
                    b'[' => self = EchoState::Csi,
                    b'O' => self = EchoState::Ss3,
                    b']' => self = EchoState::Osc,
                    b'P' | b'X' | b'^' | b'_' => self = EchoState::StringBody,
                    0x20..=0x2F => self = EchoState::EscIntermediate,
                    _ => self = EchoState::Normal,
                },
                EchoState::Csi | EchoState::Ss3 => match byte {
                    0x1B => self = EchoState::Esc,
                    0x40..=0x7E => self = EchoState::Normal,
                    _ => {}
                },
                EchoState::EscIntermediate => match byte {
                    0x1B => self = EchoState::Esc,
                    0x30..=0x7E => self = EchoState::Normal,
                    _ => {}
                },
                EchoState::Osc => match byte {
                    0x07 => self = EchoState::Normal,
                    0x1B => self = EchoState::OscEsc,
                    _ => {}
                },
                EchoState::OscEsc => match byte {
                    b'\\' | 0x07 => self = EchoState::Normal,
                    0x1B => self = EchoState::OscEsc,
                    _ => self = EchoState::Osc,
                },
                EchoState::StringBody => {
                    if byte == 0x1B {
                        self = EchoState::StringEsc;
                    }
                }
                EchoState::StringEsc => match byte {
                    b'\\' => self = EchoState::Normal,
                    0x1B => self = EchoState::StringEsc,
                    _ => self = EchoState::StringBody,
                },
            }
        }
        self
    }
}

/// Bounded queue of local echo bytes drained through `take_local_echo`. It is
/// display-only and never returned by `poll_output` as received data. Bytes
/// that do not fit are dropped (never sent to the peer).
///
/// Backspace echoes a single-column erase (`BS SP BS`) without measuring wide
/// or multi-byte characters, so those may leave residual cells on the terminal.
struct LocalEcho {
    state: EchoState,
    queue: VecDeque<u8>,
}

impl LocalEcho {
    fn new() -> Self {
        Self {
            state: EchoState::Normal,
            queue: VecDeque::new(),
        }
    }

    fn len(&self) -> usize {
        self.queue.len()
    }

    #[cfg(test)]
    fn is_empty(&self) -> bool {
        self.queue.is_empty()
    }

    fn take(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.queue).into_iter().collect()
    }

    /// Advances the escape-sequence state even when echo is disabled, then
    /// enqueues the filtered echo bytes only when `enabled` is true.
    fn process(&mut self, bytes: &[u8], enabled: bool) {
        let mut echoed = Vec::new();
        self.state = self.state.filter(bytes, &mut echoed);
        if !enabled || echoed.is_empty() {
            return;
        }
        let free = MAX_LOCAL_ECHO_BYTES.saturating_sub(self.queue.len());
        if echoed.len() > free {
            echoed.truncate(free);
            tracing::debug!(
                target: "yshell::transport::telnet",
                "local echo queue is full; dropping echoed input bytes"
            );
        }
        self.queue.extend(echoed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn protocol(mode: TelnetLocalEcho) -> TelnetProtocol {
        TelnetProtocol::new(mode, DEFAULT_TERMINAL_TYPE, PtySize::default())
    }

    fn feed(proto: &mut TelnetProtocol, bytes: &[u8]) -> (Vec<u8>, Vec<u8>) {
        let mut payload = Vec::new();
        let mut replies = Vec::new();
        proto.feed(bytes, &mut payload, &mut replies);
        (payload, replies)
    }

    fn naws_frame(size: PtySize) -> Vec<u8> {
        let mut bytes = Vec::new();
        let proto = TelnetProtocol::new(TelnetLocalEcho::Auto, DEFAULT_TERMINAL_TYPE, size);
        proto.append_naws(&mut bytes);
        bytes
    }

    #[test]
    fn default_config_and_invalid_values() {
        let config = TelnetConfig::default();
        assert!(config.host.is_empty());
        assert_eq!(config.port, 23);
        assert_eq!(config.local_echo, TelnetLocalEcho::Auto);
        assert_eq!(config.connect_timeout, Duration::from_secs(10));
        assert_eq!(config.terminal_type, "xterm-256color");

        let invalid_host = TelnetConfig::default();
        let error = TelnetSession::connect(&invalid_host).expect_err("empty host must be rejected");
        assert_eq!(error.kind, SshErrorKind::Configuration);

        let invalid_port = TelnetConfig {
            host: "127.0.0.1".to_owned(),
            port: 0,
            ..TelnetConfig::default()
        };
        let error = TelnetSession::connect(&invalid_port).expect_err("port zero must be rejected");
        assert_eq!(error.kind, SshErrorKind::Configuration);

        let invalid_timeout = TelnetConfig {
            host: "127.0.0.1".to_owned(),
            connect_timeout: Duration::ZERO,
            ..TelnetConfig::default()
        };
        let error =
            TelnetSession::connect(&invalid_timeout).expect_err("zero timeout must be rejected");
        assert_eq!(error.kind, SshErrorKind::Configuration);
    }

    #[test]
    fn iac_iac_is_decoded_as_data_and_escaped_on_send() {
        let mut proto = protocol(TelnetLocalEcho::Auto);
        let (payload, replies) = feed(&mut proto, &[IAC, IAC]);
        assert_eq!(payload, vec![0xFF]);
        assert!(replies.is_empty());
        assert_eq!(encode_nvt_input(&[0xFF, b'a']), vec![IAC, IAC, b'a']);
    }

    #[test]
    fn iac_negotiation_state_survives_chunk_boundaries() {
        let mut proto = protocol(TelnetLocalEcho::Auto);
        let (payload, replies) = feed(&mut proto, &[b'x', IAC]);
        assert_eq!(payload, vec![b'x']);
        assert!(replies.is_empty());
        let (payload, replies) = feed(&mut proto, &[WILL]);
        assert!(payload.is_empty());
        assert!(replies.is_empty());
        let (payload, replies) = feed(&mut proto, &[OPT_ECHO]);
        assert!(payload.is_empty());
        assert_eq!(replies, vec![IAC, DO, OPT_ECHO]);
        assert!(!proto.local_echo_enabled());
        let (payload, replies) = feed(&mut proto, &[IAC, IAC]);
        assert_eq!(payload, vec![0xFF]);
        assert!(replies.is_empty());
    }

    #[test]
    fn negotiation_and_subnegotiation_never_leak_into_payload() {
        let mut proto = protocol(TelnetLocalEcho::Auto);
        let (payload, replies) = feed(
            &mut proto,
            &[
                b'a', IAC, WILL, 99, b'b', IAC, DO, 98, b'c', IAC, SB, 99, 1, IAC, IAC, 2, IAC, SE,
                b'd', IAC, 242, b'e',
            ],
        );
        assert_eq!(payload, b"abcde".to_vec());
        assert_eq!(replies, vec![IAC, DONT, 99, IAC, WONT, 98]);
    }

    #[test]
    fn local_echo_policy_follows_mode_and_remote_negotiation() {
        let mut auto = protocol(TelnetLocalEcho::Auto);
        assert!(auto.local_echo_enabled());
        let (_, replies) = feed(&mut auto, &[IAC, WILL, OPT_ECHO]);
        assert_eq!(replies, vec![IAC, DO, OPT_ECHO]);
        assert!(!auto.local_echo_enabled());
        let (_, replies) = feed(&mut auto, &[IAC, WILL, OPT_ECHO]);
        assert!(replies.is_empty());
        assert!(!auto.local_echo_enabled());
        let (_, replies) = feed(&mut auto, &[IAC, WONT, OPT_ECHO]);
        assert_eq!(replies, vec![IAC, DONT, OPT_ECHO]);
        assert!(auto.local_echo_enabled());
        let (_, replies) = feed(&mut auto, &[IAC, DO, OPT_ECHO]);
        assert_eq!(replies, vec![IAC, WONT, OPT_ECHO]);
        assert!(auto.local_echo_enabled());

        let mut forced = protocol(TelnetLocalEcho::ForceLocal);
        assert!(forced.local_echo_enabled());
        let (_, replies) = feed(&mut forced, &[IAC, WILL, OPT_ECHO]);
        assert_eq!(replies, vec![IAC, DONT, OPT_ECHO]);
        assert!(forced.local_echo_enabled());
        let (_, replies) = feed(&mut forced, &[IAC, DO, OPT_ECHO]);
        assert_eq!(replies, vec![IAC, WILL, OPT_ECHO]);
        assert!(forced.local_echo_enabled());
        let (_, replies) = feed(&mut forced, &[IAC, DONT, OPT_ECHO]);
        assert_eq!(replies, vec![IAC, WONT, OPT_ECHO]);
        assert!(forced.local_echo_enabled());

        let mut disabled = protocol(TelnetLocalEcho::Disabled);
        assert!(!disabled.local_echo_enabled());
        let (_, replies) = feed(&mut disabled, &[IAC, WILL, OPT_ECHO]);
        assert_eq!(replies, vec![IAC, DONT, OPT_ECHO]);
        assert!(!disabled.local_echo_enabled());
        let (_, replies) = feed(&mut disabled, &[IAC, DO, OPT_ECHO]);
        assert_eq!(replies, vec![IAC, WONT, OPT_ECHO]);
        assert!(!disabled.local_echo_enabled());
    }

    #[test]
    fn naws_and_terminal_type_are_negotiated_and_encoded() {
        let mut proto = protocol(TelnetLocalEcho::Auto);
        let initial = proto.initial_negotiation();
        let expected = vec![
            IAC,
            WILL,
            OPT_NAWS,
            IAC,
            WILL,
            OPT_TERMINAL_TYPE,
            IAC,
            WILL,
            OPT_SUPPRESS_GO_AHEAD,
        ];
        assert_eq!(initial, expected);
        assert!(
            proto.naws_frame_if_enabled().is_none(),
            "the initial size must wait for DO NAWS"
        );

        let (payload, replies) = feed(&mut proto, &[IAC, DO, OPT_NAWS]);
        assert_eq!(
            replies,
            naws_frame(PtySize::default()),
            "DO answers the pending WILL without a duplicate WILL"
        );
        assert!(payload.is_empty());
        let (_, replies) = feed(&mut proto, &[IAC, DO, OPT_NAWS]);
        assert!(replies.is_empty());

        let (_, replies) = feed(&mut proto, &[IAC, DO, OPT_SUPPRESS_GO_AHEAD]);
        assert!(
            replies.is_empty(),
            "DO for an option we already offered via initial WILL is not answered again"
        );
        let (_, replies) = feed(&mut proto, &[IAC, DO, OPT_TERMINAL_TYPE]);
        assert!(replies.is_empty());
        let (_, replies) = feed(&mut proto, &[IAC, DO, OPT_SUPPRESS_GO_AHEAD]);
        assert!(replies.is_empty(), "an enabled option is never re-WILLed");
        let (_, replies) = feed(&mut proto, &[IAC, WILL, OPT_SUPPRESS_GO_AHEAD]);
        assert_eq!(replies, vec![IAC, DO, OPT_SUPPRESS_GO_AHEAD]);
        let (_, replies) = feed(&mut proto, &[IAC, WONT, OPT_SUPPRESS_GO_AHEAD]);
        assert_eq!(replies, vec![IAC, DONT, OPT_SUPPRESS_GO_AHEAD]);
    }

    #[test]
    fn naws_size_is_only_sent_after_do_naws_and_resize_waits_for_enable() {
        let mut proto = protocol(TelnetLocalEcho::Auto);
        let _ = proto.initial_negotiation();
        proto.size = PtySize {
            columns: 132,
            rows: 43,
            pixel_width: 0,
            pixel_height: 0,
        };
        assert!(
            proto.naws_frame_if_enabled().is_none(),
            "resizing before DO NAWS must not emit a window-size frame"
        );

        let (payload, replies) = feed(&mut proto, &[IAC, DO, OPT_NAWS]);
        assert!(payload.is_empty());
        let mut expected = Vec::new();
        proto.append_naws(&mut expected);
        assert_eq!(replies, expected, "the first DO sends the stored size");
        assert!(proto.naws_enabled());

        proto.size = PtySize::default();
        assert_eq!(
            proto.naws_frame_if_enabled(),
            Some(naws_frame(PtySize::default())),
            "after DO NAWS a resize emits the new dimensions"
        );
    }

    #[test]
    fn binary_and_sga_negotiation_accepts_both_directions() {
        let mut proto = protocol(TelnetLocalEcho::Auto);
        let (_, replies) = feed(&mut proto, &[IAC, WILL, OPT_TRANSMIT_BINARY]);
        assert_eq!(replies, vec![IAC, DO, OPT_TRANSMIT_BINARY]);
        let (_, replies) = feed(&mut proto, &[IAC, WILL, OPT_TRANSMIT_BINARY]);
        assert!(replies.is_empty());
        let (_, replies) = feed(&mut proto, &[IAC, WONT, OPT_TRANSMIT_BINARY]);
        assert_eq!(replies, vec![IAC, DONT, OPT_TRANSMIT_BINARY]);
        let (_, replies) = feed(&mut proto, &[IAC, DO, OPT_TRANSMIT_BINARY]);
        assert_eq!(replies, vec![IAC, WILL, OPT_TRANSMIT_BINARY]);
        let (_, replies) = feed(&mut proto, &[IAC, DONT, OPT_TRANSMIT_BINARY]);
        assert_eq!(replies, vec![IAC, WONT, OPT_TRANSMIT_BINARY]);
        let (_, replies) = feed(&mut proto, &[IAC, WONT, OPT_TRANSMIT_BINARY]);
        assert!(replies.is_empty());
        // A refusal for an option that was never enabled is not answered.
        let (_, replies) = feed(&mut proto, &[IAC, WONT, OPT_ECHO]);
        assert!(replies.is_empty());
        // We never want the server to send us its window size.
        let (_, replies) = feed(&mut proto, &[IAC, WILL, OPT_NAWS]);
        assert_eq!(replies, vec![IAC, DONT, OPT_NAWS]);
    }

    #[test]
    fn naws_frame_uses_big_endian_dimensions_and_escapes_iac() {
        assert_eq!(
            naws_frame(PtySize::default()),
            vec![IAC, SB, OPT_NAWS, 0x00, 0x50, 0x00, 0x18, IAC, SE]
        );
        let size = PtySize {
            columns: 255,
            rows: 0xFF00,
            pixel_width: 0,
            pixel_height: 0,
        };
        assert_eq!(
            naws_frame(size),
            vec![IAC, SB, OPT_NAWS, 0x00, IAC, IAC, IAC, IAC, 0x00, IAC, SE]
        );
    }

    #[test]
    fn terminal_type_send_answers_with_type_across_chunks() {
        let mut proto = protocol(TelnetLocalEcho::Auto);
        let (payload, replies) = feed(&mut proto, &[IAC, SB, OPT_TERMINAL_TYPE]);
        assert!(payload.is_empty());
        assert!(replies.is_empty());
        let (payload, replies) = feed(&mut proto, &[TTYPE_SEND]);
        assert!(payload.is_empty());
        assert!(replies.is_empty());
        let (payload, replies) = feed(&mut proto, &[IAC]);
        assert!(payload.is_empty());
        assert!(replies.is_empty());
        let (payload, replies) = feed(&mut proto, &[SE]);
        assert!(payload.is_empty());
        let mut expected = vec![IAC, SB, OPT_TERMINAL_TYPE, TTYPE_IS];
        expected.extend_from_slice(b"xterm-256color");
        expected.extend_from_slice(&[IAC, SE]);
        assert_eq!(replies, expected);

        // Malformed / non-SEND terminal type requests must not answer.
        let (payload, replies) = feed(&mut proto, &[IAC, SB, OPT_TERMINAL_TYPE, 7, IAC, SE, b'z']);
        assert_eq!(payload, vec![b'z']);
        assert!(replies.is_empty());
    }

    #[test]
    fn received_cr_nul_is_folded_without_breaking_crlf() {
        let mut proto = protocol(TelnetLocalEcho::Auto);
        let (payload, _) = feed(&mut proto, b"a\r\nb\r\0c\r");
        assert_eq!(payload, b"a\r\nb\rc\r".to_vec());
        let (payload, _) = feed(&mut proto, &[0x00, b'd', b'\r']);
        assert_eq!(payload, b"d\r".to_vec());
        let (payload, _) = feed(&mut proto, b"\n");
        assert_eq!(payload, vec![b'\n']);

        // CRLF split across reads must still be delivered intact.
        let mut split = protocol(TelnetLocalEcho::Auto);
        let (payload, _) = feed(&mut split, b"a\r");
        assert_eq!(payload, b"a\r".to_vec());
        let (payload, _) = feed(&mut split, b"\nb");
        assert_eq!(payload, b"\nb".to_vec());
    }

    #[test]
    fn nvt_encoding_coalesces_crlf_and_translates_line_endings() {
        assert_eq!(encode_nvt_input(b"hi\r\n"), b"hi\r\n".to_vec());
        assert_eq!(encode_nvt_input(b"hi\r"), b"hi\r\n".to_vec());
        assert_eq!(encode_nvt_input(b"hi\n"), b"hi\r\n".to_vec());
        assert_eq!(encode_nvt_input(b"\r\r\n\n"), b"\r\n\r\n\r\n".to_vec());
        assert_eq!(encode_nvt_input(&[0x7F, 0x08]), vec![0x08, 0x08]);
        assert_eq!(encode_nvt_input(&[0xFF]), vec![IAC, IAC]);
        assert_eq!(encode_nvt_input(b"\x1b[A"), b"\x1b[A".to_vec());
    }

    #[test]
    fn negotiated_binary_disables_nvt_translation_in_both_directions() {
        assert_eq!(
            encode_binary_input(b"a\r\nb\x7f\x08\xff"),
            vec![b'a', b'\r', b'\n', b'b', 0x7f, 0x08, IAC, IAC]
        );
        // NVT mapping stays the default until BINARY is actually negotiated.
        assert_eq!(encode_nvt_input(b"\r\n\x7f"), b"\r\n\x08".to_vec());

        let mut proto = protocol(TelnetLocalEcho::Auto);
        let _ = proto.initial_negotiation();
        assert!(!proto.binary_local_enabled());
        let (_, replies) = feed(&mut proto, &[IAC, WILL, OPT_TRANSMIT_BINARY]);
        assert_eq!(replies, vec![IAC, DO, OPT_TRANSMIT_BINARY]);
        let (payload, _) = feed(&mut proto, &[b'a', b'\r', 0x00, b'b', 0x7f, 0x80]);
        assert_eq!(
            payload,
            vec![b'a', b'\r', 0x00, b'b', 0x7f, 0x80],
            "remote binary keeps CR NUL and 8-bit bytes untouched"
        );

        let (_, replies) = feed(&mut proto, &[IAC, DO, OPT_TRANSMIT_BINARY]);
        assert_eq!(replies, vec![IAC, WILL, OPT_TRANSMIT_BINARY]);
        assert!(proto.binary_local_enabled());

        let (_, replies) = feed(&mut proto, &[IAC, WONT, OPT_TRANSMIT_BINARY]);
        assert_eq!(replies, vec![IAC, DONT, OPT_TRANSMIT_BINARY]);
        let (payload, _) = feed(&mut proto, &[b'\r', 0x00]);
        assert_eq!(
            payload,
            vec![b'\r'],
            "leaving binary restores NVT CR-NUL folding"
        );
    }

    #[test]
    fn subnegotiation_buffers_are_bounded_and_oversized_sb_still_finds_iac_se() {
        let mut proto = protocol(TelnetLocalEcho::Auto);
        let mut partial = vec![IAC, SB, OPT_TERMINAL_TYPE];
        partial.resize(partial.len() + MAX_SUBNEGOTIATION_BYTES + 500, b'A');
        let (payload, replies) = feed(&mut proto, &partial);
        assert!(payload.is_empty());
        assert!(replies.is_empty());
        match &proto.parse {
            ParseState::Subnegotiation { option, data } => {
                assert_eq!(*option, OPT_TERMINAL_TYPE);
                assert_eq!(
                    data.len(),
                    MAX_SUBNEGOTIATION_BYTES,
                    "SB data must stay capped while scanning for the terminator"
                );
            }
            other => panic!("expected an open subnegotiation, got {other:?}"),
        }
        let (payload, replies) = feed(&mut proto, &[IAC, SE, b'x']);
        assert_eq!(payload, vec![b'x'], "payload after IAC SE is delivered");
        assert!(
            replies.is_empty(),
            "an oversized TTYPE SB is not a valid SEND request"
        );

        // Unknown options are discarded entirely but still end at IAC SE.
        let mut unknown = vec![IAC, SB, 99];
        unknown.resize(unknown.len() + MAX_SUBNEGOTIATION_BYTES * 4, b'Z');
        unknown.extend_from_slice(&[IAC, SE, b'y']);
        let (payload, replies) = feed(&mut proto, &unknown);
        assert_eq!(payload, vec![b'y']);
        assert!(replies.is_empty());
    }

    #[test]
    fn local_echo_filter_handles_line_endings_and_backspace() {
        let mut state = EchoState::Normal;
        let mut out = Vec::new();
        state = state.filter(b"ab\r\nc", &mut out);
        assert_eq!(out, b"ab\r\nc".to_vec());
        assert_eq!(state, EchoState::Normal);

        out.clear();
        state = state.filter(b"\r", &mut out);
        assert_eq!(out, b"\r\n".to_vec());
        out.clear();
        state = state.filter(b"\n", &mut out);
        assert_eq!(out, b"\r\n".to_vec());

        out.clear();
        state = state.filter(&[0x7F, 0x08], &mut out);
        assert_eq!(out, vec![0x08, 0x20, 0x08, 0x08, 0x20, 0x08]);
        assert_eq!(state, EchoState::Normal);
    }

    #[test]
    fn local_echo_skips_escape_sequences_including_split_ones() {
        let mut state = EchoState::Normal;
        let mut out = Vec::new();
        state = state.filter(b"a\x1b[Ab\x1bOPc", &mut out);
        assert_eq!(out, b"abc".to_vec());
        assert_eq!(state, EchoState::Normal);

        out.clear();
        state = state.filter(b"one\x1b[", &mut out);
        assert_eq!(out, b"one".to_vec());
        assert_eq!(state, EchoState::Csi);
        state = state.filter(b"1;31mred", &mut out);
        assert_eq!(out, b"onered".to_vec());
        assert_eq!(state, EchoState::Normal);

        out.clear();
        state = EchoState::Normal;
        state = state.filter(b"\x1b]0;title\x07x\x1b]0;t\x1b\\y\x1b(Bz\x1b7w", &mut out);
        assert_eq!(out, b"xyzw".to_vec());
        assert_eq!(state, EchoState::Normal);
    }

    #[test]
    fn local_echo_passes_multibyte_bytes_through_unchanged() {
        let mut state = EchoState::Normal;
        let mut out = Vec::new();
        state = state.filter(&[0xE4, 0xB8, 0xAD, 0xC3, 0xBF], &mut out);
        assert_eq!(out, vec![0xE4, 0xB8, 0xAD, 0xC3, 0xBF]);
        assert_eq!(state, EchoState::Normal);
    }

    #[test]
    fn local_echo_queue_only_buffers_when_enabled() {
        let mut auto = protocol(TelnetLocalEcho::Auto);
        let mut echo = LocalEcho::new();
        echo.process(b"a", auto.local_echo_enabled());
        assert_eq!(echo.take(), b"a".to_vec());

        let (_, _) = feed(&mut auto, &[IAC, WILL, OPT_ECHO]);
        assert!(!auto.local_echo_enabled());
        echo.process(b"b", auto.local_echo_enabled());
        assert!(echo.is_empty());

        let (_, _) = feed(&mut auto, &[IAC, WONT, OPT_ECHO]);
        assert!(auto.local_echo_enabled());
        echo.process(b"c", auto.local_echo_enabled());
        assert_eq!(echo.take(), b"c".to_vec());
        assert!(echo.is_empty());

        let mut forced = protocol(TelnetLocalEcho::ForceLocal);
        let mut forced_echo = LocalEcho::new();
        let (_, _) = feed(&mut forced, &[IAC, WILL, OPT_ECHO]);
        forced_echo.process(b"x", forced.local_echo_enabled());
        assert_eq!(forced_echo.take(), b"x".to_vec());

        let disabled = protocol(TelnetLocalEcho::Disabled);
        let mut disabled_echo = LocalEcho::new();
        disabled_echo.process(b"y", disabled.local_echo_enabled());
        assert!(disabled_echo.is_empty());
    }

    #[test]
    fn local_echo_queue_is_bounded() {
        let mut echo = LocalEcho::new();
        let input = vec![b'a'; MAX_LOCAL_ECHO_BYTES + 100];
        echo.process(&input, true);
        assert_eq!(echo.len(), MAX_LOCAL_ECHO_BYTES);
        let drained = echo.take();
        assert_eq!(drained.len(), MAX_LOCAL_ECHO_BYTES);
        assert!(echo.is_empty());
    }

    #[test]
    fn local_echo_is_not_returned_by_poll_output() {
        let listener =
            std::net::TcpListener::bind("127.0.0.1:0").expect("bind a loopback listener");
        let address = listener.local_addr().expect("loopback address");
        let reader = TcpStream::connect(address).expect("connect loopback client");
        let (_server_peer, _) = listener.accept().expect("accept loopback client");
        let writer = reader.try_clone().expect("clone loopback socket");
        reader
            .set_nonblocking(true)
            .expect("nonblocking loopback read");
        writer
            .set_write_timeout(Some(WRITE_TIMEOUT))
            .expect("loopback write timeout");
        let mut session = TelnetSession {
            reader,
            writer,
            peer: "127.0.0.1:test".to_owned(),
            protocol: TelnetProtocol::new(
                TelnetLocalEcho::ForceLocal,
                DEFAULT_TERMINAL_TYPE,
                PtySize::default(),
            ),
            echo: LocalEcho::new(),
            status: SessionStatus::connected(),
        };
        ShellSession::write_input(&mut session, b"local").expect("write with local echo");
        assert!(session.local_echo_enabled());
        assert!(
            ShellSession::poll_output(&mut session)
                .expect("idle remote poll")
                .is_empty(),
            "local echo must never be reported as received remote data"
        );
        assert_eq!(
            ShellSession::take_local_echo(&mut session),
            b"local".to_vec()
        );
        assert!(ShellSession::take_local_echo(&mut session).is_empty());
    }

    #[test]
    fn disconnect_reason_keeps_the_first_cause_and_is_idempotent() {
        let mut remote = SessionStatus::connected();
        assert!(remote.is_connected());
        assert!(remote.reason().is_none());
        remote.mark_disconnected("connection closed by remote host");
        assert!(!remote.is_connected());
        remote.mark_disconnected("disconnected by user");
        assert_eq!(
            remote.reason().as_deref(),
            Some("connection closed by remote host")
        );
        remote.mark_disconnected("connection closed by remote host");
        assert_eq!(
            remote.reason().as_deref(),
            Some("connection closed by remote host")
        );

        let mut user = SessionStatus::connected();
        user.mark_disconnected("disconnected by user");
        user.mark_disconnected("disconnected by user");
        assert!(!user.is_connected());
        assert_eq!(user.reason().as_deref(), Some("disconnected by user"));
    }
}
