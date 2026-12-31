//! Local serial-port sessions backed by `serial2`.
//!
//! The transport owns its configuration shape so this crate does not depend on
//! `yshell-config`; the Host converts its serial profile into [`SerialConfig`]
//! before opening a session.

use std::collections::VecDeque;
use std::io::ErrorKind;
use std::time::Duration;

use serial2::{CharSize, FlowControl, Parity, SerialPort, Settings, StopBits};
use yshell_ssh::{PtySize, ShellSession, SshError, SshErrorKind, SshResult};

/// Read timeout for each `serial2` read call. `serial2` clamps a timeout to at
/// least 1 ms, so this is the shortest cross-platform bound.
const READ_TIMEOUT: Duration = Duration::from_millis(1);
/// Upper bound for one native port write. Input is written directly to the
/// driver (no per-write `flush`), so a stalled device/flow-control line only
/// blocks the Host thread for this bounded interval instead of waiting for the
/// whole transmit queue to drain.
const WRITE_TIMEOUT: Duration = Duration::from_secs(1);
/// Maximum device bytes collected in one `poll_output` call. Any remaining
/// bytes stay in the OS buffer and are picked up by the next poll.
const MAX_READ_BYTES_PER_POLL: usize = 16 * 1024;
/// Size of the stack buffer used for each read.
const READ_BUFFER_BYTES: usize = 4096;
/// Upper bound for locally echoed bytes waiting to be drained by
/// `take_local_echo`.
const MAX_LOCAL_ECHO_BYTES: usize = 16 * 1024;
/// How long `send_break` holds the BREAK condition.
const BREAK_DURATION: Duration = Duration::from_millis(150);
/// Maximum bytes skipped for a CSI sequence (`ESC [` ... final byte).
const MAX_CSI_BYTES: u16 = 64;
/// Maximum bytes skipped for an OSC sequence (`ESC ]` ... BEL or ST).
const MAX_OSC_BYTES: u16 = 1024;

/// Parity configured for a serial port.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SerialParity {
    /// No parity bit.
    #[default]
    None,
    /// Odd parity.
    Odd,
    /// Even parity.
    Even,
    /// Mark parity (kept for config alignment; rejected by `open`).
    Mark,
    /// Space parity (kept for config alignment; rejected by `open`).
    Space,
}

/// Number of stop bits configured for a serial port.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SerialStopBits {
    /// One stop bit.
    #[default]
    One,
    /// Two stop bits (not valid with 5 data bits).
    Two,
}

/// Flow control configured for a serial port.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SerialFlowControl {
    /// No flow control.
    #[default]
    None,
    /// XON/XOFF software flow control.
    Software,
    /// RTS/CTS hardware flow control.
    Hardware,
}

/// Newline sequence sent to the serial device.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SerialNewline {
    /// Carriage return (`\r`).
    #[default]
    Cr,
    /// Line feed (`\n`).
    Lf,
    /// Carriage return followed by line feed (`\r\n`).
    CrLf,
}

/// Parameters for opening a local serial-port session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SerialConfig {
    /// Port name or path, such as `COM3` or `/dev/ttyUSB0`.
    pub port: String,
    /// Baud rate; must be greater than zero.
    pub baud_rate: u32,
    /// Data bits per character (`5..=8`).
    pub data_bits: u8,
    /// Parity mode.
    pub parity: SerialParity,
    /// Stop bits.
    pub stop_bits: SerialStopBits,
    /// Flow control mode.
    pub flow_control: SerialFlowControl,
    /// Newline sequence sent to the device when input contains CR or LF.
    pub newline: SerialNewline,
    /// Echo successfully sent bytes into the local output queue.
    pub local_echo: bool,
    /// Initial and stored DTR line state.
    pub dtr: bool,
    /// Initial and stored RTS line state.
    pub rts: bool,
}

impl Default for SerialConfig {
    fn default() -> Self {
        Self {
            port: String::new(),
            baud_rate: 115_200,
            data_bits: 8,
            parity: SerialParity::None,
            stop_bits: SerialStopBits::One,
            flow_control: SerialFlowControl::None,
            newline: SerialNewline::Cr,
            local_echo: false,
            dtr: true,
            rts: true,
        }
    }
}

/// An interactive serial-port session implementing [`ShellSession`].
#[derive(Debug)]
pub struct SerialSession {
    config: SerialConfig,
    port: Option<SerialPort>,
    connected: bool,
    dtr: bool,
    rts: bool,
    disconnect_reason: Option<String>,
    echo_queue: VecDeque<u8>,
    local_echo: LocalEcho,
    suppress_leading_lf: bool,
}

impl SerialSession {
    /// Opens and configures a serial port, then applies the initial DTR state
    /// and (for non-hardware flow control) the initial RTS state. With RTS/CTS
    /// flow control the driver owns RTS, so the unconditional initial `set_rts`
    /// is skipped. Any failure while applying configuration or control lines
    /// is returned as an error (the port handle is released by dropping it).
    pub fn open(config: &SerialConfig) -> SshResult<Self> {
        validate_config(config)?;

        let char_size = map_char_size(config.data_bits).ok_or_else(|| {
            SshError::new(
                SshErrorKind::Configuration,
                format!(
                    "serial port `{}`: data bits {} is unsupported (expected 5..=8)",
                    config.port, config.data_bits
                ),
            )
        })?;
        let parity = map_parity(config.parity).ok_or_else(|| {
            SshError::new(
                SshErrorKind::Unsupported,
                format!(
                    "serial port `{}`: parity {} is not supported (only none, odd and even are available)",
                    config.port,
                    parity_label(config.parity)
                ),
            )
        })?;
        let stop_bits = map_stop_bits(config.stop_bits);
        let flow_control = map_flow_control(config.flow_control);
        let baud_rate = config.baud_rate;

        let mut port = SerialPort::open(config.port.as_str(), move |mut settings: Settings| {
            settings.set_raw();
            settings.set_baud_rate(baud_rate)?;
            settings.set_char_size(char_size);
            settings.set_stop_bits(stop_bits);
            settings.set_parity(parity);
            settings.set_flow_control(flow_control);
            Ok(settings)
        })
        .map_err(|error| open_error(&config.port, &error))?;

        port.set_read_timeout(READ_TIMEOUT).map_err(|error| {
            SshError::new(
                map_io_error_kind(&error, SshErrorKind::Io),
                format!(
                    "serial port `{}`: failed to set the {} ms read timeout: {error}",
                    config.port,
                    READ_TIMEOUT.as_millis()
                ),
            )
        })?;
        port.set_write_timeout(WRITE_TIMEOUT).map_err(|error| {
            SshError::new(
                map_io_error_kind(&error, SshErrorKind::Io),
                format!(
                    "serial port `{}`: failed to set the {} ms write timeout: {error}",
                    config.port,
                    WRITE_TIMEOUT.as_millis()
                ),
            )
        })?;

        port.set_dtr(config.dtr)
            .map_err(|error| control_line_error(&config.port, dtr_action(config.dtr), &error))?;
        if initial_rts_should_be_applied(config.flow_control) {
            port.set_rts(config.rts).map_err(|error| {
                control_line_error(&config.port, rts_action(config.rts), &error)
            })?;
        } else {
            // With RTS/CTS flow control the driver owns RTS and toggles it per
            // CTS handshake. Forcing a static RTS level here conflicts with
            // that automatic control on some UART/driver combinations.
            tracing::debug!(
                target: "yshell::transport::serial",
                port = %config.port,
                "skipped initial set_rts because RTS/CTS hardware flow control owns the line"
            );
        }

        tracing::debug!(
            target: "yshell::transport::serial",
            port = %config.port,
            baud_rate = config.baud_rate,
            "serial port opened"
        );

        Ok(Self {
            config: config.clone(),
            port: Some(port),
            connected: true,
            dtr: config.dtr,
            rts: config.rts,
            disconnect_reason: None,
            echo_queue: VecDeque::new(),
            local_echo: LocalEcho::default(),
            suppress_leading_lf: false,
        })
    }

    /// Sets the DTR line. The stored state changes only after the call succeeds.
    pub fn set_dtr(&mut self, enabled: bool) -> SshResult<()> {
        let result = match self.port.as_ref() {
            Some(port) if self.connected => port.set_dtr(enabled),
            _ => return Err(self.disconnected_error()),
        };
        match result {
            Ok(()) => {
                self.dtr = enabled;
                Ok(())
            }
            Err(error) => Err(control_line_error(
                &self.config.port,
                dtr_action(enabled),
                &error,
            )),
        }
    }

    /// Sets the RTS line. The stored state changes only after the call succeeds.
    pub fn set_rts(&mut self, enabled: bool) -> SshResult<()> {
        let result = match self.port.as_ref() {
            Some(port) if self.connected => port.set_rts(enabled),
            _ => return Err(self.disconnected_error()),
        };
        match result {
            Ok(()) => {
                self.rts = enabled;
                Ok(())
            }
            Err(error) => Err(control_line_error(
                &self.config.port,
                rts_action(enabled),
                &error,
            )),
        }
    }

    /// Asserts BREAK for 150 ms and then clears it.
    ///
    /// The calling thread sleeps for the whole interval. If asserting BREAK
    /// fails, nothing is held; if clearing BREAK fails, the error says the line
    /// may still be asserted.
    pub fn send_break(&mut self) -> SshResult<()> {
        let result = match self.port.as_ref() {
            Some(port) if self.connected => port.set_break(true),
            _ => return Err(self.disconnected_error()),
        };
        result.map_err(|error| control_line_error(&self.config.port, "assert BREAK", &error))?;

        std::thread::sleep(BREAK_DURATION);

        let result = match self.port.as_ref() {
            Some(port) if self.connected => port.set_break(false),
            _ => return Err(self.disconnected_error()),
        };
        result.map_err(|error| {
            SshError::new(
                map_io_error_kind(&error, SshErrorKind::Io),
                format!(
                    "serial port `{}`: failed to clear BREAK after {} ms (BREAK may still be asserted): {error}",
                    self.config.port,
                    BREAK_DURATION.as_millis()
                ),
            )
        })
    }

    /// Writes `bytes` to the device verbatim: no CR/LF translation, no local
    /// echo and no terminal echo-queue entries. Used by serial HEX send. Bytes
    /// are handed to the OS with a bounded write timeout and no per-write flush.
    pub fn write_raw_input(&mut self, bytes: &[u8]) -> SshResult<()> {
        self.write_raw_input_bytes(bytes)
    }

    /// Last successfully applied DTR state.
    pub fn dtr(&self) -> bool {
        self.dtr
    }

    /// Last successfully applied RTS state.
    pub fn rts(&self) -> bool {
        self.rts
    }

    fn poll_output_bytes(&mut self) -> SshResult<Vec<u8>> {
        // After a reported failure or an explicit disconnect, polling is a
        // harmless no-op; callers observe `is_connected()`/`disconnect_reason()`.
        if !self.connected || self.port.is_none() {
            return Ok(Vec::new());
        }

        // Only device/OS bytes belong to the real output stream. Local echo is
        // drained separately through `take_local_echo` and never mixed here.
        let mut output: Vec<u8> = Vec::new();
        let mut read_bytes = 0usize;
        let mut failure: Option<(SshErrorKind, String)> = None;
        let mut buffer = [0u8; READ_BUFFER_BYTES];

        while read_bytes < MAX_READ_BYTES_PER_POLL {
            let result = match self.port.as_ref() {
                Some(port) => port.read(&mut buffer),
                None => break,
            };
            match result {
                Ok(0) => {
                    // serial2 reports timeouts as `TimedOut`/`WouldBlock`, so a
                    // zero-length read here means end of stream (device gone).
                    failure = Some((
                        SshErrorKind::Io,
                        format!(
                            "serial port `{}` disconnected: end of stream (device unplugged or port closed)",
                            self.config.port
                        ),
                    ));
                    break;
                }
                Ok(count) => {
                    output.extend_from_slice(&buffer[..count]);
                    read_bytes += count;
                }
                Err(error) if error.kind() == ErrorKind::Interrupted => continue,
                Err(error)
                    if error.kind() == ErrorKind::TimedOut
                        || error.kind() == ErrorKind::WouldBlock =>
                {
                    break;
                }
                Err(error) => {
                    failure = Some((
                        map_io_error_kind(&error, SshErrorKind::Io),
                        format!("serial port `{}` read failed: {error}", self.config.port),
                    ));
                    break;
                }
            }
        }

        if let Some((kind, reason)) = failure {
            self.connected = false;
            self.port = None;
            self.disconnect_reason = Some(reason.clone());
            let error = SshError::new(kind, reason);
            if output.is_empty() {
                return Err(error);
            }
            // Return the bytes already collected; the disconnect is expressed
            // by `is_connected() == false` and `disconnect_reason()`, which the
            // Host observes while processing this payload. No deferred error is
            // needed, so the next poll cannot lose these bytes.
            return Ok(output);
        }

        Ok(output)
    }

    fn write_raw_input_bytes(&mut self, bytes: &[u8]) -> SshResult<()> {
        if bytes.is_empty() {
            return Ok(());
        }
        if !self.connected || self.port.is_none() {
            return Err(self.disconnected_error());
        }

        let result = match self.port.as_ref() {
            // No per-write flush: flush waits until the driver's whole transmit
            // queue drains and can block indefinitely under hardware flow
            // control. `write_all` alone still hands every byte to the OS with
            // a bounded WRITE_TIMEOUT.
            Some(port) => port.write_all(bytes),
            None => return Err(self.disconnected_error()),
        };
        match result {
            Ok(()) => Ok(()),
            Err(error) => Err(self.fail_io("write", &error)),
        }
    }

    fn write_input_bytes(&mut self, bytes: &[u8]) -> SshResult<()> {
        if bytes.is_empty() {
            return Ok(());
        }
        if !self.connected || self.port.is_none() {
            return Err(self.disconnected_error());
        }

        let converted = convert_newlines(bytes, self.config.newline, &mut self.suppress_leading_lf);
        if converted.is_empty() {
            // The only byte was the LF half of a CRLF split across writes.
            return Ok(());
        }

        let result = match self.port.as_ref() {
            // See `write_raw_input_bytes`: no per-write flush, bounded write.
            Some(port) => port.write_all(&converted),
            None => return Err(self.disconnected_error()),
        };
        match result {
            Ok(()) => {
                // Local echo follows what was sent and never goes to the device.
                append_local_echo(
                    self.config.local_echo,
                    &mut self.local_echo,
                    &mut self.echo_queue,
                    &converted,
                );
                Ok(())
            }
            Err(error) => Err(self.fail_io("write", &error)),
        }
    }

    fn close(&mut self) {
        self.port = None;
        self.connected = false;
        if self.disconnect_reason.is_none() {
            self.disconnect_reason = Some("disconnected by user".to_string());
        }
        self.echo_queue.clear();
    }

    fn fail_io(&mut self, operation: &str, error: &std::io::Error) -> SshError {
        let kind = map_io_error_kind(error, SshErrorKind::Io);
        let reason = format!(
            "serial port `{}` {operation} failed: {error}",
            self.config.port
        );
        self.port = None;
        self.connected = false;
        self.disconnect_reason = Some(reason.clone());
        SshError::new(kind, reason)
    }

    fn disconnected_error(&self) -> SshError {
        let message = self
            .disconnect_reason
            .clone()
            .unwrap_or_else(|| format!("serial port `{}` is disconnected", self.config.port));
        SshError::new(SshErrorKind::Channel, message)
    }
}

impl ShellSession for SerialSession {
    fn is_connected(&self) -> bool {
        self.connected && self.port.is_some()
    }

    fn poll_output(&mut self) -> SshResult<Vec<u8>> {
        self.poll_output_bytes()
    }

    /// Locally echoed input, kept out of [`Self::poll_output`] so the Host does
    /// not record it as received device data (RX HEX / transcript output).
    fn take_local_echo(&mut self) -> Vec<u8> {
        self.echo_queue.drain(..).collect()
    }

    fn write_input(&mut self, bytes: &[u8]) -> SshResult<()> {
        self.write_input_bytes(bytes)
    }

    fn write_raw_input(&mut self, bytes: &[u8]) -> SshResult<()> {
        SerialSession::write_raw_input(self, bytes)
    }

    /// Serial ports have no PTY size; window changes are accepted and ignored.
    fn resize_pty(&mut self, _size: PtySize) -> SshResult<()> {
        Ok(())
    }

    fn disconnect(&mut self) -> SshResult<()> {
        self.close();
        Ok(())
    }

    fn disconnect_reason(&self) -> Option<String> {
        self.disconnect_reason.clone()
    }

    fn set_dtr(&mut self, enabled: bool) -> SshResult<()> {
        SerialSession::set_dtr(self, enabled)
    }

    fn set_rts(&mut self, enabled: bool) -> SshResult<()> {
        SerialSession::set_rts(self, enabled)
    }

    fn send_break(&mut self) -> SshResult<()> {
        SerialSession::send_break(self)
    }
}

/// Lists currently available serial ports as path/name strings, sorted and
/// deduplicated. Nothing is cached; the Host may cache the result.
pub fn available_ports() -> SshResult<Vec<String>> {
    let paths = SerialPort::available_ports().map_err(|error| {
        SshError::new(
            map_io_error_kind(&error, SshErrorKind::Io),
            format!("failed to list serial ports: {error}"),
        )
    })?;
    let mut names: Vec<String> = paths
        .into_iter()
        .map(|path| path.to_string_lossy().into_owned())
        .collect();
    names.sort();
    names.dedup();
    Ok(names)
}

fn validate_config(config: &SerialConfig) -> SshResult<()> {
    if config.port.trim().is_empty() {
        return Err(SshError::new(
            SshErrorKind::Configuration,
            "serial port name must not be empty",
        ));
    }
    if config.baud_rate == 0 {
        return Err(SshError::new(
            SshErrorKind::Configuration,
            format!(
                "serial port `{}`: baud rate must be greater than 0",
                config.port
            ),
        ));
    }
    if map_char_size(config.data_bits).is_none() {
        return Err(SshError::new(
            SshErrorKind::Configuration,
            format!(
                "serial port `{}`: data bits {} is unsupported (expected 5..=8)",
                config.port, config.data_bits
            ),
        ));
    }
    if map_parity(config.parity).is_none() {
        return Err(SshError::new(
            SshErrorKind::Unsupported,
            format!(
                "serial port `{}`: parity {} is not supported (only none, odd and even are available)",
                config.port,
                parity_label(config.parity)
            ),
        ));
    }
    if config.data_bits == 5 && config.stop_bits == SerialStopBits::Two {
        // serial2's Settings does not reject this itself, but Windows rejects
        // 5 data bits with 2 stop bits and some UARTs interpret it as 1.5.
        return Err(SshError::new(
            SshErrorKind::Unsupported,
            format!(
                "serial port `{}`: 5 data bits with two stop bits is not supported",
                config.port
            ),
        ));
    }
    Ok(())
}

fn map_char_size(data_bits: u8) -> Option<CharSize> {
    match data_bits {
        5 => Some(CharSize::Bits5),
        6 => Some(CharSize::Bits6),
        7 => Some(CharSize::Bits7),
        8 => Some(CharSize::Bits8),
        _ => None,
    }
}

fn map_stop_bits(stop_bits: SerialStopBits) -> StopBits {
    match stop_bits {
        SerialStopBits::One => StopBits::One,
        SerialStopBits::Two => StopBits::Two,
    }
}

fn map_parity(parity: SerialParity) -> Option<Parity> {
    match parity {
        SerialParity::None => Some(Parity::None),
        SerialParity::Odd => Some(Parity::Odd),
        SerialParity::Even => Some(Parity::Even),
        SerialParity::Mark | SerialParity::Space => None,
    }
}

fn map_flow_control(flow_control: SerialFlowControl) -> FlowControl {
    match flow_control {
        SerialFlowControl::None => FlowControl::None,
        SerialFlowControl::Software => FlowControl::XonXoff,
        SerialFlowControl::Hardware => FlowControl::RtsCts,
    }
}

/// Whether the initial RTS level may be set explicitly after opening. With
/// RTS/CTS hardware flow control RTS is driven automatically by the driver, so
/// forcing it would fight the flow-control state machine.
fn initial_rts_should_be_applied(flow_control: SerialFlowControl) -> bool {
    !matches!(flow_control, SerialFlowControl::Hardware)
}

fn parity_label(parity: SerialParity) -> &'static str {
    match parity {
        SerialParity::None => "none",
        SerialParity::Odd => "odd",
        SerialParity::Even => "even",
        SerialParity::Mark => "mark",
        SerialParity::Space => "space",
    }
}

fn dtr_action(enabled: bool) -> &'static str {
    if enabled {
        "set DTR"
    } else {
        "clear DTR"
    }
}

fn rts_action(enabled: bool) -> &'static str {
    if enabled {
        "set RTS"
    } else {
        "clear RTS"
    }
}

fn map_io_error_kind(error: &std::io::Error, fallback: SshErrorKind) -> SshErrorKind {
    match error.kind() {
        ErrorKind::InvalidInput => SshErrorKind::Configuration,
        ErrorKind::Unsupported => SshErrorKind::Unsupported,
        _ => fallback,
    }
}

fn open_error(port: &str, error: &std::io::Error) -> SshError {
    SshError::new(
        map_io_error_kind(error, SshErrorKind::Io),
        format!("failed to open serial port `{port}`: {error}"),
    )
}

fn control_line_error(port: &str, action: &str, error: &std::io::Error) -> SshError {
    SshError::new(
        map_io_error_kind(error, SshErrorKind::Io),
        format!("serial port `{port}`: failed to {action}: {error}"),
    )
}

fn newline_sequence(newline: SerialNewline) -> &'static [u8] {
    match newline {
        SerialNewline::Cr => b"\r",
        SerialNewline::Lf => b"\n",
        SerialNewline::CrLf => b"\r\n",
    }
}

/// Converts CR, LF, and CRLF in `input` to `newline`.
///
/// A CRLF pair inside one buffer is one line break. When a buffer ends with a
/// lone CR, `suppress_leading_lf` stays set so an LF at the start of the next
/// buffer is treated as the second half of that same CRLF. Any other byte
/// (including control bytes and ESC sequences) is copied unchanged. An empty
/// input leaves the flag untouched.
fn convert_newlines(
    input: &[u8],
    newline: SerialNewline,
    suppress_leading_lf: &mut bool,
) -> Vec<u8> {
    if input.is_empty() {
        return Vec::new();
    }

    let target = newline_sequence(newline);
    let mut output = Vec::with_capacity(input.len());
    let mut index = 0usize;
    if *suppress_leading_lf && input[0] == b'\n' {
        index = 1;
    }
    *suppress_leading_lf = false;

    let mut last_consumed_was_cr = false;
    while index < input.len() {
        match input[index] {
            b'\r' => {
                index += 1;
                if index < input.len() && input[index] == b'\n' {
                    index += 1;
                    last_consumed_was_cr = false;
                } else {
                    last_consumed_was_cr = true;
                }
                output.extend_from_slice(target);
            }
            b'\n' => {
                index += 1;
                last_consumed_was_cr = false;
                output.extend_from_slice(target);
            }
            byte => {
                index += 1;
                last_consumed_was_cr = false;
                output.push(byte);
            }
        }
    }

    *suppress_leading_lf = last_consumed_was_cr;
    output
}

/// State machine that renders sent bytes as local terminal echo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum EchoMode {
    #[default]
    Normal,
    Escape,
    Csi,
    Ss3,
    EscIntermediate,
    Osc,
    OscEscape,
    StringBody,
    StringEscape,
}

/// Tracks whether input is inside an ESC control sequence so it is not echoed
/// byte by byte (arrow keys and other sequences would otherwise print garbage).
#[derive(Debug, Clone, Default)]
struct LocalEcho {
    mode: EchoMode,
    budget: u16,
    skip_lf_after_cr: bool,
}

impl LocalEcho {
    fn push(&mut self, bytes: &[u8], queue: &mut VecDeque<u8>) {
        for &byte in bytes {
            self.push_byte(byte, queue);
        }
    }

    fn push_byte(&mut self, byte: u8, queue: &mut VecDeque<u8>) {
        match self.mode {
            EchoMode::Normal => self.push_normal(byte, queue),
            EchoMode::Escape => {
                self.skip_lf_after_cr = false;
                match byte {
                    0x1B => {
                        // Another ESC while waiting for a sequence: keep skipping.
                        self.mode = EchoMode::Escape;
                    }
                    0x20..=0x2F => {
                        // Intermediate byte of an nF escape sequence.
                        self.mode = EchoMode::EscIntermediate;
                        self.budget = MAX_CSI_BYTES;
                    }
                    b'[' => {
                        self.mode = EchoMode::Csi;
                        self.budget = MAX_CSI_BYTES;
                    }
                    b'O' => {
                        self.mode = EchoMode::Ss3;
                        self.budget = MAX_CSI_BYTES;
                    }
                    b']' => {
                        self.mode = EchoMode::Osc;
                        self.budget = MAX_OSC_BYTES;
                    }
                    b'P' | b'X' | b'^' | b'_' => {
                        // DCS, SOS, PM, and APC strings end with ST (`ESC \`).
                        self.mode = EchoMode::StringBody;
                        self.budget = MAX_OSC_BYTES;
                    }
                    _ => {
                        // Complete two-byte escape sequence (0x30..=0x7E), or
                        // any other unexpected byte: resume normal echo.
                        self.mode = EchoMode::Normal;
                        self.budget = 0;
                    }
                }
            }
            EchoMode::Csi | EchoMode::Ss3 => {
                if byte == 0x1B {
                    // A new ESC aborts or restarts the current sequence.
                    self.mode = EchoMode::Escape;
                    self.budget = 0;
                } else if (0x40..=0x7E).contains(&byte) {
                    // Final byte of the sequence.
                    self.mode = EchoMode::Normal;
                    self.budget = 0;
                } else if self.budget == 0 {
                    // Malformed/oversized sequence: resume normal echo.
                    self.mode = EchoMode::Normal;
                } else {
                    self.budget -= 1;
                    if self.budget == 0 {
                        self.mode = EchoMode::Normal;
                    }
                }
            }
            EchoMode::EscIntermediate => {
                if byte == 0x1B {
                    self.mode = EchoMode::Escape;
                    self.budget = 0;
                } else if (0x30..=0x7E).contains(&byte) {
                    // Final byte of an nF escape sequence.
                    self.mode = EchoMode::Normal;
                    self.budget = 0;
                } else if self.budget == 0 {
                    self.mode = EchoMode::Normal;
                } else {
                    self.budget -= 1;
                    if self.budget == 0 {
                        self.mode = EchoMode::Normal;
                    }
                }
            }
            EchoMode::Osc => {
                if byte == 0x07 {
                    self.mode = EchoMode::Normal;
                    self.budget = 0;
                } else if byte == 0x1B {
                    self.mode = EchoMode::OscEscape;
                } else if self.budget == 0 {
                    self.mode = EchoMode::Normal;
                } else {
                    self.budget -= 1;
                    if self.budget == 0 {
                        self.mode = EchoMode::Normal;
                    }
                }
            }
            EchoMode::OscEscape => {
                if byte == b'\\' || byte == 0x07 {
                    self.mode = EchoMode::Normal;
                    self.budget = 0;
                } else if byte == 0x1B {
                    self.mode = EchoMode::OscEscape;
                } else if self.budget == 0 {
                    self.mode = EchoMode::Normal;
                } else {
                    self.mode = EchoMode::Osc;
                    self.budget -= 1;
                }
            }
            EchoMode::StringBody => {
                if byte == 0x1B {
                    self.mode = EchoMode::StringEscape;
                } else if self.budget == 0 {
                    self.mode = EchoMode::Normal;
                } else {
                    self.budget -= 1;
                    if self.budget == 0 {
                        self.mode = EchoMode::Normal;
                    }
                }
            }
            EchoMode::StringEscape => {
                if byte == b'\\' {
                    self.mode = EchoMode::Normal;
                    self.budget = 0;
                } else if byte == 0x1B {
                    self.mode = EchoMode::StringEscape;
                } else if self.budget == 0 {
                    self.mode = EchoMode::Normal;
                } else {
                    self.mode = EchoMode::StringBody;
                    self.budget -= 1;
                    if self.budget == 0 {
                        self.mode = EchoMode::Normal;
                    }
                }
            }
        }
    }

    fn push_normal(&mut self, byte: u8, queue: &mut VecDeque<u8>) {
        match byte {
            b'\r' => {
                self.skip_lf_after_cr = true;
                push_all_bounded(queue, b"\r\n");
            }
            b'\n' => {
                if self.skip_lf_after_cr {
                    // The LF half of a CRLF pair that already echoed a newline.
                    self.skip_lf_after_cr = false;
                } else {
                    push_all_bounded(queue, b"\r\n");
                }
            }
            0x08 | 0x7F => {
                // Backspace and DEL: erase the character on the local view.
                self.skip_lf_after_cr = false;
                push_all_bounded(queue, b"\x08 \x08");
            }
            0x1B => {
                self.skip_lf_after_cr = false;
                self.mode = EchoMode::Escape;
                self.budget = 0;
            }
            other => {
                // Printable ASCII, high bytes, TAB, and other non-escape
                // control bytes echo unchanged.
                self.skip_lf_after_cr = false;
                push_all_bounded(queue, &[other]);
            }
        }
    }
}

/// Appends `bytes` to the echo queue only if the whole slice fits, so a bounded
/// queue never ends with a torn multi-byte echo sequence. New echo is dropped
/// when the queue is full.
fn push_all_bounded(queue: &mut VecDeque<u8>, bytes: &[u8]) {
    if queue.len() + bytes.len() <= MAX_LOCAL_ECHO_BYTES {
        queue.extend(bytes.iter().copied());
    }
}

/// Injects sent bytes into the local echo queue only when local echo is enabled.
fn append_local_echo(enabled: bool, echo: &mut LocalEcho, queue: &mut VecDeque<u8>, bytes: &[u8]) {
    if enabled {
        echo.push(bytes, queue);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config_with_port(port: &str) -> SerialConfig {
        SerialConfig {
            port: port.to_string(),
            ..SerialConfig::default()
        }
    }

    #[test]
    fn default_config_and_enums_match_documented_values() {
        assert_eq!(
            SerialConfig::default(),
            SerialConfig {
                port: String::new(),
                baud_rate: 115_200,
                data_bits: 8,
                parity: SerialParity::None,
                stop_bits: SerialStopBits::One,
                flow_control: SerialFlowControl::None,
                newline: SerialNewline::Cr,
                local_echo: false,
                dtr: true,
                rts: true,
            }
        );
        assert_eq!(SerialParity::default(), SerialParity::None);
        assert_eq!(SerialStopBits::default(), SerialStopBits::One);
        assert_eq!(SerialFlowControl::default(), SerialFlowControl::None);
        assert_eq!(SerialNewline::default(), SerialNewline::Cr);
    }

    #[test]
    fn open_rejects_empty_port_before_touching_a_device() {
        for port in ["", " ", "\t\r\n"] {
            let error = SerialSession::open(&config_with_port(port))
                .expect_err("an empty serial port must be rejected");
            assert_eq!(error.kind, SshErrorKind::Configuration);
            assert!(
                error.message.contains("must not be empty"),
                "message: {}",
                error.message
            );
        }
    }

    #[test]
    fn open_rejects_zero_baud_before_touching_a_device() {
        let config = SerialConfig {
            baud_rate: 0,
            ..config_with_port("COM3")
        };
        let error = SerialSession::open(&config).expect_err("baud rate 0 must be rejected");
        assert_eq!(error.kind, SshErrorKind::Configuration);
        assert!(
            error.message.contains("`COM3`"),
            "message: {}",
            error.message
        );
        assert!(
            error.message.contains("baud rate must be greater than 0"),
            "message: {}",
            error.message
        );
    }

    #[test]
    fn open_rejects_invalid_data_bits_before_touching_a_device() {
        for data_bits in [0u8, 4, 9, 16, 255] {
            let config = SerialConfig {
                data_bits,
                ..config_with_port("COM_TEST")
            };
            let error =
                SerialSession::open(&config).expect_err("out-of-range data bits must be rejected");
            assert_eq!(error.kind, SshErrorKind::Configuration);
            assert!(
                error.message.contains("`COM_TEST`"),
                "message: {}",
                error.message
            );
            assert!(
                error.message.contains("data bits"),
                "message: {}",
                error.message
            );
        }
    }

    #[test]
    fn open_rejects_mark_and_space_parity_before_touching_a_device() {
        for parity in [SerialParity::Mark, SerialParity::Space] {
            let config = SerialConfig {
                parity,
                ..config_with_port("COM_TEST")
            };
            let error = SerialSession::open(&config)
                .expect_err("mark/space parity is unsupported by serial2");
            assert_eq!(error.kind, SshErrorKind::Unsupported);
            assert!(
                error.message.contains("`COM_TEST`"),
                "message: {}",
                error.message
            );
            assert!(
                error.message.contains(parity_label(parity)),
                "message: {}",
                error.message
            );
        }
    }

    #[test]
    fn open_rejects_five_data_bits_with_two_stop_bits() {
        let config = SerialConfig {
            data_bits: 5,
            stop_bits: SerialStopBits::Two,
            ..config_with_port("COM_TEST")
        };
        let error = SerialSession::open(&config)
            .expect_err("5 data bits with two stop bits is unsupported");
        assert_eq!(error.kind, SshErrorKind::Unsupported);
        assert!(
            error.message.contains("`COM_TEST`"),
            "message: {}",
            error.message
        );
        assert!(
            error.message.contains("5 data bits"),
            "message: {}",
            error.message
        );
    }

    #[test]
    fn validate_accepts_all_supported_combinations() {
        for data_bits in 5..=8 {
            for stop_bits in [SerialStopBits::One, SerialStopBits::Two] {
                if data_bits == 5 && stop_bits == SerialStopBits::Two {
                    continue;
                }
                for parity in [SerialParity::None, SerialParity::Odd, SerialParity::Even] {
                    for flow_control in [
                        SerialFlowControl::None,
                        SerialFlowControl::Software,
                        SerialFlowControl::Hardware,
                    ] {
                        for newline in [SerialNewline::Cr, SerialNewline::Lf, SerialNewline::CrLf] {
                            let config = SerialConfig {
                                port: "COM_TEST".to_string(),
                                baud_rate: 115_200,
                                data_bits,
                                parity,
                                stop_bits,
                                flow_control,
                                newline,
                                local_echo: true,
                                dtr: false,
                                rts: false,
                            };
                            assert!(
                                validate_config(&config).is_ok(),
                                "expected valid: {config:?}"
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn enum_mappings_match_serial2() {
        assert_eq!(map_char_size(5), Some(CharSize::Bits5));
        assert_eq!(map_char_size(6), Some(CharSize::Bits6));
        assert_eq!(map_char_size(7), Some(CharSize::Bits7));
        assert_eq!(map_char_size(8), Some(CharSize::Bits8));
        for data_bits in [0u8, 1, 4, 9, 10, 255] {
            assert_eq!(map_char_size(data_bits), None);
        }

        assert_eq!(map_stop_bits(SerialStopBits::One), StopBits::One);
        assert_eq!(map_stop_bits(SerialStopBits::Two), StopBits::Two);

        assert_eq!(map_parity(SerialParity::None), Some(Parity::None));
        assert_eq!(map_parity(SerialParity::Odd), Some(Parity::Odd));
        assert_eq!(map_parity(SerialParity::Even), Some(Parity::Even));
        assert_eq!(map_parity(SerialParity::Mark), None);
        assert_eq!(map_parity(SerialParity::Space), None);

        assert_eq!(map_flow_control(SerialFlowControl::None), FlowControl::None);
        assert_eq!(
            map_flow_control(SerialFlowControl::Software),
            FlowControl::XonXoff
        );
        assert_eq!(
            map_flow_control(SerialFlowControl::Hardware),
            FlowControl::RtsCts
        );
    }

    #[test]
    fn newline_conversion_maps_cr_lf_and_crlf_to_the_configured_sequence() {
        let mut suppressed = false;
        assert_eq!(
            convert_newlines(b"a\nb\r\nc\rd\r", SerialNewline::Cr, &mut suppressed),
            b"a\rb\rc\rd\r"
        );
        assert!(
            suppressed,
            "a trailing CR must suppress the next leading LF"
        );

        let mut suppressed = false;
        assert_eq!(
            convert_newlines(b"a\r\nb\rc\n", SerialNewline::Lf, &mut suppressed),
            b"a\nb\nc\n"
        );
        assert!(!suppressed);

        let mut suppressed = false;
        assert_eq!(
            convert_newlines(b"a\nb\r\nc\rd", SerialNewline::CrLf, &mut suppressed),
            b"a\r\nb\r\nc\r\nd"
        );
        assert!(!suppressed);
    }

    #[test]
    fn newline_conversion_does_not_process_crlf_twice() {
        for (newline, expected) in [
            (SerialNewline::Cr, &b"\r"[..]),
            (SerialNewline::Lf, &b"\n"[..]),
            (SerialNewline::CrLf, &b"\r\n"[..]),
        ] {
            let mut suppressed = false;
            assert_eq!(
                convert_newlines(b"\r\n", newline, &mut suppressed),
                expected
            );
            assert!(!suppressed);
        }
    }

    #[test]
    fn newline_conversion_handles_crlf_split_across_calls() {
        let mut suppressed = false;
        assert_eq!(
            convert_newlines(b"a\r", SerialNewline::CrLf, &mut suppressed),
            b"a\r\n"
        );
        assert!(suppressed);
        assert_eq!(
            convert_newlines(b"\nb", SerialNewline::CrLf, &mut suppressed),
            b"b"
        );
        assert!(!suppressed);

        assert_eq!(
            convert_newlines(b"c\r", SerialNewline::Lf, &mut suppressed),
            b"c\n"
        );
        assert!(suppressed);
        assert_eq!(
            convert_newlines(b"\n", SerialNewline::Lf, &mut suppressed),
            Vec::<u8>::new()
        );
        assert!(!suppressed);

        assert_eq!(
            convert_newlines(b"\r", SerialNewline::Cr, &mut suppressed),
            b"\r"
        );
        assert!(suppressed);
        assert_eq!(
            convert_newlines(b"\n", SerialNewline::Cr, &mut suppressed),
            Vec::<u8>::new()
        );
        assert!(!suppressed);
    }

    #[test]
    fn newline_conversion_does_not_suppress_lf_after_a_complete_crlf() {
        let mut suppressed = false;
        assert_eq!(
            convert_newlines(b"d\r\n", SerialNewline::CrLf, &mut suppressed),
            b"d\r\n"
        );
        assert!(!suppressed);
        assert_eq!(
            convert_newlines(b"\n", SerialNewline::CrLf, &mut suppressed),
            b"\r\n"
        );
        assert!(!suppressed);
    }

    #[test]
    fn newline_conversion_clears_split_state_on_a_non_lf_byte() {
        let mut suppressed = false;
        assert_eq!(
            convert_newlines(b"\r", SerialNewline::CrLf, &mut suppressed),
            b"\r\n"
        );
        assert!(suppressed);
        assert_eq!(
            convert_newlines(b"x\n", SerialNewline::CrLf, &mut suppressed),
            b"x\r\n"
        );
        assert!(!suppressed);
    }

    #[test]
    fn newline_conversion_empty_input_keeps_state() {
        let mut suppressed = true;
        assert_eq!(
            convert_newlines(b"", SerialNewline::CrLf, &mut suppressed),
            Vec::<u8>::new()
        );
        assert!(suppressed);
    }

    #[test]
    fn newline_conversion_preserves_controls_and_escape_sequences() {
        let input = b"\x1b[A\x1bOA\x03\x08abc\x7f\xff";
        for newline in [SerialNewline::Cr, SerialNewline::Lf, SerialNewline::CrLf] {
            let mut suppressed = false;
            assert_eq!(convert_newlines(input, newline, &mut suppressed), input);
            assert!(!suppressed);
        }
    }

    fn raw_write_test_session(
        connected: bool,
        reason: Option<&str>,
        suppress_leading_lf: bool,
    ) -> SerialSession {
        SerialSession {
            config: config_with_port("COM_TEST"),
            port: None,
            connected,
            dtr: true,
            rts: true,
            disconnect_reason: reason.map(str::to_owned),
            echo_queue: VecDeque::new(),
            local_echo: LocalEcho::default(),
            suppress_leading_lf,
        }
    }

    #[test]
    fn raw_write_rejects_a_disconnected_session_with_its_reason() {
        let reason = "serial port `COM_TEST` disconnected: test unplug";
        let mut session = raw_write_test_session(false, Some(reason), true);
        // Trait callers (the Host) and the inherent API must agree.
        let error = ShellSession::write_raw_input(&mut session, b"\r\nA")
            .expect_err("a disconnected serial session must reject raw writes");
        assert_eq!(error.kind, SshErrorKind::Channel);
        assert_eq!(error.message, reason);
        assert!(!session.connected);
        assert!(session.port.is_none());
        assert!(
            session.suppress_leading_lf,
            "raw writes must not touch newline state"
        );
        assert!(session.echo_queue.is_empty());

        let error = session
            .write_raw_input(b"\n")
            .expect_err("the inherent raw write must reject the same state");
        assert_eq!(error.kind, SshErrorKind::Channel);
        assert_eq!(error.message, reason);
        assert!(session.suppress_leading_lf);
        assert!(session.echo_queue.is_empty());
    }

    #[test]
    fn raw_write_empty_bytes_is_a_noop_and_keeps_state() {
        let reason = "serial port `COM_TEST` disconnected: test unplug";
        let mut session = raw_write_test_session(false, Some(reason), true);
        assert!(SerialSession::write_raw_input(&mut session, b"").is_ok());
        assert!(!session.connected);
        assert!(session.port.is_none());
        assert_eq!(session.disconnect_reason.as_deref(), Some(reason));
        assert!(session.suppress_leading_lf);
        assert!(session.echo_queue.is_empty());
        assert_eq!(session.local_echo.mode, EchoMode::Normal);
        assert_eq!(session.local_echo.budget, 0);
        assert!(!session.local_echo.skip_lf_after_cr);
    }

    #[test]
    fn raw_write_rejects_a_missing_port_even_with_the_connected_flag_set() {
        let mut session = raw_write_test_session(true, None, false);
        let error = session
            .write_raw_input(b"A")
            .expect_err("a missing port must be treated as disconnected");
        assert_eq!(error.kind, SshErrorKind::Channel);
        assert_eq!(error.message, "serial port `COM_TEST` is disconnected");
        assert!(
            session.connected,
            "the pre-write disconnected check does not mutate state"
        );
        assert!(session.port.is_none());
        assert!(session.echo_queue.is_empty());
    }

    #[test]
    fn local_echo_is_not_part_of_polled_device_output() {
        // Connected flag set but no port: `poll_output` is a harmless empty
        // read, while the local echo queue stays a separate display channel.
        let mut session = raw_write_test_session(true, None, false);
        session.echo_queue.extend(b"typed");
        let polled = ShellSession::poll_output(&mut session).expect("empty device poll");
        assert!(
            polled.is_empty(),
            "local echo must never be returned as received device data"
        );
        assert_eq!(
            ShellSession::take_local_echo(&mut session),
            b"typed".to_vec()
        );
        assert!(ShellSession::take_local_echo(&mut session).is_empty());
        assert!(session.echo_queue.is_empty());
    }

    #[test]
    fn disconnected_serial_poll_returns_empty_and_exposes_the_reason() {
        // Once a read failure was reported, polling never replays payload or a
        // deferred error; callers watch `is_connected` / `disconnect_reason`.
        let reason = "serial port `COM_TEST` read failed: simulated unplug";
        let mut session = raw_write_test_session(false, Some(reason), false);
        let polled = ShellSession::poll_output(&mut session).expect("disconnected poll");
        assert!(polled.is_empty());
        assert!(!ShellSession::is_connected(&session));
        assert_eq!(
            ShellSession::disconnect_reason(&session).as_deref(),
            Some(reason)
        );
    }

    #[test]
    fn initial_rts_is_skipped_only_for_hardware_flow_control() {
        assert!(initial_rts_should_be_applied(SerialFlowControl::None));
        assert!(initial_rts_should_be_applied(SerialFlowControl::Software));
        assert!(
            !initial_rts_should_be_applied(SerialFlowControl::Hardware),
            "RTS/CTS flow control owns RTS; forcing the initial level conflicts"
        );
    }

    fn echoed(bytes: &[u8]) -> Vec<u8> {
        let mut echo = LocalEcho::default();
        let mut queue = VecDeque::new();
        echo.push(bytes, &mut queue);
        queue.into_iter().collect()
    }

    #[test]
    fn echo_prints_printable_ascii_and_high_bytes() {
        assert_eq!(echoed(b"aZ09~ !\x80\xa0\xff"), b"aZ09~ !\x80\xa0\xff");
    }

    #[test]
    fn echo_disabled_injects_nothing_and_keeps_state() {
        let mut echo = LocalEcho::default();
        let mut queue = VecDeque::new();
        append_local_echo(false, &mut echo, &mut queue, b"abc\r\x1b[A");
        assert!(queue.is_empty());
        append_local_echo(true, &mut echo, &mut queue, b"X");
        assert_eq!(queue.into_iter().collect::<Vec<u8>>(), b"X");
    }

    #[test]
    fn echo_normalizes_newlines_to_crlf_once() {
        assert_eq!(echoed(b"a\r\nb\nc\rd"), b"a\r\nb\r\nc\r\nd".to_vec());
    }

    #[test]
    fn echo_pairs_crlf_split_across_pushes() {
        let mut echo = LocalEcho::default();
        let mut queue = VecDeque::new();
        echo.push(b"a\r", &mut queue);
        echo.push(b"\nb", &mut queue);
        assert_eq!(queue.into_iter().collect::<Vec<u8>>(), b"a\r\nb");
    }

    #[test]
    fn echo_backspace_and_del_enqueue_erase_sequence() {
        assert_eq!(echoed(b"ab\x08\x7f"), b"ab\x08 \x08\x08 \x08".to_vec());
    }

    #[test]
    fn echo_skips_csi_arrow_sequences() {
        assert_eq!(echoed(b"a\x1b[Ab\x1b[1;5Cc"), b"abc".to_vec());
    }

    #[test]
    fn echo_skips_csi_sequence_split_across_pushes() {
        let mut echo = LocalEcho::default();
        let mut queue = VecDeque::new();
        echo.push(b"a\x1b[", &mut queue);
        echo.push(b"A", &mut queue);
        echo.push(b"b", &mut queue);
        assert_eq!(queue.into_iter().collect::<Vec<u8>>(), b"ab");
    }

    #[test]
    fn echo_skips_ss3_alt_and_osc_sequences() {
        let mut echo = LocalEcho::default();
        let mut queue = VecDeque::new();
        echo.push(b"a\x1bOA\x1bx\x1b]0;title\x07b", &mut queue);
        echo.push(b"\x1b]0;title\x1b\\c", &mut queue);
        assert_eq!(queue.into_iter().collect::<Vec<u8>>(), b"abc");
    }

    #[test]
    fn echo_skips_intermediate_and_string_escape_sequences() {
        let mut echo = LocalEcho::default();
        let mut queue = VecDeque::new();
        echo.push(b"a\x1b(Bb\x1bPq0;data\x1b\\c\x1b^priv\x1b\\d", &mut queue);
        echo.push(b"\x1b_x\x1b\\e\x1b  Ff", &mut queue);
        assert_eq!(queue.into_iter().collect::<Vec<u8>>(), b"abcdef");
    }

    #[test]
    fn echo_expands_del_and_keeps_other_bytes_raw() {
        assert_eq!(
            echoed(b"a\t\x00\x03\x7fb"),
            b"a\t\x00\x03\x08 \x08b".to_vec()
        );
    }

    #[test]
    fn echo_queue_is_bounded_and_drops_new_echo_when_full() {
        let mut echo = LocalEcho::default();
        let mut queue = VecDeque::new();
        let input = [b'x'; MAX_LOCAL_ECHO_BYTES + 32];
        echo.push(&input, &mut queue);
        assert_eq!(queue.len(), MAX_LOCAL_ECHO_BYTES);
        assert!(queue.iter().all(|byte| *byte == b'x'));

        echo.push(b"\r\n\x08", &mut queue);
        assert_eq!(queue.len(), MAX_LOCAL_ECHO_BYTES);
        assert!(queue.iter().all(|byte| *byte == b'x'));

        queue.clear();
        echo.push(b"ok", &mut queue);
        assert_eq!(queue.into_iter().collect::<Vec<u8>>(), b"ok");
    }

    #[test]
    fn open_missing_port_reports_the_port_and_os_error() {
        #[cfg(windows)]
        let port = format!("COM_YSHELL_MISSING_{}", std::process::id());
        #[cfg(not(windows))]
        let port = format!("/dev/yshell-missing-port-{}", std::process::id());

        let error = SerialSession::open(&config_with_port(&port))
            .expect_err("opening a missing serial port must fail");
        assert_eq!(error.kind, SshErrorKind::Io);
        assert!(
            error.message.contains(&port),
            "message should name the port: {}",
            error.message
        );
        assert!(
            error.message.contains("failed to open serial port"),
            "message: {}",
            error.message
        );
    }

    #[test]
    fn available_ports_is_sorted_unique_and_does_not_require_hardware() {
        match available_ports() {
            Ok(ports) => {
                assert!(
                    ports.windows(2).all(|pair| pair[0] < pair[1]),
                    "ports must be sorted and unique: {ports:?}"
                );
                assert!(ports.iter().all(|name| !name.is_empty()));
            }
            Err(error) => {
                assert!(matches!(
                    error.kind,
                    SshErrorKind::Io | SshErrorKind::Unsupported
                ));
                assert!(
                    error.message.contains("failed to list serial ports"),
                    "message: {}",
                    error.message
                );
            }
        }
    }
}
