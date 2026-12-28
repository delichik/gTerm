//! NDJSON wire protocol between the Host and plugin processes.
//!
//! Each line is one [`PluginMessage`] serialized as JSON, tagged by the `type`
//! field in `snake_case` (`hello`, `welcome`, `request`, `response`, `cancel`,
//! `refuse`). A line must not exceed [`MAX_FRAME_BYTES`] bytes.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::ui::decoded_base64_len;

/// Wire protocol version spoken by Host and plugins.
pub const PROTOCOL_VERSION: u32 = 1;

/// Maximum size of one NDJSON line (excluding the trailing newline).
pub const MAX_FRAME_BYTES: usize = 8 * 1024 * 1024;

/// Host -> plugin: pick a session to connect to. Params are `null`; the result
/// is a [`SessionChoice`].
pub const METHOD_SESSION_CHOOSE: &str = "session.choose";
/// Host -> plugin: resolve a chosen session into connection details. Params are
/// a [`ResolveSessionRequest`]; the result is a [`ProvidedConnection`].
pub const METHOD_SESSION_RESOLVE: &str = "session.resolve";
/// Host -> plugin: list signing keys. Params are `null`; the result is a
/// `Vec<SignerKeyInfo>`.
pub const METHOD_KEY_LIST: &str = "key.list";
/// Host -> plugin: sign data with a key. Params are a [`SignRequest`]; the
/// result is a [`SignResponse`].
pub const METHOD_KEY_SIGN: &str = "key.sign";
/// Host -> plugin: open a proxy tunnel. Params are a [`ProxyOpenRequest`]; the
/// result is a [`ProxyEndpoint`].
pub const METHOD_PROXY_OPEN: &str = "proxy.open";
/// Host -> plugin: close a proxy tunnel previously opened with the same
/// `request_id`. Params are a [`ProxyCloseRequest`]; the result is `null`.
pub const METHOD_PROXY_CLOSE: &str = "proxy.close";
/// Host -> plugin: list panel contributions. Params are `null`; the result is a
/// `Vec<PanelContribution>`.
pub const METHOD_PANEL_DESCRIBE: &str = "panel.describe";
/// Host -> plugin: open a panel. Params are a [`PanelOpenRequest`]; the result
/// is a [`crate::ui::UiPrompt`].
pub const METHOD_PANEL_OPEN: &str = "panel.open";
/// Host -> plugin: deliver a panel action. Params are a
/// [`PanelActionRequest`]; the result is a [`crate::ui::UiPrompt`].
pub const METHOD_PANEL_ACTION: &str = "panel.action";
/// Generic UI request: params are a [`crate::ui::UiPrompt`]; the result is a
/// [`crate::ui::UiAnswer`].
pub const METHOD_UI_REQUEST: &str = "ui.request";

/// Session protocol: SSH.
pub const SESSION_PROTOCOL_SSH: &str = "ssh";
/// Session protocol: Telnet.
pub const SESSION_PROTOCOL_TELNET: &str = "telnet";
/// Session protocol: serial port.
pub const SESSION_PROTOCOL_SERIAL: &str = "serial";
/// Every session protocol accepted by `session.choose` and `session.resolve`.
pub const SESSION_PROTOCOLS: [&str; 3] = [
    SESSION_PROTOCOL_SSH,
    SESSION_PROTOCOL_TELNET,
    SESSION_PROTOCOL_SERIAL,
];

/// Telnet local echo: follow negotiation or the remote server (`auto`).
pub const TELNET_LOCAL_ECHO_AUTO: &str = "auto";
/// Telnet local echo: always echo locally (`force_local`).
pub const TELNET_LOCAL_ECHO_FORCE_LOCAL: &str = "force_local";
/// Telnet local echo: never echo locally (`disabled`).
pub const TELNET_LOCAL_ECHO_DISABLED: &str = "disabled";

/// Serial parity: none.
pub const SERIAL_PARITY_NONE: &str = "none";
/// Serial parity: odd.
pub const SERIAL_PARITY_ODD: &str = "odd";
/// Serial parity: even.
pub const SERIAL_PARITY_EVEN: &str = "even";

/// Serial stop bits: one.
pub const SERIAL_STOP_BITS_ONE: &str = "one";
/// Serial stop bits: two.
pub const SERIAL_STOP_BITS_TWO: &str = "two";

/// Serial flow control: none.
pub const SERIAL_FLOW_CONTROL_NONE: &str = "none";
/// Serial flow control: XON/XOFF software flow control.
pub const SERIAL_FLOW_CONTROL_SOFTWARE: &str = "software";
/// Serial flow control: RTS/CTS hardware flow control.
pub const SERIAL_FLOW_CONTROL_HARDWARE: &str = "hardware";

/// Serial newline: carriage return (`\r`).
pub const SERIAL_NEWLINE_CR: &str = "cr";
/// Serial newline: line feed (`\n`).
pub const SERIAL_NEWLINE_LF: &str = "lf";
/// Serial newline: carriage return followed by line feed (`\r\n`).
pub const SERIAL_NEWLINE_CR_LF: &str = "cr_lf";

/// The only signing algorithm accepted by protocol version 1.
pub const SIGN_ALGORITHM_SSH_ED25519: &str = "ssh-ed25519";
/// Every signing algorithm accepted by protocol version 1.
pub const SIGN_ALGORITHMS: [&str; 1] = [SIGN_ALGORITHM_SSH_ED25519];

/// Proxy protocol: SOCKS5.
pub const PROXY_PROTOCOL_SOCKS5: &str = "socks5";
/// Proxy protocol: HTTP CONNECT.
pub const PROXY_PROTOCOL_HTTP_CONNECT: &str = "http_connect";
/// Every proxy protocol accepted by protocol version 1.
pub const PROXY_PROTOCOLS: [&str; 2] = [PROXY_PROTOCOL_SOCKS5, PROXY_PROTOCOL_HTTP_CONNECT];

/// Standard error codes a plugin may return in [`WireError::code`].
pub const ERROR_CODE_INVALID_REQUEST: &str = "invalid_request";
/// `params` did not match the method contract.
pub const ERROR_CODE_INVALID_PARAMS: &str = "invalid_params";
/// The method is not implemented by this plugin.
pub const ERROR_CODE_UNSUPPORTED_METHOD: &str = "unsupported_method";
/// The plugin received a capability it was not granted.
pub const ERROR_CODE_PERMISSION_DENIED: &str = "permission_denied";
/// The user cancelled the operation.
pub const ERROR_CODE_CANCELLED: &str = "cancelled";
/// Unexpected plugin-side failure.
pub const ERROR_CODE_INTERNAL: &str = "internal";

/// One NDJSON frame.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum PluginMessage {
    /// Plugin -> Host handshake: protocol version, plugin id, and launch token.
    Hello {
        protocol: u32,
        plugin_id: String,
        token: String,
    },
    /// Host -> plugin handshake acknowledgement.
    Welcome { protocol: u32, plugin_id: String },
    /// Request in either direction. `id` correlates the matching `response` and
    /// `cancel` frames.
    Request {
        id: u64,
        method: String,
        #[serde(default)]
        params: Value,
    },
    /// Response to a request with the same `id`. Exactly one of `result` and
    /// `error` is meaningful: `ok` selects which.
    Response {
        id: u64,
        ok: bool,
        #[serde(default)]
        result: Value,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        error: Option<WireError>,
    },
    /// Cancel an in-flight request with the same `id`.
    Cancel { id: u64 },
    /// Refuse the connection or a handshake step.
    Refuse { reason: String },
}

/// Error payload carried by a failed [`PluginMessage::Response`].
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct WireError {
    /// Stable machine-readable error code, such as [`ERROR_CODE_INVALID_PARAMS`].
    pub code: String,
    /// Human-readable explanation.
    pub message: String,
}

/// Returns whether `protocol` is `ssh`, `telnet`, or `serial`.
#[must_use]
pub fn is_session_protocol(protocol: &str) -> bool {
    SESSION_PROTOCOLS.contains(&protocol)
}

/// Returns whether `local_echo` is `auto`, `force_local`, or `disabled`.
#[must_use]
pub fn is_telnet_local_echo(local_echo: &str) -> bool {
    matches!(
        local_echo,
        TELNET_LOCAL_ECHO_AUTO | TELNET_LOCAL_ECHO_FORCE_LOCAL | TELNET_LOCAL_ECHO_DISABLED
    )
}

/// Returns whether `parity` is supported by the serial transport (`none`, `odd`,
/// or `even`).
#[must_use]
pub fn is_serial_parity(parity: &str) -> bool {
    matches!(
        parity,
        SERIAL_PARITY_NONE | SERIAL_PARITY_ODD | SERIAL_PARITY_EVEN
    )
}

/// Returns whether `stop_bits` is `one` or `two`.
#[must_use]
pub fn is_serial_stop_bits(stop_bits: &str) -> bool {
    matches!(stop_bits, SERIAL_STOP_BITS_ONE | SERIAL_STOP_BITS_TWO)
}

/// Returns whether `flow_control` is `none`, `software`, or `hardware`.
#[must_use]
pub fn is_serial_flow_control(flow_control: &str) -> bool {
    matches!(
        flow_control,
        SERIAL_FLOW_CONTROL_NONE | SERIAL_FLOW_CONTROL_SOFTWARE | SERIAL_FLOW_CONTROL_HARDWARE
    )
}

/// Returns whether `newline` is `cr`, `lf`, or `cr_lf`.
#[must_use]
pub fn is_serial_newline(newline: &str) -> bool {
    matches!(
        newline,
        SERIAL_NEWLINE_CR | SERIAL_NEWLINE_LF | SERIAL_NEWLINE_CR_LF
    )
}

/// Returns whether `algorithm` is accepted for `key.sign`.
#[must_use]
pub fn is_supported_sign_algorithm(algorithm: &str) -> bool {
    SIGN_ALGORITHMS.contains(&algorithm)
}

/// Returns whether `protocol` is accepted for a proxy endpoint.
#[must_use]
pub fn is_supported_proxy_protocol(protocol: &str) -> bool {
    PROXY_PROTOCOLS.contains(&protocol)
}

/// Result of `session.choose`: the session the plugin wants to connect.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SessionChoice {
    /// One of `ssh`, `telnet`, or `serial`.
    pub protocol: String,
    /// Human-readable session title.
    pub title: String,
    /// Opaque plugin-defined selection token passed back to `session.resolve`.
    pub selection: String,
}

impl SessionChoice {
    /// Validates the protocol name, title, and selection token.
    pub fn validate_basic(&self) -> Result<(), String> {
        if !is_session_protocol(&self.protocol) {
            return Err(format!(
                "session protocol '{}' must be ssh, telnet, or serial",
                self.protocol
            ));
        }
        if self.title.trim().is_empty() {
            return Err("session title must not be empty".to_owned());
        }
        if self.selection.is_empty() {
            return Err("session selection must not be empty".to_owned());
        }
        Ok(())
    }
}

/// Params of `session.resolve`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ResolveSessionRequest {
    /// Opaque selection token previously returned by `session.choose`.
    pub selection: String,
    /// Session protocol of the selection (`ssh`, `telnet`, or `serial`).
    pub protocol: String,
}

impl ResolveSessionRequest {
    /// Validates the protocol name and selection token.
    pub fn validate_basic(&self) -> Result<(), String> {
        if !is_session_protocol(&self.protocol) {
            return Err(format!(
                "session protocol '{}' must be ssh, telnet, or serial",
                self.protocol
            ));
        }
        if self.selection.is_empty() {
            return Err("session selection must not be empty".to_owned());
        }
        Ok(())
    }
}

/// Connection details returned by `session.resolve`.
///
/// Serialized with `"protocol"` as the tag (`ssh`, `telnet`, or `serial`).
/// Serial option names and snake_case values match `yshell_config::SerialProfile`
/// and `TelnetLocalEcho`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "protocol", rename_all = "snake_case")]
pub enum ProvidedConnection {
    /// Plain SSH connection.
    Ssh {
        host: String,
        #[serde(default = "default_ssh_port")]
        port: u16,
        #[serde(default)]
        username: String,
        #[serde(default)]
        password: String,
    },
    /// Plain Telnet connection.
    Telnet {
        host: String,
        #[serde(default = "default_telnet_port")]
        port: u16,
        #[serde(default = "default_telnet_local_echo")]
        local_echo: String,
    },
    /// Local serial-port connection using the `SerialProfile` vocabulary.
    Serial {
        port: String,
        #[serde(default = "default_serial_baud_rate")]
        baud_rate: u32,
        #[serde(default = "default_serial_data_bits")]
        data_bits: u8,
        #[serde(default = "default_serial_parity")]
        parity: String,
        #[serde(default = "default_serial_stop_bits")]
        stop_bits: String,
        #[serde(default = "default_serial_flow_control")]
        flow_control: String,
        #[serde(default)]
        local_echo: bool,
        #[serde(default = "default_serial_newline")]
        newline: String,
        #[serde(default = "default_true")]
        dtr: bool,
        #[serde(default = "default_true")]
        rts: bool,
        #[serde(default)]
        hex_display: bool,
        #[serde(default = "default_serial_newline")]
        hex_send_newline: String,
    },
}

impl ProvidedConnection {
    /// Returns the serialized `protocol` tag (`ssh`, `telnet`, or `serial`).
    #[must_use]
    pub fn protocol(&self) -> &'static str {
        match self {
            Self::Ssh { .. } => SESSION_PROTOCOL_SSH,
            Self::Telnet { .. } => SESSION_PROTOCOL_TELNET,
            Self::Serial { .. } => SESSION_PROTOCOL_SERIAL,
        }
    }

    /// Validates required fields, ports, enum strings, and serial parameters.
    pub fn validate_basic(&self) -> Result<(), String> {
        match self {
            Self::Ssh {
                host,
                port,
                username,
                password: _,
            } => {
                validate_host("ssh host", host)?;
                validate_port("ssh port", *port)?;
                if username.trim().is_empty() {
                    return Err("ssh username must not be empty".to_owned());
                }
                Ok(())
            }
            Self::Telnet {
                host,
                port,
                local_echo,
            } => {
                validate_host("telnet host", host)?;
                validate_port("telnet port", *port)?;
                if !is_telnet_local_echo(local_echo) {
                    return Err(format!(
                        "telnet local_echo '{local_echo}' must be auto, force_local, or disabled"
                    ));
                }
                Ok(())
            }
            Self::Serial {
                port,
                baud_rate,
                data_bits,
                parity,
                stop_bits,
                flow_control,
                local_echo: _,
                newline,
                dtr: _,
                rts: _,
                hex_display: _,
                hex_send_newline,
            } => {
                if port.trim().is_empty() {
                    return Err("serial port must not be empty".to_owned());
                }
                if *baud_rate == 0 {
                    return Err("serial baud_rate must be greater than 0".to_owned());
                }
                if !(5..=8).contains(data_bits) {
                    return Err(format!(
                        "serial data_bits {data_bits} is unsupported (expected 5..=8)"
                    ));
                }
                if !is_serial_parity(parity) {
                    return Err(format!(
                        "serial parity '{parity}' is unsupported (expected none, odd, or even)"
                    ));
                }
                if !is_serial_stop_bits(stop_bits) {
                    return Err(format!(
                        "serial stop_bits '{stop_bits}' is unsupported (expected one or two)"
                    ));
                }
                if !is_serial_flow_control(flow_control) {
                    return Err(format!(
                        "serial flow_control '{flow_control}' is unsupported (expected none, software, or hardware)"
                    ));
                }
                if !is_serial_newline(newline) {
                    return Err(format!(
                        "serial newline '{newline}' is unsupported (expected cr, lf, or cr_lf)"
                    ));
                }
                if !is_serial_newline(hex_send_newline) {
                    return Err(format!(
                        "serial hex_send_newline '{hex_send_newline}' is unsupported (expected cr, lf, or cr_lf)"
                    ));
                }
                if *data_bits == 5 && stop_bits == SERIAL_STOP_BITS_TWO {
                    return Err("serial 5 data bits with two stop bits is not supported".to_owned());
                }
                Ok(())
            }
        }
    }
}

/// Descriptor of one signing key returned by `key.list`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SignerKeyInfo {
    /// Plugin-defined key identifier used in [`SignRequest::key_id`].
    pub id: String,
    /// Signing algorithm, currently only `ssh-ed25519`.
    pub algorithm: String,
    /// Standard base64 of the public key blob.
    pub public_key_base64: String,
    /// Optional human-readable label.
    pub label: String,
}

/// Params of `key.sign`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SignRequest {
    /// Key identifier from `key.list`.
    pub key_id: String,
    /// Signing algorithm from `key.list`; protocol v1 accepts only `ssh-ed25519`.
    pub algorithm: String,
    /// Standard padded base64 of the data to sign.
    pub data_base64: String,
}

impl SignRequest {
    /// Validates the key id, algorithm, and base64 payload.
    pub fn validate_basic(&self) -> Result<(), String> {
        if self.key_id.trim().is_empty() {
            return Err("key_id must not be empty".to_owned());
        }
        if !is_supported_sign_algorithm(&self.algorithm) {
            return Err(format!(
                "sign algorithm '{}' is unsupported (expected ssh-ed25519)",
                self.algorithm
            ));
        }
        decoded_base64_len(&self.data_base64).map_err(|error| format!("data_base64: {error}"))?;
        Ok(())
    }
}

/// Result of `key.sign`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SignResponse {
    /// Standard base64 of the signature.
    pub signature_base64: String,
}

/// Params of `proxy.open`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ProxyOpenRequest {
    /// Destination host the Host wants to reach through the proxy.
    pub target_host: String,
    /// Destination port.
    pub target_port: u16,
    /// Host-chosen correlation id echoed in [`ProxyCloseRequest::request_id`].
    pub request_id: String,
}

impl ProxyOpenRequest {
    /// Validates the target host/port and the correlation id.
    pub fn validate_basic(&self) -> Result<(), String> {
        validate_host("target_host", &self.target_host)?;
        validate_port("target_port", self.target_port)?;
        if self.request_id.trim().is_empty() {
            return Err("request_id must not be empty".to_owned());
        }
        Ok(())
    }
}

/// Result of `proxy.open`: the proxy credentials the Host should connect to.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ProxyEndpoint {
    /// Proxy host or address reachable from the Host.
    pub host: String,
    /// Proxy port.
    pub port: u16,
    /// Optional proxy username.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    /// Optional proxy password.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub password: Option<String>,
    /// Proxy protocol: only `socks5` or `http_connect`.
    pub protocol: String,
}

impl ProxyEndpoint {
    /// Validates the proxy host/port and protocol.
    pub fn validate_basic(&self) -> Result<(), String> {
        validate_host("proxy host", &self.host)?;
        validate_port("proxy port", self.port)?;
        if !is_supported_proxy_protocol(&self.protocol) {
            return Err(format!(
                "proxy protocol '{}' is unsupported (expected socks5 or http_connect)",
                self.protocol
            ));
        }
        Ok(())
    }
}

/// Params of `proxy.close`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ProxyCloseRequest {
    /// The `request_id` used in the matching `proxy.open`.
    pub request_id: String,
}

/// One Host-rendered panel contributed by a plugin (`panel.describe`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PanelContribution {
    /// Panel identifier used in `panel.open` and `panel.action`.
    pub id: String,
    /// Human-readable panel title.
    pub title: String,
    /// Optional short description.
    pub description: String,
}

/// Params of `panel.open`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PanelOpenRequest {
    /// Panel identifier from `panel.describe`.
    pub panel_id: String,
}

/// Params of `panel.action`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PanelActionRequest {
    /// Panel identifier from `panel.describe`.
    pub panel_id: String,
    /// Plugin-defined action name.
    pub action: String,
    /// Action payload; `null` when absent.
    pub payload: Value,
}

fn validate_host(what: &str, host: &str) -> Result<(), String> {
    if host.trim().is_empty() {
        return Err(format!("{what} must not be empty"));
    }
    if host.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(format!(
            "{what} must not contain whitespace or control characters"
        ));
    }
    Ok(())
}

fn validate_port(what: &str, port: u16) -> Result<(), String> {
    if port == 0 {
        return Err(format!("{what} must be greater than 0"));
    }
    Ok(())
}

fn default_ssh_port() -> u16 {
    22
}

fn default_telnet_port() -> u16 {
    23
}

fn default_telnet_local_echo() -> String {
    TELNET_LOCAL_ECHO_AUTO.to_owned()
}

fn default_serial_baud_rate() -> u32 {
    115_200
}

fn default_serial_data_bits() -> u8 {
    8
}

fn default_serial_parity() -> String {
    SERIAL_PARITY_NONE.to_owned()
}

fn default_serial_stop_bits() -> String {
    SERIAL_STOP_BITS_ONE.to_owned()
}

fn default_serial_flow_control() -> String {
    SERIAL_FLOW_CONTROL_NONE.to_owned()
}

fn default_serial_newline() -> String {
    SERIAL_NEWLINE_CR.to_owned()
}

fn default_true() -> bool {
    true
}
