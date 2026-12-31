//! Versioned configuration schema, profile types, migration, and inheritance.

use std::{collections::BTreeMap, fmt, str::FromStr};

use serde::{Deserialize, Serialize};
pub use yshell_encoding::Encoding;

use crate::quick_connect::{parse_quick_connect, QuickConnectError};

/// Current configuration schema version for newly-created stores.
///
/// * `1` — original profile-based schema.
/// * `2` — adds `[ui]`, `[quick_connect]`, managed `keys`, folder profile
///   overrides, and optional terminal theme fields.
pub const SCHEMA_VERSION: u32 = 2;

/// Maximum Quick Command label length (Unicode scalar values).
pub const QUICK_COMMAND_LABEL_MAX_CHARS: usize = 80;
/// Maximum Quick Command text length (Unicode scalar values).
pub const QUICK_COMMAND_COMMAND_MAX_CHARS: usize = 4096;
/// Maximum Quick Command group name length (Unicode scalar values).
pub const QUICK_COMMAND_GROUP_NAME_MAX_CHARS: usize = 80;
/// Maximum number of persisted Quick Command groups.
pub const QUICK_COMMAND_GROUPS_MAX: usize = 64;

/// Root TOML document persisted by the configuration store.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConfigDocument {
    /// Schema version used to decide whether migrations are needed.
    pub schema_version: u32,
    /// Saved session folders and sessions.
    ///
    /// Persisted under `{config_dir}/sessions/` (directory tree), not in
    /// `config.toml`. Still deserialized from legacy inline TOML for migration.
    #[serde(default, skip_serializing)]
    pub folders: Vec<FolderProfile>,
    /// Saved auth profiles keyed by id (legacy inline config.toml migration only).
    ///
    /// Persisted auth now lives on [`SessionProfile::auth`] / [`FolderProfile::auth`].
    #[serde(default, skip_serializing)]
    pub auth_profiles: BTreeMap<String, AuthProfile>,
    /// Saved proxy profiles keyed by id.
    ///
    /// Persisted under `{config_dir}/proxies/*.toml`, not in `config.toml`.
    #[serde(default, skip_serializing)]
    pub proxy_profiles: BTreeMap<String, ProxyProfile>,
    /// Default SFTP behavior inherited by sessions.
    #[serde(default)]
    pub sftp: SftpProfile,
    /// Legacy global tunnel defaults (tunnels live per-session / per-folder).
    #[serde(default, skip_serializing)]
    pub tunnel: TunnelProfile,
    /// Default appearance behavior inherited by sessions.
    #[serde(default)]
    pub appearance: AppearanceProfile,
    /// Default logging behavior inherited by sessions.
    #[serde(default)]
    pub logging: LoggingProfile,
    /// Default terminal scrollback/theme behavior inherited by sessions.
    #[serde(default)]
    pub terminal: TerminalProfile,
    /// UI preferences: new-tab behavior, dock layout, multi-window.
    #[serde(default)]
    pub ui: UiProfile,
    /// Quick Connect availability, history limit, and history.
    #[serde(default)]
    pub quick_connect: QuickConnectProfile,
    /// Managed private key metadata; key material lives in the secret store.
    ///
    /// Persisted under `{config_dir}/keys/<label>.toml`, not in `config.toml`.
    /// Still deserialized from legacy inline TOML for migration.
    #[serde(default, skip_serializing)]
    pub keys: Vec<KeyProfile>,
    /// User-managed Quick Command groups (display order = persisted order).
    ///
    /// Persisted inline in `config.toml` as `[[quick_command_groups]]`; omitted
    /// when empty so flat/legacy configuration files stay byte-identical.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub quick_command_groups: Vec<QuickCommandGroupProfile>,
    /// User-managed Quick Commands (`label` + terminal `command` text, plus an
    /// optional `group_id` association; empty = ungrouped).
    ///
    /// Persisted inline in `config.toml` as `[[quick_commands]]`; omitted when
    /// empty so existing configuration files stay byte-identical.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub quick_commands: Vec<QuickCommandProfile>,
}

/// One Quick Command group stored in `config.toml` (`[[quick_command_groups]]`).
///
/// Groups are a flat, ordered list; a command references its group through
/// [`QuickCommandProfile::group_id`]. An empty/unknown `group_id` means the
/// command is ungrouped, which is also how legacy flat configs load.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuickCommandGroupProfile {
    /// Opaque stable identifier (`quick-command-group-XXXXXXXX`).
    pub id: String,
    /// Display name shown as the group header.
    pub name: String,
}

/// One user-managed Quick Command row stored in `config.toml`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuickCommandProfile {
    /// Opaque stable identifier (`quick-command-XXXXXXXX`).
    pub id: String,
    /// Short display label shown on the Quick Commands panel row.
    pub label: String,
    /// Single-line terminal command text sent to the active terminal.
    pub command: String,
    /// Owning group id; empty means ungrouped. Optional for backward
    /// compatibility: flat configs without groups deserialize with `""` and
    /// keep every row.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub group_id: String,
}

impl Default for ConfigDocument {
    fn default() -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            folders: Vec::new(),
            auth_profiles: BTreeMap::new(),
            proxy_profiles: BTreeMap::new(),
            sftp: SftpProfile::default(),
            tunnel: TunnelProfile::default(),
            appearance: AppearanceProfile::default(),
            logging: LoggingProfile::default(),
            terminal: TerminalProfile::default(),
            ui: UiProfile::default(),
            quick_connect: QuickConnectProfile::default(),
            keys: Vec::new(),
            quick_command_groups: Vec::new(),
            quick_commands: Vec::new(),
        }
    }
}

/// Page-level Custom markers persisted by the Folder Editor.
///
/// Each flag records that the user switched that editor page off Inherit, so
/// reopening the editor keeps the page Custom even when the stored values
/// happen to equal the inherited ones. The flags are optional in TOML
/// (`#[serde(default)]`, omitted when all false) and never take part in
/// inheritance resolution.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct FolderExplicitSections {
    /// Appearance page (theme reference + fonts) is an explicit override.
    pub appearance: bool,
    /// Terminal page (scrollback limits) is an explicit override.
    pub terminal: bool,
    /// Logging page is an explicit override.
    pub logging: bool,
}

impl FolderExplicitSections {
    /// `true` when no page is marked Custom (the default state).
    #[must_use]
    pub fn is_default(&self) -> bool {
        !self.appearance && !self.terminal && !self.logging
    }
}

/// A folder node in the saved-session tree.
///
/// Folders may override the inheritable profiles for every session below them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderProfile {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub sessions: Vec<SessionProfile>,
    #[serde(default)]
    pub folders: Vec<FolderProfile>,
    /// Terminal override for this folder and its descendants.
    #[serde(default)]
    pub terminal: Option<TerminalProfile>,
    /// Logging override for this folder and its descendants.
    #[serde(default)]
    pub logging: Option<LoggingProfile>,
    /// Appearance override for this folder and its descendants.
    #[serde(default)]
    pub appearance: Option<AppearanceProfile>,
    /// Folder Editor page-level Custom markers. Optional and backward
    /// compatible: older configs without the table load as all-`false`.
    #[serde(default, skip_serializing_if = "FolderExplicitSections::is_default")]
    pub explicit_sections: FolderExplicitSections,
    /// Inline auth configuration inherited by sessions below this folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auth: Option<AuthProfile>,
    /// Legacy auth profile id inherited by sessions below this folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auth_profile_id: Option<String>,
    /// Proxy profile inherited by sessions below this folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proxy_profile_id: Option<String>,
    /// SFTP defaults for sessions below this folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sftp: Option<SftpProfile>,
    /// Tunnel defaults for sessions below this folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tunnel: Option<TunnelProfile>,
    /// Login script inherited by sessions below this folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub login_script: Option<LoginScriptProfile>,
    /// SSH Connection page defaults for sessions below this folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ssh_connection: Option<SshConnectionProfile>,
    /// Telnet Connection page defaults for sessions below this folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub telnet_connection: Option<TelnetConnectionProfile>,
    /// Serial Connection page defaults for sessions below this folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub serial_connection: Option<SerialConnectionProfile>,
    /// SSH Authentication page defaults (username/auth/algorithms).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ssh_authentication: Option<SshAuthenticationProfile>,
    /// Free-form notes shown in the folder/session editor.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
}

impl FolderProfile {
    /// Creates an empty folder node.
    pub fn new(id: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            sessions: Vec::new(),
            folders: Vec::new(),
            terminal: None,
            logging: None,
            appearance: None,
            explicit_sections: FolderExplicitSections::default(),
            auth: None,
            auth_profile_id: None,
            proxy_profile_id: None,
            sftp: None,
            tunnel: None,
            login_script: None,
            ssh_connection: None,
            telnet_connection: None,
            serial_connection: None,
            ssh_authentication: None,
            notes: None,
        }
    }

    /// Recursively finds an immutable session by id.
    #[must_use]
    pub fn find_session(&self, id: &str) -> Option<&SessionProfile> {
        self.sessions
            .iter()
            .find(|session| session.id == id)
            .or_else(|| {
                self.folders
                    .iter()
                    .find_map(|folder| folder.find_session(id))
            })
    }

    /// Recursively finds a mutable session by id.
    pub fn find_session_mut(&mut self, id: &str) -> Option<&mut SessionProfile> {
        if let Some(index) = self.sessions.iter().position(|session| session.id == id) {
            return self.sessions.get_mut(index);
        }
        self.folders
            .iter_mut()
            .find_map(|folder| folder.find_session_mut(id))
    }

    /// Recursively finds an immutable folder by id.
    #[must_use]
    pub fn find_folder(&self, id: &str) -> Option<&FolderProfile> {
        if self.id == id {
            return Some(self);
        }
        self.folders
            .iter()
            .find_map(|folder| folder.find_folder(id))
    }

    /// Recursively finds a mutable folder by id.
    pub fn find_folder_mut(&mut self, id: &str) -> Option<&mut FolderProfile> {
        if self.id == id {
            return Some(self);
        }
        self.folders
            .iter_mut()
            .find_map(|folder| folder.find_folder_mut(id))
    }

    /// Recursively removes a session by id and returns it when found.
    pub fn remove_session(&mut self, id: &str) -> Option<SessionProfile> {
        if let Some(index) = self.sessions.iter().position(|session| session.id == id) {
            return Some(self.sessions.remove(index));
        }
        self.folders
            .iter_mut()
            .find_map(|folder| folder.remove_session(id))
    }
}

/// Transport protocol of a saved session.
///
/// The session type is fixed once the session is created; switching protocols
/// is a UI/Host concern and deliberately not modeled by the configuration
/// layer. Legacy session files without a `type` field are SSH.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SessionType {
    /// Secure Shell (the default for existing/legacy sessions).
    #[default]
    Ssh,
    /// Telnet.
    Telnet,
    /// Local serial port.
    Serial,
    /// Local terminal using the platform default shell.
    Local,
}

impl SessionType {
    /// Stable snake_case identifier used in configuration files.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ssh => "ssh",
            Self::Telnet => "telnet",
            Self::Serial => "serial",
            Self::Local => "local",
        }
    }
}

impl fmt::Display for SessionType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// How a Telnet session echoes locally typed characters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum TelnetLocalEcho {
    /// Follow the Telnet negotiation/remote server (default).
    #[default]
    Auto,
    /// Always echo locally.
    ForceLocal,
    /// Never echo locally.
    Disabled,
}

/// Telnet-specific session options (`[telnet]` in a session file).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct TelnetProfile {
    /// Local echo behavior; missing fields default to [`TelnetLocalEcho::Auto`].
    pub local_echo: TelnetLocalEcho,
}

/// Serial port parity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SerialParity {
    /// No parity.
    #[default]
    None,
    /// Odd parity.
    Odd,
    /// Even parity.
    Even,
    /// Mark parity.
    Mark,
    /// Space parity.
    Space,
}

/// Serial port stop bits (`one` or `two`; 1.5 stop bits are not supported).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SerialStopBits {
    /// One stop bit.
    #[default]
    One,
    /// Two stop bits.
    Two,
}

/// Serial port flow control.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SerialFlowControl {
    /// No flow control.
    #[default]
    None,
    /// XON/XOFF software flow control.
    Software,
    /// RTS/CTS hardware flow control.
    Hardware,
}

/// Newline sequence used by a serial session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SerialNewline {
    /// Carriage return (`\r`; default).
    #[default]
    Cr,
    /// Line feed (`\n`).
    Lf,
    /// Carriage return followed by line feed (`\r\n`).
    CrLf,
}

/// Serial-port session options (`[serial]` in a session file).
///
/// Every field has a serde default so partial tables still parse; fields equal
/// to their built-in default are omitted when serializing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SerialProfile {
    /// Serial port name, e.g. `COM3` or `/dev/ttyUSB0`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub port: String,
    /// Baud rate; must be greater than zero.
    #[serde(
        default = "default_serial_baud_rate",
        skip_serializing_if = "is_default_serial_baud_rate"
    )]
    pub baud_rate: u32,
    /// Data bits (`5..=8`).
    #[serde(
        default = "default_serial_data_bits",
        skip_serializing_if = "is_default_serial_data_bits"
    )]
    pub data_bits: u8,
    /// Parity.
    ///
    /// Only `none`, `odd`, and `even` are supported by the serial transport;
    /// legacy `mark`/`space` values still deserialize but are rejected by
    /// [`SerialProfile::validate`].
    #[serde(default, skip_serializing_if = "is_default_value")]
    pub parity: SerialParity,
    /// Stop bits.
    #[serde(default, skip_serializing_if = "is_default_value")]
    pub stop_bits: SerialStopBits,
    /// Flow control.
    #[serde(default, skip_serializing_if = "is_default_value")]
    pub flow_control: SerialFlowControl,
    /// Echo locally typed characters.
    #[serde(default, skip_serializing_if = "is_false")]
    pub local_echo: bool,
    /// Newline sequence for both directions.
    #[serde(default, skip_serializing_if = "is_default_value")]
    pub newline: SerialNewline,
    /// Assert DTR on open.
    #[serde(default = "default_true", skip_serializing_if = "is_true")]
    pub dtr: bool,
    /// Assert RTS on open.
    #[serde(default = "default_true", skip_serializing_if = "is_true")]
    pub rts: bool,
    /// Show received data as hex.
    #[serde(default, skip_serializing_if = "is_false")]
    pub hex_display: bool,
    /// Newline appended to hex input.
    #[serde(default, skip_serializing_if = "is_default_value")]
    pub hex_send_newline: SerialNewline,
}

impl Default for SerialProfile {
    fn default() -> Self {
        Self {
            port: String::new(),
            baud_rate: default_serial_baud_rate(),
            data_bits: default_serial_data_bits(),
            parity: SerialParity::default(),
            stop_bits: SerialStopBits::default(),
            flow_control: SerialFlowControl::default(),
            local_echo: false,
            newline: SerialNewline::default(),
            dtr: true,
            rts: true,
            hex_display: false,
            hex_send_newline: SerialNewline::default(),
        }
    }
}

/// Serial profile validation failures.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SerialProfileError {
    /// `port` is empty or whitespace-only.
    EmptyPort,
    /// `baud_rate` is zero.
    ZeroBaudRate,
    /// `data_bits` is outside the supported `5..=8` range.
    UnsupportedDataBits(u8),
    /// The data-bits/stop-bits combination is not supported.
    UnsupportedStopBits {
        /// Configured data bits.
        data_bits: u8,
        /// Configured stop bits.
        stop_bits: SerialStopBits,
    },
    /// Mark/space parity is not supported by the serial transport.
    UnsupportedParity(SerialParity),
}

impl fmt::Display for SerialProfileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyPort => f.write_str("serial port must not be empty"),
            Self::ZeroBaudRate => f.write_str("serial baud_rate must be greater than 0"),
            Self::UnsupportedDataBits(data_bits) => {
                write!(
                    f,
                    "serial data_bits {data_bits} is unsupported (expected 5..=8)"
                )
            }
            Self::UnsupportedStopBits { data_bits, .. } => {
                write!(
                    f,
                    "serial {data_bits} data bits with two stop bits is not supported"
                )
            }
            Self::UnsupportedParity(parity) => {
                let label = match parity {
                    SerialParity::Mark => "mark",
                    SerialParity::Space => "space",
                    SerialParity::None => "none",
                    SerialParity::Odd => "odd",
                    SerialParity::Even => "even",
                };
                write!(
                    f,
                    "serial {label} parity is not supported (expected none, odd, or even)"
                )
            }
        }
    }
}

impl std::error::Error for SerialProfileError {}

impl SerialProfile {
    /// Validates the serial parameters before a connection is attempted.
    ///
    /// Rejects an empty port, a zero baud rate, data bits outside `5..=8`, the
    /// unsupported 5 data bits + 2 stop bits combination, and mark/space parity.
    pub fn validate(&self) -> Result<(), SerialProfileError> {
        if self.port.trim().is_empty() {
            return Err(SerialProfileError::EmptyPort);
        }
        if self.baud_rate == 0 {
            return Err(SerialProfileError::ZeroBaudRate);
        }
        if matches!(self.parity, SerialParity::Mark | SerialParity::Space) {
            return Err(SerialProfileError::UnsupportedParity(self.parity));
        }
        if !(5..=8).contains(&self.data_bits) {
            return Err(SerialProfileError::UnsupportedDataBits(self.data_bits));
        }
        if self.data_bits == 5 && self.stop_bits == SerialStopBits::Two {
            return Err(SerialProfileError::UnsupportedStopBits {
                data_bits: self.data_bits,
                stop_bits: self.stop_bits,
            });
        }
        Ok(())
    }
}

/// SSH connection-page defaults stored on a folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SshConnectionProfile {
    /// Target host name or address.
    pub host: String,
    /// TCP port.
    pub port: u16,
    /// Character encoding used by the connection.
    pub encoding: Encoding,
}

impl Default for SshConnectionProfile {
    fn default() -> Self {
        Self {
            host: String::new(),
            port: default_ssh_port(),
            encoding: Encoding::default(),
        }
    }
}

/// Telnet connection-page defaults stored on a folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TelnetConnectionProfile {
    /// Target host name or address.
    pub host: String,
    /// TCP port (Telnet default 23).
    pub port: u16,
    /// Character encoding used by the connection.
    pub encoding: Encoding,
    /// Local echo behavior.
    pub local_echo: TelnetLocalEcho,
}

impl Default for TelnetConnectionProfile {
    fn default() -> Self {
        Self {
            host: String::new(),
            port: 23,
            encoding: Encoding::default(),
            local_echo: TelnetLocalEcho::default(),
        }
    }
}

/// Serial connection-page defaults stored on a folder.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SerialConnectionProfile {
    /// Serial line settings.
    pub serial: SerialProfile,
    /// Character encoding used by the connection.
    pub encoding: Encoding,
}

/// SSH authentication-page defaults stored on a folder.
///
/// One page covers username, auth method and the algorithm allowlist, matching
/// the session editor's Authentication page (page-level Inherit/Custom).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SshAuthenticationProfile {
    /// Login user name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    /// Inline auth profile.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auth: Option<AuthProfile>,
    /// Legacy auth profile id lookup.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auth_profile_id: Option<String>,
    /// SSH algorithm allowlist.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub algorithms: Option<yshell_ssh::SshAlgorithmPolicy>,
}

/// Page-level Custom markers for saved sessions.
///
/// Connection and Authentication pages are stored as flat fields for
/// backward compatibility, so an explicit page whose values happen to equal
/// the inherited page needs a persisted marker. `SessionProfile` keeps this
/// optional: configs without it infer the legacy behaviour (connection is
/// explicit for SSH/Telnet/Serial; authentication is explicit when username,
/// auth or algorithms are stored).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SessionExplicitPages {
    /// Connection page (host/port/serial/telnet/encoding) is a local override.
    pub connection: bool,
    /// SSH Authentication page (username/auth/algorithms) is a local override.
    pub authentication: bool,
}

/// Saved SSH/Telnet/serial/LOCAL session profile.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionProfile {
    pub id: String,
    pub name: String,
    pub host: String,
    #[serde(default = "default_ssh_port")]
    pub port: u16,
    #[serde(default)]
    pub username: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auth: Option<AuthProfile>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auth_profile_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proxy_profile_id: Option<String>,
    #[serde(default)]
    pub host_key_policy: Option<HostKeyPolicy>,
    #[serde(default)]
    pub sftp: Option<SftpProfile>,
    #[serde(default)]
    pub tunnel: Option<TunnelProfile>,
    #[serde(default)]
    pub appearance: Option<AppearanceProfile>,
    #[serde(default)]
    pub logging: Option<LoggingProfile>,
    #[serde(default)]
    pub terminal: Option<TerminalProfile>,
    /// Session icon: `None` = default, a preset id, or a custom image path.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// Login script steps run after the connection is established.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub login_script: Option<LoginScriptProfile>,
    /// Free-form notes shown in the Session Editor.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    /// Transport type (`type` in TOML). Missing on legacy SSH sessions → [`SessionType::Ssh`].
    ///
    /// The type is fixed once the session is created; the configuration layer
    /// does not convert between types.
    #[serde(default, rename = "type")]
    pub session_type: SessionType,
    /// Character encoding shared by every session type.
    ///
    /// Missing on legacy sessions → UTF-8.
    #[serde(default)]
    pub encoding: Encoding,
    /// Telnet-specific options; `None` keeps the built-in defaults.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub telnet: Option<TelnetProfile>,
    /// Serial-port options; `None` keeps the built-in defaults.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub serial: Option<SerialProfile>,
    /// Page-level Custom markers for the Connection and Authentication pages.
    /// `None` on legacy sessions → inferred from stored values.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub explicit_pages: Option<SessionExplicitPages>,
    /// SSH algorithm policy; `None` selects the built-in modern defaults.
    ///
    /// Only meaningful for SSH sessions.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub algorithms: Option<yshell_ssh::SshAlgorithmPolicy>,
}

impl SessionProfile {
    /// Creates a session with SSH defaults.
    pub fn new(id: impl Into<String>, name: impl Into<String>, host: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            host: host.into(),
            port: default_ssh_port(),
            username: None,
            auth: None,
            auth_profile_id: None,
            proxy_profile_id: None,
            host_key_policy: None,
            sftp: None,
            tunnel: None,
            appearance: None,
            logging: None,
            terminal: None,
            icon: None,
            login_script: None,
            notes: None,
            tags: Vec::new(),
            session_type: SessionType::Ssh,
            encoding: Encoding::default(),
            telnet: None,
            serial: None,
            explicit_pages: None,
            algorithms: None,
        }
    }

    /// Creates a saved Telnet session with the default Telnet options.
    pub fn new_telnet(
        id: impl Into<String>,
        name: impl Into<String>,
        host: impl Into<String>,
        port: u16,
    ) -> Self {
        let mut session = Self::new(id, name, host);
        session.port = port;
        session.session_type = SessionType::Telnet;
        session.telnet = Some(TelnetProfile::default());
        session
    }

    /// Creates a saved serial session from a [`SerialProfile`].
    ///
    /// `name` is the display title; the configured serial port is mirrored to
    /// [`Self::host`] and [`Self::port`] is `0` because serial sessions do not
    /// use a TCP port.
    pub fn new_serial(
        id: impl Into<String>,
        name: impl Into<String>,
        profile: SerialProfile,
    ) -> Self {
        let mut session = Self::new(id, name, profile.port.clone());
        session.port = 0;
        session.session_type = SessionType::Serial;
        session.serial = Some(profile);
        session
    }

    /// Creates a saved local-terminal session (platform default shell).
    pub fn new_local(id: impl Into<String>, name: impl Into<String>) -> Self {
        let mut session = Self::new(id, name, "");
        session.port = 0;
        session.session_type = SessionType::Local;
        session
    }

    /// Returns the SSH algorithm policy to use: the embedded policy, or the
    /// built-in modern defaults when none is configured.
    #[must_use]
    pub fn effective_algorithms(&self) -> yshell_ssh::SshAlgorithmPolicy {
        self.algorithms.clone().unwrap_or_default()
    }

    /// Returns the Telnet options to use: the embedded profile or defaults.
    #[must_use]
    pub fn effective_telnet(&self) -> TelnetProfile {
        self.telnet.clone().unwrap_or_default()
    }

    /// Page-level Custom flags, inferring legacy behaviour when the saved
    /// profile has no explicit marker.
    #[must_use]
    pub fn explicit_pages_or_inferred(&self) -> SessionExplicitPages {
        if let Some(pages) = self.explicit_pages {
            return pages;
        }
        SessionExplicitPages {
            connection: self.session_type != SessionType::Local,
            authentication: self.session_type == SessionType::Ssh
                && (self.username.is_some()
                    || self.auth.is_some()
                    || self.auth_profile_id.is_some()
                    || self.algorithms.is_some()),
        }
    }

    /// Returns the serial options to use: the embedded profile or defaults.
    #[must_use]
    pub fn effective_serial(&self) -> SerialProfile {
        self.serial.clone().unwrap_or_default()
    }

    /// Applies a partial batch edit to basic user-facing fields.
    pub fn apply_basic_edit(&mut self, edit: &SessionBasicEdit) {
        if let Some(name) = &edit.name {
            self.name.clone_from(name);
        }
        if let Some(host) = &edit.host {
            self.host.clone_from(host);
        }
        if let Some(port) = edit.port {
            self.port = port;
        }
        if edit.username_set {
            self.username.clone_from(&edit.username);
        }
        if let Some(tags) = &edit.tags {
            self.tags.clone_from(tags);
        }
    }
}

/// Basic fields supported by batch edits.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SessionBasicEdit {
    pub name: Option<String>,
    pub host: Option<String>,
    pub port: Option<u16>,
    pub username: Option<String>,
    pub username_set: bool,
    pub tags: Option<Vec<String>>,
}

/// Auth material reference. Secrets are addressed by key rather than persisted inline.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthProfile {
    pub id: String,
    pub name: String,
    pub method: AuthMethod,
}

/// Supported auth methods.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AuthMethod {
    Password {
        secret_key: String,
    },
    KeyboardInteractive {
        secret_key: String,
    },
    PrivateKey {
        /// Reference to a managed [`KeyProfile`]; takes precedence over `path`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        key_id: Option<String>,
        /// Legacy private key file path, kept for backwards compatibility.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        path: String,
        #[serde(default)]
        passphrase_secret_key: Option<String>,
    },
    /// Authenticate with a public key held by an installed plugin key provider
    /// (`key.provider`). Only the provider and key identifiers are persisted;
    /// the private key never leaves the plugin process.
    PluginKey {
        plugin_id: String,
        key_id: String,
    },
    Agent,
}

impl AuthMethod {
    /// Returns the managed key profile id when this is a `PrivateKey` method.
    #[must_use]
    pub fn private_key_id(&self) -> Option<&str> {
        match self {
            Self::PrivateKey { key_id, .. } => key_id.as_deref(),
            _ => None,
        }
    }

    /// Returns the legacy key file path when set on a `PrivateKey` method.
    #[must_use]
    pub fn private_key_path(&self) -> Option<&str> {
        match self {
            Self::PrivateKey { path, .. } if !path.is_empty() => Some(path),
            _ => None,
        }
    }

    /// Returns the `(plugin_id, key_id)` pair when this is a plugin key method.
    #[must_use]
    pub fn plugin_key(&self) -> Option<(&str, &str)> {
        match self {
            Self::PluginKey { plugin_id, key_id } => Some((plugin_id, key_id)),
            _ => None,
        }
    }

    /// Whether this method delegates signing to a plugin key provider.
    #[must_use]
    pub fn is_plugin_key(&self) -> bool {
        matches!(self, Self::PluginKey { .. })
    }
}

/// Where the private key material of a [`AuthMethod::PrivateKey`] comes from.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PrivateKeySource<'a> {
    /// Managed key metadata resolved through `key_id`.
    Managed(&'a KeyProfile),
    /// Legacy private key file path.
    Path(&'a str),
}

/// Optional SSH proxy/jump profile.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProxyProfile {
    pub id: String,
    pub name: String,
    /// When set, the proxy endpoint is opened per connection by the installed
    /// plugin `plugin_id` (`proxy.provider`); the host/port/credentials fields
    /// below are ignored for plugin-backed profiles.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plugin_id: Option<String>,
    #[serde(default)]
    pub protocol: ProxyProtocol,
    pub host: String,
    #[serde(default = "default_ssh_port")]
    pub port: u16,
    #[serde(default)]
    pub username: Option<String>,
    #[serde(default = "default_true")]
    pub resolve_dns_by_proxy: bool,
    #[serde(default)]
    pub password_secret_key: Option<String>,
}

impl ProxyProfile {
    /// Whether this profile is backed by a plugin proxy provider.
    #[must_use]
    pub fn is_plugin_provider(&self) -> bool {
        self.plugin_id
            .as_deref()
            .is_some_and(|plugin_id| !plugin_id.trim().is_empty())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ProxyProtocol {
    Socks4,
    Socks4a,
    #[default]
    Socks5,
    HttpConnect,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HostKeyPolicy {
    Strict,
    TrustOnFirstUse,
    AcceptAnyForTesting,
}

/// SFTP defaults or session override.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SftpProfile {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub initial_directory: Option<String>,
    /// Show dot-files in both panes by default.
    #[serde(default = "default_true")]
    pub show_hidden: bool,
    /// What to do when a transfer target already exists.
    #[serde(default)]
    pub conflict_action: SftpConflictAction,
    /// External editor used for remote edits; `None` = system default.
    ///
    /// An absolute path or a known editor id, as written by Settings → SFTP.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub external_editor: Option<String>,
}

impl Default for SftpProfile {
    fn default() -> Self {
        Self {
            enabled: true,
            initial_directory: None,
            show_hidden: true,
            conflict_action: SftpConflictAction::default(),
            external_editor: None,
        }
    }
}

/// Default action when an SFTP transfer would overwrite an existing entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SftpConflictAction {
    /// Ask in the conflict dialog.
    #[default]
    Ask,
    /// Overwrite the target.
    Replace,
    /// Skip the conflicting entry.
    Skip,
    /// Stop the whole transfer.
    Stop,
}

/// Local/remote tunnel defaults or session override.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct TunnelProfile {
    #[serde(default)]
    pub forwards: Vec<TunnelForward>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TunnelForward {
    /// Display name shown in the tunnel list / editor.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Whether the tunnel starts with the session ("On connect").
    #[serde(default = "default_true")]
    pub enabled: bool,
    pub kind: TunnelForwardKind,
    pub bind_host: String,
    pub bind_port: u16,
    pub target_host: String,
    pub target_port: u16,
    /// Dynamic (`-D`) only: SOCKS5 username for RFC 1929 authentication.
    /// When set, the SOCKS5 listener requires username/password and rejects
    /// no-auth clients. Stored in the config file (plain text), not a keychain.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub socks5_username: Option<String>,
    /// Dynamic (`-D`) only: SOCKS5 password paired with `socks5_username`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub socks5_password: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TunnelForwardKind {
    Local,
    Remote,
    Dynamic,
}

/// Login script attached to a folder or a session.
///
/// Steps run in order after the SSH session is established. The login-script
/// UI edits one step row at a time; the list order is the execution order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct LoginScriptProfile {
    #[serde(default)]
    pub steps: Vec<LoginStep>,
}

impl LoginScriptProfile {
    /// Returns true when no step would actually run.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.steps.is_empty()
    }
}

/// One login-script step.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoginStep {
    /// Display name shown in the step list.
    pub name: String,
    pub action: LoginStepAction,
}

/// What a login-script step does.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum LoginStepAction {
    /// Send a key sequence (Escape sequences allowed, newline = Enter).
    Keys {
        #[serde(default)]
        keys: String,
        /// Expand tokens such as `{host}` / `{username}` before sending.
        #[serde(default)]
        tokens: bool,
    },
    /// Wait before running the next step.
    Wait {
        #[serde(default)]
        millis: u64,
    },
}

/// Middle-click behavior on the terminal surface.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum MiddleClickAction {
    /// Paste the clipboard selection.
    #[default]
    Paste,
    /// Ignore middle clicks.
    DoNothing,
}

/// Right-click behavior on the terminal surface.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum RightClickAction {
    /// Open the terminal context menu.
    #[default]
    ContextMenu,
    /// Paste the clipboard selection.
    Paste,
    /// Ignore right clicks.
    DoNothing,
}

/// Behavior when the pasted text spans multiple lines.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum MultiLinePastePolicy {
    /// Show the multi-line paste confirmation first.
    #[default]
    Ask,
    /// Paste immediately.
    Paste,
    /// Refuse the paste.
    Block,
}

/// How terminal lines wider than the current viewport are displayed on resize / scrollback.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum WideLineMode {
    /// Keep narrower historical lines as-is and truncate wider lines at the right edge.
    #[default]
    Truncate,
    /// Wrap lines wider than the current window into multiple display rows.
    Wrap,
}

/// Application color mode (Settings → Appearance → App theme).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum AppearanceMode {
    /// Follow the operating-system theme.
    #[default]
    System,
    /// Always use the light theme.
    Light,
    /// Always use the dark theme.
    Dark,
}

/// MCP listen scope (Settings → MCP → Listen).
///
/// * [`Self::Local`] — bind `127.0.0.1` (loopback only).
/// * [`Self::Lan`] — bind `0.0.0.0` (reachable on the LAN; API key recommended).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum McpListenMode {
    /// Loopback only (`127.0.0.1`).
    #[default]
    Local,
    /// All interfaces (`0.0.0.0`); API key optional but recommended.
    Lan,
}

impl McpListenMode {
    /// Bind address used by the GUI MCP TCP acceptor.
    #[must_use]
    pub const fn bind_host(self) -> &'static str {
        match self {
            Self::Local => "127.0.0.1",
            Self::Lan => "0.0.0.0",
        }
    }

    /// Stable id for UI / projection (`local` / `lan`).
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::Local => "local",
            Self::Lan => "lan",
        }
    }

    /// Parse a stable id; unknown values fall back to [`Self::Local`].
    #[must_use]
    pub fn from_id(id: &str) -> Self {
        match id {
            "lan" => Self::Lan,
            _ => Self::Local,
        }
    }
}

/// Default MCP TCP port (Settings → MCP → Port).
pub const fn default_mcp_port() -> u16 {
    18765
}

/// Default lifetime (minutes) of an MCP control grant kept for the same
/// conversation.
pub const fn default_mcp_control_grant_minutes() -> u32 {
    MCP_CONTROL_GRANT_MINUTES_DEFAULT
}

/// Default lifetime (minutes) of a same-conversation MCP control grant.
pub const MCP_CONTROL_GRANT_MINUTES_DEFAULT: u32 = 60;

/// Smallest accepted MCP control-grant lifetime (minutes).
pub const MCP_CONTROL_GRANT_MINUTES_MIN: u32 = 1;

/// Largest accepted MCP control-grant lifetime (minutes).
pub const MCP_CONTROL_GRANT_MINUTES_MAX: u32 = 1440;

/// Default auto-timeout (seconds) of an MCP consent prompt.
pub const fn default_mcp_consent_timeout_secs() -> u32 {
    MCP_CONSENT_TIMEOUT_SECS_DEFAULT
}

/// Default auto-timeout (seconds) of an MCP consent prompt.
pub const MCP_CONSENT_TIMEOUT_SECS_DEFAULT: u32 = 60;

/// Smallest accepted MCP consent auto-timeout (seconds).
pub const MCP_CONSENT_TIMEOUT_SECS_MIN: u32 = 1;

/// Largest accepted MCP consent auto-timeout (seconds).
pub const MCP_CONSENT_TIMEOUT_SECS_MAX: u32 = 3600;

/// Accent color preset (Settings → Appearance → App theme).
///
/// Ids match `yshell_ui::appearance::ACCENT_PRESETS`; `follow_system` keeps the
/// platform accent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum AccentColor {
    /// Follow the operating-system accent.
    #[default]
    FollowSystem,
    /// Windows blue.
    Blue,
    /// Teal.
    Teal,
    /// Purple.
    Purple,
    /// Green.
    Green,
    /// Orange.
    Orange,
    /// Magenta.
    Magenta,
}

/// Visual defaults or session override.
///
/// Every field carries a serde default so that a folder/session can override a
/// single attribute; attributes omitted at a level fall back to that level's
/// built-in default rather than to a farther level.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppearanceProfile {
    #[serde(default = "default_theme")]
    pub theme: String,
    #[serde(default = "default_terminal_font_family")]
    pub font_family: String,
    #[serde(default = "default_font_size")]
    pub font_size: u16,
}

impl Default for AppearanceProfile {
    fn default() -> Self {
        Self {
            theme: default_theme(),
            font_family: default_terminal_font_family(),
            font_size: default_font_size(),
        }
    }
}

/// Logging defaults or session override.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoggingProfile {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub directory: Option<String>,
    #[serde(default = "default_log_format")]
    pub format: String,
}

impl Default for LoggingProfile {
    fn default() -> Self {
        Self {
            enabled: false,
            directory: None,
            format: default_log_format(),
        }
    }
}

/// Terminal scrollback/theme defaults, folder override, or session override.
///
/// Scrollback fields are concrete (missing keys fall back to the built-in
/// defaults); every theme field is optional so that a nearer level can set a
/// single attribute without resetting the others. Use
/// [`TerminalProfile::inherit_from`] to merge a nearer profile over a farther
/// one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TerminalProfile {
    /// Maximum number of scrollback lines kept per session.
    #[serde(default = "default_scrollback_lines")]
    pub scrollback_lines: usize,
    /// Maximum number of cells (`columns` summed over lines) kept in scrollback.
    #[serde(default = "default_scrollback_max_cells")]
    pub scrollback_max_cells: usize,
    /// Named color scheme resolved by the terminal/UI layer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color_scheme: Option<String>,
    /// Default foreground color (`#RRGGBB`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub foreground: Option<String>,
    /// Default background color (`#RRGGBB`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background: Option<String>,
    /// Cursor color (`#RRGGBB`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor: Option<String>,
    /// Selection highlight color (`#RRGGBB`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selection: Option<String>,
    /// The 16 ANSI palette entries as `#RRGGBB` strings.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ansi: Option<[String; 16]>,
    /// Primary font family for the terminal.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font_family: Option<String>,
    /// Primary font size in logical pixels.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font_size: Option<u16>,
    /// Single backup/fallback font file tried for glyphs missing from the
    /// primary face. Only one value is supported (TERM-5); the terminal
    /// renderer loads it before the bundled CJK face.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backup_font: Option<String>,
    /// Legacy `fallback_fonts = [...]` list from older configs.
    ///
    /// Read-only migration input: [`ConfigDocument::sanitize`] keeps the first
    /// non-empty entry as [`Self::backup_font`], records a
    /// [`ConfigWarning::MultipleFallbackFonts`] when extra entries are dropped,
    /// and clears this field. It is never serialized again, so saving writes the
    /// single-value field.
    #[serde(default, rename = "fallback_fonts", skip_serializing)]
    pub legacy_fallback_fonts: Option<Vec<String>>,
}

impl TerminalProfile {
    /// Returns `self` with unset optional fields filled from `fallback`.
    ///
    /// Scrollback fields are concrete and always come from `self`, whether or
    /// not the profile was explicitly configured.
    #[must_use]
    pub fn inherit_from(mut self, fallback: &Self) -> Self {
        self.color_scheme = self.color_scheme.or_else(|| fallback.color_scheme.clone());
        self.foreground = self.foreground.or_else(|| fallback.foreground.clone());
        self.background = self.background.or_else(|| fallback.background.clone());
        self.cursor = self.cursor.or_else(|| fallback.cursor.clone());
        self.selection = self.selection.or_else(|| fallback.selection.clone());
        self.ansi = self.ansi.or_else(|| fallback.ansi.clone());
        self.font_family = self.font_family.or_else(|| fallback.font_family.clone());
        self.font_size = self.font_size.or(fallback.font_size);
        self.backup_font = self.backup_font.or_else(|| fallback.backup_font.clone());
        self
    }
}

impl Default for TerminalProfile {
    fn default() -> Self {
        Self {
            scrollback_lines: default_scrollback_lines(),
            scrollback_max_cells: default_scrollback_max_cells(),
            color_scheme: None,
            foreground: None,
            background: None,
            cursor: None,
            selection: None,
            ansi: None,
            font_family: None,
            font_size: None,
            backup_font: None,
            legacy_fallback_fonts: None,
        }
    }
}

/// UI preferences (`[ui]`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UiProfile {
    /// What the new-tab action (`+`) opens.
    #[serde(default)]
    pub new_tab_mode: NewTabMode,
    /// Whether the new-page action opens Quick Connect (default on).
    #[serde(default = "default_true")]
    pub new_page_quick_connect: bool,
    /// Docked panel layout shared by every window.
    #[serde(default)]
    pub layout: LayoutProfile,
    /// Whether opening additional windows is allowed.
    #[serde(default = "default_true")]
    pub multi_window_enabled: bool,
    /// UI language: `system` (follow OS), `zh-CN`, or `en-US`.
    #[serde(default = "default_ui_language")]
    pub language: String,
    /// App theme color mode (Settings → Appearance → App theme).
    #[serde(default)]
    pub appearance_mode: AppearanceMode,
    /// App theme accent preset.
    #[serde(default)]
    pub appearance_accent: AccentColor,
    /// Reduce (disable) UI animations globally (Settings → General → Motion).
    ///
    /// Persisted so the motion preference survives a restart without relying on
    /// any process environment variable.
    #[serde(default)]
    pub reduce_motion: bool,
    /// Terminal middle-click behavior.
    #[serde(default)]
    pub terminal_middle_click: MiddleClickAction,
    /// Terminal right-click behavior.
    #[serde(default)]
    pub terminal_right_click: RightClickAction,
    /// How multi-line pastes are handled.
    #[serde(default)]
    pub terminal_multi_line_paste: MultiLinePastePolicy,
    /// Copy a terminal selection to the clipboard as soon as it is made.
    #[serde(default)]
    pub terminal_auto_copy: bool,
    /// How terminal lines wider than the viewport are handled on resize / scrollback.
    #[serde(default)]
    pub terminal_wide_line_mode: WideLineMode,
    /// Last directory shown in the Local files panel (absolute path).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local_directory: Option<String>,
    /// When true, write process debug logs under `{config_dir}/logs`.
    #[serde(default)]
    pub debug_logging: bool,
    /// Confirm before closing a tab/window that still has active sessions.
    #[serde(default = "default_true")]
    pub confirm_close_session: bool,
    /// Confirm before quitting the application (last window close / Quit).
    #[serde(default = "default_true")]
    pub confirm_quit_app: bool,
    /// Keep gTerm running in the Windows notification area (常驻托盘) after the
    /// last window closes, so an enabled MCP endpoint stays reachable.
    ///
    /// Default off: closing the last window quits gTerm. Independent of
    /// [`Self::mcp_enabled`] — residency never enables MCP by itself.
    #[serde(default)]
    pub resident_in_tray: bool,
    /// When true, the GUI hosts the local MCP IPC endpoint for `yshell --mcp`.
    /// Default off: MCP is opt-in from Settings → MCP.
    #[serde(default)]
    pub mcp_enabled: bool,
    /// TCP port for the GUI MCP acceptor (`1–65535`; default 18765).
    #[serde(default = "default_mcp_port")]
    pub mcp_port: u16,
    /// Bind scope: Local (`127.0.0.1`) or LAN (`0.0.0.0`).
    #[serde(default)]
    pub mcp_listen: McpListenMode,
    /// Shared secret verified on every MCP IPC request. Optional for Local and
    /// LAN; **recommended** when [`Self::mcp_listen`] is [`McpListenMode::Lan`].
    /// Empty → mint a session token into `mcp-endpoint.json` on start.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub mcp_api_key: String,
    /// When true, AI may **view** user-created connections (not only AI-origin tabs).
    #[serde(default)]
    pub mcp_view_user_connections: bool,
    /// When true, AI may **control** user-created connections; implies view.
    #[serde(default)]
    pub mcp_control_user_connections: bool,
    /// When true, MCP `request_control` skips the consent dialog (Settings /
    /// the dialog's "don't ask again" both write this flag). Only meaningful
    /// while [`Self::mcp_enabled`] is true.
    #[serde(default)]
    pub mcp_auto_approve_control: bool,
    /// Same-conversation lifetime of an MCP control grant, in minutes
    /// (`1..=1440`; default 60). `0` is sanitized back to the default and
    /// values outside the range are clamped.
    #[serde(default = "default_mcp_control_grant_minutes")]
    pub mcp_control_grant_minutes: u32,
    /// Seconds before an unanswered MCP consent prompt auto-resolves
    /// (`1..=3600`; default 60). `0` is sanitized back to the default and
    /// values outside the range are clamped.
    #[serde(default = "default_mcp_consent_timeout_secs")]
    pub mcp_consent_timeout_secs: u32,
    /// Whether an MCP consent timeout **allows** the pending request; `false`
    /// (default) rejects it.
    #[serde(default)]
    pub mcp_consent_timeout_allow: bool,
    /// Maximum number of SFTP transfers (uploads and downloads) that run at
    /// the same time.
    ///
    /// The transfer worker keeps this many jobs in flight; everything else
    /// waits in the queue. `1` means "one transfer at a time".
    #[serde(default = "default_sftp_max_parallel_transfers")]
    pub sftp_max_parallel_transfers: usize,
    /// Whether the SFTP workspace shows the local directory pane. When false
    /// only the remote pane is shown and downloads land in
    /// [`Self::sftp_download_directory`] (or the system Downloads folder).
    #[serde(default = "default_true")]
    pub sftp_show_local_directory: bool,
    /// Default local directory for SFTP downloads while the local pane is
    /// hidden. `None` (or an empty value) uses the system Downloads folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sftp_download_directory: Option<String>,
    /// Keyboard shortcut user overrides (`[ui.keymap]`): stable binding id ->
    /// canonical chord string, or `""` for an explicitly cleared binding.
    /// Missing ids inherit the built-in default; unknown/invalid entries are
    /// ignored by the Shell (docs/design/shortcuts.md §5).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub keymap: BTreeMap<String, String>,
}

impl Default for UiProfile {
    fn default() -> Self {
        Self {
            new_tab_mode: NewTabMode::default(),
            new_page_quick_connect: true,
            layout: LayoutProfile::default(),
            multi_window_enabled: true,
            language: default_ui_language(),
            appearance_mode: AppearanceMode::default(),
            appearance_accent: AccentColor::default(),
            reduce_motion: false,
            terminal_middle_click: MiddleClickAction::default(),
            terminal_right_click: RightClickAction::default(),
            terminal_multi_line_paste: MultiLinePastePolicy::default(),
            terminal_auto_copy: false,
            terminal_wide_line_mode: WideLineMode::default(),
            local_directory: None,
            debug_logging: false,
            confirm_close_session: true,
            confirm_quit_app: true,
            resident_in_tray: false,
            mcp_enabled: false,
            mcp_port: default_mcp_port(),
            mcp_listen: McpListenMode::default(),
            mcp_api_key: String::new(),
            mcp_view_user_connections: false,
            mcp_control_user_connections: false,
            mcp_auto_approve_control: false,
            mcp_control_grant_minutes: MCP_CONTROL_GRANT_MINUTES_DEFAULT,
            mcp_consent_timeout_secs: MCP_CONSENT_TIMEOUT_SECS_DEFAULT,
            mcp_consent_timeout_allow: false,
            sftp_max_parallel_transfers: default_sftp_max_parallel_transfers(),
            sftp_show_local_directory: true,
            sftp_download_directory: None,
            keymap: BTreeMap::new(),
        }
    }
}

/// Default number of SFTP transfers that run at the same time.
pub const fn default_sftp_max_parallel_transfers() -> usize {
    4
}

/// Smallest accepted number of parallel SFTP transfers.
pub const SFTP_MAX_PARALLEL_TRANSFERS_MIN: usize = 1;

/// Largest accepted number of parallel SFTP transfers.
pub const SFTP_MAX_PARALLEL_TRANSFERS_MAX: usize = 16;

/// Clamps a configured parallel-transfer count into the supported range.
#[must_use]
pub fn clamp_sftp_max_parallel_transfers(value: usize) -> usize {
    value.clamp(
        SFTP_MAX_PARALLEL_TRANSFERS_MIN,
        SFTP_MAX_PARALLEL_TRANSFERS_MAX,
    )
}

fn default_ui_language() -> String {
    "system".to_owned()
}

/// Destination of the new-tab action.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum NewTabMode {
    /// Open the Quick Connect page.
    #[default]
    QuickConnect,
    /// Open the session editor.
    SessionEditor,
}

/// Tool panels that can be docked into the left/right panel stacks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PanelId {
    Sessions,
    /// Local filesystem browser (independent of SFTP).
    Local,
    Sftp,
    Tunnels,
    QuickCommands,
    Transfers,
    /// Host-rendered panes contributed by `panel.provider` plugins.
    Plugins,
}

impl PanelId {
    /// Returns the stable snake_case name used in configuration files.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Sessions => "sessions",
            Self::Local => "local",
            Self::Sftp => "sftp",
            Self::Tunnels => "tunnels",
            Self::QuickCommands => "quick_commands",
            Self::Transfers => "transfers",
            Self::Plugins => "plugins",
        }
    }
}

impl fmt::Display for PanelId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Side of the main window a dock region lives on (Left / Right / Bottom; no Top per D40).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PanelSide {
    Left,
    Right,
    Bottom,
}

impl PanelSide {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Right => "right",
            Self::Bottom => "bottom",
        }
    }
}

/// Six JetBrains-style anchor slots on the left and right tool stripes (D40).
///
/// * Left stripe: `LeftTop` — `LeftBottom` (top section), `BottomLeft` (bottom corner).
/// * Right stripe: `RightTop` — `RightBottom` (top section), `BottomRight` (bottom corner).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DockSlot {
    LeftTop,
    LeftBottom,
    RightTop,
    RightBottom,
    BottomLeft,
    BottomRight,
}

impl DockSlot {
    /// All six slots in canonical stripe order.
    pub const ALL: [Self; 6] = [
        Self::LeftTop,
        Self::LeftBottom,
        Self::BottomLeft,
        Self::RightTop,
        Self::RightBottom,
        Self::BottomRight,
    ];

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::LeftTop => "left_top",
            Self::LeftBottom => "left_bottom",
            Self::RightTop => "right_top",
            Self::RightBottom => "right_bottom",
            Self::BottomLeft => "bottom_left",
            Self::BottomRight => "bottom_right",
        }
    }

    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "left_top" | "left-top" => Some(Self::LeftTop),
            "left_bottom" | "left-bottom" => Some(Self::LeftBottom),
            "right_top" | "right-top" => Some(Self::RightTop),
            "right_bottom" | "right-bottom" => Some(Self::RightBottom),
            "bottom_left" | "bottom-left" => Some(Self::BottomLeft),
            "bottom_right" | "bottom-right" => Some(Self::BottomRight),
            _ => None,
        }
    }

    /// The dock region (`Left`, `Right`, or `Bottom`) this slot renders into.
    #[must_use]
    pub const fn side(self) -> PanelSide {
        match self {
            Self::LeftTop | Self::LeftBottom => PanelSide::Left,
            Self::RightTop | Self::RightBottom => PanelSide::Right,
            Self::BottomLeft | Self::BottomRight => PanelSide::Bottom,
        }
    }

    /// Paired slot sharing the same dock region.
    #[must_use]
    pub const fn pair(self) -> Self {
        match self {
            Self::LeftTop => Self::LeftBottom,
            Self::LeftBottom => Self::LeftTop,
            Self::RightTop => Self::RightBottom,
            Self::RightBottom => Self::RightTop,
            Self::BottomLeft => Self::BottomRight,
            Self::BottomRight => Self::BottomLeft,
        }
    }
}

impl fmt::Display for DockSlot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A panel placed in a left/right stack along with its collapsed state (legacy N3 shape).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PanelSlot {
    /// Which panel occupies this slot.
    pub panel: PanelId,
    /// Whether the panel is collapsed to its title bar.
    #[serde(default)]
    pub collapsed: bool,
}

/// Persisted dock layout (`[ui.layout]`).
///
/// D40 adopts the 6-slot Tool Stripe + Left/Right/Bottom layout:
/// `panel_slots` assigns each dockable panel to one of the 6 [`DockSlot`]s;
/// `active_slots` records which single panel (if any) is currently open in each
/// slot. Region dimensions (`left_width`, `right_width`, `bottom_height`) and
/// paired split ratios (`left_split_ratio`, `right_split_ratio`,
/// `bottom_split_ratio`) persist independently of which panel is open.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LayoutProfile {
    /// Legacy left stack, kept for backward-compatible config deserialization.
    #[serde(default = "default_left_panels")]
    pub left: Vec<PanelSlot>,
    /// Legacy right stack, kept for backward-compatible config deserialization.
    #[serde(default = "default_right_panels")]
    pub right: Vec<PanelSlot>,
    /// Legacy vertical split ratios for the left stack.
    #[serde(default)]
    pub left_ratios: Vec<f32>,
    /// Legacy vertical split ratios for the right stack.
    #[serde(default)]
    pub right_ratios: Vec<f32>,
    /// Persisted width of the left dock in logical pixels.
    #[serde(default = "default_left_width")]
    pub left_width: u32,
    /// Persisted width of the right dock in logical pixels.
    #[serde(default = "default_right_width")]
    pub right_width: u32,
    /// Persisted height of the bottom dock in logical pixels.
    #[serde(default = "default_bottom_height")]
    pub bottom_height: u32,
    /// Split ratio (`LeftTop` share, 0..1) when both `LeftTop` and `LeftBottom` are open.
    #[serde(default = "default_split_ratio")]
    pub left_split_ratio: f32,
    /// Split ratio (`RightTop` share, 0..1) when both `RightTop` and `RightBottom` are open.
    #[serde(default = "default_split_ratio")]
    pub right_split_ratio: f32,
    /// Split ratio (`BottomLeft` share, 0..1) when both `BottomLeft` and `BottomRight` are open.
    #[serde(default = "default_bottom_split_ratio")]
    pub bottom_split_ratio: f32,
    /// Slot assignment for each dockable panel.
    #[serde(default = "default_panel_slots")]
    pub panel_slots: BTreeMap<PanelId, DockSlot>,
    /// Active (visible) panel per slot; absent slot means hidden.
    #[serde(default = "default_active_slots")]
    pub active_slots: BTreeMap<DockSlot, PanelId>,
    /// Side collapsed automatically in narrow windows, when the user pinned one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub narrow_collapsed_side: Option<PanelSide>,
}

impl Default for LayoutProfile {
    fn default() -> Self {
        Self {
            left: default_left_panels(),
            right: default_right_panels(),
            left_ratios: Vec::new(),
            right_ratios: Vec::new(),
            left_width: default_left_width(),
            right_width: default_right_width(),
            bottom_height: default_bottom_height(),
            left_split_ratio: default_split_ratio(),
            right_split_ratio: default_split_ratio(),
            bottom_split_ratio: default_bottom_split_ratio(),
            panel_slots: default_panel_slots(),
            active_slots: default_active_slots(),
            narrow_collapsed_side: None,
        }
    }
}

/// Quick Connect preferences and history (`[quick_connect]`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuickConnectProfile {
    /// Whether Quick Connect targets are recorded in `history`.
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// Maximum number of history entries kept.
    #[serde(default = "default_quick_connect_limit")]
    pub limit: usize,
    /// Recently used targets, newest first. Targets are normalized on load.
    ///
    /// Persisted in `{config_dir}/quick_connect_history.toml`, not in `config.toml`.
    #[serde(default, skip_serializing)]
    pub history: Vec<QuickConnectEntry>,
}

impl Default for QuickConnectProfile {
    fn default() -> Self {
        Self {
            enabled: true,
            limit: default_quick_connect_limit(),
            history: Vec::new(),
        }
    }
}

/// One recorded Quick Connect target.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuickConnectEntry {
    /// Normalized target (`user@host:port` form).
    pub target: String,
    /// Unix epoch seconds of the last use; `0` means unknown.
    #[serde(default)]
    pub last_used_at: i64,
    /// Number of times this target has been used.
    #[serde(default)]
    pub use_count: u32,
}

/// Managed private key metadata (`keys`).
///
/// The private key material and its passphrase live in the secret store and are
/// only referenced by [`KeyProfile::secret_ref`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyProfile {
    /// Stable identifier referenced by `AuthMethod::PrivateKey::key_id`.
    pub id: String,
    /// User-visible label.
    #[serde(default)]
    pub label: String,
    /// Key algorithm, e.g. `ssh-ed25519`.
    #[serde(default)]
    pub algorithm: String,
    /// OpenSSH-style fingerprint of the public key.
    #[serde(default)]
    pub fingerprint: String,
    /// OpenSSH public key line derived from the private key.
    #[serde(default)]
    pub public_key: String,
    /// Secret store reference holding the private key material.
    #[serde(default)]
    pub secret_ref: String,
    /// Secret store reference holding an optional remembered passphrase.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub passphrase_secret_ref: Option<String>,
    /// Optional user comment (defaults to the key's own comment when absent).
    #[serde(default)]
    pub comment: Option<String>,
}

/// A session with all inheritable defaults resolved.
///
/// Resolution walks the session, its nearest ancestor folder, the remaining
/// ancestors up to the root folder, the document-level defaults, and finally
/// the built-in defaults. Optional fields are taken from the nearest level that
/// sets them; non-optional fields are taken from the nearest level that has the
/// corresponding section at all.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedSessionProfile {
    pub session: SessionProfile,
    pub auth: Option<AuthProfile>,
    pub proxy: Option<ProxyProfile>,
    pub sftp: SftpProfile,
    pub tunnel: TunnelProfile,
    pub appearance: AppearanceProfile,
    pub logging: LoggingProfile,
    pub terminal: TerminalProfile,
    /// Effective login script (session override, then folder chain).
    pub login_script: Option<LoginScriptProfile>,
}

impl ConfigDocument {
    /// Serializes the document as TOML.
    pub fn to_toml_string(&self) -> Result<String, toml::ser::Error> {
        toml::to_string_pretty(self)
    }

    /// Parses a document from TOML, runs migrations, and sanitizes it.
    ///
    /// Non-fatal problems found while sanitizing (invalid Quick Connect targets,
    /// invalid colors) are reported by [`Self::from_toml_str_with_warnings`].
    pub fn from_toml_str(input: &str) -> Result<Self, ConfigSchemaError> {
        Self::from_toml_str_with_warnings(input).map(|(document, _)| document)
    }

    /// Parses a document from TOML and returns the non-fatal warnings it dropped.
    pub fn from_toml_str_with_warnings(
        input: &str,
    ) -> Result<(Self, Vec<ConfigWarning>), ConfigSchemaError> {
        let value = toml::Value::from_str(input)?;
        migrate_value_with_warnings(value)
    }

    /// Finds a session anywhere in the folder tree.
    #[must_use]
    pub fn find_session(&self, id: &str) -> Option<&SessionProfile> {
        self.folders
            .iter()
            .find_map(|folder| folder.find_session(id))
    }

    /// Finds a mutable session anywhere in the folder tree.
    pub fn find_session_mut(&mut self, id: &str) -> Option<&mut SessionProfile> {
        self.folders
            .iter_mut()
            .find_map(|folder| folder.find_session_mut(id))
    }

    /// Finds a folder anywhere in the folder tree.
    #[must_use]
    pub fn find_folder(&self, id: &str) -> Option<&FolderProfile> {
        self.folders
            .iter()
            .find_map(|folder| folder.find_folder(id))
    }

    /// Finds a mutable folder anywhere in the folder tree.
    pub fn find_folder_mut(&mut self, id: &str) -> Option<&mut FolderProfile> {
        self.folders
            .iter_mut()
            .find_map(|folder| folder.find_folder_mut(id))
    }

    /// Finds a managed private key profile by id.
    #[must_use]
    pub fn find_key(&self, id: &str) -> Option<&KeyProfile> {
        self.keys.iter().find(|key| key.id == id)
    }

    /// Resolves the private key source of an auth method, preferring `key_id`.
    ///
    /// Returns `None` for non-`PrivateKey` methods. A `key_id` that does not
    /// resolve to a [`KeyProfile`] falls back to the legacy `path` when set.
    #[must_use]
    pub fn resolve_private_key_source<'a>(
        &'a self,
        method: &'a AuthMethod,
    ) -> Option<PrivateKeySource<'a>> {
        let AuthMethod::PrivateKey { key_id, path, .. } = method else {
            return None;
        };
        if let Some(key) = key_id.as_deref().and_then(|id| self.find_key(id)) {
            return Some(PrivateKeySource::Managed(key));
        }
        if !path.is_empty() {
            return Some(PrivateKeySource::Path(path));
        }
        None
    }

    /// Applies a basic edit to every matching session id and returns the count updated.
    pub fn batch_edit_basic<'a>(
        &mut self,
        ids: impl IntoIterator<Item = &'a str>,
        edit: &SessionBasicEdit,
    ) -> usize {
        ids.into_iter()
            .filter(|id| {
                self.find_session_mut(id)
                    .map(|session| session.apply_basic_edit(edit))
                    .is_some()
            })
            .count()
    }

    /// Removes a session anywhere in the folder tree.
    pub fn remove_session(&mut self, id: &str) -> Option<SessionProfile> {
        self.folders
            .iter_mut()
            .find_map(|folder| folder.remove_session(id))
    }

    /// Resolves a session against its ancestor folders, document defaults, and
    /// built-in defaults.
    #[must_use]
    pub fn resolve_session(&self, id: &str) -> Option<ResolvedSessionProfile> {
        let (session, folder_chain) = self.find_session_with_folder_chain(id)?;
        Some(self.resolve_session_parts(session, &folder_chain))
    }

    /// Resolves a not-yet-saved session that is being edited for `folder_id`
    /// (Session Editor previews: the draft's explicit fields win, then the
    /// target folder chain, then the document defaults and built-in defaults).
    #[must_use]
    pub fn resolve_session_draft(
        &self,
        session: &SessionProfile,
        folder_id: &str,
    ) -> ResolvedSessionProfile {
        let folder_chain = self.folder_chain_to(folder_id);
        self.resolve_session_parts(session, &folder_chain)
    }

    /// Returns the session's own configured auth (inline `session.auth` or legacy `auth_profiles` lookup).
    #[must_use]
    pub fn resolve_session_own_auth<'a>(
        &'a self,
        session: &'a SessionProfile,
    ) -> Option<&'a AuthProfile> {
        session.auth.as_ref().or_else(|| {
            session
                .auth_profile_id
                .as_deref()
                .and_then(|id| self.auth_profiles.get(id))
        })
    }

    /// Returns a folder's own configured auth (inline `folder.auth` or legacy `auth_profiles` lookup).
    #[must_use]
    pub fn resolve_folder_own_auth<'a>(
        &'a self,
        folder: &'a FolderProfile,
    ) -> Option<&'a AuthProfile> {
        folder.auth.as_ref().or_else(|| {
            folder
                .auth_profile_id
                .as_deref()
                .and_then(|id| self.auth_profiles.get(id))
        })
    }

    /// Merges a session (or draft) over its nearest-first folder chain and the
    /// document defaults.
    fn resolve_session_parts(
        &self,
        session: &SessionProfile,
        folder_chain: &[&FolderProfile],
    ) -> ResolvedSessionProfile {
        let mut resolved_session = session.clone();
        let explicit = session.explicit_pages_or_inferred();

        // --- Connection page: page-level inherit by session type -------------
        if !explicit.connection {
            match session.session_type {
                SessionType::Ssh => {
                    let connection = folder_chain
                        .iter()
                        .find_map(|folder| folder.ssh_connection.as_ref())
                        .cloned()
                        .unwrap_or_default();
                    resolved_session.host = connection.host;
                    resolved_session.port = connection.port;
                    resolved_session.encoding = connection.encoding;
                }
                SessionType::Telnet => {
                    let connection = folder_chain
                        .iter()
                        .find_map(|folder| folder.telnet_connection.as_ref())
                        .cloned()
                        .unwrap_or_default();
                    resolved_session.host = connection.host;
                    resolved_session.port = connection.port;
                    resolved_session.encoding = connection.encoding;
                    resolved_session.telnet = Some(TelnetProfile {
                        local_echo: connection.local_echo,
                    });
                }
                SessionType::Serial => {
                    let connection = folder_chain
                        .iter()
                        .find_map(|folder| folder.serial_connection.as_ref())
                        .cloned()
                        .unwrap_or_default();
                    resolved_session.host = connection.serial.port.clone();
                    resolved_session.port = 0;
                    resolved_session.encoding = connection.encoding;
                    resolved_session.serial = Some(connection.serial);
                }
                SessionType::Local => {
                    resolved_session.host.clear();
                    resolved_session.port = 0;
                    resolved_session.encoding = Encoding::Utf8;
                }
            }
        }

        // --- Authentication page (SSH): username + auth + algorithms --------
        let auth = if session.session_type == SessionType::Ssh {
            if !explicit.authentication {
                let inherited = folder_chain.iter().find_map(|folder| {
                    if let Some(page) = folder.ssh_authentication.as_ref() {
                        Some((
                            page.username.clone(),
                            page.auth.clone(),
                            page.auth_profile_id.clone(),
                            page.algorithms.clone(),
                        ))
                    } else if folder.auth.is_some() || folder.auth_profile_id.is_some() {
                        Some((
                            None,
                            folder.auth.clone(),
                            folder.auth_profile_id.clone(),
                            None,
                        ))
                    } else {
                        None
                    }
                });
                let (username, own_auth, auth_profile_id, algorithms) =
                    inherited.unwrap_or((None, None, None, None));
                resolved_session.username = username;
                resolved_session.auth = own_auth;
                resolved_session.auth_profile_id = auth_profile_id;
                resolved_session.algorithms = algorithms;
            }
            resolved_session.auth.clone().or_else(|| {
                resolved_session
                    .auth_profile_id
                    .as_deref()
                    .and_then(|id| self.auth_profiles.get(id))
                    .cloned()
            })
        } else {
            self.resolve_session_own_auth(session).cloned().or_else(|| {
                folder_chain
                    .iter()
                    .find_map(|folder| self.resolve_folder_own_auth(folder))
                    .cloned()
            })
        };

        let appearance = nearest_or(
            std::iter::once(session.appearance.as_ref())
                .chain(folder_chain.iter().map(|folder| folder.appearance.as_ref())),
            &self.appearance,
        )
        .clone();
        let logging = nearest_or(
            std::iter::once(session.logging.as_ref())
                .chain(folder_chain.iter().map(|folder| folder.logging.as_ref())),
            &self.logging,
        )
        .clone();
        let terminal = resolve_terminal_profile(session, folder_chain, &self.terminal);
        let proxy_profile_id = session.proxy_profile_id.as_deref().or_else(|| {
            folder_chain
                .iter()
                .find_map(|folder| folder.proxy_profile_id.as_deref())
        });
        let sftp = nearest_or(
            std::iter::once(session.sftp.as_ref())
                .chain(folder_chain.iter().map(|folder| folder.sftp.as_ref())),
            &self.sftp,
        )
        .clone();
        let tunnel = nearest_or(
            std::iter::once(session.tunnel.as_ref())
                .chain(folder_chain.iter().map(|folder| folder.tunnel.as_ref())),
            &self.tunnel,
        )
        .clone();
        let login_script = std::iter::once(session.login_script.as_ref())
            .chain(
                folder_chain
                    .iter()
                    .map(|folder| folder.login_script.as_ref()),
            )
            .flatten()
            .next()
            .cloned();

        ResolvedSessionProfile {
            auth,
            proxy: proxy_profile_id
                .and_then(|proxy_id| self.proxy_profiles.get(proxy_id))
                .cloned(),
            sftp,
            tunnel,
            appearance,
            logging,
            terminal,
            login_script,
            session: resolved_session,
        }
    }

    /// Folder chain to `folder_id`, nearest ancestor (the folder itself) first.
    ///
    /// Unknown ids resolve to an empty chain, so callers fall back to the
    /// document defaults instead of failing.
    #[must_use]
    pub fn folder_chain_to(&self, folder_id: &str) -> Vec<&FolderProfile> {
        fn path<'a>(
            folder: &'a FolderProfile,
            id: &str,
            chain: &mut Vec<&'a FolderProfile>,
        ) -> bool {
            chain.push(folder);
            if folder.id == id {
                return true;
            }
            for child in &folder.folders {
                if path(child, id, chain) {
                    return true;
                }
            }
            chain.pop();
            false
        }

        let mut chain = Vec::new();
        for folder in &self.folders {
            if path(folder, folder_id, &mut chain) {
                chain.reverse();
                return chain;
            }
        }
        Vec::new()
    }

    /// Drops invalid Quick Connect entries and clears invalid theme values,
    /// returning a warning for every change.
    ///
    /// Invalid Quick Connect targets are removed; valid targets are rewritten to
    /// their canonical `user@host:port` form. Invalid colors (`#RRGGBB` expected)
    /// are cleared so resolution falls back to the next level.
    pub fn sanitize(&mut self) -> Vec<ConfigWarning> {
        let mut warnings = Vec::new();

        self.quick_connect
            .history
            .retain_mut(|entry| match parse_quick_connect(&entry.target) {
                Ok(target) => {
                    entry.target = target.canonical();
                    true
                }
                Err(error) => {
                    warnings.push(ConfigWarning::InvalidQuickConnectTarget {
                        target: std::mem::take(&mut entry.target),
                        error,
                    });
                    false
                }
            });

        sanitize_terminal_colors(&mut self.terminal, "terminal", &mut warnings);
        sanitize_terminal_fonts(&mut self.terminal, "terminal", &mut warnings);
        sanitize_sftp_profile(&mut self.sftp);
        sanitize_tunnel_profile(&mut self.tunnel);
        self.ui.sftp_max_parallel_transfers =
            clamp_sftp_max_parallel_transfers(self.ui.sftp_max_parallel_transfers);
        if self.ui.mcp_port == 0 {
            self.ui.mcp_port = default_mcp_port();
        }
        self.ui.mcp_control_grant_minutes = if self.ui.mcp_control_grant_minutes == 0 {
            MCP_CONTROL_GRANT_MINUTES_DEFAULT
        } else {
            self.ui
                .mcp_control_grant_minutes
                .clamp(MCP_CONTROL_GRANT_MINUTES_MIN, MCP_CONTROL_GRANT_MINUTES_MAX)
        };
        self.ui.mcp_consent_timeout_secs = if self.ui.mcp_consent_timeout_secs == 0 {
            MCP_CONSENT_TIMEOUT_SECS_DEFAULT
        } else {
            self.ui
                .mcp_consent_timeout_secs
                .clamp(MCP_CONSENT_TIMEOUT_SECS_MIN, MCP_CONSENT_TIMEOUT_SECS_MAX)
        };
        // Control implies View (D34 / contract §14.3).
        if self.ui.mcp_control_user_connections {
            self.ui.mcp_view_user_connections = true;
        }
        // LAN without a key cannot stay enabled.
        if self.ui.mcp_listen == McpListenMode::Lan && self.ui.mcp_api_key.trim().is_empty() {
            self.ui.mcp_enabled = false;
        }
        for folder in &mut self.folders {
            let prefix = format!("folders[{}]", folder.id);
            sanitize_folder(folder, &prefix, &mut warnings);
        }
        // Quick Command groups: normalize on load. Blank, multi-line or
        // over-long names are dropped; missing/duplicate ids are repaired;
        // entries beyond the group cap are dropped. Groups are independent of
        // rows so legacy flat configs (no group table, no `group_id` field)
        // load unchanged with every command ungrouped.
        let mut seen_quick_command_group_ids = std::collections::BTreeSet::new();
        self.quick_command_groups.retain_mut(|group| {
            group.name = group.name.trim().to_owned();
            if group.name.is_empty()
                || group.name.chars().any(|ch| ch == '\n' || ch == '\r')
                || group.name.chars().count() > QUICK_COMMAND_GROUP_NAME_MAX_CHARS
            {
                return false;
            }
            if group.id.trim().is_empty() || !seen_quick_command_group_ids.insert(group.id.clone())
            {
                group.id = crate::ids::generate_opaque_id("quick-command-group");
                seen_quick_command_group_ids.insert(group.id.clone());
            }
            true
        });
        if self.quick_command_groups.len() > QUICK_COMMAND_GROUPS_MAX {
            warnings.push(ConfigWarning::StorageNotice {
                message: format!(
                    "quick_commands: dropped {} group(s) beyond the maximum of {QUICK_COMMAND_GROUPS_MAX}",
                    self.quick_command_groups.len() - QUICK_COMMAND_GROUPS_MAX
                ),
            });
            self.quick_command_groups.truncate(QUICK_COMMAND_GROUPS_MAX);
            seen_quick_command_group_ids = self
                .quick_command_groups
                .iter()
                .map(|group| group.id.clone())
                .collect();
        }
        // Quick Commands: normalize on load. Empty label/command rows cannot
        // be run or edited meaningfully and are dropped; missing or duplicate
        // ids are replaced so every row has a stable CRUD identity. Unknown
        // group ids (deleted group / hand-edited TOML) fall back to ungrouped
        // rather than dropping the command.
        let mut seen_quick_command_ids = std::collections::BTreeSet::new();
        self.quick_commands.retain_mut(|entry| {
            entry.label = entry.label.trim().to_owned();
            entry.command = entry.command.trim().to_owned();
            entry.group_id = entry.group_id.trim().to_owned();
            // The editor accepts single-line values only; rows hand-edited into
            // a multi-line or over-long shape are dropped on load just like
            // blank rows, so the persisted list always matches what the panel
            // can edit and run.
            if entry.label.is_empty()
                || entry.command.is_empty()
                || entry.label.chars().any(|ch| ch == '\n' || ch == '\r')
                || entry.command.chars().any(|ch| ch == '\n' || ch == '\r')
                || entry.label.chars().count() > QUICK_COMMAND_LABEL_MAX_CHARS
                || entry.command.chars().count() > QUICK_COMMAND_COMMAND_MAX_CHARS
            {
                return false;
            }
            if entry.id.trim().is_empty() || !seen_quick_command_ids.insert(entry.id.clone()) {
                entry.id = crate::ids::generate_opaque_id("quick-command");
                seen_quick_command_ids.insert(entry.id.clone());
            }
            if !entry.group_id.is_empty() && !seen_quick_command_group_ids.contains(&entry.group_id)
            {
                entry.group_id.clear();
            }
            true
        });

        warnings
    }

    /// Walks the folder tree to a session, returning the session and the chain
    /// of folders that contain it (nearest ancestor first).
    fn find_session_with_folder_chain<'a>(
        &'a self,
        id: &str,
    ) -> Option<(&'a SessionProfile, Vec<&'a FolderProfile>)> {
        fn walk<'a>(
            folder: &'a FolderProfile,
            id: &str,
            chain: &mut Vec<&'a FolderProfile>,
        ) -> Option<&'a SessionProfile> {
            chain.push(folder);
            if let Some(session) = folder.sessions.iter().find(|session| session.id == id) {
                return Some(session);
            }
            for child in &folder.folders {
                if let Some(session) = walk(child, id, chain) {
                    return Some(session);
                }
            }
            chain.pop();
            None
        }

        for folder in &self.folders {
            let mut chain = Vec::new();
            if let Some(session) = walk(folder, id, &mut chain) {
                chain.reverse();
                return Some((session, chain));
            }
        }
        None
    }
}

/// Non-fatal problems detected while loading configuration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfigWarning {
    /// A Quick Connect history entry was dropped because its target is invalid.
    InvalidQuickConnectTarget {
        target: String,
        error: QuickConnectError,
    },
    /// A color value was not `#RRGGBB` and was cleared.
    InvalidColor {
        location: String,
        field: &'static str,
        value: String,
    },
    /// An ANSI palette entry was not `#RRGGBB`; the whole palette was cleared.
    InvalidAnsiColor {
        location: String,
        index: usize,
        value: String,
    },
    /// A font size of `0` was cleared.
    InvalidFontSize { location: String },
    /// A legacy `fallback_fonts` list held more than one entry; only the first
    /// became `backup_font` (TERM-5).
    MultipleFallbackFonts {
        location: String,
        kept: String,
        dropped: usize,
    },
    /// Inline color overrides were promoted into a named user theme.
    MigratedColorOverrides {
        location: String,
        theme_id: String,
        theme_name: String,
    },
    /// Non-fatal notice from session/key file stores or legacy migration.
    StorageNotice { message: String },
}

impl fmt::Display for ConfigWarning {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidQuickConnectTarget { target, error } => write!(
                f,
                "dropped invalid quick connect history target '{target}': {error}"
            ),
            Self::InvalidColor {
                location,
                field,
                value,
            } => write!(
                f,
                "cleared invalid color '{value}' at {location}.{field} (expected #RRGGBB)"
            ),
            Self::InvalidAnsiColor {
                location,
                index,
                value,
            } => write!(
                f,
                "cleared ANSI palette at {location} because entry {index} ('{value}') is not #RRGGBB"
            ),
            Self::InvalidFontSize { location } => {
                write!(f, "cleared font size 0 at {location}.font_size")
            }
            Self::MultipleFallbackFonts {
                location,
                kept,
                dropped,
            } => write!(
                f,
                "kept only fallback font '{kept}' at {location}; dropped {dropped} extra entr{}",
                if *dropped == 1 { "y" } else { "ies" }
            ),
            Self::MigratedColorOverrides {
                location,
                theme_id,
                theme_name,
            } => write!(
                f,
                "migrated inline color overrides at {location} into theme '{theme_name}' ({theme_id})"
            ),
            Self::StorageNotice { message } => f.write_str(message),
        }
    }
}

/// Schema/migration parse errors.
#[derive(Debug)]
pub enum ConfigSchemaError {
    TomlDe(toml::de::Error),
    UnsupportedVersion(u32),
    MissingVersion,
}

impl fmt::Display for ConfigSchemaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TomlDe(error) => write!(f, "invalid TOML configuration: {error}"),
            Self::UnsupportedVersion(version) => {
                write!(f, "unsupported configuration schema version {version}")
            }
            Self::MissingVersion => f.write_str("missing configuration schema_version"),
        }
    }
}

impl std::error::Error for ConfigSchemaError {}

impl From<toml::de::Error> for ConfigSchemaError {
    fn from(value: toml::de::Error) -> Self {
        Self::TomlDe(value)
    }
}

/// Migrates a parsed TOML value into the current schema.
pub fn migrate_value(value: toml::Value) -> Result<ConfigDocument, ConfigSchemaError> {
    migrate_value_with_warnings(value).map(|(document, _)| document)
}

/// Migrates a parsed TOML value into the current schema and reports warnings.
///
/// Older schema versions are read as-is: every section added since version 1
/// carries `#[serde(default)]`, so missing sections fall back to defaults and
/// only the version marker needs rewriting.
pub fn migrate_value_with_warnings(
    mut value: toml::Value,
) -> Result<(ConfigDocument, Vec<ConfigWarning>), ConfigSchemaError> {
    let version = value
        .get("schema_version")
        .and_then(toml::Value::as_integer)
        .ok_or(ConfigSchemaError::MissingVersion)?;
    if version < 0 {
        return Err(ConfigSchemaError::UnsupportedVersion(version as u32));
    }
    let version = version as u32;
    if version > SCHEMA_VERSION {
        return Err(ConfigSchemaError::UnsupportedVersion(version));
    }

    value["schema_version"] = toml::Value::Integer(i64::from(SCHEMA_VERSION));
    let mut document: ConfigDocument =
        toml::Value::try_into(value).map_err(ConfigSchemaError::TomlDe)?;
    let warnings = document.sanitize();
    Ok((document, warnings))
}

/// Returns the nearest present level, falling back to the document defaults.
fn nearest_or<'a, T>(levels: impl IntoIterator<Item = Option<&'a T>>, fallback: &'a T) -> &'a T {
    levels.into_iter().flatten().next().unwrap_or(fallback)
}

/// Resolves the terminal profile: session > nearest ancestor folder > … > root
/// folder > global > built-in defaults.
fn resolve_terminal_profile(
    session: &SessionProfile,
    folder_chain: &[&FolderProfile],
    global: &TerminalProfile,
) -> TerminalProfile {
    // `folder_chain` is nearest-ancestor-first; folding from the root down lets
    // every nearer level override the resolved farther levels.
    let mut resolved = global.clone();
    for folder in folder_chain.iter().rev() {
        if let Some(terminal) = folder.terminal.as_ref() {
            resolved = terminal.clone().inherit_from(&resolved);
        }
    }
    if let Some(terminal) = session.terminal.as_ref() {
        resolved = terminal.clone().inherit_from(&resolved);
    }
    resolved
}

/// Clears terminal theme values that are not `#RRGGBB`, recording warnings.
fn sanitize_terminal_colors(
    terminal: &mut TerminalProfile,
    location: &str,
    warnings: &mut Vec<ConfigWarning>,
) {
    let fields: [(&'static str, &mut Option<String>); 4] = [
        ("foreground", &mut terminal.foreground),
        ("background", &mut terminal.background),
        ("cursor", &mut terminal.cursor),
        ("selection", &mut terminal.selection),
    ];
    for (field, slot) in fields {
        let invalid = slot.as_deref().filter(|value| !is_hex_color(value));
        if let Some(value) = invalid {
            warnings.push(ConfigWarning::InvalidColor {
                location: location.to_owned(),
                field,
                value: value.to_owned(),
            });
            *slot = None;
        }
    }

    if let Some(ansi) = terminal.ansi.as_ref() {
        if let Some((index, value)) = ansi
            .iter()
            .enumerate()
            .find(|(_, value)| !is_hex_color(value))
        {
            warnings.push(ConfigWarning::InvalidAnsiColor {
                location: location.to_owned(),
                index,
                value: value.clone(),
            });
            terminal.ansi = None;
        }
    }

    if terminal.font_size == Some(0) {
        warnings.push(ConfigWarning::InvalidFontSize {
            location: location.to_owned(),
        });
        terminal.font_size = None;
    }
}

/// Migrates the legacy multi-value `fallback_fonts` list into the single
/// `backup_font` field (TERM-5) and normalizes the single value.
///
/// The first non-empty legacy entry is kept; extra entries are dropped with a
/// [`ConfigWarning::MultipleFallbackFonts`] warning. The legacy field is always
/// cleared so the next save writes the single-value schema.
fn sanitize_terminal_fonts(
    terminal: &mut TerminalProfile,
    location: &str,
    warnings: &mut Vec<ConfigWarning>,
) {
    if let Some(legacy) = terminal.legacy_fallback_fonts.take() {
        let entries: Vec<String> = legacy
            .into_iter()
            .map(|entry| entry.trim().to_owned())
            .filter(|entry| !entry.is_empty())
            .collect();
        if terminal.backup_font.is_none() {
            terminal.backup_font = entries.first().cloned();
        }
        if entries.len() > 1 {
            let kept_is_entry = terminal
                .backup_font
                .as_ref()
                .is_some_and(|kept| entries.iter().any(|entry| entry == kept));
            let dropped = entries.len() - usize::from(kept_is_entry);
            if dropped > 0 {
                warnings.push(ConfigWarning::MultipleFallbackFonts {
                    location: location.to_owned(),
                    kept: terminal.backup_font.clone().unwrap_or_default(),
                    dropped,
                });
            }
        }
    }

    if terminal
        .backup_font
        .as_deref()
        .is_some_and(|value| value.trim().is_empty())
    {
        terminal.backup_font = None;
    } else if let Some(value) = terminal.backup_font.as_mut() {
        let trimmed = value.trim().to_owned();
        if *value != trimmed {
            *value = trimmed;
        }
    }
}

/// Recursively sanitizes a folder and every session/descendant folder.
fn sanitize_folder(folder: &mut FolderProfile, prefix: &str, warnings: &mut Vec<ConfigWarning>) {
    if let Some(section) = folder.terminal.as_mut() {
        let location = format!("{prefix}.terminal");
        sanitize_terminal_colors(section, &location, warnings);
        sanitize_terminal_fonts(section, &location, warnings);
    }
    if let Some(section) = folder.sftp.as_mut() {
        sanitize_sftp_profile(section);
    }
    if let Some(script) = folder.login_script.as_mut() {
        sanitize_login_script(script);
    }
    if let Some(tunnel) = folder.tunnel.as_mut() {
        sanitize_tunnel_profile(tunnel);
    }
    sanitize_notes(&mut folder.notes);
    for session in &mut folder.sessions {
        sanitize_session_entry(session);
        if let Some(section) = session.terminal.as_mut() {
            let location = format!("{prefix}.sessions[{}].terminal", session.id);
            sanitize_terminal_colors(section, &location, warnings);
            sanitize_terminal_fonts(section, &location, warnings);
        }
        if let Some(section) = session.sftp.as_mut() {
            sanitize_sftp_profile(section);
        }
        if let Some(script) = session.login_script.as_mut() {
            sanitize_login_script(script);
        }
        if let Some(tunnel) = session.tunnel.as_mut() {
            sanitize_tunnel_profile(tunnel);
        }
        sanitize_notes(&mut session.notes);
    }
    for child in &mut folder.folders {
        let child_prefix = format!("{prefix}.folders[{}]", child.id);
        sanitize_folder(child, &child_prefix, warnings);
    }
}

/// Trims notes; an empty note means "no notes".
fn sanitize_notes(notes: &mut Option<String>) {
    *notes = notes
        .take()
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty());
}

/// Trims tunnel display names; an empty name means "unnamed".
fn sanitize_tunnel_profile(profile: &mut TunnelProfile) {
    for forward in &mut profile.forwards {
        forward.name = forward
            .name
            .take()
            .map(|value| value.trim().to_owned())
            .filter(|value| !value.is_empty());
        forward.socks5_username = forward
            .socks5_username
            .take()
            .map(|value| value.trim().to_owned())
            .filter(|value| !value.is_empty());
        if forward.socks5_username.is_none() || forward.kind != TunnelForwardKind::Dynamic {
            // Credentials only make sense for a Dynamic SOCKS5 listener and a
            // password without a username can never authenticate.
            forward.socks5_username = None;
            forward.socks5_password = None;
        }
    }
}

/// Trims the session icon reference; an empty value means "default icon".
fn sanitize_session_entry(session: &mut SessionProfile) {
    session.icon = session
        .icon
        .take()
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty());
}

/// Trims the configured external editor; an empty value means "system default".
fn sanitize_sftp_profile(section: &mut SftpProfile) {
    section.external_editor = section
        .external_editor
        .take()
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty());
}

/// Largest accepted login-script wait, so a stray value cannot hang a connect.
pub const LOGIN_STEP_MAX_WAIT_MILLIS: u64 = 60_000;

/// Normalizes login-script steps: trims names, fills empty names, clamps waits.
fn sanitize_login_script(script: &mut LoginScriptProfile) {
    for (index, step) in script.steps.iter_mut().enumerate() {
        step.name = step.name.trim().to_owned();
        if step.name.is_empty() {
            step.name = format!("Step {}", index + 1);
        }
        if let LoginStepAction::Wait { millis } = &mut step.action {
            *millis = (*millis).min(LOGIN_STEP_MAX_WAIT_MILLIS);
        }
    }
}

/// Returns whether `value` is a `#RRGGBB` color string.
fn is_hex_color(value: &str) -> bool {
    let Some(digits) = value.strip_prefix('#') else {
        return false;
    };
    digits.len() == 6 && digits.chars().all(|ch| ch.is_ascii_hexdigit())
}

const fn default_ssh_port() -> u16 {
    22
}

fn default_theme() -> String {
    "system".to_owned()
}

fn default_terminal_font_family() -> String {
    "monospace".to_owned()
}

const fn default_font_size() -> u16 {
    13
}

const fn default_true() -> bool {
    true
}

fn default_log_format() -> String {
    "text".to_owned()
}

const fn default_scrollback_lines() -> usize {
    10_000
}

const fn default_scrollback_max_cells() -> usize {
    2_000_000
}

const fn default_quick_connect_limit() -> usize {
    20
}

const fn default_serial_baud_rate() -> u32 {
    115_200
}

const fn default_serial_data_bits() -> u8 {
    8
}

fn is_default_serial_baud_rate(value: &u32) -> bool {
    *value == default_serial_baud_rate()
}

fn is_default_serial_data_bits(value: &u8) -> bool {
    *value == default_serial_data_bits()
}

fn is_default_value<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}

fn is_false(value: &bool) -> bool {
    !*value
}

fn is_true(value: &bool) -> bool {
    *value
}

const fn default_left_width() -> u32 {
    260
}

const fn default_right_width() -> u32 {
    280
}

const fn default_bottom_height() -> u32 {
    260
}

const fn default_split_ratio() -> f32 {
    0.5
}

const fn default_bottom_split_ratio() -> f32 {
    0.62
}

fn default_panel_slots() -> BTreeMap<PanelId, DockSlot> {
    BTreeMap::from([
        (PanelId::Sessions, DockSlot::LeftTop),
        (PanelId::Sftp, DockSlot::BottomLeft),
        (PanelId::Transfers, DockSlot::BottomRight),
        (PanelId::Tunnels, DockSlot::RightTop),
        (PanelId::QuickCommands, DockSlot::RightBottom),
        (PanelId::Plugins, DockSlot::LeftBottom),
    ])
}

fn default_active_slots() -> BTreeMap<DockSlot, PanelId> {
    BTreeMap::from([(DockSlot::LeftTop, PanelId::Sessions)])
}

fn default_left_panels() -> Vec<PanelSlot> {
    vec![PanelSlot {
        panel: PanelId::Sessions,
        collapsed: false,
    }]
}

fn default_right_panels() -> Vec<PanelSlot> {
    [PanelId::Tunnels, PanelId::QuickCommands]
        .into_iter()
        .map(|panel| PanelSlot {
            panel,
            collapsed: false,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_document() -> ConfigDocument {
        let mut document = ConfigDocument {
            sftp: SftpProfile {
                enabled: true,
                initial_directory: Some("/srv".to_owned()),
                ..SftpProfile::default()
            },
            ..ConfigDocument::default()
        };
        document.auth_profiles.insert(
            "auth-1".to_owned(),
            AuthProfile {
                id: "auth-1".to_owned(),
                name: "Key".to_owned(),
                method: AuthMethod::Agent,
            },
        );
        let mut session = SessionProfile::new("session-1", "Prod", "example.com");
        session.auth_profile_id = Some("auth-1".to_owned());
        document.folders.push(FolderProfile {
            sessions: vec![session],
            ..FolderProfile::new("folder-1", "Servers")
        });
        document
    }

    fn sample_ui() -> UiProfile {
        UiProfile {
            new_tab_mode: NewTabMode::SessionEditor,
            layout: LayoutProfile {
                left: vec![
                    PanelSlot {
                        panel: PanelId::Sessions,
                        collapsed: true,
                    },
                    PanelSlot {
                        panel: PanelId::Tunnels,
                        collapsed: false,
                    },
                ],
                right: vec![PanelSlot {
                    panel: PanelId::Transfers,
                    collapsed: false,
                }],
                left_ratios: vec![0.4],
                right_ratios: Vec::new(),
                left_width: 260,
                right_width: 380,
                narrow_collapsed_side: Some(PanelSide::Right),
                ..LayoutProfile::default()
            },
            multi_window_enabled: false,
            reduce_motion: true,
            ..UiProfile::default()
        }
    }

    #[test]
    fn toml_round_trip_preserves_global_profiles_not_folders_or_keys() {
        let mut document = sample_document();
        document.ui = sample_ui();
        document.quick_connect = QuickConnectProfile {
            enabled: false,
            limit: 5,
            history: vec![QuickConnectEntry {
                target: "alice@example.com:2200".to_owned(),
                last_used_at: 1_725_000_000,
                use_count: 3,
            }],
        };
        document.keys = vec![KeyProfile {
            id: "key-1".to_owned(),
            label: "Work".to_owned(),
            algorithm: "ssh-ed25519".to_owned(),
            fingerprint: "SHA256:abc".to_owned(),
            public_key: "ssh-ed25519 AAAA work".to_owned(),
            secret_ref: "local://yshell/keys/key-1/material".to_owned(),
            passphrase_secret_ref: None,
            comment: Some("work key".to_owned()),
        }];
        document.folders[0].terminal = Some(TerminalProfile {
            font_size: Some(15),
            ..TerminalProfile::default()
        });
        document
            .find_session_mut("session-1")
            .expect("session")
            .terminal = Some(TerminalProfile {
            color_scheme: Some("Ayu Mirage".to_owned()),
            foreground: Some("#c0c0c0".to_owned()),
            background: None,
            cursor: Some("#ffffff".to_owned()),
            selection: None,
            ansi: Some(std::array::from_fn(|_| "#000000".to_owned())),
            font_family: Some("JetBrains Mono".to_owned()),
            font_size: Some(14),
            backup_font: Some("Noto Sans Mono CJK".to_owned()),
            ..TerminalProfile::default()
        });

        let toml = document.to_toml_string().expect("serialize");
        assert!(
            !toml.contains("[[folders]]") && !toml.contains("folders"),
            "folders must not serialize into config.toml"
        );
        assert!(
            !toml.contains("[[keys]]") && !toml.contains("secret_ref"),
            "keys must not serialize into config.toml"
        );
        assert!(
            !toml.contains("auth_profiles")
                && !toml.contains("proxy_profiles")
                && !toml.contains("[[quick_connect.history]]")
                && !toml.contains("[tunnel]"),
            "externalized sections must not serialize into config.toml:\n{toml}"
        );
        let parsed = ConfigDocument::from_toml_str(&toml).expect("parse");

        assert_eq!(parsed.ui, document.ui);
        assert_eq!(parsed.quick_connect.enabled, document.quick_connect.enabled);
        assert_eq!(parsed.quick_connect.limit, document.quick_connect.limit);
        assert!(parsed.quick_connect.history.is_empty());
        assert!(parsed.auth_profiles.is_empty());
        assert!(parsed.proxy_profiles.is_empty());
        assert!(parsed.folders.is_empty());
        assert!(parsed.keys.is_empty());
    }

    #[test]
    fn resolves_document_defaults_and_references() {
        let resolved = sample_document()
            .resolve_session("session-1")
            .expect("session should resolve");

        assert_eq!(resolved.sftp.initial_directory.as_deref(), Some("/srv"));
        assert_eq!(resolved.auth.expect("auth").name, "Key");
    }

    #[test]
    fn terminal_profile_defaults_and_overrides_resolve() {
        let mut document = sample_document();
        assert_eq!(document.terminal.scrollback_lines, 10_000);
        assert_eq!(document.terminal.scrollback_max_cells, 2_000_000);
        assert_eq!(
            document
                .resolve_session("session-1")
                .expect("resolve")
                .terminal,
            TerminalProfile::default()
        );

        document.terminal.scrollback_lines = 500;
        document.terminal.scrollback_max_cells = 50_000;
        document.terminal.font_family = Some("Global Mono".to_owned());
        document
            .find_session_mut("session-1")
            .expect("session")
            .terminal = Some(TerminalProfile {
            scrollback_lines: 42,
            scrollback_max_cells: 4_200,
            font_size: Some(16),
            ..TerminalProfile::default()
        });

        let resolved = document.resolve_session("session-1").expect("resolve");
        assert_eq!(resolved.terminal.scrollback_lines, 42);
        assert_eq!(resolved.terminal.scrollback_max_cells, 4_200);
        assert_eq!(resolved.terminal.font_size, Some(16));
        // A nearer level that omits an optional field inherits it.
        assert_eq!(
            resolved.terminal.font_family.as_deref(),
            Some("Global Mono")
        );

        let toml = document.to_toml_string().expect("serialize");
        let reparsed = ConfigDocument::from_toml_str(&toml).expect("parse");
        assert_eq!(reparsed.terminal, document.terminal);
        assert!(
            reparsed.folders.is_empty(),
            "folders live on disk, not in config.toml"
        );
    }

    #[test]
    fn draft_resolution_uses_target_folder_chain_and_document_defaults() {
        let mut document = sample_document();
        // root folder -> child folder, both with terminal overrides.
        document
            .find_folder_mut("folder-1")
            .expect("folder")
            .terminal = Some(TerminalProfile {
            color_scheme: Some("nord".to_owned()),
            font_size: Some(13),
            ..TerminalProfile::default()
        });
        document
            .find_folder_mut("folder-1")
            .expect("folder")
            .folders
            .push(FolderProfile {
                terminal: Some(TerminalProfile {
                    color_scheme: Some("dracula".to_owned()),
                    ..TerminalProfile::default()
                }),
                ..FolderProfile::new("folder-2", "Nested")
            });
        document.terminal.font_family = Some("Global Mono".to_owned());

        let chain: Vec<&str> = document
            .folder_chain_to("folder-2")
            .iter()
            .map(|folder| folder.id.as_str())
            .collect();
        assert_eq!(chain, ["folder-2", "folder-1"], "nearest ancestor first");

        let draft = SessionProfile::new("draft", "Draft", "example.com");
        let resolved = document.resolve_session_draft(&draft, "folder-2");
        assert_eq!(resolved.terminal.color_scheme.as_deref(), Some("dracula"));
        // The draft inherits the nested chain: folder-2 -> folder-1 -> global.
        assert_eq!(resolved.terminal.font_size, Some(13));
        assert_eq!(
            resolved.terminal.font_family.as_deref(),
            Some("Global Mono"),
            "the draft inherits document defaults"
        );

        // A draft override wins over the whole chain but keeps the other fields.
        let mut draft = draft;
        draft.terminal = Some(TerminalProfile {
            color_scheme: Some("one-dark".to_owned()),
            ..TerminalProfile::default()
        });
        let resolved = document.resolve_session_draft(&draft, "folder-2");
        assert_eq!(resolved.terminal.color_scheme.as_deref(), Some("one-dark"));
        assert_eq!(resolved.terminal.font_size, Some(13));

        // Unknown target folder: the draft still resolves against the document.
        let resolved = document.resolve_session_draft(&draft, "missing-folder");
        assert_eq!(resolved.terminal.color_scheme.as_deref(), Some("one-dark"));
        assert_eq!(
            resolved.terminal.font_family.as_deref(),
            Some("Global Mono")
        );
        assert!(document.folder_chain_to("missing-folder").is_empty());
    }

    #[test]
    fn folder_chain_to_returns_empty_for_unknown_ids() {
        let document = sample_document();
        assert!(document.folder_chain_to("nope").is_empty());
        assert_eq!(document.folder_chain_to("folder-1").len(), 1);
    }

    #[test]
    fn terminal_profile_defaults_fill_missing_toml_keys() {
        let parsed = ConfigDocument::from_toml_str("schema_version = 1\n").expect("parse");
        assert_eq!(parsed.terminal, TerminalProfile::default());
    }

    #[test]
    fn keyboard_interactive_auth_profile_round_trips() {
        let mut session = SessionProfile::new("s-kbdint", "Kbd", "example.test");
        session.auth = Some(AuthProfile {
            id: "auth-kbdint".to_owned(),
            name: "Keyboard Interactive".to_owned(),
            method: AuthMethod::KeyboardInteractive {
                secret_key: "local://yshell/auth-kbdint/keyboard-interactive".to_owned(),
            },
        });

        let session_toml = toml::to_string(&session).expect("serialize session");
        let parsed_session: SessionProfile = toml::from_str(&session_toml).expect("parse session");
        assert_eq!(parsed_session, session);

        let document = ConfigDocument {
            auth_profiles: BTreeMap::from([(
                "auth-kbdint".to_owned(),
                session.auth.clone().expect("auth"),
            )]),
            ..ConfigDocument::default()
        };
        let config_toml = document.to_toml_string().expect("serialize config");
        assert!(!config_toml.contains("auth_profiles"));
        let reparsed = ConfigDocument::from_toml_str(&config_toml).expect("parse");
        assert!(reparsed.auth_profiles.is_empty());
    }

    #[test]
    fn batch_edits_basic_fields() {
        let mut document = sample_document();
        let edit = SessionBasicEdit {
            port: Some(2200),
            username: Some("deploy".to_owned()),
            username_set: true,
            ..SessionBasicEdit::default()
        };

        assert_eq!(
            document.batch_edit_basic(["session-1"].into_iter(), &edit),
            1
        );
        let session = document.find_session("session-1").expect("edited");
        assert_eq!(session.port, 2200);
        assert_eq!(session.username.as_deref(), Some("deploy"));
    }

    #[test]
    fn removes_session_from_folder_tree() {
        let mut document = sample_document();

        let removed = document
            .remove_session("session-1")
            .expect("removed session");

        assert_eq!(removed.id, "session-1");
        assert!(document.find_session("session-1").is_none());
    }

    #[test]
    fn migrates_schema_zero_to_current() {
        let parsed = ConfigDocument::from_toml_str("schema_version = 0\n").expect("migration");

        assert_eq!(SCHEMA_VERSION, 2);
        assert_eq!(parsed.schema_version, SCHEMA_VERSION);
        assert!(parsed.folders.is_empty());
    }

    #[test]
    fn migrates_schema_one_document_preserving_data() {
        let input = r#"
schema_version = 1

[terminal]
scrollback_lines = 2_000

[[folders]]
id = "root"
name = "Root"

[[folders.sessions]]
id = "legacy"
name = "Legacy"
host = "example.test"
auth_profile_id = "auth-key"

[folders.sessions.terminal]
scrollback_lines = 500

[auth_profiles.auth-key]
id = "auth-key"
name = "Legacy key"
[auth_profiles.auth-key.method]
type = "private_key"
path = "/home/me/.ssh/id_ed25519"
"#;

        let parsed = ConfigDocument::from_toml_str(input).expect("v1 migration");

        assert_eq!(parsed.schema_version, 2);
        assert_eq!(parsed.terminal.scrollback_lines, 2_000);
        let session = parsed.find_session("legacy").expect("session survives");
        assert_eq!(session.host, "example.test");
        // Legacy SSH sessions stay SSH with default encoding and no
        // Telnet/serial/algorithm overrides.
        assert_eq!(session.session_type, SessionType::Ssh);
        assert_eq!(session.encoding, Encoding::default());
        assert!(session.telnet.is_none());
        assert!(session.serial.is_none());
        assert!(session.algorithms.is_none());
        assert_eq!(
            session
                .terminal
                .as_ref()
                .expect("override")
                .scrollback_lines,
            500
        );
        assert_eq!(parsed.ui, UiProfile::default());
        assert_eq!(parsed.quick_connect, QuickConnectProfile::default());
        assert!(parsed.keys.is_empty());

        let auth = parsed.auth_profiles.get("auth-key").expect("auth");
        assert_eq!(
            auth.method.private_key_path(),
            Some("/home/me/.ssh/id_ed25519")
        );
        assert_eq!(auth.method.private_key_id(), None);
    }

    #[test]
    fn migrates_multiple_fallback_fonts_to_one_backup_font() {
        let input = r#"
schema_version = 2

[terminal]
font_family = "JetBrains Mono"
font_size = 15
fallback_fonts = ["/fonts/first.ttf", "/fonts/second.ttf", "  "]

[[folders]]
id = "root"
name = "Root"

[[folders.sessions]]
id = "legacy-session"
name = "Legacy"
host = "example.test"

[folders.sessions.terminal]
fallback_fonts = ["/fonts/session-only.ttf"]
"#;

        let (parsed, warnings) = ConfigDocument::from_toml_str_with_warnings(input).expect("parse");

        // Primary font survives; only the first legacy entry becomes the backup.
        assert_eq!(
            parsed.terminal.font_family.as_deref(),
            Some("JetBrains Mono")
        );
        assert_eq!(parsed.terminal.font_size, Some(15));
        assert_eq!(
            parsed.terminal.backup_font.as_deref(),
            Some("/fonts/first.ttf")
        );
        assert_eq!(parsed.terminal.legacy_fallback_fonts, None);
        let session_terminal = parsed
            .find_session("legacy-session")
            .and_then(|session| session.terminal.as_ref())
            .expect("session terminal override");
        assert_eq!(
            session_terminal.backup_font.as_deref(),
            Some("/fonts/session-only.ttf")
        );
        assert_eq!(session_terminal.legacy_fallback_fonts, None);

        // Resolution keeps the primary font and the nearest backup font.
        let resolved = parsed.resolve_session("legacy-session").expect("resolve");
        assert_eq!(
            resolved.terminal.font_family.as_deref(),
            Some("JetBrains Mono")
        );
        assert_eq!(
            resolved.terminal.backup_font.as_deref(),
            Some("/fonts/session-only.ttf")
        );

        // The dropped extra entry is reported once, with the kept value.
        let dropped: Vec<&ConfigWarning> = warnings
            .iter()
            .filter(|warning| matches!(warning, ConfigWarning::MultipleFallbackFonts { .. }))
            .collect();
        assert_eq!(dropped.len(), 1, "warnings: {warnings:?}");
        let ConfigWarning::MultipleFallbackFonts {
            location,
            kept,
            dropped,
        } = dropped[0]
        else {
            unreachable!()
        };
        assert_eq!(location, "terminal");
        assert_eq!(kept, "/fonts/first.ttf");
        assert_eq!(*dropped, 1);

        // A single legacy entry migrates silently (no warning).
        let single = r#"
schema_version = 2

[terminal]
fallback_fonts = ["/fonts/only.ttf"]
"#;
        let (single, warnings) =
            ConfigDocument::from_toml_str_with_warnings(single).expect("parse single");
        assert_eq!(
            single.terminal.backup_font.as_deref(),
            Some("/fonts/only.ttf")
        );
        assert!(!warnings
            .iter()
            .any(|warning| matches!(warning, ConfigWarning::MultipleFallbackFonts { .. })));

        // Saving writes the single-value field and never the legacy array.
        let toml = parsed.to_toml_string().expect("serialize");
        assert!(toml.contains("backup_font = \"/fonts/first.ttf\""));
        assert!(!toml.contains("fallback_fonts"));
    }

    #[test]
    fn rejects_future_schema_version() {
        let error = ConfigDocument::from_toml_str("schema_version = 99\n")
            .expect_err("future version must be rejected");

        assert!(matches!(error, ConfigSchemaError::UnsupportedVersion(99)));
    }

    #[test]
    fn ui_section_defaults_and_round_trips() {
        let defaulted = ConfigDocument::from_toml_str("schema_version = 2\n").expect("parse");
        assert_eq!(defaulted.ui.new_tab_mode, NewTabMode::QuickConnect);
        assert!(defaulted.ui.multi_window_enabled);
        assert_eq!(
            defaulted.ui.layout.left,
            vec![PanelSlot {
                panel: PanelId::Sessions,
                collapsed: false
            }]
        );
        assert_eq!(
            defaulted.ui.layout.right,
            vec![
                PanelSlot {
                    panel: PanelId::Tunnels,
                    collapsed: false
                },
                PanelSlot {
                    panel: PanelId::QuickCommands,
                    collapsed: false
                },
            ]
        );
        assert_eq!(defaulted.ui.layout.left_width, 260);
        assert_eq!(defaulted.ui.layout.right_width, 280);
        assert_eq!(defaulted.ui.layout.narrow_collapsed_side, None);
        assert_eq!(
            defaulted.ui.layout.panel_slots.get(&PanelId::Plugins),
            Some(&DockSlot::LeftBottom)
        );

        let document = ConfigDocument {
            ui: sample_ui(),
            ..ConfigDocument::default()
        };
        let toml = document.to_toml_string().expect("serialize");
        // `new_tab_mode` uses the documented kebab-case spelling.
        assert!(toml.contains("new_tab_mode = \"session-editor\""));
        assert!(toml.contains("narrow_collapsed_side = \"right\""));
        let reparsed = ConfigDocument::from_toml_str(&toml).expect("parse");
        assert_eq!(reparsed.ui, document.ui);
    }

    #[test]
    fn ui_section_parses_partial_values() {
        let parsed = ConfigDocument::from_toml_str(
            r#"
schema_version = 2

[ui]
new_tab_mode = "session-editor"
multi_window_enabled = false

[ui.layout]
left_width = 300

[[ui.layout.right]]
panel = "quick_commands"
collapsed = true
"#,
        )
        .expect("parse");

        assert_eq!(parsed.ui.new_tab_mode, NewTabMode::SessionEditor);
        assert!(!parsed.ui.multi_window_enabled);
        assert_eq!(parsed.ui.layout.left_width, 300);
        // Unspecified fields keep their defaults.
        assert_eq!(parsed.ui.layout.left.len(), 1);
        assert_eq!(parsed.ui.layout.right_width, 280);
        assert!(!parsed.ui.reduce_motion);
        assert!(parsed.ui.confirm_close_session);
        assert!(parsed.ui.confirm_quit_app);
        assert_eq!(
            parsed.ui.layout.right,
            vec![PanelSlot {
                panel: PanelId::QuickCommands,
                collapsed: true
            }]
        );
    }

    #[test]
    fn confirmations_default_to_on_for_existing_configs() {
        let parsed = ConfigDocument::from_toml_str("schema_version = 2\n").expect("parse");
        assert!(parsed.ui.confirm_close_session);
        assert!(parsed.ui.confirm_quit_app);
    }

    #[test]
    fn resident_in_tray_defaults_off_and_round_trips() {
        // 旧配置没有这个字段：默认关闭（窗口全关即退出），且常驻不会顺带打开 MCP。
        let defaulted = ConfigDocument::from_toml_str("schema_version = 2\n").expect("parse");
        assert!(!defaulted.ui.resident_in_tray);
        assert!(!defaulted.ui.mcp_enabled);
        assert!(!UiProfile::default().resident_in_tray);

        let mut document = ConfigDocument::default();
        document.ui.resident_in_tray = true;
        let toml = document.to_toml_string().expect("serialize");
        assert!(toml.contains("resident_in_tray = true"));
        let reparsed = ConfigDocument::from_toml_str(&toml).expect("parse");
        assert!(reparsed.ui.resident_in_tray);
        // 与 mcp_enabled 独立：常驻打开不代表 MCP 打开。
        assert!(!reparsed.ui.mcp_enabled);
    }

    #[test]
    fn panel_id_serializes_as_snake_case() {
        let cases = [
            (PanelId::Sessions, "sessions"),
            (PanelId::Local, "local"),
            (PanelId::Sftp, "sftp"),
            (PanelId::Tunnels, "tunnels"),
            (PanelId::QuickCommands, "quick_commands"),
            (PanelId::Transfers, "transfers"),
            (PanelId::Plugins, "plugins"),
        ];
        for (panel, expected) in cases {
            let value = toml::Value::try_from(panel).expect("serialize");
            assert_eq!(value.as_str(), Some(expected));
            assert_eq!(PanelId::as_str(panel), expected);
        }
    }

    #[test]
    fn quick_connect_defaults_and_round_trip() {
        let defaulted = QuickConnectProfile::default();
        assert!(defaulted.enabled);
        assert_eq!(defaulted.limit, 20);
        assert!(defaulted.history.is_empty());

        let document = ConfigDocument {
            quick_connect: QuickConnectProfile {
                enabled: true,
                limit: 20,
                history: vec![QuickConnectEntry {
                    target: "root@1.1.1.1:12345".to_owned(),
                    last_used_at: 42,
                    use_count: 2,
                }],
            },
            ..ConfigDocument::default()
        };

        let toml = document.to_toml_string().expect("serialize");
        assert!(!toml.contains("history"));
        let reparsed = ConfigDocument::from_toml_str(&toml).expect("parse");
        assert_eq!(
            reparsed.quick_connect.enabled,
            document.quick_connect.enabled
        );
        assert_eq!(reparsed.quick_connect.limit, document.quick_connect.limit);
        assert!(reparsed.quick_connect.history.is_empty());
    }

    #[test]
    fn sanitize_normalizes_and_drops_invalid_quick_targets() {
        let input = r#"
schema_version = 2

[quick_connect]
limit = 20

[[quick_connect.history]]
target = "ssh://bob@example.com:2222/ignored"
use_count = 1

[[quick_connect.history]]
target = "not a host"

[[quick_links]]
id = "legacy"
label = "Legacy"
target = "example.com"

"#;

        let (parsed, warnings) = ConfigDocument::from_toml_str_with_warnings(input).expect("parse");

        assert_eq!(parsed.quick_connect.history.len(), 1);
        assert_eq!(
            parsed.quick_connect.history[0].target,
            "bob@example.com:2222"
        );
        assert!(warnings.iter().any(|warning| matches!(
            warning,
            ConfigWarning::InvalidQuickConnectTarget { target, .. } if target == "not a host"
        )));
        // 快速链接已下线：旧配置里的 `[[quick_links]]` 直接忽略（不再解析/写回）。
        assert!(!warnings
            .iter()
            .any(|warning| warning.to_string().contains("quick link")));
    }

    #[test]
    fn folder_inheritance_resolves_nearest_overrides_field_by_field() {
        let input = r##"
schema_version = 2

[terminal]
scrollback_lines = 5_000
scrollback_max_cells = 100_000
font_family = "Global Mono"
color_scheme = "Global Scheme"

[appearance]
theme = "dark"

[logging]
enabled = true
format = "raw"

[[folders]]
id = "root"
name = "Root"

[folders.terminal]
font_size = 16

[[folders.folders]]
id = "child"
name = "Child"

[folders.folders.terminal]
color_scheme = "Child Scheme"

[folders.folders.appearance]
theme = "light"

[folders.folders.logging]
enabled = false
format = "text"

[[folders.folders.folders]]
id = "leaf"
name = "Leaf"

[folders.folders.folders.terminal]
background = "#101010"

[[folders.folders.folders.sessions]]
id = "s1"
name = "Nested"
host = "example.test"

[folders.folders.folders.sessions.terminal]
foreground = "#abcdef"
font_size = 18

[[folders.sessions]]
id = "s2"
name = "Root level"
host = "example.test"
"##;

        let document = ConfigDocument::from_toml_str(input).expect("parse");

        let nested = document.resolve_session("s1").expect("resolve nested");
        assert_eq!(nested.terminal.foreground.as_deref(), Some("#abcdef"));
        // Session level wins over the folder levels.
        assert_eq!(nested.terminal.font_size, Some(18));
        assert_eq!(nested.terminal.background.as_deref(), Some("#101010"));
        assert_eq!(
            nested.terminal.color_scheme.as_deref(),
            Some("Child Scheme")
        );
        // Unset at every nearer level, so the global value survives.
        assert_eq!(nested.terminal.font_family.as_deref(), Some("Global Mono"));
        // Appearance/logging resolve to the nearest ancestor section that sets
        // the profile at all (child), not the global section.
        assert_eq!(nested.appearance.theme, "light");
        assert_eq!(nested.appearance.font_size, 13);
        assert!(!nested.logging.enabled);
        assert_eq!(nested.logging.format, "text");

        let root_level = document.resolve_session("s2").expect("resolve root");
        assert_eq!(root_level.terminal.font_size, Some(16));
        assert_eq!(
            root_level.terminal.color_scheme.as_deref(),
            Some("Global Scheme")
        );
        assert_eq!(root_level.appearance.theme, "dark");
        assert!(root_level.logging.enabled);
        assert_eq!(root_level.logging.format, "raw");
    }

    #[test]
    fn ui_appearance_and_terminal_defaults_apply_and_round_trip() {
        let document = ConfigDocument::from_toml_str("schema_version = 2\n").expect("minimal");
        assert_eq!(document.ui.appearance_mode, AppearanceMode::System);
        assert_eq!(document.ui.appearance_accent, AccentColor::FollowSystem);
        assert!(!document.ui.reduce_motion);
        assert_eq!(document.ui.terminal_middle_click, MiddleClickAction::Paste);
        assert_eq!(
            document.ui.terminal_right_click,
            RightClickAction::ContextMenu
        );
        assert_eq!(
            document.ui.terminal_multi_line_paste,
            MultiLinePastePolicy::Ask
        );
        assert!(!document.ui.terminal_auto_copy);
        assert_eq!(document.ui.terminal_wide_line_mode, WideLineMode::Truncate);
        assert_eq!(document.sftp.conflict_action, SftpConflictAction::Ask);
        assert!(document.sftp.show_hidden);
        assert!(document.sftp.external_editor.is_none());

        let input = r##"
schema_version = 2

[ui]
appearance_mode = "light"
appearance_accent = "teal"
reduce_motion = true
terminal_middle_click = "do_nothing"
terminal_right_click = "paste"
terminal_multi_line_paste = "block"
terminal_auto_copy = true
terminal_wide_line_mode = "wrap"

[sftp]
show_hidden = false
conflict_action = "replace"
external_editor = "code"
"##;
        let document = ConfigDocument::from_toml_str(input).expect("parse");
        assert_eq!(document.ui.appearance_mode, AppearanceMode::Light);
        assert_eq!(document.ui.appearance_accent, AccentColor::Teal);
        assert!(document.ui.reduce_motion);
        assert_eq!(
            document.ui.terminal_middle_click,
            MiddleClickAction::DoNothing
        );
        assert_eq!(document.ui.terminal_right_click, RightClickAction::Paste);
        assert_eq!(
            document.ui.terminal_multi_line_paste,
            MultiLinePastePolicy::Block
        );
        assert!(document.ui.terminal_auto_copy);
        assert_eq!(document.ui.terminal_wide_line_mode, WideLineMode::Wrap);
        assert!(!document.sftp.show_hidden);
        assert_eq!(document.sftp.conflict_action, SftpConflictAction::Replace);
        assert_eq!(document.sftp.external_editor.as_deref(), Some("code"));

        let serialized = document.to_toml_string().expect("serialize");
        let reparsed = ConfigDocument::from_toml_str(&serialized).expect("reparse");
        assert_eq!(reparsed.ui, document.ui);
        assert_eq!(reparsed.sftp, document.sftp);
    }

    #[test]
    fn sftp_local_directory_visibility_and_download_directory_round_trip() {
        let defaulted = ConfigDocument::from_toml_str("schema_version = 2\n").expect("parse");
        assert!(defaulted.ui.sftp_show_local_directory);
        assert_eq!(defaulted.ui.sftp_download_directory, None);
        assert!(UiProfile::default().sftp_show_local_directory);
        assert_eq!(UiProfile::default().sftp_download_directory, None);

        let document = ConfigDocument::from_toml_str(
            r#"
schema_version = 2

[ui]
sftp_show_local_directory = false
sftp_download_directory = "D:\\Downloads\\yshell"
"#,
        )
        .expect("parse");
        assert!(!document.ui.sftp_show_local_directory);
        assert_eq!(
            document.ui.sftp_download_directory.as_deref(),
            Some("D:\\Downloads\\yshell")
        );

        let serialized = document.to_toml_string().expect("serialize");
        assert!(serialized.contains("sftp_show_local_directory = false"));
        assert!(serialized.contains("sftp_download_directory = "));
        let reparsed = ConfigDocument::from_toml_str(&serialized).expect("reparse");
        assert_eq!(reparsed.ui, document.ui);
    }

    #[test]
    fn folder_level_auth_proxy_sftp_tunnel_and_login_script_inherit() {
        let mut document = ConfigDocument::default();
        document.auth_profiles.insert(
            "auth-folder".to_owned(),
            AuthProfile {
                id: "auth-folder".to_owned(),
                name: "Folder key".to_owned(),
                method: AuthMethod::Agent,
            },
        );
        document.proxy_profiles.insert(
            "proxy-folder".to_owned(),
            ProxyProfile {
                id: "proxy-folder".to_owned(),
                name: "Folder proxy".to_owned(),
                plugin_id: None,
                protocol: ProxyProtocol::Socks5,
                host: "proxy.test".to_owned(),
                port: 1080,
                username: None,
                resolve_dns_by_proxy: true,
                password_secret_key: None,
            },
        );

        let mut folder = FolderProfile::new("folder", "Folder");
        folder.auth_profile_id = Some("auth-folder".to_owned());
        folder.proxy_profile_id = Some("proxy-folder".to_owned());
        folder.sftp = Some(SftpProfile {
            show_hidden: false,
            ..SftpProfile::default()
        });
        folder.tunnel = Some(TunnelProfile {
            forwards: vec![TunnelForward {
                name: Some("db".to_owned()),
                enabled: true,
                kind: TunnelForwardKind::Local,
                bind_host: "127.0.0.1".to_owned(),
                bind_port: 8080,
                target_host: "db.test".to_owned(),
                target_port: 5432,
                socks5_username: None,
                socks5_password: None,
            }],
        });
        folder.login_script = Some(LoginScriptProfile {
            steps: vec![LoginStep {
                name: "wait".to_owned(),
                action: LoginStepAction::Wait { millis: 250 },
            }],
        });
        folder
            .sessions
            .push(SessionProfile::new("inherited", "Inherited", "host.test"));
        document.folders.push(folder);

        let resolved = document.resolve_session("inherited").expect("resolve");
        assert!(resolved.auth.is_some());
        assert!(resolved.proxy.is_some());
        assert!(!resolved.sftp.show_hidden);
        assert_eq!(resolved.tunnel.forwards.len(), 1);
        assert_eq!(
            resolved
                .login_script
                .as_ref()
                .expect("inherited login script")
                .steps
                .len(),
            1
        );

        // Session-level values win over the folder.
        let mut explicit = SessionProfile::new("explicit", "Explicit", "host.test");
        explicit.sftp = Some(SftpProfile {
            show_hidden: true,
            ..SftpProfile::default()
        });
        explicit.login_script = Some(LoginScriptProfile { steps: Vec::new() });
        document.folders[0].sessions.push(explicit);

        let resolved = document
            .resolve_session("explicit")
            .expect("resolve explicit");
        assert!(resolved.sftp.show_hidden);
        assert!(resolved
            .login_script
            .as_ref()
            .is_some_and(LoginScriptProfile::is_empty));
    }

    #[test]
    fn folder_connection_defaults_inherit_by_session_type() {
        let mut document = ConfigDocument::default();
        let mut folder = FolderProfile::new("ops", "Ops");
        folder.ssh_connection = Some(SshConnectionProfile {
            host: "ssh.ops.test".to_owned(),
            port: 2222,
            encoding: Encoding::Utf8,
        });
        folder.telnet_connection = Some(TelnetConnectionProfile {
            host: "telnet.ops.test".to_owned(),
            port: 2323,
            encoding: Encoding::Utf8,
            local_echo: TelnetLocalEcho::ForceLocal,
        });
        folder.serial_connection = Some(SerialConnectionProfile {
            serial: SerialProfile {
                port: "COM7".to_owned(),
                baud_rate: 9600,
                ..SerialProfile::default()
            },
            encoding: Encoding::Utf8,
        });

        let inherit = Some(SessionExplicitPages {
            connection: false,
            authentication: false,
        });
        let mut ssh = SessionProfile::new("ssh", "SSH", "ignored.example");
        ssh.explicit_pages = inherit;
        folder.sessions.push(ssh);
        let mut telnet = SessionProfile::new_telnet("telnet", "Telnet", "ignored", 1);
        telnet.explicit_pages = inherit;
        folder.sessions.push(telnet);
        let mut serial = SessionProfile::new_serial(
            "serial",
            "Serial",
            SerialProfile {
                port: "COM1".to_owned(),
                ..SerialProfile::default()
            },
        );
        serial.explicit_pages = inherit;
        folder.sessions.push(serial);
        let mut local = SessionProfile::new_local("local", "Local");
        local.explicit_pages = inherit;
        folder.sessions.push(local);

        // Nearest folder wins over its parent.
        let mut child = FolderProfile::new("child", "Child");
        child.ssh_connection = Some(SshConnectionProfile {
            host: "ssh.child.test".to_owned(),
            port: 2200,
            encoding: Encoding::Utf8,
        });
        let mut child_ssh = SessionProfile::new("child-ssh", "Child SSH", "ignored");
        child_ssh.explicit_pages = inherit;
        child.sessions.push(child_ssh);
        folder.folders.push(child);
        document.folders.push(folder);

        let resolved = document.resolve_session("ssh").expect("ssh resolve");
        assert_eq!(resolved.session.host, "ssh.ops.test");
        assert_eq!(resolved.session.port, 2222);
        let resolved = document.resolve_session("telnet").expect("telnet resolve");
        assert_eq!(resolved.session.host, "telnet.ops.test");
        assert_eq!(resolved.session.port, 2323);
        assert_eq!(
            resolved.session.effective_telnet().local_echo,
            TelnetLocalEcho::ForceLocal
        );
        let resolved = document.resolve_session("serial").expect("serial resolve");
        assert_eq!(resolved.session.host, "COM7");
        assert_eq!(resolved.session.effective_serial().baud_rate, 9600);
        assert_eq!(resolved.session.port, 0);
        let local = document.resolve_session("local").expect("local resolve");
        assert!(local.session.host.is_empty());
        assert_eq!(local.session.port, 0);
        let child = document
            .resolve_session("child-ssh")
            .expect("child resolve");
        assert_eq!(child.session.host, "ssh.child.test");
        assert_eq!(child.session.port, 2200);

        // An explicit Connection page keeps the session's own values.
        let explicit = SessionProfile::new("explicit", "Explicit", "own.example");
        document.folders[0].sessions.push(explicit);
        let resolved = document
            .resolve_session("explicit")
            .expect("explicit resolve");
        assert_eq!(resolved.session.host, "own.example");
        assert_eq!(resolved.session.port, 22);
    }

    #[test]
    fn folder_authentication_page_inherits_username_auth_and_algorithms() {
        let mut document = ConfigDocument::default();
        let policy = yshell_ssh::SshAlgorithmPolicy::default();
        let mut folder = FolderProfile::new("ops", "Ops");
        folder.ssh_authentication = Some(SshAuthenticationProfile {
            username: Some("ops-user".to_owned()),
            auth: Some(AuthProfile {
                id: "auth-ops".to_owned(),
                name: "Ops agent".to_owned(),
                method: AuthMethod::Agent,
            }),
            auth_profile_id: None,
            algorithms: Some(policy.clone()),
        });
        let mut ssh = SessionProfile::new("ssh", "SSH", "host.test");
        ssh.username = Some("own-user".to_owned());
        ssh.explicit_pages = Some(SessionExplicitPages {
            connection: true,
            authentication: false,
        });
        folder.sessions.push(ssh);
        document.folders.push(folder);

        let resolved = document.resolve_session("ssh").expect("resolve");
        assert_eq!(resolved.session.username.as_deref(), Some("ops-user"));
        assert_eq!(
            resolved.auth.as_ref().map(|auth| auth.id.as_str()),
            Some("auth-ops")
        );
        assert_eq!(resolved.session.effective_algorithms(), policy);

        // Draft preview with an inheriting Authentication page resolves the same.
        let mut draft = SessionProfile::new("draft", "Draft", "host.test");
        draft.explicit_pages = Some(SessionExplicitPages {
            connection: true,
            authentication: false,
        });
        let preview = document.resolve_session_draft(&draft, "ops");
        assert_eq!(preview.session.username.as_deref(), Some("ops-user"));
        assert!(preview.auth.is_some());
    }

    #[test]
    fn legacy_session_without_markers_keeps_explicit_connection() {
        let mut document = ConfigDocument::default();
        let mut folder = FolderProfile::new("ops", "Ops");
        folder.ssh_connection = Some(SshConnectionProfile {
            host: "folder.test".to_owned(),
            port: 2222,
            encoding: Encoding::Utf8,
        });
        let legacy = SessionProfile::new("legacy", "Legacy", "legacy.test");
        assert!(legacy.explicit_pages.is_none());
        folder.sessions.push(legacy);
        document.folders.push(folder);

        let resolved = document.resolve_session("legacy").expect("resolve");
        assert_eq!(resolved.session.host, "legacy.test");
        assert_eq!(resolved.session.port, 22);
    }

    #[test]
    fn login_script_and_icon_are_sanitized() {
        let input = r##"
schema_version = 2

[[folders]]
id = "f"
name = "F"

[[folders.sessions]]
id = "s"
name = "S"
host = "h"
icon = "  /icons/server.png  "

[folders.sessions.login_script]
steps = [
  { name = "  ", action = { kind = "wait", millis = 999_999 } },
  { name = " login ", action = { kind = "keys", keys = "echo hi\n", tokens = true } },
]

[[folders.sessions]]
id = "empty-icon"
name = "Empty"
host = "h"
icon = "   "
"##;
        let document = ConfigDocument::from_toml_str(input).expect("parse");
        let session = document.find_session("s").expect("session");
        assert_eq!(session.icon.as_deref(), Some("/icons/server.png"));
        let script = session.login_script.as_ref().expect("script");
        assert_eq!(script.steps[0].name, "Step 1");
        assert!(matches!(
            script.steps[0].action,
            LoginStepAction::Wait { millis } if millis == LOGIN_STEP_MAX_WAIT_MILLIS
        ));
        assert_eq!(script.steps[1].name, "login");
        assert!(matches!(
            &script.steps[1].action,
            LoginStepAction::Keys { keys, tokens } if keys == "echo hi\n" && *tokens
        ));
        assert!(document
            .find_session("empty-icon")
            .expect("empty icon session")
            .icon
            .is_none());
    }

    #[test]
    fn notes_and_tunnel_metadata_are_sanitized() {
        let input = r##"
schema_version = 2

[[folders]]
id = "f"
name = "F"
notes = "  folder note  "

[folders.tunnel]
forwards = [{ name = "  db  ", enabled = false, kind = "local", bind_host = "127.0.0.1", bind_port = 8080, target_host = "db.test", target_port = 5432 }]

[[folders.sessions]]
id = "s"
name = "S"
host = "h"
notes = "   "

[folders.sessions.tunnel]
forwards = [{ name = "  ", enabled = true, kind = "local", bind_host = "127.0.0.1", bind_port = 8081, target_host = "x.test", target_port = 1 }]
"##;
        let document = ConfigDocument::from_toml_str(input).expect("parse");
        let folder = &document.folders[0];
        assert_eq!(folder.notes.as_deref(), Some("folder note"));
        let folder_tunnel = folder.tunnel.as_ref().expect("folder tunnel");
        assert_eq!(folder_tunnel.forwards[0].name.as_deref(), Some("db"));
        assert!(!folder_tunnel.forwards[0].enabled);

        let session = document.find_session("s").expect("session");
        assert!(session.notes.is_none());
        let session_tunnel = session.tunnel.as_ref().expect("session tunnel");
        assert!(session_tunnel.forwards[0].name.is_none());
        assert!(session_tunnel.forwards[0].enabled);
    }

    #[test]
    fn tunnel_socks5_credentials_are_kept_only_for_dynamic_forwards_and_trimmed() {
        let input = r##"
schema_version = 2

[[folders]]
id = "f"
name = "F"

[folders.tunnel]
forwards = [
  { name = "socks", enabled = true, kind = "dynamic", bind_host = "127.0.0.1", bind_port = 1080, target_host = "", target_port = 0, socks5_username = "  alice  ", socks5_password = " p@ss word " },
  { name = "local", enabled = true, kind = "local", bind_host = "127.0.0.1", bind_port = 8080, target_host = "db.test", target_port = 5432, socks5_username = "bob", socks5_password = "x" },
  { name = "noauth", enabled = true, kind = "dynamic", bind_host = "127.0.0.1", bind_port = 1081, target_host = "", target_port = 0, socks5_username = "   ", socks5_password = "orphan" },
]

[[folders.sessions]]
id = "s"
name = "S"
host = "h"
"##;
        let document = ConfigDocument::from_toml_str(input).expect("parse");
        let forwards = &document.folders[0]
            .tunnel
            .as_ref()
            .expect("tunnel")
            .forwards;
        assert_eq!(forwards[0].socks5_username.as_deref(), Some("alice"));
        assert_eq!(
            forwards[0].socks5_password.as_deref(),
            Some(" p@ss word "),
            "passwords are kept verbatim (spaces may be part of the secret)"
        );
        assert_eq!(forwards[1].socks5_username, None, "auth is Dynamic-only");
        assert_eq!(forwards[1].socks5_password, None);
        assert_eq!(
            forwards[2].socks5_username, None,
            "blank username = no auth"
        );
        assert_eq!(forwards[2].socks5_password, None);

        // Session files serialize through the session store; verify the
        // forward's own TOML keeps configured credentials and omits absent /
        // orphaned ones (old configs without these fields stay unchanged).
        let socks_toml = toml::to_string(&forwards[0]).expect("serialize socks forward");
        assert!(socks_toml.contains("socks5_username = \"alice\""));
        assert!(socks_toml.contains("socks5_password = \" p@ss word \""));
        let local_toml = toml::to_string(&forwards[1]).expect("serialize local forward");
        assert!(!local_toml.contains("socks5"), "{local_toml}");
        let noauth_toml = toml::to_string(&forwards[2]).expect("serialize noauth forward");
        assert!(!noauth_toml.contains("socks5"), "{noauth_toml}");
        assert!(!noauth_toml.contains("orphan"), "{noauth_toml}");
        // Legacy forwards without the auth fields still parse as no-auth.
        let legacy = r#"kind = "dynamic"
bind_host = "127.0.0.1"
bind_port = 1080
target_host = ""
target_port = 0
"#;
        let parsed: TunnelForward = toml::from_str(legacy).expect("legacy forward");
        assert_eq!(parsed.socks5_username, None);
        assert_eq!(parsed.socks5_password, None);
        assert!(
            parsed.enabled,
            "legacy forwards keep the default On-connect flag"
        );
    }

    #[test]
    fn folder_without_overrides_inherits_global_profiles() {
        let input = r##"
schema_version = 2

[appearance]
theme = "dark"
font_family = "Global Mono"
font_size = 15

[[folders]]
id = "root"
name = "Root"

[[folders.sessions]]
id = "s1"
name = "S"
host = "example.test"
"##;

        let document = ConfigDocument::from_toml_str(input).expect("parse");
        let resolved = document.resolve_session("s1").expect("resolve");

        assert_eq!(resolved.appearance.theme, "dark");
        assert_eq!(resolved.appearance.font_family, "Global Mono");
        assert_eq!(resolved.appearance.font_size, 15);
    }

    #[test]
    fn session_without_overrides_uses_global_profiles() {
        let document = sample_document();
        let resolved = document.resolve_session("session-1").expect("resolve");

        assert_eq!(resolved.terminal, document.terminal);
        assert_eq!(resolved.appearance, document.appearance);
        assert_eq!(resolved.logging, document.logging);
    }

    #[test]
    fn sanitize_clears_invalid_colors_and_falls_back() {
        let input = r##"
schema_version = 2

[terminal]
foreground = "red"
font_size = 0

[[folders]]
id = "root"
name = "Root"

[[folders.sessions]]
id = "s1"
name = "S"
host = "example.test"

[folders.sessions.terminal]
background = "#12345"
ansi = ["#000000", "#111111", "#222222", "#333333", "#444444", "#555555", "#666666", "#777777", "#888888", "#999999", "#aaaaaa", "#bbbbbb", "#cccccc", "#dddddd", "#eeeeee", "not-a-color"]
"##;

        let (parsed, warnings) = ConfigDocument::from_toml_str_with_warnings(input).expect("parse");

        assert_eq!(parsed.terminal.foreground, None);
        assert_eq!(parsed.terminal.font_size, None);
        let session = parsed.find_session("s1").expect("session");
        let terminal = session.terminal.as_ref().expect("override");
        assert_eq!(terminal.background, None);
        assert_eq!(terminal.ansi, None);
        assert!(warnings.iter().any(|warning| matches!(
            warning,
            ConfigWarning::InvalidColor {
                field: "foreground",
                ..
            }
        )));
        assert!(warnings
            .iter()
            .any(|warning| matches!(warning, ConfigWarning::InvalidAnsiColor { index: 15, .. })));
        assert!(warnings
            .iter()
            .any(|warning| matches!(warning, ConfigWarning::InvalidFontSize { .. })));

        // The cleared values fall back to the next level during resolution.
        let resolved = parsed.resolve_session("s1").expect("resolve");
        assert_eq!(resolved.terminal.foreground, None);
        assert_eq!(resolved.terminal.ansi, None);
    }

    #[test]
    fn keys_resolve_by_id_in_memory_and_auth_round_trips() {
        let auth = AuthProfile {
            id: "auth-1".to_owned(),
            name: "Ops".to_owned(),
            method: AuthMethod::PrivateKey {
                key_id: Some("key-1".to_owned()),
                path: String::new(),
                passphrase_secret_key: Some("local://yshell/keys/key-1/passphrase".to_owned()),
            },
        };
        let mut session = SessionProfile::new("s-ops", "Ops", "ops.test");
        session.auth = Some(auth.clone());

        let document = ConfigDocument {
            keys: vec![KeyProfile {
                id: "key-1".to_owned(),
                label: "Ops".to_owned(),
                algorithm: "ssh-ed25519".to_owned(),
                fingerprint: "SHA256:xyz".to_owned(),
                public_key: "ssh-ed25519 AAAA ops".to_owned(),
                secret_ref: "local://yshell/keys/key-1/material".to_owned(),
                passphrase_secret_ref: None,
                comment: None,
            }],
            auth_profiles: BTreeMap::from([("auth-1".to_owned(), auth)]),
            ..ConfigDocument::default()
        };

        assert_eq!(document.find_key("key-1").expect("key").label, "Ops");
        let toml = document.to_toml_string().expect("serialize");
        let reparsed = ConfigDocument::from_toml_str(&toml).expect("parse");
        assert!(reparsed.keys.is_empty());
        assert!(reparsed.auth_profiles.is_empty());

        let session_toml = toml::to_string(&session).expect("serialize session");
        let reparsed_session: SessionProfile =
            toml::from_str(&session_toml).expect("parse session");
        let parsed_auth = reparsed_session.auth.as_ref().expect("inline auth");
        assert_eq!(parsed_auth.method.private_key_id(), Some("key-1"));
        assert_eq!(parsed_auth.method.private_key_path(), None);
    }

    #[test]
    fn inline_folder_and_session_auth_override_legacy_references() {
        let mut document = ConfigDocument::default();
        let mut folder = FolderProfile::new("folder-1", "Servers");
        folder.auth = Some(AuthProfile {
            id: "auth-folder".to_owned(),
            name: "Folder Agent".to_owned(),
            method: AuthMethod::Agent,
        });
        let inherited = SessionProfile::new("s-inherit", "Inherit", "inherit.test");
        let mut custom = SessionProfile::new("s-custom", "Custom", "custom.test");
        custom.auth = Some(AuthProfile {
            id: "auth-custom".to_owned(),
            name: "Custom Password".to_owned(),
            method: AuthMethod::Password {
                secret_key: "local://yshell/secret-1".to_owned(),
            },
        });
        folder.sessions.push(inherited);
        folder.sessions.push(custom);
        document.folders.push(folder);

        assert!(document
            .resolve_folder_own_auth(&document.folders[0])
            .is_some());
        assert!(document
            .resolve_session_own_auth(&document.folders[0].sessions[0])
            .is_none());
        assert!(document
            .resolve_session_own_auth(&document.folders[0].sessions[1])
            .is_some());

        let resolved_inherit = document.resolve_session("s-inherit").expect("inherit");
        assert_eq!(
            resolved_inherit.auth.expect("inherited auth").name,
            "Folder Agent"
        );
        let resolved_custom = document.resolve_session("s-custom").expect("custom");
        assert_eq!(
            resolved_custom.auth.expect("custom auth").name,
            "Custom Password"
        );
    }

    #[test]
    fn private_key_without_path_still_parses() {
        let input = r#"
schema_version = 2

[auth_profiles.auth-1]
id = "auth-1"
name = "Key only"
[auth_profiles.auth-1.method]
type = "private_key"
key_id = "key-1"
"#;

        let parsed = ConfigDocument::from_toml_str(input).expect("parse");
        let auth = parsed.auth_profiles.get("auth-1").expect("auth");

        assert_eq!(auth.method.private_key_id(), Some("key-1"));
        assert_eq!(auth.method.private_key_path(), None);
        assert!(matches!(
            &auth.method,
            AuthMethod::PrivateKey { path, .. } if path.is_empty()
        ));
    }

    #[test]
    fn private_key_source_prefers_key_id_and_falls_back_to_path() {
        let document = ConfigDocument {
            keys: vec![KeyProfile {
                id: "key-1".to_owned(),
                label: "Managed".to_owned(),
                algorithm: "ssh-ed25519".to_owned(),
                fingerprint: "SHA256:x".to_owned(),
                public_key: "ssh-ed25519 AAAA".to_owned(),
                secret_ref: "local://yshell/keys/key-1/material".to_owned(),
                passphrase_secret_ref: None,
                comment: None,
            }],
            ..ConfigDocument::default()
        };

        let managed = AuthMethod::PrivateKey {
            key_id: Some("key-1".to_owned()),
            path: "/legacy/key".to_owned(),
            passphrase_secret_key: None,
        };
        assert!(matches!(
            document.resolve_private_key_source(&managed),
            Some(PrivateKeySource::Managed(key)) if key.label == "Managed"
        ));

        let dangling = AuthMethod::PrivateKey {
            key_id: Some("missing".to_owned()),
            path: "/legacy/key".to_owned(),
            passphrase_secret_key: None,
        };
        assert!(matches!(
            document.resolve_private_key_source(&dangling),
            Some(PrivateKeySource::Path("/legacy/key"))
        ));

        let path_only = AuthMethod::PrivateKey {
            key_id: None,
            path: "/legacy/key".to_owned(),
            passphrase_secret_key: None,
        };
        assert!(matches!(
            document.resolve_private_key_source(&path_only),
            Some(PrivateKeySource::Path("/legacy/key"))
        ));

        let empty = AuthMethod::PrivateKey {
            key_id: None,
            path: String::new(),
            passphrase_secret_key: None,
        };
        assert_eq!(document.resolve_private_key_source(&empty), None);
        assert_eq!(
            document.resolve_private_key_source(&AuthMethod::Agent),
            None
        );
    }

    #[test]
    fn missing_schema_version_is_rejected() {
        let error = ConfigDocument::from_toml_str("[terminal]\nscrollback_lines = 5\n")
            .expect_err("missing version");

        assert!(matches!(error, ConfigSchemaError::MissingVersion));
    }

    #[test]
    fn inherit_from_fills_only_unset_fields() {
        let nearer = TerminalProfile {
            font_size: Some(14),
            ..TerminalProfile::default()
        };
        let farther = TerminalProfile {
            font_size: Some(11),
            font_family: Some("Farther".to_owned()),
            backup_font: Some("/fonts/farther.ttf".to_owned()),
            scrollback_lines: 777,
            ..TerminalProfile::default()
        };

        let merged = nearer.inherit_from(&farther);

        assert_eq!(merged.font_size, Some(14));
        assert_eq!(merged.font_family.as_deref(), Some("Farther"));
        assert_eq!(merged.backup_font.as_deref(), Some("/fonts/farther.ttf"));
        // Scrollback is concrete and always comes from the nearer profile.
        assert_eq!(merged.scrollback_lines, 10_000);
    }

    #[test]
    fn sanitize_mcp_d34_rules() {
        let mut document = ConfigDocument::default();
        document.ui.mcp_enabled = true;
        document.ui.mcp_listen = McpListenMode::Lan;
        document.ui.mcp_api_key.clear();
        document.ui.mcp_control_user_connections = true;
        document.ui.mcp_view_user_connections = false;
        document.ui.mcp_port = 0;

        let _ = document.sanitize();

        assert!(!document.ui.mcp_enabled);
        assert!(document.ui.mcp_view_user_connections);
        assert_eq!(document.ui.mcp_port, default_mcp_port());
        assert_eq!(document.ui.mcp_listen.bind_host(), "0.0.0.0");
    }

    #[test]
    fn mcp_control_grant_and_consent_timeout_defaults_and_round_trip() {
        // 旧配置缺字段：使用默认值（60 分钟 / 60 秒 / 超时拒绝）。
        let parsed = ConfigDocument::from_toml_str("schema_version = 2\n").expect("parse");
        assert_eq!(
            parsed.ui.mcp_control_grant_minutes,
            MCP_CONTROL_GRANT_MINUTES_DEFAULT
        );
        assert_eq!(
            parsed.ui.mcp_consent_timeout_secs,
            MCP_CONSENT_TIMEOUT_SECS_DEFAULT
        );
        assert!(!parsed.ui.mcp_consent_timeout_allow);
        assert_eq!(
            UiProfile::default().mcp_control_grant_minutes,
            MCP_CONTROL_GRANT_MINUTES_DEFAULT
        );
        assert_eq!(
            UiProfile::default().mcp_consent_timeout_secs,
            MCP_CONSENT_TIMEOUT_SECS_DEFAULT
        );
        assert!(!UiProfile::default().mcp_consent_timeout_allow);
        assert_eq!(default_mcp_control_grant_minutes(), 60);
        assert_eq!(default_mcp_consent_timeout_secs(), 60);

        let mut document = ConfigDocument::default();
        document.ui.mcp_control_grant_minutes = 15;
        document.ui.mcp_consent_timeout_secs = 30;
        document.ui.mcp_consent_timeout_allow = true;
        let toml = document.to_toml_string().expect("serialize");
        assert!(toml.contains("mcp_control_grant_minutes = 15"));
        assert!(toml.contains("mcp_consent_timeout_secs = 30"));
        assert!(toml.contains("mcp_consent_timeout_allow = true"));
        let reparsed = ConfigDocument::from_toml_str(&toml).expect("parse");
        assert_eq!(reparsed.ui.mcp_control_grant_minutes, 15);
        assert_eq!(reparsed.ui.mcp_consent_timeout_secs, 30);
        assert!(reparsed.ui.mcp_consent_timeout_allow);
    }

    #[test]
    fn sanitize_mcp_control_grant_and_consent_timeout_clamps_and_falls_back() {
        let mut document = ConfigDocument::default();
        // `0` falls back to the default.
        document.ui.mcp_control_grant_minutes = 0;
        document.ui.mcp_consent_timeout_secs = 0;
        let _ = document.sanitize();
        assert_eq!(
            document.ui.mcp_control_grant_minutes,
            MCP_CONTROL_GRANT_MINUTES_DEFAULT
        );
        assert_eq!(
            document.ui.mcp_consent_timeout_secs,
            MCP_CONSENT_TIMEOUT_SECS_DEFAULT
        );

        // Above the accepted range clamps to the maximum.
        document.ui.mcp_control_grant_minutes = u32::MAX;
        document.ui.mcp_consent_timeout_secs = u32::MAX;
        let _ = document.sanitize();
        assert_eq!(
            document.ui.mcp_control_grant_minutes,
            MCP_CONTROL_GRANT_MINUTES_MAX
        );
        assert_eq!(
            document.ui.mcp_consent_timeout_secs,
            MCP_CONSENT_TIMEOUT_SECS_MAX
        );

        // Values inside the range are preserved, and the allow flag is kept.
        document.ui.mcp_control_grant_minutes = 1;
        document.ui.mcp_consent_timeout_secs = 1;
        document.ui.mcp_consent_timeout_allow = true;
        let _ = document.sanitize();
        assert_eq!(document.ui.mcp_control_grant_minutes, 1);
        assert_eq!(document.ui.mcp_consent_timeout_secs, 1);
        assert!(document.ui.mcp_consent_timeout_allow);
    }

    #[test]
    fn legacy_ssh_session_toml_defaults_to_ssh_utf8_and_none() {
        let input = r#"
id = "legacy-ssh"
name = "Legacy SSH"
host = "legacy.example.test"
port = 2200
username = "deploy"
auth_profile_id = "auth-legacy"
host_key_policy = "strict"
icon = "server"
tags = ["prod", "web"]
"#;

        let session: SessionProfile =
            toml::from_str(input).expect("legacy SSH session should parse");

        assert_eq!(session.session_type, SessionType::Ssh);
        assert_eq!(session.encoding, Encoding::default());
        assert!(session.telnet.is_none());
        assert!(session.serial.is_none());
        assert!(session.algorithms.is_none());
        assert_eq!(
            session.effective_algorithms(),
            yshell_ssh::SshAlgorithmPolicy::default()
        );
        assert_eq!(session.effective_telnet(), TelnetProfile::default());
        assert_eq!(session.effective_serial(), SerialProfile::default());

        // Existing SSH fields survive unchanged.
        assert_eq!(session.id, "legacy-ssh");
        assert_eq!(session.name, "Legacy SSH");
        assert_eq!(session.host, "legacy.example.test");
        assert_eq!(session.port, 2200);
        assert_eq!(session.username.as_deref(), Some("deploy"));
        assert_eq!(session.auth_profile_id.as_deref(), Some("auth-legacy"));
        assert_eq!(session.host_key_policy, Some(HostKeyPolicy::Strict));
        assert_eq!(session.icon.as_deref(), Some("server"));
        assert_eq!(session.tags, ["prod", "web"]);
    }

    #[test]
    fn ssh_session_profile_round_trips_with_algorithms() {
        let mut session = SessionProfile::new("ssh-1", "Prod", "prod.example.test");
        session.username = Some("deploy".to_owned());
        session.port = 2222;
        session.algorithms = Some(yshell_ssh::SshAlgorithmPolicy::default());

        let toml = toml::to_string(&session).expect("serialize SSH session");
        assert!(toml.contains("type = \"ssh\""), "{toml}");
        assert!(toml.contains("encoding = "), "{toml}");
        assert!(toml.contains("[algorithms]"), "{toml}");
        assert!(!toml.contains("[telnet]"), "{toml}");
        assert!(!toml.contains("[serial]"), "{toml}");

        let parsed: SessionProfile = toml::from_str(&toml).expect("parse SSH session");
        assert_eq!(parsed, session);
        assert_eq!(parsed.session_type, SessionType::Ssh);
        assert!(parsed.telnet.is_none());
        assert!(parsed.serial.is_none());
        assert!(parsed.algorithms.is_some());
        assert_eq!(
            parsed.effective_algorithms(),
            yshell_ssh::SshAlgorithmPolicy::default()
        );
    }

    #[test]
    fn telnet_session_profile_round_trips() {
        let mut session =
            SessionProfile::new_telnet("telnet-1", "Router", "router.example.test", 2323);
        assert_eq!(session.session_type, SessionType::Telnet);
        assert_eq!(session.host, "router.example.test");
        assert_eq!(session.port, 2323);
        assert_eq!(session.telnet, Some(TelnetProfile::default()));
        assert_eq!(session.encoding, Encoding::default());
        assert!(session.serial.is_none());
        assert!(session.algorithms.is_none());

        session.telnet = Some(TelnetProfile {
            local_echo: TelnetLocalEcho::ForceLocal,
        });
        let toml = toml::to_string(&session).expect("serialize Telnet session");
        assert!(toml.contains("type = \"telnet\""), "{toml}");
        assert!(toml.contains("local_echo = \"force_local\""), "{toml}");
        assert!(!toml.contains("[serial]"), "{toml}");
        assert!(!toml.contains("[algorithms]"), "{toml}");

        let parsed: SessionProfile = toml::from_str(&toml).expect("parse Telnet session");
        assert_eq!(parsed, session);
        assert_eq!(parsed.session_type, SessionType::Telnet);
        assert_eq!(
            parsed.effective_telnet().local_echo,
            TelnetLocalEcho::ForceLocal
        );
    }

    fn custom_serial_profile() -> SerialProfile {
        SerialProfile {
            port: "COM7".to_owned(),
            baud_rate: 921_600,
            data_bits: 7,
            parity: SerialParity::Even,
            stop_bits: SerialStopBits::Two,
            flow_control: SerialFlowControl::Hardware,
            local_echo: true,
            newline: SerialNewline::CrLf,
            dtr: false,
            rts: false,
            hex_display: true,
            hex_send_newline: SerialNewline::Lf,
        }
    }

    #[test]
    fn serial_session_profile_round_trips() {
        let profile = custom_serial_profile();
        assert_eq!(profile.validate(), Ok(()));
        let session = SessionProfile::new_serial("serial-1", "Console", profile.clone());
        assert_eq!(session.session_type, SessionType::Serial);
        assert_eq!(session.name, "Console");
        assert_eq!(session.host, "COM7");
        assert_eq!(session.port, 0);
        assert_eq!(session.serial.as_ref(), Some(&profile));
        assert_eq!(session.encoding, Encoding::default());
        assert!(session.telnet.is_none());
        assert!(session.algorithms.is_none());
        assert_eq!(session.effective_serial(), profile);

        let toml = toml::to_string(&session).expect("serialize serial session");
        assert!(toml.contains("type = \"serial\""), "{toml}");
        assert!(toml.contains("[serial]"), "{toml}");
        assert!(toml.contains("port = \"COM7\""), "{toml}");
        assert!(toml.contains("parity = \"even\""), "{toml}");
        assert!(toml.contains("stop_bits = \"two\""), "{toml}");
        assert!(toml.contains("flow_control = \"hardware\""), "{toml}");
        assert!(toml.contains("newline = \"cr_lf\""), "{toml}");
        assert!(toml.contains("hex_send_newline = \"lf\""), "{toml}");
        assert!(!toml.contains("[telnet]"), "{toml}");
        assert!(!toml.contains("[algorithms]"), "{toml}");

        let parsed: SessionProfile = toml::from_str(&toml).expect("parse serial session");
        assert_eq!(parsed, session);
        assert_eq!(parsed.session_type, SessionType::Serial);
        assert_eq!(parsed.serial.as_ref(), Some(&profile));
        assert_eq!(parsed.effective_serial(), profile);

        // A serial session using only default values still round-trips as
        // `Some(..)`: the empty `[serial]` table stays explicit on write.
        let default_session = SessionProfile::new_serial(
            "serial-default",
            "Default serial",
            SerialProfile::default(),
        );
        let default_toml =
            toml::to_string(&default_session).expect("serialize default serial session");
        assert!(default_toml.contains("[serial]"), "{default_toml}");
        let parsed_default: SessionProfile =
            toml::from_str(&default_toml).expect("parse default serial session");
        assert_eq!(parsed_default, default_session);
        assert_eq!(parsed_default.serial, Some(SerialProfile::default()));
    }

    #[test]
    fn serial_profile_defaults_serde_and_toml_format() {
        let defaulted = SerialProfile::default();
        assert!(defaulted.port.is_empty());
        assert_eq!(defaulted.baud_rate, 115_200);
        assert_eq!(defaulted.data_bits, 8);
        assert_eq!(defaulted.parity, SerialParity::None);
        assert_eq!(defaulted.stop_bits, SerialStopBits::One);
        assert_eq!(defaulted.flow_control, SerialFlowControl::None);
        assert!(!defaulted.local_echo);
        assert_eq!(defaulted.newline, SerialNewline::Cr);
        assert!(defaulted.dtr);
        assert!(defaulted.rts);
        assert!(!defaulted.hex_display);
        assert_eq!(defaulted.hex_send_newline, SerialNewline::Cr);

        // A partial table fills every omitted field from the built-in defaults.
        let parsed: SerialProfile =
            toml::from_str("port = \"COM3\"\n").expect("parse partial serial profile");
        assert_eq!(
            parsed,
            SerialProfile {
                port: "COM3".to_owned(),
                ..SerialProfile::default()
            }
        );
        assert!(parsed.dtr);
        assert!(parsed.rts);

        // Default-valued fields are skipped when writing.
        let minimal = toml::to_string(&SerialProfile {
            port: "COM3".to_owned(),
            ..SerialProfile::default()
        })
        .expect("serialize minimal serial profile");
        assert!(minimal.contains("port = \"COM3\""), "{minimal}");
        for omitted in [
            "baud_rate",
            "data_bits",
            "parity",
            "stop_bits",
            "flow_control",
            "local_echo",
            "newline",
            "dtr",
            "rts",
            "hex_display",
            "hex_send_newline",
        ] {
            assert!(
                !minimal.contains(omitted),
                "default field `{omitted}` should be skipped: {minimal}"
            );
        }
        let reparsed: SerialProfile =
            toml::from_str(&minimal).expect("reparse minimal serial profile");
        assert_eq!(
            reparsed,
            SerialProfile {
                port: "COM3".to_owned(),
                ..SerialProfile::default()
            }
        );

        // Non-default values are written with their stable snake_case ids.
        let custom = toml::to_string(&custom_serial_profile()).expect("serialize custom profile");
        for expected in [
            "port = \"COM7\"",
            "baud_rate = ",
            "data_bits = 7",
            "parity = \"even\"",
            "stop_bits = \"two\"",
            "flow_control = \"hardware\"",
            "local_echo = true",
            "newline = \"cr_lf\"",
            "dtr = false",
            "rts = false",
            "hex_display = true",
            "hex_send_newline = \"lf\"",
        ] {
            assert!(
                custom.contains(expected),
                "missing `{expected}` in:\n{custom}"
            );
        }
    }

    #[test]
    fn session_type_and_serial_enum_string_ids() {
        for (value, expected) in [
            (SessionType::Ssh, "ssh"),
            (SessionType::Telnet, "telnet"),
            (SessionType::Serial, "serial"),
            (SessionType::Local, "local"),
        ] {
            let serialized = toml::Value::try_from(value).expect("serialize session type");
            assert_eq!(serialized.as_str(), Some(expected));
            assert_eq!(value.to_string(), expected);
            assert_eq!(value.as_str(), expected);
        }
        assert_eq!(SessionType::default(), SessionType::Ssh);
        let local = SessionProfile::new_local("local-1", "Local");
        assert_eq!(local.session_type, SessionType::Local);
        assert_eq!(local.host, "");
        assert_eq!(local.port, 0);
        assert!(local.telnet.is_none() && local.serial.is_none());

        for (value, expected) in [
            (TelnetLocalEcho::Auto, "auto"),
            (TelnetLocalEcho::ForceLocal, "force_local"),
            (TelnetLocalEcho::Disabled, "disabled"),
        ] {
            let serialized = toml::Value::try_from(value).expect("serialize local echo");
            assert_eq!(serialized.as_str(), Some(expected));
        }
        assert_eq!(TelnetLocalEcho::default(), TelnetLocalEcho::Auto);
        assert_eq!(TelnetProfile::default().local_echo, TelnetLocalEcho::Auto);

        for (value, expected) in [
            (SerialParity::None, "none"),
            (SerialParity::Odd, "odd"),
            (SerialParity::Even, "even"),
            (SerialParity::Mark, "mark"),
            (SerialParity::Space, "space"),
        ] {
            let serialized = toml::Value::try_from(value).expect("serialize parity");
            assert_eq!(serialized.as_str(), Some(expected));
        }
        assert_eq!(SerialParity::default(), SerialParity::None);

        for (value, expected) in [(SerialStopBits::One, "one"), (SerialStopBits::Two, "two")] {
            let serialized = toml::Value::try_from(value).expect("serialize stop bits");
            assert_eq!(serialized.as_str(), Some(expected));
        }
        assert_eq!(SerialStopBits::default(), SerialStopBits::One);

        for (value, expected) in [
            (SerialFlowControl::None, "none"),
            (SerialFlowControl::Software, "software"),
            (SerialFlowControl::Hardware, "hardware"),
        ] {
            let serialized = toml::Value::try_from(value).expect("serialize flow control");
            assert_eq!(serialized.as_str(), Some(expected));
        }
        assert_eq!(SerialFlowControl::default(), SerialFlowControl::None);

        for (value, expected) in [
            (SerialNewline::Cr, "cr"),
            (SerialNewline::Lf, "lf"),
            (SerialNewline::CrLf, "cr_lf"),
        ] {
            let serialized = toml::Value::try_from(value).expect("serialize newline");
            assert_eq!(serialized.as_str(), Some(expected));
        }
        assert_eq!(SerialNewline::default(), SerialNewline::Cr);
    }

    #[test]
    fn serial_profile_validation_rejects_invalid_parameters() {
        let valid = SerialProfile {
            port: "COM3".to_owned(),
            ..SerialProfile::default()
        };
        assert_eq!(valid.validate(), Ok(()));

        let empty = SerialProfile {
            port: "   ".to_owned(),
            ..SerialProfile::default()
        };
        assert_eq!(empty.validate(), Err(SerialProfileError::EmptyPort));
        assert!(!empty
            .validate()
            .expect_err("empty port")
            .to_string()
            .is_empty());

        let zero_baud = SerialProfile {
            port: "COM3".to_owned(),
            baud_rate: 0,
            ..SerialProfile::default()
        };
        assert_eq!(zero_baud.validate(), Err(SerialProfileError::ZeroBaudRate));

        for data_bits in [4, 9] {
            let unsupported = SerialProfile {
                port: "COM3".to_owned(),
                data_bits,
                ..SerialProfile::default()
            };
            assert_eq!(
                unsupported.validate(),
                Err(SerialProfileError::UnsupportedDataBits(data_bits))
            );
        }

        let five_two = SerialProfile {
            port: "COM3".to_owned(),
            data_bits: 5,
            stop_bits: SerialStopBits::Two,
            ..SerialProfile::default()
        };
        assert_eq!(
            five_two.validate(),
            Err(SerialProfileError::UnsupportedStopBits {
                data_bits: 5,
                stop_bits: SerialStopBits::Two,
            })
        );
        assert!(!five_two.validate().expect_err("5+2").to_string().is_empty());

        let five_one = SerialProfile {
            data_bits: 5,
            ..valid.clone()
        };
        assert_eq!(five_one.validate(), Ok(()));
        let eight_two = SerialProfile {
            stop_bits: SerialStopBits::Two,
            ..valid.clone()
        };
        assert_eq!(eight_two.validate(), Ok(()));
        for data_bits in 5..=8 {
            let profile = SerialProfile {
                data_bits,
                ..valid.clone()
            };
            assert_eq!(profile.validate(), Ok(()));
        }

        // Parity: none/odd/even are supported; mark/space are rejected with a
        // clear error instead of failing only when the port is opened.
        for parity in [SerialParity::None, SerialParity::Odd, SerialParity::Even] {
            let profile = SerialProfile {
                parity,
                ..valid.clone()
            };
            assert_eq!(profile.validate(), Ok(()), "{parity:?}");
        }
        for parity in [SerialParity::Mark, SerialParity::Space] {
            let profile = SerialProfile {
                parity,
                ..valid.clone()
            };
            assert_eq!(
                profile.validate(),
                Err(SerialProfileError::UnsupportedParity(parity))
            );
            let message = profile
                .validate()
                .expect_err("mark/space parity")
                .to_string();
            assert!(message.contains("not supported"), "{message}");
            assert!(message.contains("none, odd, or even"), "{message}");
        }
        // Legacy configs that still contain mark/space keep parsing (no panic)
        // and fail validation with the explicit unsupported-parity error.
        let legacy: SerialProfile =
            toml::from_str("port = \"COM3\"\nparity = \"mark\"\n").expect("legacy parity parses");
        assert_eq!(legacy.parity, SerialParity::Mark);
        assert_eq!(
            legacy.validate(),
            Err(SerialProfileError::UnsupportedParity(SerialParity::Mark))
        );
    }

    #[test]
    fn ui_new_page_quick_connect_defaults_on_and_round_trips() {
        let defaulted = ConfigDocument::from_toml_str("schema_version = 2\n").expect("parse");
        assert!(defaulted.ui.new_page_quick_connect);
        assert!(UiProfile::default().new_page_quick_connect);

        let disabled = ConfigDocument::from_toml_str(
            "schema_version = 2\n\n[ui]\nnew_page_quick_connect = false\n",
        )
        .expect("parse");
        assert!(!disabled.ui.new_page_quick_connect);

        let toml = disabled.to_toml_string().expect("serialize");
        assert!(toml.contains("new_page_quick_connect = false"), "{toml}");
        let reparsed = ConfigDocument::from_toml_str(&toml).expect("reparse");
        assert_eq!(reparsed.ui, disabled.ui);
        assert!(!reparsed.ui.new_page_quick_connect);

        let enabled_toml = ConfigDocument::default()
            .to_toml_string()
            .expect("serialize default");
        assert!(
            enabled_toml.contains("new_page_quick_connect = true"),
            "{enabled_toml}"
        );
    }

    #[test]
    fn sanitize_preserves_telnet_and_serial_session_fields() {
        let input = r#"
schema_version = 2

[[folders]]
id = "proto"
name = "Protocols"

[[folders.sessions]]
id = "telnet-1"
name = "Router"
host = "router.example.test"
port = 2323
type = "telnet"

[folders.sessions.telnet]
local_echo = "disabled"

[[folders.sessions]]
id = "serial-1"
name = "Console"
host = "COM7"
port = 0
type = "serial"

[folders.sessions.serial]
port = "COM7"
baud_rate = 57600
data_bits = 7
parity = "even"
"#;

        let document = ConfigDocument::from_toml_str(input).expect("parse");
        let telnet = document.find_session("telnet-1").expect("telnet session");
        assert_eq!(telnet.session_type, SessionType::Telnet);
        assert_eq!(
            telnet.telnet,
            Some(TelnetProfile {
                local_echo: TelnetLocalEcho::Disabled,
            })
        );
        assert_eq!(telnet.encoding, Encoding::default());

        let serial = document.find_session("serial-1").expect("serial session");
        assert_eq!(serial.session_type, SessionType::Serial);
        let profile = serial.serial.as_ref().expect("serial profile");
        assert_eq!(profile.port, "COM7");
        assert_eq!(profile.baud_rate, 57_600);
        assert_eq!(profile.data_bits, 7);
        assert_eq!(profile.parity, SerialParity::Even);
        // Unspecified serial fields keep their defaults through sanitize.
        assert_eq!(profile.stop_bits, SerialStopBits::One);
        assert_eq!(profile.flow_control, SerialFlowControl::None);
        assert_eq!(profile.newline, SerialNewline::Cr);
        assert!(profile.dtr);
        assert!(profile.rts);

        let resolved = document.resolve_session("serial-1").expect("resolve");
        assert_eq!(resolved.session.session_type, SessionType::Serial);
        assert_eq!(
            resolved.session.effective_serial(),
            serial.effective_serial()
        );
    }
}
