//! N2 Quick Connect：工作区覆盖层状态、输入态、历史持久化与行投影。
//!
//! 设计：`docs/product/archive/yshell-next-n2-quick-connect.md` §1/§2/§4。
//!
//! TAB-6 起 Quick Connect 是**工作区级覆盖层**，不再占用标签页：
//! * 开关由 [`AppRuntime::quick_connect_visible`] 驱动（打开/关闭/切换不改变
//!   标签数量）；零标签时仍可打开覆盖层，关闭后保持空工作区（D1，不强制重开）。
//! * 页面（`ui/pages/quick_connect.slint`）只渲染；本模块投影行数据、错误文案与摘要。
//! * 历史即时写回 `config.toml`；写失败只提示状态栏，不阻断连接（§1.5）。
//! * 连接成功钩子由 `connection.rs` 在 shell 真正连上后调用
//!   （`record_connect_success`），覆盖直连、密码重试与主机密钥信任三条路径。
//! * "最近使用"是相对时间文案（Rust 侧拼装）：投影不发生文案就不会变，
//!   所以 [`AppRuntime::quick_connect_relative_time_due`] 给出下一次刷新时刻，
//!   由应用级 tick（`windows.rs`）在到期时触发一次重新投影。

use std::collections::BTreeSet;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::session_runtime::SessionSource;
use yshell_config::{
    parse_quick_connect, Encoding, QuickConnectEntry, QuickConnectTarget, SerialFlowControl,
    SerialNewline, SerialParity, SerialProfile, SerialStopBits, SessionProfile, SessionType,
    TelnetLocalEcho,
};

use super::*;

/// "最近连接"的显示上限（历史本身由 `quick_connect.limit` 限制，默认 20）。
const QUICK_CONNECT_ROW_LIMIT: usize = 20;

/// 已保存会话最近使用的记录条数上限（仅内存态）。
const RECENT_SAVED_USAGE_LIMIT: usize = 8;

/// "最近连接"行（与 Slint `QuickConnectRow` 字段一一对应，纯展示投影）。
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct QuickConnectRowData {
    /// `"recent"`（QC 历史）/ `"saved"`（已保存会话最近使用）。
    pub kind: String,
    pub title: String,
    pub target: String,
    pub last_used_text: String,
}

/// One selectable option in a Quick Connect protocol form (stable id + label).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct QuickConnectOptionData {
    pub id: String,
    pub label: String,
}

/// One field of the Quick Connect protocol form. The Shell localizes labels by
/// stable `id`; `label` is a plain fallback.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct QuickConnectFieldData {
    pub id: String,
    pub label: String,
    pub value: String,
    /// `text` (editable input; `options` may carry suggestions) or `choice`.
    pub kind: String,
    pub placeholder: String,
    pub options: Vec<QuickConnectOptionData>,
}

impl QuickConnectOptionData {
    fn new(id: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
        }
    }
}

/// Protocol ids accepted by `set_quick_connect_protocol`.
pub(crate) const QUICK_CONNECT_PROTOCOL_SSH: &str = "ssh";
pub(crate) const QUICK_CONNECT_PROTOCOL_TELNET: &str = "telnet";
pub(crate) const QUICK_CONNECT_PROTOCOL_SERIAL: &str = "serial";

/// Per-tab Quick Connect form draft. Only the focused overlay reads/edits its
/// own draft; switching protocol or typing never starts a connection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct QuickConnectDraft {
    pub(crate) protocol: String,
    ssh_host: String,
    ssh_port: String,
    ssh_username: String,
    ssh_encoding: String,
    telnet_host: String,
    telnet_port: String,
    telnet_encoding: String,
    telnet_local_echo: String,
    serial_port: String,
    serial_baud: String,
    serial_data_bits: String,
    serial_parity: String,
    serial_stop_bits: String,
    serial_flow_control: String,
    serial_newline: String,
    serial_local_echo: String,
    serial_encoding: String,
    /// Ports from the most recent successful enumeration (options for `port`).
    pub(crate) serial_ports: Vec<String>,
}

impl Default for QuickConnectDraft {
    fn default() -> Self {
        Self {
            protocol: QUICK_CONNECT_PROTOCOL_SSH.to_owned(),
            ssh_host: String::new(),
            ssh_port: "22".to_owned(),
            ssh_username: String::new(),
            ssh_encoding: Encoding::default().id().to_owned(),
            telnet_host: String::new(),
            telnet_port: "23".to_owned(),
            telnet_encoding: Encoding::default().id().to_owned(),
            telnet_local_echo: "auto".to_owned(),
            serial_port: String::new(),
            serial_baud: "115200".to_owned(),
            serial_data_bits: "8".to_owned(),
            serial_parity: "none".to_owned(),
            serial_stop_bits: "one".to_owned(),
            serial_flow_control: "none".to_owned(),
            serial_newline: "cr".to_owned(),
            serial_local_echo: "off".to_owned(),
            serial_encoding: Encoding::default().id().to_owned(),
            serial_ports: Vec::new(),
        }
    }
}

fn encoding_options() -> Vec<QuickConnectOptionData> {
    Encoding::ALL
        .iter()
        .map(|encoding| QuickConnectOptionData::new(encoding.id(), encoding.label()))
        .collect()
}

fn choice_field(
    id: &str,
    label: &str,
    value: &str,
    options: Vec<QuickConnectOptionData>,
) -> QuickConnectFieldData {
    QuickConnectFieldData {
        id: id.to_owned(),
        label: label.to_owned(),
        value: value.to_owned(),
        kind: "choice".to_owned(),
        placeholder: String::new(),
        options,
    }
}

fn text_field(id: &str, label: &str, value: &str, placeholder: &str) -> QuickConnectFieldData {
    QuickConnectFieldData {
        id: id.to_owned(),
        label: label.to_owned(),
        value: value.to_owned(),
        kind: "text".to_owned(),
        placeholder: placeholder.to_owned(),
        options: Vec::new(),
    }
}

/// Editable text field that also carries enumerated suggestions (serial port
/// names). Shells render it as a normal text input, so a COM/tty port can
/// always be typed manually even when enumeration is empty or failed.
fn text_field_with_options(
    id: &str,
    label: &str,
    value: &str,
    placeholder: &str,
    options: Vec<QuickConnectOptionData>,
) -> QuickConnectFieldData {
    QuickConnectFieldData {
        id: id.to_owned(),
        label: label.to_owned(),
        value: value.to_owned(),
        kind: "text".to_owned(),
        placeholder: placeholder.to_owned(),
        options,
    }
}

fn telnet_local_echo_options() -> Vec<QuickConnectOptionData> {
    vec![
        QuickConnectOptionData::new("auto", "Auto"),
        QuickConnectOptionData::new("force_local", "Always"),
        QuickConnectOptionData::new("disabled", "Never"),
    ]
}

fn serial_local_echo_options() -> Vec<QuickConnectOptionData> {
    vec![
        QuickConnectOptionData::new("off", "Off"),
        QuickConnectOptionData::new("on", "On"),
    ]
}

impl QuickConnectDraft {
    /// Stable protocol id for the projection (`ssh` | `telnet` | `serial`).
    pub(crate) fn protocol(&self) -> &str {
        match self.protocol.as_str() {
            QUICK_CONNECT_PROTOCOL_TELNET => QUICK_CONNECT_PROTOCOL_TELNET,
            QUICK_CONNECT_PROTOCOL_SERIAL => QUICK_CONNECT_PROTOCOL_SERIAL,
            _ => QUICK_CONNECT_PROTOCOL_SSH,
        }
    }

    /// Switches the visible form protocol; other protocols' drafts are kept.
    pub(crate) fn set_protocol(&mut self, protocol: &str) -> bool {
        match protocol {
            QUICK_CONNECT_PROTOCOL_SSH
            | QUICK_CONNECT_PROTOCOL_TELNET
            | QUICK_CONNECT_PROTOCOL_SERIAL => {
                self.protocol = protocol.to_owned();
                true
            }
            _ => false,
        }
    }

    /// Applies one field edit from the focused form. Unknown field ids are
    /// ignored for the current protocol.
    pub(crate) fn set_field(&mut self, field_id: &str, value: &str) -> bool {
        match self.protocol() {
            QUICK_CONNECT_PROTOCOL_SSH => match field_id {
                "host" => self.ssh_host = value.to_owned(),
                "port" => self.ssh_port = value.to_owned(),
                "username" => self.ssh_username = value.to_owned(),
                "encoding" => self.ssh_encoding = value.to_owned(),
                _ => return false,
            },
            QUICK_CONNECT_PROTOCOL_TELNET => match field_id {
                "host" => self.telnet_host = value.to_owned(),
                "port" => self.telnet_port = value.to_owned(),
                "encoding" => self.telnet_encoding = value.to_owned(),
                "local_echo" => self.telnet_local_echo = value.to_owned(),
                _ => return false,
            },
            _ => match field_id {
                "port" => self.serial_port = value.to_owned(),
                "baud" => self.serial_baud = value.to_owned(),
                "data_bits" => self.serial_data_bits = value.to_owned(),
                "parity" => self.serial_parity = value.to_owned(),
                "stop_bits" => self.serial_stop_bits = value.to_owned(),
                "flow_control" => self.serial_flow_control = value.to_owned(),
                "newline" => self.serial_newline = value.to_owned(),
                "local_echo" => self.serial_local_echo = value.to_owned(),
                "encoding" => self.serial_encoding = value.to_owned(),
                _ => return false,
            },
        }
        true
    }

    /// Projection fields for the current protocol.
    pub(crate) fn fields(&self) -> Vec<QuickConnectFieldData> {
        match self.protocol() {
            QUICK_CONNECT_PROTOCOL_SSH => vec![
                text_field("host", "Host", &self.ssh_host, "example.com"),
                text_field("port", "Port", &self.ssh_port, "22"),
                text_field("username", "Username", &self.ssh_username, ""),
                choice_field(
                    "encoding",
                    "Encoding",
                    &self.ssh_encoding,
                    encoding_options(),
                ),
            ],
            QUICK_CONNECT_PROTOCOL_TELNET => vec![
                text_field("host", "Host", &self.telnet_host, "example.com"),
                text_field("port", "Port", &self.telnet_port, "23"),
                choice_field(
                    "encoding",
                    "Encoding",
                    &self.telnet_encoding,
                    encoding_options(),
                ),
                choice_field(
                    "local_echo",
                    "Local echo",
                    &self.telnet_local_echo,
                    telnet_local_echo_options(),
                ),
            ],
            _ => {
                let mut ports: Vec<QuickConnectOptionData> = self
                    .serial_ports
                    .iter()
                    .map(|port| QuickConnectOptionData::new(port, port))
                    .collect();
                let current = self.serial_port.trim();
                if !current.is_empty() && !ports.iter().any(|option| option.id == current) {
                    ports.insert(0, QuickConnectOptionData::new(current, current));
                }
                vec![
                    text_field_with_options(
                        "port",
                        "Port",
                        &self.serial_port,
                        "COM3 / /dev/ttyUSB0",
                        ports,
                    ),
                    text_field("baud", "Baud rate", &self.serial_baud, "115200"),
                    choice_field(
                        "data_bits",
                        "Data bits",
                        &self.serial_data_bits,
                        ["5", "6", "7", "8"]
                            .iter()
                            .map(|bits| QuickConnectOptionData::new(*bits, *bits))
                            .collect(),
                    ),
                    choice_field(
                        "parity",
                        "Parity",
                        &self.serial_parity,
                        [("none", "None"), ("odd", "Odd"), ("even", "Even")]
                            .iter()
                            .map(|(id, label)| QuickConnectOptionData::new(*id, *label))
                            .collect(),
                    ),
                    choice_field(
                        "stop_bits",
                        "Stop bits",
                        &self.serial_stop_bits,
                        vec![
                            QuickConnectOptionData::new("one", "1"),
                            QuickConnectOptionData::new("two", "2"),
                        ],
                    ),
                    choice_field(
                        "flow_control",
                        "Flow control",
                        &self.serial_flow_control,
                        [
                            ("none", "None"),
                            ("software", "XON/XOFF"),
                            ("hardware", "RTS/CTS"),
                        ]
                        .iter()
                        .map(|(id, label)| QuickConnectOptionData::new(*id, *label))
                        .collect(),
                    ),
                    choice_field(
                        "newline",
                        "Newline",
                        &self.serial_newline,
                        vec![
                            QuickConnectOptionData::new("cr", "CR"),
                            QuickConnectOptionData::new("lf", "LF"),
                            QuickConnectOptionData::new("cr_lf", "CRLF"),
                        ],
                    ),
                    choice_field(
                        "local_echo",
                        "Local echo",
                        &self.serial_local_echo,
                        serial_local_echo_options(),
                    ),
                    choice_field(
                        "encoding",
                        "Encoding",
                        &self.serial_encoding,
                        encoding_options(),
                    ),
                ]
            }
        }
    }

    fn parse_encoding_id(value: &str) -> Result<Encoding, String> {
        let trimmed = value.trim();
        if trimmed.is_empty() {
            return Ok(Encoding::default());
        }
        Encoding::from_id(trimmed).ok_or_else(|| format!("Unknown character encoding `{trimmed}`."))
    }

    /// Parses an SSH target + encoding from the SSH form.
    pub(crate) fn ssh_target(&self) -> Result<(QuickConnectTarget, Encoding), String> {
        let host = self.ssh_host.trim();
        if host.is_empty() {
            return Err("Enter a host name or address.".to_owned());
        }
        let port = parse_port_text(&self.ssh_port, 22)?;
        let username = self.ssh_username.trim();
        let username = (!username.is_empty()).then(|| username.to_owned());
        let encoding = Self::parse_encoding_id(&self.ssh_encoding)?;
        Ok((
            QuickConnectTarget {
                username,
                host: host.to_owned(),
                port,
            },
            encoding,
        ))
    }

    /// Parses Telnet fields: host, port, encoding, local echo.
    pub(crate) fn telnet_fields(&self) -> Result<(String, u16, Encoding, TelnetLocalEcho), String> {
        let host = self.telnet_host.trim();
        if host.is_empty() {
            return Err("Enter a host name or address.".to_owned());
        }
        let port = parse_port_text(&self.telnet_port, 23)?;
        let encoding = Self::parse_encoding_id(&self.telnet_encoding)?;
        let local_echo = match self.telnet_local_echo.trim() {
            "auto" | "" => TelnetLocalEcho::Auto,
            "force_local" => TelnetLocalEcho::ForceLocal,
            "disabled" => TelnetLocalEcho::Disabled,
            other => {
                return Err(format!(
                    "Unknown local echo mode `{other}` (expected auto, force_local, or disabled)."
                ));
            }
        };
        Ok((host.to_owned(), port, encoding, local_echo))
    }

    /// Parses the serial form into a validated [`SerialProfile`] + encoding.
    pub(crate) fn serial_fields(&self) -> Result<(SerialProfile, Encoding), String> {
        let port = self.serial_port.trim();
        let baud_rate: u32 = self
            .serial_baud
            .trim()
            .parse()
            .map_err(|_| "Baud rate must be a whole number.".to_owned())?;
        let data_bits: u8 = self
            .serial_data_bits
            .trim()
            .parse()
            .map_err(|_| "Data bits must be a whole number.".to_owned())?;
        let parity = match self.serial_parity.trim() {
            "none" | "" => SerialParity::None,
            "odd" => SerialParity::Odd,
            "even" => SerialParity::Even,
            "mark" | "space" => {
                return Err(
                    "Serial parity Mark/Space is not supported; choose None, Odd, or Even."
                        .to_owned(),
                );
            }
            other => return Err(format!("Unknown parity `{other}`.")),
        };
        let stop_bits = match self.serial_stop_bits.trim() {
            "one" | "" => SerialStopBits::One,
            "two" => SerialStopBits::Two,
            other => {
                return Err(format!(
                    "Unknown stop bits `{other}` (expected one or two)."
                ))
            }
        };
        let flow_control = match self.serial_flow_control.trim() {
            "none" | "" => SerialFlowControl::None,
            "software" => SerialFlowControl::Software,
            "hardware" => SerialFlowControl::Hardware,
            other => {
                return Err(format!(
                    "Unknown flow control `{other}` (expected none, software, or hardware)."
                ));
            }
        };
        let newline = match self.serial_newline.trim() {
            "cr" | "" => SerialNewline::Cr,
            "lf" => SerialNewline::Lf,
            "cr_lf" => SerialNewline::CrLf,
            other => {
                return Err(format!(
                    "Unknown newline `{other}` (expected cr, lf, or cr_lf)."
                ))
            }
        };
        let local_echo = match self.serial_local_echo.trim() {
            "off" | "" => false,
            "on" => true,
            other => {
                return Err(format!(
                    "Unknown local echo value `{other}` (expected off or on)."
                ))
            }
        };
        let encoding = Self::parse_encoding_id(&self.serial_encoding)?;
        let defaults = SerialProfile::default();
        let profile = SerialProfile {
            port: port.to_owned(),
            baud_rate,
            data_bits,
            parity,
            stop_bits,
            flow_control,
            local_echo,
            newline,
            dtr: defaults.dtr,
            rts: defaults.rts,
            hex_display: defaults.hex_display,
            hex_send_newline: defaults.hex_send_newline,
        };
        profile
            .validate()
            .map_err(|error| format!("Invalid serial settings: {error}"))?;
        Ok((profile, encoding))
    }

    /// Builds an unsaved profile template for the editor prefill.
    pub(crate) fn prefill_profile(&self) -> Result<SessionProfile, String> {
        match self.protocol() {
            QUICK_CONNECT_PROTOCOL_SSH => {
                let (target, encoding) = self.ssh_target()?;
                let mut profile = SessionProfile::new(
                    String::new(),
                    if target.host.trim().is_empty() {
                        "SSH".to_owned()
                    } else {
                        target.host.clone()
                    },
                    target.host.clone(),
                );
                profile.port = target.port;
                profile.username = target.username;
                profile.encoding = encoding;
                profile.algorithms = Some(yshell_ssh::SshAlgorithmPolicy::default());
                Ok(profile)
            }
            QUICK_CONNECT_PROTOCOL_TELNET => {
                let (host, port, encoding, local_echo) = self.telnet_fields()?;
                let mut profile =
                    SessionProfile::new_telnet(String::new(), host.clone(), host, port);
                profile.encoding = encoding;
                profile.telnet = Some(yshell_config::TelnetProfile { local_echo });
                Ok(profile)
            }
            _ => {
                let (serial, encoding) = self.serial_fields()?;
                let mut profile =
                    SessionProfile::new_serial(String::new(), serial.port.clone(), serial);
                profile.encoding = encoding;
                Ok(profile)
            }
        }
    }

    /// Updates the SSH fields from a canonical target (legacy input / reconnect).
    pub(crate) fn fill_ssh_from_target(
        &mut self,
        target: &QuickConnectTarget,
        encoding: Option<Encoding>,
    ) {
        self.ssh_host = target.host.clone();
        self.ssh_port = target.port.to_string();
        self.ssh_username = target.username.clone().unwrap_or_default();
        if let Some(encoding) = encoding {
            self.ssh_encoding = encoding.id().to_owned();
        }
    }
}

fn parse_port_text(value: &str, default: u16) -> Result<u16, String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Ok(default);
    }
    match trimmed.parse::<u16>() {
        Ok(port) if port > 0 => Ok(port),
        _ => Err(format!(
            "Port must be a number between 1 and 65535 (got `{trimmed}`)."
        )),
    }
}

/// Validated Quick Connect form input routed to the connection starters.
pub(crate) enum QuickConnectFormInput {
    Ssh((QuickConnectTarget, Encoding)),
    Telnet {
        host: String,
        port: u16,
        encoding: Encoding,
        local_echo: TelnetLocalEcho,
    },
    Serial {
        profile: SerialProfile,
        encoding: Encoding,
    },
}

impl AppRuntime {
    // ------------------------------------------- 新标签页（原 Quick Connect）
    /// `+` 按钮：新建一个 New Tab 页（快速连接作为标签内容，不再使用本地终端）。
    ///
    /// `Ctrl+N`（`start_new_saved_session_editor`）不经过这里，始终打开编辑器；
    /// `Ctrl+O` 也创建/聚焦 New Tab。
    pub fn handle_new_tab_default(&mut self) -> AppProjection {
        self.open_new_tab()
    }

    /// Open the Quick Connect layer on the focused tab when it is reusable
    /// (local shell / disconnected), otherwise create a fresh new page.
    pub fn open_quick_connect(&mut self) -> AppProjection {
        if self.quick_connect_visible() {
            self.set_status_kind(
                "quick-connect-activated",
                "Activated the Quick Connect page.".to_owned(),
                String::new(),
                String::new(),
            );
            return self.projection();
        }
        if let Some(tab_id) = self.reusable_active_tab_id() {
            if let Some(index) = self.tab_index(&tab_id) {
                self.tabs[index].quick_connect_overlay = true;
                self.tabs[index].quick_connect_error.clear();
                self.active_tab_id = Some(tab_id);
                self.active_session_id = self.tabs[index].session_id().map(str::to_owned);
                self.refresh_active_view_mirrors();
                return self.projection();
            }
        }
        let before = self.tabs.len();
        let created = self.open_new_tab();
        // An explicit New Connection action must show the layer even when the
        // default display setting is off for future pages. Only touch a tab
        // that was actually created here (never a live tab when spawning the
        // local shell failed).
        if self.tabs.len() > before {
            if let Some(index) = self
                .active_tab_id
                .as_deref()
                .and_then(|tab_id| self.tab_index(tab_id))
            {
                self.tabs[index].quick_connect_overlay = true;
            }
        }
        created
    }

    /// Hide the Quick Connect layer; the tab and its local shell stay alive.
    pub fn dismiss_quick_connect(&mut self) -> AppProjection {
        if self.quick_connect_visible() {
            self.close_quick_connect()
        } else {
            self.projection()
        }
    }

    /// Hide the Quick Connect layer on the focused tab. The tab and local shell
    /// are never closed by dismissing the layer.
    pub fn close_quick_connect(&mut self) -> AppProjection {
        let Some(index) = self
            .active_tab_id
            .as_deref()
            .and_then(|tab_id| self.tab_index(tab_id))
        else {
            return self.projection();
        };
        self.tabs[index].quick_connect_overlay = false;
        self.set_status_kind(
            "quick-connect-closed",
            "Closed the Quick Connect layer.".to_owned(),
            String::new(),
            String::new(),
        );
        self.projection()
    }

    /// Ctrl+O：当前是 New Tab 时关闭，否则新建/聚焦 New Tab。
    pub fn toggle_quick_connect(&mut self) -> AppProjection {
        if self.quick_connect_visible() {
            self.close_quick_connect()
        } else {
            self.open_quick_connect()
        }
    }

    /// Whether the focused tab currently shows the Quick Connect layer.
    pub(crate) fn quick_connect_visible(&self) -> bool {
        self.active_tab_id
            .as_deref()
            .and_then(|tab_id| self.tab_index(tab_id))
            .is_some_and(|index| self.tabs[index].quick_connect_overlay)
    }

    // -------------------------------------------------------- 输入与提交（§2）
    /// 输入框逐键回传：写入当前 New Tab 的独立输入状态。
    ///
    /// Whitespace-only input is stored as empty so Connect / Clear stay gated
    /// the same as a truly blank field (Slint has no `trim` for the enable check).
    pub fn update_quick_connect_input(&mut self, value: &str) -> AppProjection {
        let value = if value.trim().is_empty() { "" } else { value };
        if let Some(index) = self
            .active_tab_id
            .as_deref()
            .and_then(|tab_id| self.tab_index(tab_id))
            .filter(|index| self.tabs[*index].quick_connect_overlay)
        {
            self.tabs[index].quick_connect_input = value.to_owned();
            self.tabs[index].quick_connect_error.clear();
        }
        self.projection()
    }

    /// Enter / "连接"：解析并直连（legacy SSH input）。
    ///
    /// * 解析失败：只更新当前 overlay 的内联错误，不创建标签；
    /// * 解析成功：走统一路由（可复用标签原地替换本地 shell；否则新建标签）;
    /// * 需要密码/主机密钥确认时，弹窗流程结束后仍回到目标 tab。
    pub fn submit_quick_connect(&mut self, input: &str) -> AppResult<AppProjection> {
        let input = input.trim();
        let mut active_overlay = self
            .active_tab_id
            .as_deref()
            .and_then(|tab_id| self.tab_index(tab_id))
            .filter(|index| self.tabs[*index].quick_connect_overlay);
        // Robustness for non-UI callers: submitting a Quick Connect target
        // always has a page to live in (reusable focused tab, or a fresh new
        // page with its local shell; a live tab is never touched).
        if active_overlay.is_none() {
            let _ = self.connection_target_tab_for_new_connection();
            active_overlay = self
                .active_tab_id
                .as_deref()
                .and_then(|tab_id| self.tab_index(tab_id))
                .filter(|index| self.tabs[*index].quick_connect_overlay);
        }
        if input.is_empty() {
            if let Some(index) = active_overlay {
                self.tabs[index].quick_connect_input.clear();
                self.tabs[index].quick_connect_error.clear();
            }
            return Ok(self.projection());
        }
        let target = match parse_quick_connect(input) {
            Ok(target) => target,
            Err(error) => {
                let detail = error.to_string();
                if let Some(index) = active_overlay {
                    self.tabs[index].quick_connect_input = input.to_owned();
                    self.tabs[index].quick_connect_error = detail.clone();
                }
                self.set_status_kind(
                    "quick-connect-error",
                    format!("Quick Connect error: {detail}"),
                    detail,
                    String::new(),
                );
                return Ok(self.projection());
            }
        };
        let canonical = target.canonical();
        // Legacy single-input Quick Connect is the SSH form: only saved SSH
        // rows match it, so its auth/keychain/host-key policy applies.
        if let Some(profile_id) = self.saved_profile_id_for_quick_connect_target(&canonical) {
            return self.open_saved_session(&profile_id);
        }
        self.start_ssh_quick_connection(target, None, Some(input))
    }

    /// Applies `set_quick_connect_protocol([id])` to the focused overlay draft.
    pub fn set_quick_connect_protocol(&mut self, protocol: &str) -> AppProjection {
        let Some(tab_id) = self.active_tab_id.clone() else {
            return self.projection();
        };
        let Some(index) = self.tab_index(&tab_id) else {
            return self.projection();
        };
        if !self.tabs[index].quick_connect_overlay {
            return self.projection();
        }
        if self.quick_connect_draft_mut(&tab_id).set_protocol(protocol) {
            self.tabs[index].quick_connect_error.clear();
        } else {
            let message =
                format!("Unknown protocol `{protocol}` (expected ssh, telnet, or serial).");
            self.tabs[index].quick_connect_error = message.clone();
            self.set_status_kind(
                "quick-connect-error",
                format!("Quick Connect error: {message}"),
                message,
                String::new(),
            );
        }
        self.projection()
    }

    /// Applies `update_quick_connect_field([id, value])` to the focused draft.
    ///
    /// Typing never starts a connection and never clears the running local shell.
    pub fn update_quick_connect_field(&mut self, field_id: &str, value: &str) -> AppProjection {
        let Some(tab_id) = self.active_tab_id.clone() else {
            return self.projection();
        };
        let Some(index) = self.tab_index(&tab_id) else {
            return self.projection();
        };
        if !self.tabs[index].quick_connect_overlay {
            return self.projection();
        }
        let applied = self
            .quick_connect_draft_mut(&tab_id)
            .set_field(field_id, value);
        if applied {
            self.tabs[index].quick_connect_error.clear();
        }
        self.projection()
    }

    /// Enumerates serial ports for the focused form; on failure the previously
    /// known ports/current text stay and an explicit error is reported.
    pub fn refresh_quick_connect_serial_ports(&mut self) -> AppProjection {
        let Some(tab_id) = self.active_tab_id.clone() else {
            return self.projection();
        };
        let Some(index) = self.tab_index(&tab_id) else {
            return self.projection();
        };
        if !self.tabs[index].quick_connect_overlay {
            return self.projection();
        }
        match yshell_transport::serial::available_ports() {
            Ok(ports) => {
                self.quick_connect_draft_mut(&tab_id).serial_ports = ports.clone();
                self.tabs[index].quick_connect_error.clear();
                let count = ports.len().to_string();
                self.set_status_kind(
                    "quick-connect-serial-ports",
                    format!("Found {} serial port(s).", ports.len()),
                    count,
                    String::new(),
                );
            }
            Err(error) => {
                let message = format!("Could not list serial ports: {error}");
                self.tabs[index].quick_connect_error = message.clone();
                self.set_status_kind(
                    "quick-connect-serial-ports-failed",
                    message.clone(),
                    message,
                    String::new(),
                );
            }
        }
        self.projection()
    }

    /// Submits the focused protocol form (`ssh` | `telnet` | `serial`).
    pub fn submit_quick_connect_form(&mut self) -> AppResult<AppProjection> {
        let Some(tab_id) = self.active_tab_id.clone() else {
            return Ok(self.projection());
        };
        let Some(index) = self.tab_index(&tab_id) else {
            return Ok(self.projection());
        };
        if !self.tabs[index].quick_connect_overlay {
            return Ok(self.projection());
        }
        let draft = self.quick_connect_draft_for(&tab_id);
        // Keep the draft even when validation fails so the user can fix it.
        self.quick_connect_drafts
            .insert(tab_id.clone(), draft.clone());
        let parsed = match draft.protocol() {
            QUICK_CONNECT_PROTOCOL_SSH => draft.ssh_target().map(QuickConnectFormInput::Ssh),
            QUICK_CONNECT_PROTOCOL_TELNET => {
                draft
                    .telnet_fields()
                    .map(
                        |(host, port, encoding, local_echo)| QuickConnectFormInput::Telnet {
                            host,
                            port,
                            encoding,
                            local_echo,
                        },
                    )
            }
            _ => draft
                .serial_fields()
                .map(|(profile, encoding)| QuickConnectFormInput::Serial { profile, encoding }),
        };
        let input = match parsed {
            Ok(input) => input,
            Err(message) => {
                self.quick_connect_form_error(&tab_id, &message);
                return Ok(self.projection());
            }
        };
        match input {
            QuickConnectFormInput::Ssh((target, encoding)) => {
                let canonical = target.canonical();
                if let Some(profile_id) = self
                    .saved_profile_id_for_quick_connect_target_of_type(&canonical, SessionType::Ssh)
                {
                    // Hide the layer on this tab before the saved-session path
                    // rebinds it (the tab is reusable, so it stays the target).
                    self.hide_quick_connect_layer(&tab_id);
                    return self.open_saved_session(&profile_id);
                }
                let input_hint = canonical;
                self.start_ssh_quick_connection(target, Some(encoding), Some(&input_hint))
            }
            QuickConnectFormInput::Telnet {
                host,
                port,
                encoding,
                local_echo,
            } => self.start_manual_telnet(host, port, local_echo, encoding, draft),
            QuickConnectFormInput::Serial { profile, encoding } => {
                self.start_manual_serial(profile, encoding, draft)
            }
        }
    }

    /// "保存为会话" on the Quick Connect layer: opens the prefilled new-session
    /// editor. Nothing is written to disk and the running connection is not
    /// interrupted; Cancel leaves nothing behind.
    pub fn save_quick_connect_as_session(&mut self) -> AppProjection {
        let Some(tab_id) = self.active_tab_id.clone() else {
            return self.projection();
        };
        let Some(index) = self.tab_index(&tab_id) else {
            return self.projection();
        };
        if !self.tabs[index].quick_connect_overlay {
            return self.projection();
        }
        let draft = self.quick_connect_draft_for(&tab_id);
        match draft.prefill_profile() {
            Ok(profile) => self.open_new_session_editor_prefilled(&profile),
            Err(message) => {
                self.quick_connect_form_error(&tab_id, &message);
                self.projection()
            }
        }
    }

    /// "保存为会话" in the toolbar: only manual targets (manual SSH quick
    /// connect, manual Telnet, manual serial) are savable. Saved sessions are
    /// edited in the Sessions editor and are not rewritten here.
    pub fn save_active_connection_as_session(&mut self) -> AppProjection {
        let Some(tab_id) = self.active_tab_id.clone() else {
            return self.projection();
        };
        let Some(index) = self.tab_index(&tab_id) else {
            return self.projection();
        };
        let Some(target) = self.tabs[index].retained_remote_target.clone() else {
            self.set_status_kind(
                "session-save-manual-unavailable",
                "Only manually created connections can be saved here.".to_owned(),
                String::new(),
                String::new(),
            );
            return self.projection();
        };
        if !target.is_manual() {
            let (kind, message) = match &target.kind {
                crate::session_runtime::RetainedRemoteTargetKind::Provider { .. } => (
                    "session-save-provider-unavailable",
                    "Plugin-provided sessions cannot be saved as connection profiles.".to_owned(),
                ),
                _ => (
                    "session-save-manual-unavailable",
                    "Saved sessions are edited in the Sessions editor.".to_owned(),
                ),
            };
            self.set_status_kind(kind, message, String::new(), String::new());
            return self.projection();
        }
        let profile = match &target.kind {
            crate::session_runtime::RetainedRemoteTargetKind::SshQuick {
                host,
                port,
                username,
            } => {
                let mut profile = SessionProfile::new(String::new(), host.clone(), host.clone());
                profile.port = *port;
                profile.username = username.clone();
                profile.encoding = target.encoding;
                profile.algorithms = Some(yshell_ssh::SshAlgorithmPolicy::default());
                profile
            }
            crate::session_runtime::RetainedRemoteTargetKind::Telnet {
                host,
                port,
                local_echo,
            } => {
                let mut profile =
                    SessionProfile::new_telnet(String::new(), host.clone(), host.clone(), *port);
                profile.encoding = target.encoding;
                profile.telnet = Some(yshell_config::TelnetProfile {
                    local_echo: *local_echo,
                });
                profile
            }
            crate::session_runtime::RetainedRemoteTargetKind::Serial { profile } => {
                let mut profile = SessionProfile::new_serial(
                    String::new(),
                    profile.port.clone(),
                    profile.clone(),
                );
                profile.encoding = target.encoding;
                profile
            }
            crate::session_runtime::RetainedRemoteTargetKind::SavedSession { .. }
            | crate::session_runtime::RetainedRemoteTargetKind::Provider { .. } => {
                return self.projection();
            }
        };
        self.open_new_session_editor_prefilled(&profile)
    }

    fn quick_connect_form_error(&mut self, tab_id: &str, message: &str) {
        if let Some(index) = self.tab_index(tab_id) {
            self.tabs[index].quick_connect_error = message.to_owned();
        }
        self.set_status_kind(
            "quick-connect-error",
            format!("Quick Connect error: {message}"),
            message.to_owned(),
            String::new(),
        );
    }

    /// Persists `[ui] new_page_quick_connect`. Only pages created afterwards
    /// pick up the new value; existing pages/layers are untouched.
    pub fn set_new_page_quick_connect(&mut self, enabled: bool) -> AppResult<AppProjection> {
        let previous = self.config_document.ui.new_page_quick_connect;
        if previous != enabled {
            self.config_document.ui.new_page_quick_connect = enabled;
            if let Err(error) = self.config_store.save(&self.config_document) {
                // Keep Host memory aligned with disk when persistence fails.
                self.config_document.ui.new_page_quick_connect = previous;
                return Err(AppError::from_error(error));
            }
        }
        self.ui_dirty = true;
        if enabled {
            self.set_status_kind(
                "settings-new-page-quick-connect-enabled",
                "New pages will show Quick Connect.".to_owned(),
                String::new(),
                String::new(),
            );
        } else {
            self.set_status_kind(
                "settings-new-page-quick-connect-disabled",
                "New pages will open directly in the local shell.".to_owned(),
                String::new(),
                String::new(),
            );
        }
        Ok(self.projection())
    }

    fn quick_connect_draft_for(&self, tab_id: &str) -> QuickConnectDraft {
        self.quick_connect_drafts
            .get(tab_id)
            .cloned()
            .unwrap_or_default()
    }

    pub(crate) fn quick_connect_draft_mut(&mut self, tab_id: &str) -> &mut QuickConnectDraft {
        self.quick_connect_drafts
            .entry(tab_id.to_owned())
            .or_default()
    }

    /// Protocol id of the projected window's focused tab for the projection.
    pub(crate) fn quick_connect_protocol_for_projection(&self) -> String {
        let tab_id = self.projection_active_tab_id();
        self.quick_connect_drafts
            .get(&tab_id)
            .map(|draft| draft.protocol().to_owned())
            .unwrap_or_else(|| QUICK_CONNECT_PROTOCOL_SSH.to_owned())
    }

    /// Form fields of the projected window's focused tab for the projection.
    pub(crate) fn quick_connect_fields_for_projection(&self) -> Vec<QuickConnectFieldData> {
        let tab_id = self.projection_active_tab_id();
        self.quick_connect_drafts
            .get(&tab_id)
            .map(QuickConnectDraft::fields)
            .unwrap_or_else(|| QuickConnectDraft::default().fields())
    }

    /// Hides the Quick Connect layer on one tab (focus briefly on that tab).
    fn hide_quick_connect_layer(&mut self, tab_id: &str) {
        if let Some(index) = self.tab_index(tab_id) {
            self.tabs[index].quick_connect_overlay = false;
        }
    }

    /// 连接成功钩子（由 `connection.rs` 在 shell 连上后调用）。
    ///
    /// QC 直连：落 Quick Connect 历史；已保存会话：记录该 profile 的最近使用与
    /// 历史（行投影据此合并去重）。
    pub(crate) fn record_connect_success(&mut self, session_id: &str) {
        // `SessionSource` 不实现 Clone，先取出需要的最小信息。
        let saved_profile_id = match self.sessions.get(session_id).map(|runtime| &runtime.source) {
            Some(SessionSource::QuickConnect) => None,
            Some(SessionSource::SavedSession { profile_id }) => Some(profile_id.clone()),
            // 草稿/本地终端不计入 Quick Connect 历史。
            Some(
                SessionSource::Draft
                | SessionSource::Local
                | SessionSource::Manual
                | SessionSource::Provider { .. },
            )
            | None => {
                return;
            }
        };
        let Some(profile_id) = saved_profile_id else {
            let Some(target) = self.pending_quick_connect_targets.remove(session_id) else {
                return;
            };
            self.record_quick_connect_usage(&target);
            return;
        };
        let Some(profile) = self
            .config_document
            .resolve_session(&profile_id)
            .map(|resolved| resolved.session)
        else {
            return;
        };
        self.mark_saved_session_used(&profile_id);
        if profile.session_type != SessionType::Ssh {
            // Only SSH saved sessions are Quick Connect targets. Telnet/serial
            // canonical text (`host:23`, `COM3:0`) is not an SSH quick-connect
            // target and must never be written into `quick_connect.history`;
            // those saved sessions still count as recently used above.
            return;
        }
        let canonical =
            canonical_target_text(profile.username.as_deref(), &profile.host, profile.port);
        self.record_quick_connect_usage(&canonical);
    }

    /// 把目标写入 `quick_connect.history`（去重、前插、按 `limit` 截断、即时写回）。
    fn record_quick_connect_usage(&mut self, canonical: &str) {
        if !self.config_document.quick_connect.enabled {
            return;
        }
        let now = now_epoch_seconds();
        let history = &mut self.config_document.quick_connect.history;
        if let Some(entry) = history.iter_mut().find(|entry| entry.target == canonical) {
            entry.last_used_at = now;
            entry.use_count = entry.use_count.saturating_add(1);
            let updated = entry.clone();
            history.retain(|entry| entry.target != canonical);
            history.insert(0, updated);
        } else {
            history.insert(
                0,
                QuickConnectEntry {
                    target: canonical.to_owned(),
                    last_used_at: now,
                    use_count: 1,
                },
            );
        }
        let limit = self.config_document.quick_connect.limit.max(1);
        history.truncate(limit);
        // D37：`quick-connect-history` 现被摘要模板占用（`TextFormats.status-message`），
        // 持久化失败改用独立 kind，避免被套进 "{0} recorded target(s)…" 模板。
        self.persist_config_with_status();
    }

    fn mark_saved_session_used(&mut self, profile_id: &str) {
        let now = now_epoch_seconds();
        self.recent_saved_usage
            .retain(|(existing, _)| existing != profile_id);
        self.recent_saved_usage
            .insert(0, (profile_id.to_owned(), now));
        self.recent_saved_usage.truncate(RECENT_SAVED_USAGE_LIMIT);
    }

    // ---------------------------------------------------- 历史（§1.4）
    /// `clear-history`（D12：可清空）。
    pub fn quick_connect_history_clear(&mut self) -> AppResult<AppProjection> {
        // Report only actionable SSH Quick Connect rows; hidden legacy
        // Telnet/serial pollution is cleared too but not counted for the user.
        let cleared = self.quick_connect_history_count();
        self.config_document.quick_connect.history.clear();
        self.persist_config_with_status();
        self.set_status_kind(
            "quick-connect-history-cleared",
            format!("Cleared {cleared} Quick Connect history entrie(s)."),
            cleared.to_string(),
            String::new(),
        );
        Ok(self.projection())
    }

    /// 复制成功后的状态栏文案（剪贴板写入由 bootstrap 完成）。
    pub fn quick_connect_copied_status(&mut self, target: &str) -> AppProjection {
        self.set_status_kind(
            "quick-connect-copied",
            format!("Copied `{target}` to the clipboard."),
            target.to_owned(),
            String::new(),
        );
        self.projection()
    }

    // ------------------------------------------------------------ 投影辅助（§4）
    /// "最近连接"行：已保存会话最近使用 + QC 历史，按目标去重、时间倒序。
    pub(crate) fn quick_connect_row_data(&self) -> Vec<QuickConnectRowData> {
        let now = now_epoch_seconds();
        // (时间戳, 种类优先级, 行)：同目标同时存在 saved/recent 时优先显示 saved（带会话名）。
        let mut rows: Vec<(i64, u8, QuickConnectRowData)> = Vec::new();
        for (profile_id, last_used_at) in &self.recent_saved_usage {
            let Some(profile) = self
                .config_document
                .resolve_session(profile_id)
                .map(|resolved| resolved.session)
            else {
                continue;
            };
            if profile.session_type != SessionType::Ssh {
                // Quick Connect rows route to the SSH saved-session flow;
                // Telnet/serial sessions are managed from the Sessions editor.
                continue;
            }
            rows.push((
                *last_used_at,
                1,
                QuickConnectRowData {
                    kind: "saved".to_owned(),
                    title: profile.name.clone(),
                    target: canonical_target_text(
                        profile.username.as_deref(),
                        &profile.host,
                        profile.port,
                    ),
                    last_used_text: format_relative_time(*last_used_at, now),
                },
            ));
        }
        for entry in &self.config_document.quick_connect.history {
            if !self.history_entry_is_ssh_quick_connect(&entry.target) {
                // Legacy polluted rows written by Telnet/serial saved sessions
                // before this fix are hidden without deleting SSH history.
                continue;
            }
            rows.push((
                entry.last_used_at,
                0,
                QuickConnectRowData {
                    kind: "recent".to_owned(),
                    title: entry.target.clone(),
                    target: entry.target.clone(),
                    last_used_text: format_relative_time(entry.last_used_at, now),
                },
            ));
        }
        rows.sort_by(|left, right| right.0.cmp(&left.0).then_with(|| right.1.cmp(&left.1)));
        let mut seen = BTreeSet::new();
        let mut result = Vec::new();
        for (_, _, row) in rows {
            if !seen.insert(row.target.clone()) {
                continue;
            }
            result.push(row);
            if result.len() >= QUICK_CONNECT_ROW_LIMIT {
                break;
            }
        }
        result
    }

    /// Whether a persisted `quick_connect.history` target is a legitimate SSH
    /// Quick Connect target.
    ///
    /// Legacy versions also recorded saved Telnet/serial attachments, whose
    /// canonical text (`host:23`, `COM3:0`) is not an SSH quick-connect target.
    /// A row is treated as polluted only when it parses as a Quick Connect
    /// target and matches the `host:port` of a saved non-SSH profile while no
    /// saved SSH profile uses that same endpoint. User SSH history rows (and
    /// ambiguous rows that also have an SSH profile on the same endpoint) are
    /// kept. Unparseable targets are hidden because they cannot be activated
    /// as SSH Quick Connect targets anyway.
    fn history_entry_is_ssh_quick_connect(&self, target: &str) -> bool {
        let Ok(parsed) = parse_quick_connect(target) else {
            return false;
        };
        let mut same_endpoint_non_ssh = false;
        for profile in self.saved_session_profiles() {
            if profile.host != parsed.host || profile.port != parsed.port {
                continue;
            }
            if profile.session_type == SessionType::Ssh {
                return true;
            }
            same_endpoint_non_ssh = true;
        }
        !same_endpoint_non_ssh
    }

    /// Number of history entries that are actual SSH Quick Connect targets
    /// (legacy Telnet/serial pollution is excluded from the UI count).
    fn quick_connect_history_count(&self) -> usize {
        self.config_document
            .quick_connect
            .history
            .iter()
            .filter(|entry| self.history_entry_is_ssh_quick_connect(&entry.target))
            .count()
    }

    /// 把 Quick Connect 目标解析回它代表的已保存会话 profile（若有）。
    ///
    /// Quick Connect 行本身不携带任何凭据：`saved` 行只是
    /// `recent_saved_usage` 中某个已保存会话的投影，只显示规范化的
    /// `[user@]host:port` 目标。因此点击 Saved 行（或手动输入同一个目标）时，
    /// 必须回到已保存会话路径（[`Self::open_saved_session`]）：由它解析该
    /// profile 的认证方式、密钥库/托管密钥、主机密钥策略、代理与隧道，并在
    /// 服务端要求输入时挂起真实的密码 / 主机密钥 / AuthPrompt 弹窗。
    /// 若仍按裸 Quick Connect 目标处理（仅 Agent 认证、无 profile 信息），
    /// 需要凭据的已保存会话就会直接 failed 且没有任何提示。
    ///
    /// Legacy single-input Quick Connect is the SSH form, so only saved SSH
    /// sessions can match its `[user@]host:port` text. `_of_type` is the
    /// explicit form used by the protocol-specific Quick Connect fields.
    pub(crate) fn saved_profile_id_for_quick_connect_target(&self, target: &str) -> Option<String> {
        self.saved_profile_id_for_quick_connect_target_of_type(target, SessionType::Ssh)
    }

    /// Same lookup restricted to one saved session type. The SSH form uses
    /// this so a saved Telnet/serial profile with the same `host:port` text is
    /// never opened through the SSH path.
    pub(crate) fn saved_profile_id_for_quick_connect_target_of_type(
        &self,
        target: &str,
        session_type: SessionType,
    ) -> Option<String> {
        self.recent_saved_usage.iter().find_map(|(profile_id, _)| {
            let profile = self
                .config_document
                .resolve_session(profile_id)
                .map(|resolved| resolved.session)?;
            if profile.session_type != session_type {
                return None;
            }
            let canonical =
                canonical_target_text(profile.username.as_deref(), &profile.host, profile.port);
            (canonical == target).then(|| profile_id.clone())
        })
    }

    /// 输入框下方的摘要（历史开关/条数/上限；回退文案，正式渲染走 `parts`）。
    pub(crate) fn quick_connect_summary_text(&self) -> String {
        let profile = &self.config_document.quick_connect;
        if !profile.enabled {
            return "Connection history is disabled.".to_owned();
        }
        format!(
            "{} recorded target(s); keep up to {}.",
            self.quick_connect_history_count(),
            profile.limit
        )
    }

    /// D37：QC 摘要的结构化 kind/参数（页面经 `TextFormats.status-message` 渲染）。
    ///
    /// 启用态：`("quick-connect-history", 条数, 上限)`；历史关闭态没有模板，
    /// 返回空 kind 让 UI 回退 `quick_connect_summary_text()`（页面本身已有
    /// `@tr("Connection history is disabled.")` 空态提示）。
    pub(crate) fn quick_connect_summary_parts(&self) -> (String, String, String) {
        let profile = &self.config_document.quick_connect;
        if !profile.enabled {
            return (String::new(), String::new(), String::new());
        }
        (
            "quick-connect-history".to_owned(),
            self.quick_connect_history_count().to_string(),
            profile.limit.to_string(),
        )
    }

    /// 写回 Quick Connect 历史；失败只更新状态栏（§1.5：保存失败不阻断连接）。
    fn persist_config_with_status(&mut self) {
        if let Err(error) = self
            .config_store
            .save_quick_connect_history(&self.config_document.quick_connect.history)
        {
            let detail = error.to_string();
            self.set_status_kind(
                "quick-connect-persist-failed",
                format!("Failed to persist Quick Connect state: {detail}"),
                detail,
                String::new(),
            );
        }
    }
}

// ------------------------------------------------- 相对时间刷新（"最近使用"）
impl AppRuntime {
    /// "最近使用"的相对时间是否到期需要刷新。
    ///
    /// 相对时间在投影时拼装，没有新投影就一直是旧文案（"just now" 卡住不动）。
    /// 应用级 tick 调用这里：返回 true 表示该重新投影一次。
    #[allow(dead_code)] // Legacy Slint Shell tick helper (not compiled).
    pub(crate) fn quick_connect_relative_time_due(&mut self) -> bool {
        self.quick_connect_relative_time_due_at(now_epoch_seconds())
    }

    /// [`Self::quick_connect_relative_time_due`] 的可测版本（显式传入"现在"）。
    #[allow(dead_code)] // Legacy Slint Shell tick helper (not compiled).
    pub(crate) fn quick_connect_relative_time_due_at(&mut self, now: i64) -> bool {
        if !self.quick_connect_page_visible() {
            return false;
        }
        let due = self
            .quick_connect_next_refresh_at
            .is_some_and(|deadline| now >= deadline);
        // 每次都重算：历史/最近使用变化后，下一次刷新点必须跟着变。
        self.quick_connect_next_refresh_at = self.next_relative_change_at(now);
        due
    }

    /// QC 页当前是否可见（任一窗口/叶子上的 New Tab 页）。
    #[allow(dead_code)] // Legacy Slint Shell tick helper (not compiled).
    fn quick_connect_page_visible(&self) -> bool {
        self.tabs.iter().any(|tab| tab.quick_connect_overlay)
    }

    /// 所有可见记录里，下一次相对时间文案变化的时刻（epoch 秒）。
    #[allow(dead_code)] // Legacy Slint Shell tick helper (not compiled).
    fn next_relative_change_at(&self, now: i64) -> Option<i64> {
        let history = self
            .config_document
            .quick_connect
            .history
            .iter()
            .filter(|entry| self.history_entry_is_ssh_quick_connect(&entry.target))
            .map(|entry| entry.last_used_at);
        let saved = self.recent_saved_usage.iter().map(|(_, at)| *at);
        history
            .chain(saved)
            .filter_map(|timestamp| next_relative_change_at(timestamp, now))
            .min()
    }
}

/// `[user@]host:port` 规范化（IPv6 加方括号，端口必带）。
fn canonical_target_text(username: Option<&str>, host: &str, port: u16) -> String {
    QuickConnectTarget {
        username: username.map(str::to_owned),
        host: host.to_owned(),
        port,
    }
    .canonical()
}

pub(crate) fn now_epoch_seconds() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| i64::try_from(duration.as_secs()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

/// 最近使用时间的展示文案（相对时间；仅 Rust 侧拼装，不参与翻译）。
pub(crate) fn format_relative_time(timestamp: i64, now: i64) -> String {
    if timestamp <= 0 {
        return String::new();
    }
    let delta = now.saturating_sub(timestamp).max(0);
    match delta {
        0..=59 => "just now".to_owned(),
        60..=3_599 => {
            let minutes = delta / 60;
            if minutes == 1 {
                "1 minute ago".to_owned()
            } else {
                format!("{minutes} minutes ago")
            }
        }
        3_600..=86_399 => {
            let hours = delta / 3_600;
            if hours == 1 {
                "1 hour ago".to_owned()
            } else {
                format!("{hours} hours ago")
            }
        }
        86_400..=172_799 => "Yesterday".to_owned(),
        _ => {
            let days = delta / 86_400;
            format!("{days} days ago")
        }
    }
}

/// 单条记录的下一次文案变化时刻（epoch 秒）。
///
/// 文案按"秒 → 分 → 时 → 天"分段推进（桶宽 60s / 3600s / 86400s），所以下一次
/// 变化落在当前桶的下一个整桶边界上，不必轮询比较文案本身。
#[allow(dead_code)] // Legacy Slint Shell tick helper (not compiled).
pub(crate) fn next_relative_change_at(timestamp: i64, now: i64) -> Option<i64> {
    if timestamp <= 0 {
        return None;
    }
    let delta = now.saturating_sub(timestamp).max(0);
    let bucket: i64 = if delta < 3_600 {
        60
    } else if delta < 86_400 {
        3_600
    } else {
        86_400
    };
    Some(timestamp + bucket * (delta / bucket + 1))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::tests::tab_runtime;
    use crate::session_runtime::SessionRuntime;

    fn saved_sessions_folder(runtime: &mut AppRuntime) -> &mut yshell_config::FolderProfile {
        runtime
            .config_document
            .folders
            .iter_mut()
            .find(|folder| folder.id == SAVED_SESSIONS_FOLDER_ID)
            .expect("saved sessions root folder")
    }

    #[test]
    fn saved_telnet_and_serial_success_only_mark_recent_use() {
        let temp = tempfile::tempdir().expect("tempdir");
        let mut runtime = tab_runtime(temp.path(), 0);
        let serial_profile = SerialProfile {
            port: "COM3".to_owned(),
            ..SerialProfile::default()
        };
        {
            let folder = saved_sessions_folder(&mut runtime);
            folder.sessions.push(SessionProfile::new_telnet(
                "saved-telnet",
                "Telnet Edge",
                "telnet.example.test",
                23,
            ));
            folder.sessions.push(SessionProfile::new_serial(
                "saved-serial",
                "Serial Console",
                serial_profile.clone(),
            ));
        }
        runtime.sessions.insert(
            "saved-telnet-session".to_owned(),
            SessionRuntime::from_telnet(
                1,
                "Telnet Edge".to_owned(),
                "telnet.example.test".to_owned(),
                23,
                TelnetLocalEcho::Auto,
                Encoding::Utf8,
                SessionSource::SavedSession {
                    profile_id: "saved-telnet".to_owned(),
                },
            ),
        );
        runtime.sessions.insert(
            "saved-serial-session".to_owned(),
            SessionRuntime::from_serial(
                2,
                "Serial Console".to_owned(),
                serial_profile,
                Encoding::Utf8,
                SessionSource::SavedSession {
                    profile_id: "saved-serial".to_owned(),
                },
            ),
        );

        runtime.record_connect_success("saved-telnet-session");
        runtime.record_connect_success("saved-serial-session");

        assert!(
            runtime.config_document.quick_connect.history.is_empty(),
            "Telnet/serial saved sessions must never write SSH canonical history"
        );
        assert!(runtime
            .recent_saved_usage
            .iter()
            .any(|(profile_id, _)| profile_id == "saved-telnet"));
        assert!(runtime
            .recent_saved_usage
            .iter()
            .any(|(profile_id, _)| profile_id == "saved-serial"));
        assert!(
            runtime.quick_connect_row_data().is_empty(),
            "non-SSH saved sessions must not be projected as SSH quick targets"
        );
        assert_eq!(runtime.quick_connect_history_count(), 0);
    }

    #[test]
    fn legacy_non_ssh_history_rows_are_filtered_without_hiding_ssh_rows() {
        let temp = tempfile::tempdir().expect("tempdir");
        let mut runtime = tab_runtime(temp.path(), 0);
        {
            let folder = saved_sessions_folder(&mut runtime);
            folder.sessions.push(SessionProfile::new_telnet(
                "saved-telnet",
                "Telnet Edge",
                "telnet.example.test",
                23,
            ));
            folder.sessions.push(SessionProfile::new_serial(
                "saved-serial",
                "Serial Console",
                SerialProfile {
                    port: "COM3".to_owned(),
                    ..SerialProfile::default()
                },
            ));
            // Same endpoint is also saved as SSH: that target stays visible
            // because the history row could be a legitimate SSH record.
            folder.sessions.push(SessionProfile::new_telnet(
                "saved-telnet-shared",
                "Shared Telnet",
                "shared.example.test",
                23,
            ));
            let mut ssh_same =
                SessionProfile::new("saved-ssh-shared", "Shared SSH", "shared.example.test");
            ssh_same.port = 23;
            folder.sessions.push(ssh_same);
        }
        let now = now_epoch_seconds();
        runtime.config_document.quick_connect.history = vec![
            QuickConnectEntry {
                target: "telnet.example.test:23".to_owned(),
                last_used_at: now,
                use_count: 1,
            },
            QuickConnectEntry {
                target: "COM3:0".to_owned(),
                last_used_at: now,
                use_count: 1,
            },
            QuickConnectEntry {
                target: "ops@ssh.example.test:22".to_owned(),
                last_used_at: now - 1,
                use_count: 1,
            },
            QuickConnectEntry {
                target: "shared.example.test:23".to_owned(),
                last_used_at: now - 2,
                use_count: 1,
            },
        ];

        let rows = runtime.quick_connect_row_data();
        let recent_targets: Vec<&str> = rows
            .iter()
            .filter(|row| row.kind == "recent")
            .map(|row| row.target.as_str())
            .collect();
        assert!(
            recent_targets.contains(&"ops@ssh.example.test:22"),
            "user SSH history must survive: {recent_targets:?}"
        );
        assert!(
            recent_targets.contains(&"shared.example.test:23"),
            "ambiguous SSH history sharing an endpoint with a saved SSH profile is kept: {recent_targets:?}"
        );
        assert!(
            !recent_targets.contains(&"telnet.example.test:23"),
            "legacy Telnet canonical history must be filtered: {recent_targets:?}"
        );
        assert!(
            !recent_targets.contains(&"COM3:0"),
            "legacy serial canonical history must be filtered: {recent_targets:?}"
        );
        assert_eq!(runtime.quick_connect_history_count(), 2);
        assert_eq!(runtime.quick_connect_summary_parts().1, "2");
        assert!(runtime.quick_connect_summary_text().contains("2 recorded"));
    }
}
