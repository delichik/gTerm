//! Runtime-owned session state for one live or pending shell session.

use std::borrow::Cow;
use std::collections::VecDeque;
use std::fmt::Write as _;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use yshell_config::{
    Encoding, LoggingProfile, QuickConnectTarget, SerialNewline, SerialProfile, SessionProfile,
    SessionType, TelnetLocalEcho, TelnetProfile, TerminalProfile,
};
use yshell_core::{SessionId, SessionState, TabId};
use yshell_logging::{
    LogPathContext, PathTemplate, Redactor, SessionLogOptions, SessionLogger, TranscriptDirection,
    TranscriptFormat, TransferLogger,
};
use yshell_ssh::{
    AuthMethod, HostKeyPolicy, PtySize, ShellSession, SshConnectionConfig, SshError, SshErrorKind,
    SshTransport,
};
use yshell_terminal::{
    GridPoint, SearchMatch, SearchQuery, SelectionRange, TerminalCell, TerminalGrid,
    TerminalParser, TerminalSnapshot, DEFAULT_SCROLLBACK_LINES, DEFAULT_SCROLLBACK_MAX_CELLS,
};

use crate::runtime::{config_host_key_policy_to_runtime, SessionCodec, TerminalAppearance};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionSource {
    QuickConnect,
    SavedSession {
        profile_id: String,
    },
    /// Manually created Telnet/serial connection from Quick Connect. The
    /// connection parameters stay in memory and can be saved on demand.
    Manual,
    /// 草稿会话（历史 `+` 行为）。TAB-4 起 `+` 新建本地终端，草稿标签暂无可达 UI
    /// 入口；保留变体以维持既有生命周期代码与测试（后续可整体清理）。
    #[allow(dead_code)]
    Draft,
    /// 应用内本地 PTY 终端（`yshell-local`，TAB-4/TAB-5）。
    ///
    /// 本地会话不持有 SSH 连接：`ssh_config` 只是占位配置（端口 0 / 空用户名），
    /// 任何误入 SSH 路径的连接都会在配置校验阶段失败，而不是连到错误目标。
    #[allow(dead_code)]
    Local,
    /// Session provided by an installed plugin (`session.provider`). The
    /// connection details came from `session.resolve` and are only kept in this
    /// runtime's config, never persisted to a `SessionProfile`.
    Provider {
        plugin_id: String,
        protocol: String,
        selection: String,
        display_title: String,
    },
}

/// Transport backing a runtime session. Remote terminal transports all share
/// the Host character-set codec; local shells are Unicode native and SFTP uses
/// the SSH transport but never a terminal codec.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TransportKind {
    Local,
    Ssh,
    Telnet,
    Serial,
}

impl TransportKind {
    /// Whether this transport is a remote interactive terminal (SSH, Telnet
    /// or serial). SFTP also rides SSH but is excluded by the caller.
    #[must_use]
    pub const fn is_remote_terminal(self) -> bool {
        matches!(self, Self::Ssh | Self::Telnet | Self::Serial)
    }

    /// Stable id used by status/overlay/diagnostics.
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::Local => "local",
            Self::Ssh => "ssh",
            Self::Telnet => "telnet",
            Self::Serial => "serial",
        }
    }

    /// Maps a saved session type onto its transport kind.
    #[must_use]
    pub const fn from_session_type(session_type: SessionType) -> Self {
        match session_type {
            SessionType::Ssh => Self::Ssh,
            SessionType::Telnet => Self::Telnet,
            SessionType::Serial => Self::Serial,
            SessionType::Local => Self::Local,
        }
    }
}

/// How to rebuild the last remote connection of a tab (reconnect/save/encoding).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RetainedRemoteTargetKind {
    /// Manually typed SSH target (Agent auth quick connect).
    SshQuick {
        host: String,
        port: u16,
        username: Option<String>,
    },
    /// Saved profile: reconnect re-reads the saved configuration.
    SavedSession { profile_id: String },
    /// Manually created Telnet target.
    Telnet {
        host: String,
        port: u16,
        local_echo: TelnetLocalEcho,
    },
    /// Manually created serial target.
    Serial { profile: SerialProfile },
    /// Plugin-provided session: reconnect asks the plugin to resolve again.
    Provider {
        plugin_id: String,
        protocol: String,
        selection: String,
        display_title: String,
    },
}

/// Last remote connection attempt remembered by a tab. Title, encoding and
/// view mode survive disconnect/fallback; nothing is auto-reconnected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RetainedRemoteTarget {
    pub kind: RetainedRemoteTargetKind,
    /// Encoding chosen for this connection (toolbar changes update this).
    pub encoding: Encoding,
    /// Terminal or SFTP view the connection was opened in.
    pub view_mode: SessionViewMode,
}

impl RetainedRemoteTarget {
    /// Whether this target was created manually (toolbar Save enabled).
    #[must_use]
    pub fn is_manual(&self) -> bool {
        matches!(
            self.kind,
            RetainedRemoteTargetKind::SshQuick { .. }
                | RetainedRemoteTargetKind::Telnet { .. }
                | RetainedRemoteTargetKind::Serial { .. }
        )
    }

    /// Whether the remembered connection belongs to an SFTP view.
    #[must_use]
    pub const fn is_sftp(&self) -> bool {
        matches!(self.view_mode, SessionViewMode::Sftp)
    }

    /// Human-readable target summary for banners and status text.
    #[must_use]
    pub fn target_text(&self) -> String {
        match &self.kind {
            RetainedRemoteTargetKind::SshQuick {
                host,
                port,
                username,
            } => format!(
                "{}@{}:{}",
                username.as_deref().unwrap_or("<default>"),
                host,
                port
            ),
            RetainedRemoteTargetKind::SavedSession { profile_id } => profile_id.clone(),
            RetainedRemoteTargetKind::Telnet { host, port, .. } => format!("{host}:{port}"),
            RetainedRemoteTargetKind::Serial { profile } => serial_target_label(profile),
            RetainedRemoteTargetKind::Provider { display_title, .. } => display_title.clone(),
        }
    }
}

/// `COM3 115200 8N1` style summary used for serial titles and banners.
#[must_use]
pub fn serial_target_label(profile: &SerialProfile) -> String {
    let parity = match profile.parity {
        yshell_config::SerialParity::None => "N",
        yshell_config::SerialParity::Odd => "O",
        yshell_config::SerialParity::Even => "E",
        yshell_config::SerialParity::Mark => "M",
        yshell_config::SerialParity::Space => "S",
    };
    let stop = match profile.stop_bits {
        yshell_config::SerialStopBits::One => "1",
        yshell_config::SerialStopBits::Two => "2",
    };
    format!(
        "{} {} {}{}{}",
        profile.port, profile.baud_rate, profile.data_bits, parity, stop
    )
}

/// Upper bound on the raw bytes kept in the serial HEX log (RX + TX).
pub const SERIAL_HEX_LOG_MAX_BYTES: usize = 8 * 1024;
/// Upper bound on the rendered HEX log lines (16 bytes per line).
pub const SERIAL_HEX_LOG_MAX_LINES: usize = 512;
/// Bytes rendered on one HEX log line before wrapping to a continuation line.
pub const SERIAL_HEX_BYTES_PER_LINE: usize = 16;

/// Direction of one bounded entry in the serial HEX log.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SerialHexDirection {
    /// Bytes received from the serial transport (before decoding/parsing).
    Rx,
    /// Bytes handed to the serial transport for sending.
    Tx,
}

impl SerialHexDirection {
    /// Short line prefix used by the formatted HEX log (`RX` / `TX`).
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Rx => "RX",
            Self::Tx => "TX",
        }
    }
}

/// One raw byte run recorded for the serial HEX view.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SerialHexEntry {
    pub direction: SerialHexDirection,
    pub bytes: Vec<u8>,
}

/// Mirrors the serial transport's CR/LF conversion for the ordinary terminal
/// input paths so the Host can record the bytes the transport actually emits
/// in the serial HEX `TX` log. Raw HEX sends bypass this conversion entirely
/// through `ShellSession::write_raw_input` and must not touch this mirror.
///
/// `SerialSession::write_input` rewrites CR, LF and CRLF to the configured
/// serial newline and can suppress an LF that starts the next write after a
/// trailing lone CR. This is the same state machine over the same inputs.
/// Returns the bytes the transport would actually send and the next
/// suppression flag.
#[must_use]
pub(crate) fn convert_serial_newlines(
    bytes: &[u8],
    newline: SerialNewline,
    mut suppress_leading_lf: bool,
) -> (Vec<u8>, bool) {
    if bytes.is_empty() {
        return (Vec::new(), suppress_leading_lf);
    }
    let target: &[u8] = match newline {
        SerialNewline::Cr => b"\r",
        SerialNewline::Lf => b"\n",
        SerialNewline::CrLf => b"\r\n",
    };
    let mut output = Vec::with_capacity(bytes.len());
    let mut index = 0usize;
    if suppress_leading_lf && bytes[0] == b'\n' {
        index = 1;
    }
    let mut last_consumed_was_cr = false;
    while index < bytes.len() {
        match bytes[index] {
            b'\r' => {
                index += 1;
                if index < bytes.len() && bytes[index] == b'\n' {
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
    suppress_leading_lf = last_consumed_was_cr;
    (output, suppress_leading_lf)
}

/// Everything the app layer needs to map pixels to grid cells.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TerminalViewportMetrics {
    pub columns: u16,
    pub rows: u16,
    /// Absolute line shown in the first visible row.
    pub top_absolute_row: usize,
    /// Lines scrolled back from the bottom (0 = live view).
    pub viewport_offset: usize,
}

/// N6：会话日志输出类型（REC 指示与菜单启用条件）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SessionLoggingMode {
    /// 没有日志输出。
    #[default]
    Off,
    /// 配置驱动的自动日志（`configure_logging` 打开）。
    Auto,
    /// 运行时手动开启到指定文件（弹窗 → [`SessionRuntime::start_logging`]）。
    Manual,
}

impl SessionLoggingMode {
    /// N6：投影/状态文案用的稳定 id（`off`/`auto`/`manual`）。
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Auto => "auto",
            Self::Manual => "manual",
        }
    }
}

/// N6：运行时手动日志选项。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ManualLoggingOptions {
    /// 勾选"记录本地输入"时，输入按 [`TranscriptDirection::Input`] 写入日志。
    pub include_input: bool,
}

/// Which workspace page owns this runtime session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionViewMode {
    /// Interactive terminal page (shell channel).
    Terminal,
    /// SFTP page (local + remote columns; no shell channel).
    Sftp,
}

impl SessionViewMode {
    #[allow(dead_code)]
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::Terminal => "terminal",
            Self::Sftp => "sftp",
        }
    }
}

/// 终端数据流动指示的短时保持窗口：最近一次真实输入/输出字节之后，对应方向
/// 的箭头保持点亮这么久，然后由 Host tick 自动衰减回空闲（无动画）。
pub const TERMINAL_ACTIVITY_HOLD: Duration = Duration::from_millis(500);

/// Local terminal notice line appended when a live shell is ready, before any
/// remote MOTD/banner output. Never logged as remote output or sent remotely.
pub(crate) const CONNECTION_ESTABLISHED_NOTICE: &str = "Connection established.\r\n";
/// Second local notice line shown with the established notice (the shortcut
/// itself is handled by the Shell/GPUI layer).
pub(crate) const CONNECTION_ESCAPE_HINT: &str = "To escape to local shell, press 'Ctrl+Alt+]'.\r\n";

/// Upper bound on non-empty output chunks read from one shell in a single
/// Host `poll_shell_output` call. Continuous output stays queued in the
/// transport/OS and is picked up by the next tick instead of pinning the UI.
const MAX_SHELL_POLL_CHUNKS: usize = 256;
/// Upper bound on raw output bytes read from one shell per Host poll.
const MAX_SHELL_POLL_BYTES: usize = 256 * 1024;

/// 最近一次活动是否仍在保持窗口内。`now` 由调用方传入，投影/tick/测试共用同一
/// 时钟；`None`（从未有真实字节）永远是空闲。
fn terminal_activity_within_hold(last: Option<Instant>, now: Instant) -> bool {
    last.is_some_and(|at| now.saturating_duration_since(at) < TERMINAL_ACTIVITY_HOLD)
}

#[derive(Debug)]
pub struct SessionRuntime {
    session_id: SessionId,
    tab_id: TabId,
    pub display_name: String,
    pub source: SessionSource,
    /// Terminal/SFTP page mode for this runtime. New Tab pages have no runtime.
    pub view_mode: SessionViewMode,
    /// Transport behind this runtime (local shell / SSH / Telnet / serial).
    pub transport_kind: TransportKind,
    /// Character encoding for remote terminals (always UTF-8 for local shells).
    pub encoding: Encoding,
    /// Streaming decoder/encoder for remote transports; `None` for local shells
    /// (local input/output stays Unicode native, no conversion).
    codec: Option<SessionCodec>,
    /// Telnet options (local echo) for a Telnet runtime; `None` otherwise.
    pub telnet_config: Option<TelnetProfile>,
    /// Serial options (line settings + advanced toggles) for a serial runtime.
    pub serial_config: Option<SerialProfile>,
    /// Serial advanced view: whether the raw RX/TX HEX log is shown. Initialized
    /// from `SerialProfile.hex_display`; only meaningful for serial runtimes.
    serial_hex_display: bool,
    /// Serial advanced view: newline appended to HEX sends (runtime choice,
    /// reflected back into the profile / retained target for reconnect/save).
    serial_hex_send_newline: SerialNewline,
    /// Bounded raw RX/TX byte log behind the serial HEX view. Never touches the
    /// terminal parser/grid or the character-set codec.
    serial_hex_log: VecDeque<SerialHexEntry>,
    /// Latest serial advanced-operation failure (invalid HEX, a raw write
    /// failure, or a control-line error); cleared on a successful operation.
    serial_advanced_error: String,
    /// Host mirror of the serial transport's trailing-CR suppression flag for
    /// ordinary terminal input TX logging (see [`convert_serial_newlines`]).
    /// Raw HEX writes bypass the converter and must neither read nor change it.
    serial_newline_suppress_lf: bool,
    /// Whether this remote runtime ever reached a live connected state. Used to
    /// decide whether a fallback local shell writes the disconnect banner.
    ever_connected: bool,
    /// Overrides `connection_target_text` when set (Telnet/serial targets).
    remote_target_label: String,
    pub ssh_config: SshConnectionConfig,
    /// Authenticated SSH transport shared by terminal and SFTP modes.
    pub transport: Option<SshTransport>,
    pub terminal_parser: TerminalParser,
    pub terminal_grid: TerminalGrid,
    pub shell_session: Option<Box<dyn ShellSession>>,
    /// Error recorded when a poll failed after collecting output bytes (or
    /// after the transport marked itself disconnected). While set, the shell
    /// is reported disconnected so the tab's shell-closed path runs even if a
    /// custom session still claims to be connected. Cleared on reattach.
    shell_poll_failure: Option<String>,
    /// Plugin proxy lease for the live SSH connection (`proxy.provider`).
    /// Released on disconnect/reconnect; also closed by its own `Drop`.
    pub(crate) plugin_proxy_lease: Option<crate::connect_jobs::PluginProxyLease>,
    pub state: SessionState,
    session_logger: Option<SessionLogger>,
    /// Format of the currently open `session_logger` (kept Host-side because the
    /// logger does not expose its format). Text (`Sanitized`) transcripts get
    /// decoded Unicode text; `Raw` transcripts keep the original bytes.
    session_log_format: TranscriptFormat,
    transfer_logger: Option<TransferLogger>,
    logging_notice: Option<String>,
    /// N6：手动日志选项；`Some` = 当前 `session_logger` 由运行时手动开启。
    ///
    /// 手动日志优先：开启时暂停配置驱动的自动日志，且本会话内不再自动恢复。
    manual_logging: Option<ManualLoggingOptions>,
    /// N6：手动日志开启过（含停止后）就不再自动打开配置驱动的自动日志。
    auto_logging_suppressed: bool,
    /// N6：最近一次日志文件路径（停止/写失败后仍可用于"打开日志文件"）。
    last_logging_path: Option<PathBuf>,
    terminal_limits: (usize, usize),
    viewport_offset: usize,
    selection: Option<SelectionRange>,
    /// Anchor cell for an in-progress left-button drag; `None` when idle.
    selection_anchor: Option<GridPoint>,
    /// True once the pointer left the anchor cell during the current drag.
    selection_drag_moved: bool,
    frame_id: u64,
    /// 该 runtime 的终端网格是从同标签旧 Terminal 会话承接来的（见
    /// [`Self::restore_terminal_screen`]）。SFTP → Terminal 仅在已承接旧屏幕
    /// 时跳过清屏；普通 SFTP 标签切回终端仍按既有语义清空。
    carried_terminal_screen: bool,
    /// Local connection-process notice state for this connection attempt.
    /// `Connecting to ...` is appended at most once; auth/host-key retries that
    /// resume the same runtime do not add another line. A new runtime (reconnect
    /// or a new tab) starts a new attempt. Notices never enter the transcript,
    /// serial HEX log, or anything sent to the remote shell.
    connection_notice_connecting_shown: bool,
    connection_notice_established_shown: bool,
    /// The live shell is attached and the first `poll_shell_output` should
    /// write established/hint before draining any remote MOTD/banner output.
    connection_notice_established_pending: bool,
    /// N5/D17：创建时冻结的外观（调色板 + 字体 + 字号）。
    appearance: TerminalAppearance,
    /// WP1：连接 overlay 当前阶段（`tcp` / `handshake` / `host-key` / `auth` / `shell`）。
    pub connection_stage: String,
    /// WP1：最近一次连接失败详情（overlay「Copy error」）。
    pub connection_error: String,
    /// WP1：后台 connect job 进行中（StatusBar busy + overlay 连接中）。
    pub connection_in_flight: bool,
    /// Live shell PTY may have been allocated from a connect-job snapshot that
    /// predates later viewport syncs into `ssh_config`. When set, the next
    /// viewport sync must call `resize_pty` even if columns/rows already match
    /// the desired size in config (otherwise the remote keeps the stale size
    /// until the user manually resizes the window).
    pty_force_resync: bool,
    /// Absolute grid line at the last terminal input (MCP `since_input` start).
    pub(crate) mcp_output_watermark: Option<usize>,
    /// Mirror `[ui] terminal_wide_line_mode == Wrap` for grid resizes and resets.
    wrap_wide_lines: bool,
    /// 数据流动指示（上行）：最近一次成功写入 shell 的输入字节时间（0 字节不计；
    /// 解析器自动回写的 VT 应答不算用户输入）。
    last_input_activity: Option<Instant>,
    /// 数据流动指示（下行）：最近一次从 shell 轮询到并解析了输出字节的时间
    /// （0 字节轮询不计）。
    last_output_activity: Option<Instant>,
}

/// 同标签换绑会话时随标签保留的终端显示状态（见
/// [`SessionRuntime::snapshot_terminal_screen_for_rebind`]）。
///
/// 只有用户看得到的画面与选区；解析器、日志、连接、SFTP、隧道等仍属于
/// 旧会话，不在此结构里。
#[derive(Debug)]
pub(crate) struct PreservedTerminalScreen {
    terminal_grid: TerminalGrid,
    viewport_offset: usize,
    selection: Option<SelectionRange>,
    selection_anchor: Option<GridPoint>,
    selection_drag_moved: bool,
}

impl SessionRuntime {
    pub fn from_quick_connect(target: QuickConnectTarget, _ordinal: usize) -> Self {
        let username = target.username.clone().unwrap_or_else(|| "user".to_owned());
        let display_name = format!(
            "{}@{}:{}",
            target.username.as_deref().unwrap_or("<default>"),
            target.host,
            target.port
        );
        let ssh_config = SshConnectionConfig::new(
            target.host.clone(),
            target.port,
            AuthMethod::Agent { username },
        );
        let runtime = Self {
            session_id: SessionId::new(yshell_config::generate_opaque_id("session")),
            tab_id: TabId::new(yshell_config::generate_opaque_id("tab")),
            display_name,
            source: SessionSource::QuickConnect,
            view_mode: SessionViewMode::Terminal,
            transport_kind: TransportKind::Ssh,
            encoding: Encoding::Utf8,
            codec: Some(SessionCodec::new(Encoding::Utf8)),
            telnet_config: None,
            serial_config: None,
            ever_connected: false,
            remote_target_label: String::new(),
            ssh_config,
            transport: None,
            terminal_parser: TerminalParser::new(),
            terminal_grid: TerminalGrid::new(120, 32),
            shell_session: None,
            shell_poll_failure: None,
            plugin_proxy_lease: None,
            state: SessionState::Connecting,
            session_logger: None,
            session_log_format: TranscriptFormat::Sanitized,
            transfer_logger: None,
            logging_notice: None,
            manual_logging: None,
            auto_logging_suppressed: false,
            last_logging_path: None,
            terminal_limits: (DEFAULT_SCROLLBACK_LINES, DEFAULT_SCROLLBACK_MAX_CELLS),
            viewport_offset: 0,
            selection: None,
            selection_anchor: None,
            selection_drag_moved: false,
            frame_id: 0,
            carried_terminal_screen: false,
            connection_notice_connecting_shown: false,
            connection_notice_established_shown: false,
            connection_notice_established_pending: false,
            appearance: TerminalAppearance::default(),
            connection_stage: String::new(),
            connection_error: String::new(),
            connection_in_flight: false,
            pty_force_resync: false,
            mcp_output_watermark: None,
            wrap_wide_lines: false,
            last_input_activity: None,
            last_output_activity: None,
            serial_hex_display: false,
            serial_hex_send_newline: SerialNewline::Cr,
            serial_hex_log: VecDeque::new(),
            serial_advanced_error: String::new(),
            serial_newline_suppress_lf: false,
        };
        runtime.log_runtime_event("Quick Connect accepted. Preparing runtime session.");
        runtime
    }

    pub fn from_profile(profile: &SessionProfile, _ordinal: usize) -> Self {
        let username = profile
            .username
            .clone()
            .unwrap_or_else(|| "user".to_owned());
        let mut ssh_config = SshConnectionConfig::new(
            profile.host.clone(),
            profile.port,
            AuthMethod::Agent { username },
        );
        // D7：会话级主机密钥策略必须进入运行时配置，否则密码挂起前的主机密钥
        // 探针 `probe_host_key_before_password`（它读取 `runtime.ssh_config`）会退回
        // 默认的 Strict，对 `accept_any_for_testing` / TOFU 会话错误地弹出确认框。
        ssh_config.host_key_policy = profile
            .host_key_policy
            .map(config_host_key_policy_to_runtime)
            .unwrap_or(HostKeyPolicy::Strict);
        // SSH algorithm allowlists come from the saved profile; `None` uses the
        // modern built-in defaults (quick connect always uses the defaults).
        ssh_config.algorithms = profile.effective_algorithms();
        let runtime = Self {
            // N0：同一 saved session 允许重复打开（重复连接），因此每个运行时实例
            // 都必须有唯一 session id（日志目录、dispatcher、SFTP 状态都按 id 归属）；
            // profile id 仍保存在 `SessionSource::SavedSession` 里。
            session_id: SessionId::new(yshell_config::generate_opaque_id("session")),
            tab_id: TabId::new(yshell_config::generate_opaque_id("tab")),
            display_name: profile.name.clone(),
            source: SessionSource::SavedSession {
                profile_id: profile.id.clone(),
            },
            view_mode: SessionViewMode::Terminal,
            transport_kind: TransportKind::from_session_type(profile.session_type),
            encoding: profile.encoding,
            codec: Some(SessionCodec::new(profile.encoding)),
            telnet_config: profile.telnet.clone(),
            serial_config: profile.serial.clone(),
            ever_connected: false,
            remote_target_label: match profile.session_type {
                SessionType::Ssh => String::new(),
                SessionType::Telnet => format!("{}:{}", profile.host, profile.port),
                SessionType::Serial => serial_target_label(&profile.effective_serial()),
                SessionType::Local => String::new(),
            },
            ssh_config,
            transport: None,
            terminal_parser: TerminalParser::new(),
            terminal_grid: TerminalGrid::new(120, 32),
            shell_session: None,
            shell_poll_failure: None,
            plugin_proxy_lease: None,
            state: SessionState::Idle,
            session_logger: None,
            session_log_format: TranscriptFormat::Sanitized,
            transfer_logger: None,
            logging_notice: None,
            manual_logging: None,
            auto_logging_suppressed: false,
            last_logging_path: None,
            terminal_limits: (DEFAULT_SCROLLBACK_LINES, DEFAULT_SCROLLBACK_MAX_CELLS),
            viewport_offset: 0,
            selection: None,
            selection_anchor: None,
            selection_drag_moved: false,
            frame_id: 0,
            carried_terminal_screen: false,
            connection_notice_connecting_shown: false,
            connection_notice_established_shown: false,
            connection_notice_established_pending: false,
            appearance: TerminalAppearance::default(),
            connection_stage: String::new(),
            connection_error: String::new(),
            connection_in_flight: false,
            pty_force_resync: false,
            mcp_output_watermark: None,
            wrap_wide_lines: false,
            last_input_activity: None,
            last_output_activity: None,
            serial_hex_display: false,
            serial_hex_send_newline: SerialNewline::Cr,
            serial_hex_log: VecDeque::new(),
            serial_advanced_error: String::new(),
            serial_newline_suppress_lf: false,
        };
        runtime.log_runtime_event("Saved session loaded into runtime inventory.");
        runtime
    }

    /// TAB-4：本地 PTY 终端会话（不经过 SSH）。
    ///
    /// `display_name` 是 shell 名（`bash` / `pwsh` / `cmd`…），也是标签标题与状态栏
    /// 目标文案。`ssh_config` 只作占位：host 固定为 `local`、端口 0、空用户名，
    /// 任何误入 SSH 路径的代码都会在 `SshConnectionConfig::validate` 处失败。
    #[allow(dead_code)]
    pub fn from_local(
        _ordinal: usize,
        display_name: String,
        shell_session: Box<dyn ShellSession>,
    ) -> Self {
        let mut ssh_config = SshConnectionConfig::new(
            "local",
            0,
            AuthMethod::Agent {
                username: String::new(),
            },
        );
        // 连接建立前 `current_pty_size` 就应反映本地 shell 的初始尺寸；实际尺寸由
        // `open_local_terminal` 在 attach 时用 spawn 配置覆盖。
        ssh_config.pty.size = PtySize::default();
        let mut runtime = Self {
            session_id: SessionId::new(yshell_config::generate_opaque_id("session")),
            tab_id: TabId::new(yshell_config::generate_opaque_id("tab")),
            display_name,
            source: SessionSource::Local,
            view_mode: SessionViewMode::Terminal,
            transport_kind: TransportKind::Local,
            encoding: Encoding::Utf8,
            codec: None,
            telnet_config: None,
            serial_config: None,
            ever_connected: true,
            remote_target_label: String::new(),
            ssh_config,
            transport: None,
            terminal_parser: TerminalParser::new(),
            terminal_grid: TerminalGrid::new(120, 32),
            shell_session: None,
            shell_poll_failure: None,
            plugin_proxy_lease: None,
            state: SessionState::Connected,
            session_logger: None,
            session_log_format: TranscriptFormat::Sanitized,
            transfer_logger: None,
            logging_notice: None,
            manual_logging: None,
            auto_logging_suppressed: false,
            last_logging_path: None,
            terminal_limits: (DEFAULT_SCROLLBACK_LINES, DEFAULT_SCROLLBACK_MAX_CELLS),
            viewport_offset: 0,
            selection: None,
            selection_anchor: None,
            selection_drag_moved: false,
            frame_id: 0,
            carried_terminal_screen: false,
            connection_notice_connecting_shown: false,
            connection_notice_established_shown: false,
            connection_notice_established_pending: false,
            appearance: TerminalAppearance::default(),
            connection_stage: String::new(),
            connection_error: String::new(),
            connection_in_flight: false,
            pty_force_resync: false,
            mcp_output_watermark: None,
            wrap_wide_lines: false,
            last_input_activity: None,
            last_output_activity: None,
            serial_hex_display: false,
            serial_hex_send_newline: SerialNewline::Cr,
            serial_hex_log: VecDeque::new(),
            serial_advanced_error: String::new(),
            serial_newline_suppress_lf: false,
        };
        // 本地 shell 已由调用方 spawn 并确认连接；`attach_shell_session` 同时置位
        // `pty_force_resync`，让下一次视口同步把真实窗口尺寸推给 PTY。
        runtime.attach_shell_session(shell_session);
        runtime.log_runtime_event("Local PTY shell attached to the runtime session.");
        runtime
    }

    /// Builds a pending Telnet runtime (manual quick connect or saved profile).
    ///
    /// The TCP connection itself is opened by the Host transport job; this
    /// constructor only carries the parameters and the encoding codec.
    #[allow(clippy::too_many_arguments)]
    pub fn from_telnet(
        _ordinal: usize,
        display_name: String,
        host: String,
        port: u16,
        local_echo: TelnetLocalEcho,
        encoding: Encoding,
        source: SessionSource,
    ) -> Self {
        let ssh_config = SshConnectionConfig::new(
            host.clone(),
            port,
            AuthMethod::Agent {
                username: String::new(),
            },
        );
        let telnet_config = TelnetProfile { local_echo };
        let runtime = Self {
            session_id: SessionId::new(yshell_config::generate_opaque_id("session")),
            tab_id: TabId::new(yshell_config::generate_opaque_id("tab")),
            display_name,
            source,
            view_mode: SessionViewMode::Terminal,
            transport_kind: TransportKind::Telnet,
            encoding,
            codec: Some(SessionCodec::new(encoding)),
            telnet_config: Some(telnet_config),
            serial_config: None,
            ever_connected: false,
            remote_target_label: format!("{host}:{port}"),
            ssh_config,
            transport: None,
            terminal_parser: TerminalParser::new(),
            terminal_grid: TerminalGrid::new(120, 32),
            shell_session: None,
            shell_poll_failure: None,
            plugin_proxy_lease: None,
            state: SessionState::Idle,
            session_logger: None,
            session_log_format: TranscriptFormat::Sanitized,
            transfer_logger: None,
            logging_notice: None,
            manual_logging: None,
            auto_logging_suppressed: false,
            last_logging_path: None,
            terminal_limits: (DEFAULT_SCROLLBACK_LINES, DEFAULT_SCROLLBACK_MAX_CELLS),
            viewport_offset: 0,
            selection: None,
            selection_anchor: None,
            selection_drag_moved: false,
            frame_id: 0,
            carried_terminal_screen: false,
            connection_notice_connecting_shown: false,
            connection_notice_established_shown: false,
            connection_notice_established_pending: false,
            appearance: TerminalAppearance::default(),
            connection_stage: String::new(),
            connection_error: String::new(),
            connection_in_flight: false,
            pty_force_resync: false,
            mcp_output_watermark: None,
            wrap_wide_lines: false,
            last_input_activity: None,
            last_output_activity: None,
            serial_hex_display: false,
            serial_hex_send_newline: SerialNewline::Cr,
            serial_hex_log: VecDeque::new(),
            serial_advanced_error: String::new(),
            serial_newline_suppress_lf: false,
        };
        runtime.log_runtime_event("Telnet runtime created. Waiting for the Host transport job.");
        runtime
    }

    /// Builds a pending serial runtime from a [`SerialProfile`].
    pub fn from_serial(
        _ordinal: usize,
        display_name: String,
        profile: SerialProfile,
        encoding: Encoding,
        source: SessionSource,
    ) -> Self {
        let target_label = serial_target_label(&profile);
        let hex_display = profile.hex_display;
        let hex_send_newline = profile.hex_send_newline;
        let ssh_config = SshConnectionConfig::new(
            profile.port.clone(),
            0,
            AuthMethod::Agent {
                username: String::new(),
            },
        );
        let runtime = Self {
            session_id: SessionId::new(yshell_config::generate_opaque_id("session")),
            tab_id: TabId::new(yshell_config::generate_opaque_id("tab")),
            display_name,
            source,
            view_mode: SessionViewMode::Terminal,
            transport_kind: TransportKind::Serial,
            encoding,
            codec: Some(SessionCodec::new(encoding)),
            telnet_config: None,
            serial_config: Some(profile),
            ever_connected: false,
            remote_target_label: target_label,
            ssh_config,
            transport: None,
            terminal_parser: TerminalParser::new(),
            terminal_grid: TerminalGrid::new(120, 32),
            shell_session: None,
            shell_poll_failure: None,
            plugin_proxy_lease: None,
            state: SessionState::Idle,
            session_logger: None,
            session_log_format: TranscriptFormat::Sanitized,
            transfer_logger: None,
            logging_notice: None,
            manual_logging: None,
            auto_logging_suppressed: false,
            last_logging_path: None,
            terminal_limits: (DEFAULT_SCROLLBACK_LINES, DEFAULT_SCROLLBACK_MAX_CELLS),
            viewport_offset: 0,
            selection: None,
            selection_anchor: None,
            selection_drag_moved: false,
            frame_id: 0,
            carried_terminal_screen: false,
            connection_notice_connecting_shown: false,
            connection_notice_established_shown: false,
            connection_notice_established_pending: false,
            appearance: TerminalAppearance::default(),
            connection_stage: String::new(),
            connection_error: String::new(),
            connection_in_flight: false,
            pty_force_resync: false,
            mcp_output_watermark: None,
            wrap_wide_lines: false,
            last_input_activity: None,
            last_output_activity: None,
            serial_hex_display: hex_display,
            serial_hex_send_newline: hex_send_newline,
            serial_hex_log: VecDeque::new(),
            serial_advanced_error: String::new(),
            serial_newline_suppress_lf: false,
        };
        runtime.log_runtime_event("Serial runtime created. Waiting for the Host transport job.");
        runtime
    }

    /// 旧 `+` 行为：新建一个草稿终端标签。
    ///
    /// TAB-4 起 `+` 走 [`SessionRuntime::from_local`]（本地 PTY 终端），草稿标签暂
    /// 无可达 UI 入口；保留实现与测试覆盖，便于后续恢复"临时会话"入口。
    #[allow(dead_code)]
    pub fn draft(_ordinal: usize) -> Self {
        let runtime = Self {
            session_id: SessionId::new(yshell_config::generate_opaque_id("session")),
            tab_id: TabId::new(yshell_config::generate_opaque_id("tab")),
            display_name: "New Session".to_owned(),
            source: SessionSource::Draft,
            view_mode: SessionViewMode::Terminal,
            transport_kind: TransportKind::Ssh,
            encoding: Encoding::Utf8,
            codec: Some(SessionCodec::new(Encoding::Utf8)),
            telnet_config: None,
            serial_config: None,
            ever_connected: false,
            remote_target_label: String::new(),
            ssh_config: SshConnectionConfig::new(
                "example.com",
                22,
                AuthMethod::Agent {
                    username: "user".to_owned(),
                },
            ),
            transport: None,
            terminal_parser: TerminalParser::new(),
            terminal_grid: TerminalGrid::new(120, 32),
            shell_session: None,
            shell_poll_failure: None,
            plugin_proxy_lease: None,
            state: SessionState::Idle,
            session_logger: None,
            session_log_format: TranscriptFormat::Sanitized,
            transfer_logger: None,
            logging_notice: None,
            manual_logging: None,
            auto_logging_suppressed: false,
            last_logging_path: None,
            terminal_limits: (DEFAULT_SCROLLBACK_LINES, DEFAULT_SCROLLBACK_MAX_CELLS),
            viewport_offset: 0,
            selection: None,
            selection_anchor: None,
            selection_drag_moved: false,
            frame_id: 0,
            carried_terminal_screen: false,
            connection_notice_connecting_shown: false,
            connection_notice_established_shown: false,
            connection_notice_established_pending: false,
            appearance: TerminalAppearance::default(),
            connection_stage: String::new(),
            connection_error: String::new(),
            connection_in_flight: false,
            pty_force_resync: false,
            mcp_output_watermark: None,
            wrap_wide_lines: false,
            last_input_activity: None,
            last_output_activity: None,
            serial_hex_display: false,
            serial_hex_send_newline: SerialNewline::Cr,
            serial_hex_log: VecDeque::new(),
            serial_advanced_error: String::new(),
            serial_newline_suppress_lf: false,
        };
        runtime.log_runtime_event("Draft session created. Waiting for connection details.");
        runtime
    }

    /// Builds an SSH runtime whose connection config was resolved by a plugin
    /// (`session.provider`). Host-owned defaults (strict host-key policy, empty
    /// known_hosts/proxy/tunnels, default algorithms) are filled by the Host
    /// connection path; the plugin only supplied host/port/username/password.
    pub fn from_provider_ssh(
        _ordinal: usize,
        display_name: String,
        source: SessionSource,
        ssh_config: SshConnectionConfig,
        encoding: Encoding,
    ) -> Self {
        let display_title = match &source {
            SessionSource::Provider { display_title, .. } => display_title.clone(),
            _ => display_name.clone(),
        };
        let runtime = Self {
            session_id: SessionId::new(yshell_config::generate_opaque_id("session")),
            tab_id: TabId::new(yshell_config::generate_opaque_id("tab")),
            display_name,
            source,
            view_mode: SessionViewMode::Terminal,
            transport_kind: TransportKind::Ssh,
            encoding,
            codec: Some(SessionCodec::new(encoding)),
            telnet_config: None,
            serial_config: None,
            ever_connected: false,
            remote_target_label: display_title,
            ssh_config,
            transport: None,
            terminal_parser: TerminalParser::new(),
            terminal_grid: TerminalGrid::new(120, 32),
            shell_session: None,
            shell_poll_failure: None,
            plugin_proxy_lease: None,
            state: SessionState::Idle,
            session_logger: None,
            session_log_format: TranscriptFormat::Sanitized,
            transfer_logger: None,
            logging_notice: None,
            manual_logging: None,
            auto_logging_suppressed: false,
            last_logging_path: None,
            terminal_limits: (DEFAULT_SCROLLBACK_LINES, DEFAULT_SCROLLBACK_MAX_CELLS),
            viewport_offset: 0,
            selection: None,
            selection_anchor: None,
            selection_drag_moved: false,
            frame_id: 0,
            carried_terminal_screen: false,
            connection_notice_connecting_shown: false,
            connection_notice_established_shown: false,
            connection_notice_established_pending: false,
            appearance: TerminalAppearance::default(),
            connection_stage: String::new(),
            connection_error: String::new(),
            connection_in_flight: false,
            pty_force_resync: false,
            mcp_output_watermark: None,
            wrap_wide_lines: false,
            last_input_activity: None,
            last_output_activity: None,
            serial_hex_display: false,
            serial_hex_send_newline: SerialNewline::Cr,
            serial_hex_log: VecDeque::new(),
            serial_advanced_error: String::new(),
            serial_newline_suppress_lf: false,
        };
        runtime.log_runtime_event("Plugin-provided SSH target loaded into the runtime session.");
        runtime
    }

    /// Builds a Telnet runtime for a plugin-provided session.
    pub fn from_provider_telnet(
        ordinal: usize,
        display_name: String,
        host: String,
        port: u16,
        local_echo: TelnetLocalEcho,
        encoding: Encoding,
        source: SessionSource,
    ) -> Self {
        let display_title = match &source {
            SessionSource::Provider { display_title, .. } => display_title.clone(),
            _ => display_name.clone(),
        };
        let mut runtime = Self::from_telnet(
            ordinal,
            display_name,
            host,
            port,
            local_echo,
            encoding,
            source,
        );
        runtime.remote_target_label = display_title;
        runtime.log_runtime_event("Plugin-provided Telnet target loaded into the runtime session.");
        runtime
    }

    /// Builds a serial runtime for a plugin-provided session.
    pub fn from_provider_serial(
        ordinal: usize,
        display_name: String,
        profile: SerialProfile,
        encoding: Encoding,
        source: SessionSource,
    ) -> Self {
        let display_title = match &source {
            SessionSource::Provider { display_title, .. } => display_title.clone(),
            _ => display_name.clone(),
        };
        let mut runtime = Self::from_serial(ordinal, display_name, profile, encoding, source);
        runtime.remote_target_label = display_title;
        runtime.log_runtime_event("Plugin-provided serial target loaded into the runtime session.");
        runtime
    }

    /// `user@host:port` for overlay / status bar target summary.
    ///
    /// TAB-4：本地终端没有 `user@host`，目标文案就是 shell 名（如 `bash`）。
    pub fn connection_target_text(&self) -> String {
        if !self.remote_target_label.is_empty() {
            return self.remote_target_label.clone();
        }
        if self.is_local() {
            return self.display_name.clone();
        }
        format!(
            "{}@{}:{}",
            self.username_label(),
            self.ssh_config.host,
            self.ssh_config.port
        )
    }

    /// TAB-4：是否是应用内本地 PTY 终端（无 SSH 连接）。
    #[must_use]
    pub fn is_local(&self) -> bool {
        matches!(&self.source, SessionSource::Local) || self.transport_kind == TransportKind::Local
    }

    /// Whether this runtime is a remote interactive terminal transport (SSH,
    /// Telnet or serial) rather than a local shell or an SFTP view.
    #[must_use]
    pub fn is_remote_terminal(&self) -> bool {
        !self.is_local() && !self.is_sftp() && self.transport_kind.is_remote_terminal()
    }

    /// Whether text input/output goes through the character-set codec.
    #[must_use]
    pub fn supports_encoding(&self) -> bool {
        self.codec.is_some() && self.transport_kind.is_remote_terminal()
    }

    /// Encodes user text (keyboard/IME/paste) with the current encoding.
    ///
    /// Local shells are Unicode native: the text is returned as UTF-8 bytes.
    /// Returns the bytes to send plus the characters that cannot be encoded
    /// (which are omitted from the bytes, never replaced by `?`).
    pub(crate) fn encode_text_input(&mut self, text: &str) -> (Vec<u8>, Vec<char>) {
        match self.codec.as_mut() {
            Some(codec) => {
                let outcome = codec.encode(text);
                (outcome.bytes, outcome.unmappable)
            }
            None => (text.as_bytes().to_vec(), Vec::new()),
        }
    }

    /// Builds a local-shell runtime opened from a saved LOCAL session.
    pub(crate) fn from_saved_local(
        ordinal: usize,
        display_name: String,
        shell_session: Box<dyn ShellSession>,
        profile_id: String,
    ) -> Self {
        let mut runtime = Self::from_local(ordinal, display_name, shell_session);
        runtime.source = SessionSource::SavedSession { profile_id };
        runtime
    }

    /// Characters of `text` that the current encoding cannot represent.
    ///
    /// Local shells are Unicode native, so nothing is unmappable. The check
    /// uses a throw-away encoder and never disturbs the streaming encoder.
    #[must_use]
    pub(crate) fn unmappable_text_input(&self, text: &str) -> Vec<char> {
        match self.codec.as_ref() {
            Some(codec) if self.supports_encoding() => codec.unmappable_chars(text),
            _ => Vec::new(),
        }
    }

    /// Switches the codec to `encoding` for subsequent bytes only. Already
    /// displayed content is never re-interpreted and no screen reset happens.
    pub(crate) fn set_encoding(&mut self, encoding: Encoding) {
        self.encoding = encoding;
        if let Some(codec) = self.codec.as_mut() {
            codec.set_encoding(encoding);
        }
    }

    /// Flushes a dangling multi-byte sequence from the previous encoding before
    /// an encoding switch. The caller feeds the returned text to the parser.
    pub(crate) fn finish_decoder_tail(&mut self) -> String {
        self.codec
            .as_mut()
            .map(SessionCodec::finish_decode)
            .unwrap_or_default()
    }

    /// Marks that this remote runtime reached a live connected state at least
    /// once (drives the disconnect banner on fallback).
    pub(crate) fn mark_ever_connected(&mut self) {
        self.ever_connected = true;
    }

    /// Whether this remote runtime ever reached a live connected state.
    #[must_use]
    pub(crate) fn was_ever_connected(&self) -> bool {
        self.ever_connected
    }

    /// Appends plain notice text to the terminal grid through the parser
    /// (ordinary output colour). Used for the disconnect banner written when
    /// falling back to a local shell. Does not clear existing content.
    pub(crate) fn append_terminal_notice(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        self.terminal_parser
            .advance(&mut self.terminal_grid, text.as_bytes());
        self.frame_id = self.frame_id.wrapping_add(1);
        self.clamp_view_state();
    }

    /// Target summary for the local connection-process notice: `host:port` for
    /// SSH/Telnet, a readable serial line label such as `COM3 115200 8N1` for
    /// serial. Never includes the username or any credential text.
    #[must_use]
    pub(crate) fn connection_notice_target_text(&self) -> String {
        match self.transport_kind {
            TransportKind::Serial => self
                .serial_config
                .as_ref()
                .map(serial_target_label)
                .filter(|label| !label.trim().is_empty())
                .unwrap_or_else(|| self.remote_target_label.clone()),
            TransportKind::Ssh | TransportKind::Telnet => {
                let host = self.ssh_config.host.trim();
                if !host.is_empty() {
                    format!("{host}:{}", self.ssh_config.port)
                } else if !self.remote_target_label.is_empty() {
                    self.remote_target_label.clone()
                } else {
                    self.connection_target_text()
                }
            }
            TransportKind::Local => self.display_name.clone(),
        }
    }

    /// Append one local notice line (with a leading newline only when the
    /// current cursor is mid-line, so a previous prompt is not overwritten).
    fn append_terminal_notice_line(&mut self, line: &str) {
        let mut text = String::new();
        if self.terminal_grid.cursor_column != 0 || !self.current_line_text().trim().is_empty() {
            text.push_str("\r\n");
        }
        text.push_str(line);
        text.push_str("\r\n");
        self.append_terminal_notice(&text);
    }

    /// Shows `Connecting to <target>...` once for this connection attempt.
    ///
    /// Called before the remote connect starts. Password/host-key/auth retries
    /// that reuse this runtime return `false` and leave the single line in
    /// place. A new runtime (reconnect/new tab) starts a fresh attempt.
    pub(crate) fn begin_connection_notice(&mut self) -> bool {
        if self.is_sftp() || !self.is_remote_terminal() || self.connection_notice_connecting_shown {
            return false;
        }
        let line = format!("Connecting to {}...", self.connection_notice_target_text());
        self.connection_notice_connecting_shown = true;
        self.connection_notice_established_shown = false;
        self.connection_notice_established_pending = false;
        self.append_terminal_notice_line(&line);
        true
    }

    /// Whether this attempt already appended its `Connecting to ...` line.
    #[cfg(test)]
    #[must_use]
    pub(crate) fn connection_notice_connecting_shown(&self) -> bool {
        self.connection_notice_connecting_shown
    }

    /// Whether this attempt already appended `Connection established.` + hint.
    #[cfg(test)]
    #[must_use]
    pub(crate) fn connection_notice_established_shown(&self) -> bool {
        self.connection_notice_established_shown
    }

    /// Queue the success notice for a live shell that has just been attached.
    ///
    /// The first [`Self::poll_shell_output`] flushes it before draining any
    /// remote output, so the notice sits ahead of MOTD/banner/prompt while the
    /// PTY resize still runs against the final viewport. Requires a prior
    /// `Connecting to ...` for the same attempt and is idempotent.
    pub(crate) fn queue_connection_established_notice(&mut self) -> bool {
        if self.is_sftp()
            || !self.is_remote_terminal()
            || !self.connection_notice_connecting_shown
            || self.connection_notice_established_shown
            || self.connection_notice_established_pending
        {
            return false;
        }
        self.connection_notice_established_pending = true;
        true
    }

    /// Drop a queued success notice after the shell attach/resize failed.
    pub(crate) fn discard_pending_connection_established_notice(&mut self) {
        self.connection_notice_established_pending = false;
    }

    /// Flush a queued success notice if the attached shell is really live.
    /// Writes exactly once; skipped when the shell already disconnected.
    pub(crate) fn flush_pending_connection_established_notice(&mut self) -> bool {
        if !self.connection_notice_established_pending {
            return false;
        }
        self.connection_notice_established_pending = false;
        if self.connection_notice_established_shown
            || !self.connection_notice_connecting_shown
            || self.is_sftp()
            || !self
                .shell_session
                .as_ref()
                .is_some_and(|shell| shell.is_connected())
        {
            return false;
        }
        self.connection_notice_established_shown = true;
        let mut text = String::new();
        if self.terminal_grid.cursor_column != 0 || !self.current_line_text().trim().is_empty() {
            text.push_str("\r\n");
        }
        text.push_str(CONNECTION_ESTABLISHED_NOTICE);
        text.push_str(CONNECTION_ESCAPE_HINT);
        self.append_terminal_notice(&text);
        true
    }

    /// Appends already-decoded parser bytes (used when flushing the tail of the
    /// previous encoding on a switch). Never clears existing content.
    pub(crate) fn append_terminal_bytes(&mut self, bytes: &[u8]) {
        if bytes.is_empty() {
            return;
        }
        self.terminal_parser.advance(&mut self.terminal_grid, bytes);
        self.frame_id = self.frame_id.wrapping_add(1);
        self.clamp_view_state();
    }

    /// Whether this runtime is currently rendering the SFTP page.
    #[must_use]
    pub const fn is_sftp(&self) -> bool {
        matches!(self.view_mode, SessionViewMode::Sftp)
    }

    /// Attaches the authenticated SSH transport that both modes share.
    pub fn attach_transport(&mut self, transport: SshTransport) {
        self.transport = Some(transport);
    }

    /// Rebinds this runtime to an existing workspace tab (Quick Connect submit
    /// converts the active New Tab in place).
    pub fn retarget_tab_id(&mut self, tab_id: &str) {
        self.tab_id = TabId::new(tab_id.to_owned());
    }

    pub fn set_view_mode(&mut self, mode: SessionViewMode) {
        self.view_mode = mode;
    }

    /// Closes the shell channel but keeps the SSH transport for an SFTP switch.
    ///
    /// This is the "end the terminal session without dropping the connection"
    /// half of the Terminal → SFTP conversion.
    pub fn close_shell_channel(&mut self) -> Result<(), yshell_ssh::SshError> {
        let Some(shell_session) = self.shell_session.as_mut() else {
            return Ok(());
        };
        shell_session.disconnect()?;
        self.shell_session = None;
        self.shell_poll_failure = None;
        if self.is_serial() {
            self.serial_hex_log.clear();
            self.serial_advanced_error.clear();
            self.serial_newline_suppress_lf = false;
        }
        Ok(())
    }

    pub fn clear_connection_overlay(&mut self) {
        self.connection_stage.clear();
        self.connection_error.clear();
        self.connection_in_flight = false;
    }

    pub fn begin_connection_overlay(&mut self, stage: &str) {
        self.connection_stage = stage.to_owned();
        self.connection_error.clear();
        self.connection_in_flight = true;
    }

    pub fn session_id(&self) -> &SessionId {
        &self.session_id
    }

    pub fn tab_id(&self) -> &TabId {
        &self.tab_id
    }

    pub fn host_label(&self) -> String {
        if self.is_local() {
            return self.display_name.clone();
        }
        format!("{}:{}", self.ssh_config.host, self.ssh_config.port)
    }

    pub fn username_label(&self) -> &str {
        if self.is_local() {
            return "";
        }
        self.ssh_config.username()
    }

    pub fn state_label(&self) -> &'static str {
        match self.state {
            SessionState::Idle => "idle",
            SessionState::Connecting => "connecting",
            SessionState::Connected => "connected",
            SessionState::Disconnected => "disconnected",
            SessionState::Failed => "failed",
        }
    }

    pub fn set_state(&mut self, state: SessionState) {
        self.state = state;
    }

    /// D1/D2：运行时内部诊断只进 tracing 日志，不再写进终端网格。
    ///
    /// 终端网格只承载远端 shell 的字节流；此前的 `append_status_line` 会把
    /// 连接状态机文案与远端输出混排（审计 B 轮3 #3/#4）。
    pub fn log_runtime_event(&self, message: &str) {
        tracing::debug!(
            target: "yshell::runtime",
            session = self.session_id.as_str(),
            "{message}"
        );
    }

    pub fn visible_text(&self) -> String {
        let lines = self.terminal_grid.visible_lines();
        if lines.iter().all(|line| line.is_empty()) {
            String::new()
        } else {
            lines.join("\n")
        }
    }

    #[must_use]
    pub fn key_mode(&self) -> yshell_terminal::KeyMode {
        yshell_terminal::KeyMode {
            application_cursor: self.terminal_grid.modes().application_cursor,
        }
    }

    #[must_use]
    pub fn viewport_text(&self) -> String {
        let rows = usize::from(self.terminal_grid.rows);
        if rows == 0 {
            return String::new();
        }
        let scrollback = self.terminal_grid.scrollback_len();
        let top = scrollback.saturating_sub(self.viewport_offset);
        let lines: Vec<String> = (0..rows)
            .map(|offset| {
                self.terminal_grid
                    .line_text_absolute(top + offset)
                    .unwrap_or_default()
            })
            .collect();
        if lines.iter().all(|line| line.is_empty()) {
            String::new()
        } else {
            lines.join("\n")
        }
    }

    pub fn visible_lines(&self) -> Vec<String> {
        self.terminal_grid.visible_lines()
    }

    pub fn cursor_position(&self) -> (u16, u16) {
        (
            self.terminal_grid.cursor_column,
            self.terminal_grid.cursor_row,
        )
    }

    /// Search visible lines with literal or regex mode.
    pub fn find_visible_text(
        &self,
        query: &str,
        case_sensitive: bool,
        regex: bool,
    ) -> Result<Vec<SearchMatch>, String> {
        self.find_visible_text_with_options(query, case_sensitive, false, regex)
    }

    pub fn find_visible_text_with_options(
        &self,
        query: &str,
        case_sensitive: bool,
        whole_word: bool,
        regex: bool,
    ) -> Result<Vec<SearchMatch>, String> {
        SearchQuery::new(query)
            .case_sensitive(case_sensitive)
            .whole_word(whole_word)
            .regex(regex)
            .try_find_in_grid(&self.terminal_grid)
    }

    #[must_use]
    pub fn has_scrollback(&self) -> bool {
        self.terminal_grid.scrollback_len() > 0
    }

    #[must_use]
    pub fn has_screen_content(&self) -> bool {
        !self.visible_text().trim().is_empty()
    }

    /// Absolute-line text under the live cursor (screen row, not viewport).
    #[must_use]
    pub fn current_line_text(&self) -> String {
        let absolute = self
            .terminal_grid
            .scrollback_len()
            .saturating_add(usize::from(self.terminal_grid.cursor_row));
        self.terminal_grid
            .line_text_absolute(absolute)
            .unwrap_or_default()
    }

    /// Select only the live screen (excludes scrollback).
    pub fn select_screen_terminal(&mut self) -> bool {
        if self.terminal_grid.columns == 0 || self.terminal_grid.rows == 0 {
            return false;
        }
        self.selection_anchor = None;
        self.selection_drag_moved = false;
        if !self.has_screen_content() {
            self.selection = None;
            self.frame_id = self.frame_id.wrapping_add(1);
            return false;
        }
        let start_row = self.terminal_grid.scrollback_len();
        let end_row = start_row
            .saturating_add(usize::from(self.terminal_grid.rows))
            .saturating_sub(1);
        self.selection = Some(SelectionRange {
            start: GridPoint {
                column: 0,
                row: u16::try_from(start_row).unwrap_or(u16::MAX),
            },
            end: GridPoint {
                column: self.terminal_grid.columns.saturating_sub(1),
                row: u16::try_from(end_row).unwrap_or(u16::MAX),
            },
        });
        self.frame_id = self.frame_id.wrapping_add(1);
        true
    }

    pub fn clear_visible_terminal(&mut self) {
        self.reset_terminal_view("Terminal view cleared. Live shell remains attached.");
    }

    /// 清空终端视图（网格 + 解析器 + 选区 + 视口偏移）。
    ///
    /// 仅用于用户显式清屏/重置的路径；重连、标签换绑必须保留旧屏幕，
    /// 不要调用它。
    pub fn reset_terminal_view(&mut self, reason: &str) {
        let columns = self.terminal_grid.columns;
        let rows = self.terminal_grid.rows;
        let (line_limit, cell_limit) = self.terminal_limits;
        self.terminal_parser = TerminalParser::new();
        self.terminal_grid = TerminalGrid::with_limits(columns, rows, line_limit, cell_limit);
        self.terminal_grid.set_wrap_on_resize(self.wrap_wide_lines);
        self.viewport_offset = 0;
        self.selection = None;
        self.selection_anchor = None;
        self.selection_drag_moved = false;
        self.carried_terminal_screen = false;
        self.frame_id = self.frame_id.wrapping_add(1);
        self.log_runtime_event(reason);
    }

    /// 同一会话重连：保留终端屏幕，只丢弃随旧 shell 流结束的状态。
    ///
    /// 网格（内容、光标、回滚缓冲、终端模式）、视口偏移、选区原样保留；
    /// 解析器（旧流里未完成的转义序列、待回的 VT 回应）、shell 上报的目录
    /// 属于旧连接，不能带给新 shell。frame id 递增让 UI 重新渲染。
    pub(crate) fn keep_terminal_screen_for_reattach(&mut self, reason: &str) {
        self.terminal_parser = TerminalParser::new();
        self.terminal_grid.set_reported_cwd(None);
        self.frame_id = self.frame_id.wrapping_add(1);
        self.log_runtime_event(reason);
    }

    /// 拍下同标签旧会话的终端显示状态快照，供换绑新会话后继续显示。
    ///
    /// 只取用户看得到的东西：网格（内容、光标、回滚、模式）、视口偏移、
    /// 选区。解析器/日志/连接/SFTP/隧道/水位都属于旧会话，留在旧 runtime 里
    /// 随它一起释放。**这是只读快照（clone）**：激活流程在成功换绑前仍有
    /// 少数可失败步骤；若失败，旧 runtime 的屏幕必须原样保留，所以不能提前
    /// 把旧网格移走。成功换绑后旧 runtime 由 `release_tab_session` 回收。
    pub(crate) fn snapshot_terminal_screen_for_rebind(&self) -> PreservedTerminalScreen {
        PreservedTerminalScreen {
            terminal_grid: self.terminal_grid.clone(),
            viewport_offset: self.viewport_offset,
            selection: self.selection,
            selection_anchor: self.selection_anchor,
            selection_drag_moved: self.selection_drag_moved,
        }
    }

    /// 把同标签旧会话的屏幕快照接到新会话 runtime 上。
    ///
    /// 新会话自己的终端配置为准：回滚上限、宽行换行模式套到旧网格上，
    /// 网格列行对齐新会话已按视口 seed 的 PTY 尺寸（窗口在断开期间变化时
    /// 重新 resize）。旧会话上报的目录不带过来；解析器用新的（新 shell 的
    /// 字节流不能接在旧 shell 的半截转义序列后面）。frame id 递增保证重绘。
    pub(crate) fn restore_terminal_screen(&mut self, screen: PreservedTerminalScreen) {
        let PreservedTerminalScreen {
            terminal_grid,
            viewport_offset,
            selection,
            selection_anchor,
            selection_drag_moved,
        } = screen;
        self.terminal_grid = terminal_grid;
        let (line_limit, cell_limit) = self.terminal_limits;
        self.terminal_grid
            .set_scrollback_limits(line_limit, cell_limit);
        self.terminal_grid.set_wrap_on_resize(self.wrap_wide_lines);
        let pty = self.ssh_config.pty.size;
        let columns = pty.columns.max(1);
        let rows = pty.rows.max(1);
        if columns != self.terminal_grid.columns || rows != self.terminal_grid.rows {
            self.terminal_grid.resize(columns, rows);
        }
        self.terminal_grid.set_reported_cwd(None);
        self.terminal_parser = TerminalParser::new();
        self.viewport_offset = viewport_offset;
        self.selection = selection;
        self.selection_anchor = selection_anchor;
        self.selection_drag_moved = selection_drag_moved;
        self.clamp_view_state();
        self.carried_terminal_screen = true;
        self.frame_id = self.frame_id.wrapping_add(1);
        self.log_runtime_event("Reused tab kept the previous terminal screen for the new session.");
    }

    /// 取走“终端网格来自旧 Terminal 标签承接”的标记。
    ///
    /// 仅供 SFTP → Terminal 模式切换判断是否跳过清屏：一次承接的旧屏幕在第一次
    /// 切回终端时被消费，之后的模式切换回到既有的“新终端屏幕”语义。
    pub(crate) fn take_carried_terminal_screen(&mut self) -> bool {
        std::mem::take(&mut self.carried_terminal_screen)
    }

    /// Clear scrollback only; keep the live screen cells and cursor.
    ///
    /// Returns `true` when scrollback was non-empty and was cleared.
    pub fn clear_scrollback_only(&mut self) -> bool {
        if self.terminal_grid.scrollback_len() == 0 {
            return false;
        }
        self.terminal_grid.clear_scrollback();
        self.viewport_offset = 0;
        // Absolute selection rows referenced scrollback; drop the selection.
        self.selection = None;
        self.selection_anchor = None;
        self.selection_drag_moved = false;
        self.frame_id = self.frame_id.wrapping_add(1);
        self.log_runtime_event("Terminal scrollback cleared. Live screen kept.");
        true
    }

    /// Current frame revision used by the app to decide when to re-render.
    #[must_use]
    pub const fn frame_id(&self) -> u64 {
        self.frame_id
    }

    /// Lines scrolled back from the live bottom (0 = live view).
    #[must_use]
    pub const fn viewport_offset(&self) -> usize {
        self.viewport_offset
    }

    #[must_use]
    pub fn terminal_selection_active(&self) -> bool {
        self.selection.is_some_and(|selection| {
            let range = selection.normalized();
            // Multi-cell ranges are always active. A single cell is active when
            // it holds copyable text (e.g. double-click on a one-character word).
            range.start != range.end
                || !selection.copy_text_absolute(&self.terminal_grid).is_empty()
        })
    }

    /// Grid geometry plus the absolute line at the top of the viewport.
    #[must_use]
    pub fn terminal_viewport_metrics(&self) -> TerminalViewportMetrics {
        TerminalViewportMetrics {
            columns: self.terminal_grid.columns,
            rows: self.terminal_grid.rows,
            top_absolute_row: self
                .terminal_grid
                .scrollback_len()
                .saturating_sub(self.viewport_offset),
            viewport_offset: self.viewport_offset,
        }
    }

    /// Scroll the viewport; positive `delta` moves back into scrollback.
    ///
    /// Returns true when the offset changed.
    pub fn scroll_terminal(&mut self, delta: i32) -> bool {
        let maximum = self.terminal_grid.scrollback_len() as i64;
        let next = (self.viewport_offset as i64 + i64::from(delta)).clamp(0, maximum) as usize;
        if next == self.viewport_offset {
            return false;
        }
        self.viewport_offset = next;
        self.frame_id = self.frame_id.wrapping_add(1);
        true
    }

    pub fn scroll_terminal_to_bottom(&mut self) -> bool {
        if self.viewport_offset == 0 {
            return false;
        }
        self.viewport_offset = 0;
        self.frame_id = self.frame_id.wrapping_add(1);
        true
    }

    pub fn scroll_terminal_to_line(&mut self, line_from_top: usize) -> bool {
        let current_top = self
            .terminal_grid
            .scrollback_len()
            .saturating_sub(self.viewport_offset);
        let delta = if line_from_top >= current_top {
            -i32::try_from(line_from_top - current_top).unwrap_or(i32::MAX)
        } else {
            i32::try_from(current_top - line_from_top).unwrap_or(i32::MAX)
        };
        self.scroll_terminal(delta)
    }

    /// Replace the whole selection (absolute rows); `None` clears it.
    pub fn set_terminal_selection(&mut self, selection: Option<SelectionRange>) -> bool {
        self.selection = selection;
        self.frame_id = self.frame_id.wrapping_add(1);
        self.selection.is_some()
    }

    /// Start a drag selection at an absolute grid point.
    ///
    /// Clears any previous selection immediately (click-to-focus / click-to-
    /// dismiss). A new painted range appears only after the pointer moves to
    /// another cell — a plain click must not leave a one-cell highlight.
    pub fn begin_terminal_selection(&mut self, point: GridPoint) -> bool {
        self.selection_anchor = Some(point);
        self.selection_drag_moved = false;
        self.set_terminal_selection(None)
    }

    /// Extend the active drag selection to an absolute grid point.
    pub fn update_terminal_selection(&mut self, point: GridPoint) -> bool {
        let start = self.selection_anchor.unwrap_or(point);
        if point != start {
            self.selection_drag_moved = true;
        }
        if !self.selection_drag_moved {
            return false;
        }
        self.set_terminal_selection(Some(SelectionRange { start, end: point }))
    }

    /// Finish a pointer drag. Clears the selection when the click never left
    /// the anchor cell (plain click = focus / dismiss only).
    pub fn finish_terminal_selection(&mut self) -> bool {
        let moved = self.selection_drag_moved;
        self.selection_anchor = None;
        self.selection_drag_moved = false;
        if moved {
            return self.selection.is_some();
        }
        if self.selection.is_none() {
            return false;
        }
        self.selection = None;
        self.frame_id = self.frame_id.wrapping_add(1);
        false
    }

    /// Select the word under an absolute grid point; clears on whitespace.
    pub fn select_word_at(&mut self, point: GridPoint) -> bool {
        self.selection_anchor = None;
        self.selection_drag_moved = false;
        self.selection = SelectionRange::word_at(&self.terminal_grid, point);
        self.frame_id = self.frame_id.wrapping_add(1);
        self.selection.is_some()
    }

    /// Select the whole visual line under an absolute grid point (triple-click).
    ///
    /// The range covers the full absolute row (`0..=columns-1`), so it works
    /// for both live and scrollback lines; an unaddressable point clears the
    /// selection like a failed word selection does.
    pub fn select_line_at(&mut self, point: GridPoint) -> bool {
        self.selection_anchor = None;
        self.selection_drag_moved = false;
        self.selection = SelectionRange::line_at(&self.terminal_grid, point);
        self.frame_id = self.frame_id.wrapping_add(1);
        self.selection.is_some()
    }

    pub fn select_all_terminal(&mut self) -> bool {
        self.selection_anchor = None;
        self.selection_drag_moved = false;
        self.selection = SelectionRange::select_all(&self.terminal_grid);
        self.frame_id = self.frame_id.wrapping_add(1);
        self.selection.is_some()
    }

    #[must_use]
    pub fn terminal_selection_text(&self) -> String {
        self.selection
            .map(|selection| selection.copy_text_absolute(&self.terminal_grid))
            .unwrap_or_default()
    }

    /// Characters and display rows covered by the current terminal selection.
    ///
    /// * Characters are the Unicode scalar count of the exact text
    ///   [`Self::terminal_selection_text`] returns (trailing blanks trimmed per
    ///   logical line, soft-wrapped rows joined without a newline, hard line
    ///   breaks counted as `\n` characters).
    /// * Rows are the display/grid rows of the normalized selection range,
    ///   inclusive: blank rows and each soft-wrapped row count as one row.
    /// * `None` when there is no active selection (same truth as
    ///   [`Self::terminal_selection_active`]). A multi-cell range over blank
    ///   cells is still a selection and reports `(0, rows)`.
    #[must_use]
    pub fn terminal_selection_summary(&self) -> Option<(usize, usize)> {
        if !self.terminal_selection_active() {
            return None;
        }
        let selection = self.selection?;
        let characters = selection
            .copy_text_absolute(&self.terminal_grid)
            .chars()
            .count();
        Some((characters, selection.display_line_count()))
    }

    /// Viewport coordinates of the cursor when it actually appears in the
    /// current viewport (`viewport_offset == 0`, terminal DECTCEM cursor
    /// display enabled, and cursor within non-empty grid bounds).
    #[must_use]
    pub fn viewport_cursor(&self) -> Option<(u16, u16)> {
        if self.viewport_offset == 0
            && self.terminal_grid.modes().cursor_visible
            && self.terminal_grid.cursor_column < self.terminal_grid.columns
            && self.terminal_grid.cursor_row < self.terminal_grid.rows
        {
            Some((
                self.terminal_grid.cursor_column,
                self.terminal_grid.cursor_row,
            ))
        } else {
            None
        }
    }

    /// Whether the cursor actually appears in the current viewport.
    #[must_use]
    pub fn cursor_in_viewport(&self) -> bool {
        self.viewport_cursor().is_some()
    }

    /// Slice the grid for the renderer: viewport lines plus cursor/selection
    /// in viewport coordinates.
    ///
    /// Visible rows borrow the live grid; rows that come from the compressed
    /// scrollback are expanded into owned buffers.
    #[must_use]
    pub fn terminal_render_snapshot(&self) -> Option<TerminalSnapshot<'_>> {
        let columns = usize::from(self.terminal_grid.columns);
        let rows = usize::from(self.terminal_grid.rows);
        if rows == 0 || columns == 0 {
            return None;
        }
        let scrollback = self.terminal_grid.scrollback_len();
        let top = scrollback.saturating_sub(self.viewport_offset);
        let mut lines = Vec::with_capacity(rows);
        for row in 0..rows {
            let absolute = top + row;
            if absolute < scrollback {
                let mut cells = self.terminal_grid.line_cells(absolute).unwrap_or_default();
                yshell_terminal::normalize_line_width(&mut cells, columns);
                lines.push(Cow::Owned(cells));
            } else {
                let visible_row = u16::try_from(absolute - scrollback).unwrap_or(u16::MAX);
                lines.push(match self.terminal_grid.visible_cells(visible_row) {
                    Some(cells) if cells.len() == columns => Cow::Borrowed(cells),
                    Some(cells) => {
                        let mut normalized = cells.to_vec();
                        yshell_terminal::normalize_line_width(&mut normalized, columns);
                        Cow::Owned(normalized)
                    }
                    None => Cow::Owned(vec![TerminalCell::default(); columns]),
                });
            }
        }
        let cursor = self.viewport_cursor();
        Some(TerminalSnapshot {
            lines,
            cursor,
            selection: self.viewport_selection(top),
            default_background: self.terminal_grid.default_background(),
        })
    }

    fn viewport_selection(&self, top_absolute_row: usize) -> Option<SelectionRange> {
        let selection = self.selection?.normalized();
        let rows = usize::from(self.terminal_grid.rows);
        let columns = usize::from(self.terminal_grid.columns);
        if rows == 0 || columns == 0 {
            return None;
        }
        let bottom = top_absolute_row + rows - 1;
        let start_row = usize::from(selection.start.row);
        let end_row = usize::from(selection.end.row);
        if end_row < top_absolute_row || start_row > bottom {
            return None;
        }
        let start_clamped = start_row.max(top_absolute_row);
        let end_clamped = end_row.min(bottom);
        Some(SelectionRange {
            start: GridPoint {
                column: if start_row < top_absolute_row {
                    0
                } else {
                    selection.start.column
                },
                row: u16::try_from(start_clamped - top_absolute_row).unwrap_or(u16::MAX),
            },
            end: GridPoint {
                column: if end_row > bottom {
                    self.terminal_grid.columns.saturating_sub(1)
                } else {
                    selection.end.column
                },
                row: u16::try_from(end_clamped - top_absolute_row).unwrap_or(u16::MAX),
            },
        })
    }

    fn clamp_view_state(&mut self) {
        let scrollback = self.terminal_grid.scrollback_len();
        if self.viewport_offset > scrollback {
            self.viewport_offset = scrollback;
        }
        let total = self.terminal_grid.total_lines();
        let Some(selection) = self.selection else {
            return;
        };
        if total == 0 {
            self.selection = None;
            return;
        }
        let last = u16::try_from(total - 1).unwrap_or(u16::MAX);
        let range = selection.normalized();
        let last_column = self.terminal_grid.columns.saturating_sub(1);
        self.selection = Some(SelectionRange {
            start: GridPoint {
                column: range.start.column.min(last_column),
                row: range.start.row.min(last),
            },
            end: GridPoint {
                column: range.end.column.min(last_column),
                row: range.end.row.min(last),
            },
        });
    }

    pub fn sidebar_summary(&self) -> String {
        let source = match &self.source {
            SessionSource::QuickConnect => "quick-connect",
            SessionSource::SavedSession { .. } => "saved",
            SessionSource::Manual => match self.transport_kind {
                TransportKind::Telnet => "telnet",
                TransportKind::Serial => "serial",
                _ => "manual",
            },
            SessionSource::Draft => "draft",
            SessionSource::Local => "local",
            SessionSource::Provider { .. } => "provider",
        };
        format!("{} [{}] {}", self.display_name, self.state_label(), source)
    }

    pub fn attach_shell_session(&mut self, shell_session: Box<dyn ShellSession>) {
        self.shell_session = Some(shell_session);
        self.connection_notice_established_pending = false;
        // A fresh shell starts with no stale Host-side poll failure.
        self.shell_poll_failure = None;
        // A new shell has not reported its working directory yet; never carry
        // the previous shell's OSC 7 / OSC 9;9 report into it.
        self.terminal_grid.set_reported_cwd(None);
        // Connect jobs snapshot ssh_config at submit time; viewport sync may
        // update desired size while the handshake runs. Force the next sync to
        // push the live window size onto the newly attached shell.
        self.pty_force_resync = true;
        if self.transport_kind == TransportKind::Serial {
            // New serial connection: a fresh bounded HEX log, no stale error
            // or newline-conversion carry-over; view preferences come from the
            // profile used for this connection.
            self.serial_hex_log.clear();
            self.serial_advanced_error.clear();
            self.serial_newline_suppress_lf = false;
            if let Some(profile) = self.serial_config.as_ref() {
                self.serial_hex_display = profile.hex_display;
                self.serial_hex_send_newline = profile.hex_send_newline;
            }
        }
    }

    /// Working directory last reported by the live shell (OSC 7 / OSC 9;9).
    ///
    /// Cleared by a terminal reset, by attaching a new shell, and on
    /// disconnect. `None` means "unknown", never "the local process cwd".
    #[must_use]
    pub fn reported_cwd(&self) -> Option<&str> {
        self.terminal_grid.reported_cwd()
    }

    /// See [`Self::pty_force_resync`].
    pub fn needs_pty_viewport_resync(&self) -> bool {
        self.pty_force_resync
    }

    pub(crate) fn clear_pty_force_resync(&mut self) {
        self.pty_force_resync = false;
    }

    /// Apply the resolved terminal profile to the grid.
    ///
    /// The caps are remembered so grid rebuilds (clearing the view or future
    /// PTY rebuild paths) keep the configured scrollback limits.
    /// N5/D17：把创建时解析出的外观冻结到本会话（之后的外观改动不影响它）。
    pub(crate) fn configure_appearance(&mut self, appearance: TerminalAppearance) {
        self.appearance = appearance;
        self.frame_id = self.frame_id.wrapping_add(1);
    }

    /// N5：本会话冻结的外观（渲染器同步用）。
    pub(crate) const fn appearance(&self) -> &TerminalAppearance {
        &self.appearance
    }

    pub fn configure_terminal_limits(&mut self, terminal: &TerminalProfile) {
        self.terminal_limits = (terminal.scrollback_lines, terminal.scrollback_max_cells);
        self.terminal_grid
            .set_scrollback_limits(terminal.scrollback_lines, terminal.scrollback_max_cells);
        self.clamp_view_state();
        self.frame_id = self.frame_id.wrapping_add(1);
    }

    pub fn set_wide_line_mode(&mut self, wrap: bool) {
        if self.wrap_wide_lines == wrap {
            return;
        }
        self.wrap_wide_lines = wrap;
        self.terminal_grid.set_wrap_on_resize(wrap);
        self.clamp_view_state();
        self.frame_id = self.frame_id.wrapping_add(1);
    }

    pub fn configure_logging(&mut self, config_dir: &Path, logging: &LoggingProfile) {
        // N6：手动日志优先。手动日志开启过（含已停止）后，本会话不再自动打开
        // 配置驱动的自动日志，保持当前输出不变（避免与手动输出抢占同一文件）。
        if self.auto_logging_suppressed {
            return;
        }
        self.session_logger = None;
        self.transfer_logger = None;
        self.logging_notice = None;
        let transcript_format = transcript_format(logging);
        self.session_log_format = transcript_format;

        if !logging.enabled {
            return;
        }

        let log_root = logging_root(config_dir, logging);
        let session_context = LogPathContext::now(self.session_id.as_str(), "terminal");
        let session_log_path = log_root.join(
            PathTemplate::new("{session_id}/{kind}-{timestamp}.log").render(&session_context),
        );
        let transfer_context = LogPathContext::now(self.session_id.as_str(), "transfer");
        let transfer_log_path = log_root.join(
            PathTemplate::new("{session_id}/{kind}-{timestamp}.log").render(&transfer_context),
        );
        // Use the stream logger (same as manual logging): `Raw` keeps bytes
        // untouched and `Sanitized` strips ANSI + redacts the Unicode text we
        // pass in (the legacy line logger would lossy-decode non-UTF-8 output
        // and escape raw bytes).
        match SessionLogger::open_with(
            SessionLogOptions::new(session_log_path.clone()).with_format(transcript_format),
        ) {
            Ok(logger) => {
                self.session_logger = Some(logger);
            }
            Err(error) => {
                self.set_logging_notice(format!(
                    "session transcript logging could not start at `{}`: {error}",
                    session_log_path.display()
                ));
            }
        }

        match TransferLogger::open(&transfer_log_path, Redactor::default()) {
            Ok(logger) => {
                self.transfer_logger = Some(logger);
            }
            Err(error) => {
                self.set_logging_notice(format!(
                    "transfer logging could not start at `{}`: {error}",
                    transfer_log_path.display()
                ));
            }
        }
    }

    /// Polls currently available output from the shell and feeds it into the
    /// terminal, serial HEX log and transcript.
    ///
    /// Work is bounded per call: at most [`MAX_SHELL_POLL_CHUNKS`] non-empty
    /// chunks or [`MAX_SHELL_POLL_BYTES`] raw bytes are read, and anything left
    /// stays queued in the transport/OS for the next tick. Only real received
    /// data is returned. Locally echoed input (taken separately through
    /// [`ShellSession::take_local_echo`]) is displayed first through the same
    /// decoder/parser, but never lights output activity, never enters the
    /// serial RX HEX log and never becomes transcript Output.
    ///
    /// A read error after some output was already collected must not discard
    /// that output: all chunks are processed and `Ok(chunks)` is returned,
    /// while the error is recorded so [`Self::shell_is_connected`] reports
    /// `false` and the tab's shell-closed fallback runs with that reason.
    pub fn poll_shell_output(&mut self) -> Result<Vec<Vec<u8>>, yshell_ssh::SshError> {
        if self.shell_session.is_none() {
            return Ok(Vec::new());
        }
        // A prior poll already recorded a fatal failure: never poll a dead
        // shell again or replay payload; the tab observes the disconnect.
        if self.shell_poll_failure.is_some() {
            self.connection_notice_established_pending = false;
            return Ok(Vec::new());
        }
        // Local success notice goes ahead of any remote output drained below.
        self.flush_pending_connection_established_notice();

        let (chunks, local_echo, poll_error) = {
            let shell_session = self
                .shell_session
                .as_mut()
                .expect("shell session checked above");
            // Display previously typed local echo before newly received
            // remote/device data, preserving chronological order.
            let local_echo = shell_session.take_local_echo();
            let mut chunks: Vec<Vec<u8>> = Vec::new();
            let mut poll_error: Option<yshell_ssh::SshError> = None;
            let mut chunk_count = 0usize;
            let mut byte_count = 0usize;
            while chunk_count < MAX_SHELL_POLL_CHUNKS && byte_count < MAX_SHELL_POLL_BYTES {
                match shell_session.poll_output() {
                    Ok(bytes) => {
                        if bytes.is_empty() {
                            break;
                        }
                        chunk_count += 1;
                        byte_count = byte_count.saturating_add(bytes.len());
                        chunks.push(bytes);
                    }
                    Err(error) => {
                        poll_error = Some(error);
                        break;
                    }
                }
            }
            (chunks, local_echo, poll_error)
        };
        if let Some(error) = poll_error.as_ref() {
            // Keep the bytes already collected; surface the disconnect through
            // `shell_is_connected`/`shell_disconnect_reason`.
            self.shell_poll_failure = Some(error.to_string());
        }

        // Local echo is display-only: same decoder/parser so edits render on
        // the grid, but no RX HEX, no transcript Output and no output activity.
        let echo_present = !local_echo.is_empty();
        if echo_present {
            let decoded = self.codec.as_mut().map(|codec| codec.decode(&local_echo));
            if let Some(decoded) = decoded.as_deref() {
                if !decoded.is_empty() {
                    self.terminal_parser
                        .advance(&mut self.terminal_grid, decoded.as_bytes());
                }
            } else {
                self.terminal_parser
                    .advance(&mut self.terminal_grid, &local_echo);
            }
        }

        if !chunks.is_empty() {
            // 数据流动（下行）：真实收到并解析了输出字节（循环只收集非空块）。
            // 只统计从 shell 收到的字节，不是屏幕变化/日志/输入同步的状态。
            self.last_output_activity = Some(Instant::now());
            // Serial HEX log: record the raw bytes before decoding/parsing. This
            // is a side-channel bounded buffer only; the terminal parser/grid
            // and the character-set decoder below keep receiving the exact
            // same bytes.
            if self.transport_kind == TransportKind::Serial {
                for bytes in &chunks {
                    self.record_serial_hex(SerialHexDirection::Rx, bytes);
                }
            }
            for bytes in &chunks {
                // Remote transports deliver raw bytes in the connection's
                // encoding: decode to Unicode (UTF-8) before the parser sees
                // them. Decoder state persists across chunks, so split
                // multi-byte characters are reassembled. Local shells are
                // already Unicode (no codec).
                let decoded = self.codec.as_mut().map(|codec| codec.decode(bytes));
                if let Some(decoded) = decoded.as_deref() {
                    if !decoded.is_empty() {
                        self.terminal_parser
                            .advance(&mut self.terminal_grid, decoded.as_bytes());
                    }
                } else {
                    self.terminal_parser.advance(&mut self.terminal_grid, bytes);
                }
                // Output in text format logs the decoded Unicode; raw format
                // uses the original transport bytes.
                self.record_transcript_chunk(
                    TranscriptDirection::Output,
                    bytes,
                    decoded.as_deref(),
                );
            }
        }
        let responses = self.terminal_parser.take_responses();
        if !responses.is_empty() {
            let is_serial = self.transport_kind == TransportKind::Serial;
            let mut serial_written: Vec<Vec<u8>> = Vec::new();
            if let Some(shell_session) = self.shell_session.as_mut() {
                for response in responses {
                    if let Err(error) = shell_session.write_input(&response) {
                        tracing::debug!(error = %error, "failed sending VT device response");
                        break;
                    }
                    if is_serial {
                        serial_written.push(response);
                    }
                }
            }
            for response in &serial_written {
                let newline = self.serial_newline_target();
                let (converted, next_suppress) =
                    convert_serial_newlines(response, newline, self.serial_newline_suppress_lf);
                self.serial_newline_suppress_lf = next_suppress;
                self.record_serial_hex(SerialHexDirection::Tx, &converted);
            }
        }
        if echo_present || !chunks.is_empty() {
            self.frame_id = self.frame_id.wrapping_add(1);
            self.clamp_view_state();
        }
        match poll_error {
            // No payload was at risk; preserve the historical error return for
            // pure failures. The Host-side failure marker above still makes
            // `shell_is_connected` report false.
            Some(error) if chunks.is_empty() => Err(error),
            _ => Ok(chunks),
        }
    }

    /// 数据流动指示（上行输入 / 下行输出）：在 [`TERMINAL_ACTIVITY_HOLD`] 保持
    /// 窗口内是否有真实字节流动。仅表示当前 runtime 自己的活动；调用方（投影 /
    /// tick）负责限定到当前投影窗口的活动终端，切 tab 不会串到别的会话。
    #[must_use]
    pub(crate) fn terminal_dataflow_at(&self, now: Instant) -> (bool, bool) {
        (
            terminal_activity_within_hold(self.last_input_activity, now),
            terminal_activity_within_hold(self.last_output_activity, now),
        )
    }

    /// 单测：清除连接首屏同步读取留下的活动时间戳，建立确定的空闲基线。
    #[cfg(test)]
    pub(crate) fn reset_terminal_activity_for_testing(&mut self) {
        self.last_input_activity = None;
        self.last_output_activity = None;
    }

    pub fn shell_is_connected(&self) -> Option<bool> {
        let session = self.shell_session.as_ref()?;
        if self.shell_poll_failure.is_some() {
            // The Host observed a fatal poll error; report closed even if a
            // custom transport still claims to be connected.
            return Some(false);
        }
        Some(session.is_connected())
    }

    pub fn shell_disconnect_reason(&self) -> Option<String> {
        let session = self.shell_session.as_ref()?;
        session
            .disconnect_reason()
            .or_else(|| self.shell_poll_failure.clone())
    }

    pub fn wait_for_shell_exit_drain(&self, timeout: std::time::Duration) {
        if let Some(session) = self.shell_session.as_ref() {
            session.wait_for_exit_drain(timeout);
        }
    }

    pub fn write_terminal_input(
        &mut self,
        bytes: &[u8],
    ) -> Result<Vec<Vec<u8>>, yshell_ssh::SshError> {
        if self.shell_session.is_none() {
            return Ok(Vec::new());
        }
        // Watermark before write so MCP `since_input` includes echo + output.
        self.mark_mcp_input_watermark();
        let shell_session = self
            .shell_session
            .as_mut()
            .expect("shell session checked above");
        shell_session.write_input(bytes)?;
        if self.transport_kind == TransportKind::Serial && !bytes.is_empty() {
            // Serial HEX log for ordinary terminal input: mirror the transport
            // newline conversion so TX records what the transport actually
            // emits. Raw HEX sends bypass this path and this state.
            let newline = self.serial_newline_target();
            let (converted, next_suppress) =
                convert_serial_newlines(bytes, newline, self.serial_newline_suppress_lf);
            self.serial_newline_suppress_lf = next_suppress;
            self.record_serial_hex(SerialHexDirection::Tx, &converted);
        }
        if !bytes.is_empty() {
            // 数据流动（上行）：成功写入 shell 的用户/同步/MCP 输入字节。
            // 0 字节不点亮；`poll_shell_output` 中解析器自动回写的 VT 应答
            // 直接走 `shell_session.write_input`，不经过这里，不算用户输入。
            self.last_input_activity = Some(Instant::now());
        }
        // N6：勾选"记录本地输入"的手动日志按 Input 方向记录（自动日志不记输入，
        // 沿用 G0 语义）。
        // Track the transmitted input through the codec's logging decoder so
        // text transcripts show the original Unicode (including stateful
        // encodings) instead of lossy-decoding raw wire bytes.
        let transcript_input = if self.supports_encoding() {
            self.codec
                .as_mut()
                .map(|codec| codec.decode_transcript_input(bytes))
        } else {
            None
        };
        self.record_transcript_chunk(
            TranscriptDirection::Input,
            bytes,
            transcript_input.as_deref(),
        );
        self.poll_shell_output()
    }

    /// Serial newline sequence the transport uses for ordinary input.
    fn serial_newline_target(&self) -> SerialNewline {
        self.serial_config
            .as_ref()
            .map_or(SerialNewline::Cr, |profile| profile.newline)
    }

    /// Whether this runtime is backed by a serial transport.
    #[must_use]
    pub fn is_serial(&self) -> bool {
        self.transport_kind == TransportKind::Serial
    }

    /// Serial advanced view: current HEX-display toggle.
    #[must_use]
    pub fn serial_hex_display(&self) -> bool {
        self.serial_hex_display
    }

    /// Serial advanced view: runtime newline choice appended to HEX sends.
    #[must_use]
    pub fn serial_hex_send_newline(&self) -> SerialNewline {
        self.serial_hex_send_newline
    }

    /// Latest serial advanced-operation failure; empty when clean.
    #[must_use]
    pub fn serial_advanced_error(&self) -> &str {
        &self.serial_advanced_error
    }

    /// Records an inline serial advanced-operation failure.
    pub fn set_serial_advanced_error(&mut self, message: impl Into<String>) {
        self.serial_advanced_error = message.into();
    }

    /// Clears the inline serial advanced-operation failure.
    pub fn clear_serial_advanced_error(&mut self) {
        self.serial_advanced_error.clear();
    }

    /// Sets the runtime HEX-display toggle and mirrors it into the serial
    /// profile so reconnect/save keep the chosen preference.
    pub fn set_serial_hex_display(&mut self, enabled: bool) {
        self.serial_hex_display = enabled;
        if let Some(profile) = self.serial_config.as_mut() {
            profile.hex_display = enabled;
        }
    }

    /// Sets the runtime HEX-send newline choice and mirrors it into the serial
    /// profile so reconnect/save keep the chosen preference.
    pub fn set_serial_hex_send_newline(&mut self, newline: SerialNewline) {
        self.serial_hex_send_newline = newline;
        if let Some(profile) = self.serial_config.as_mut() {
            profile.hex_send_newline = newline;
        }
    }

    /// Clears only the bounded raw HEX log; the terminal grid/scrollback is
    /// untouched.
    pub fn clear_serial_hex_log(&mut self) {
        self.serial_hex_log.clear();
    }

    /// Number of raw bytes currently held by the bounded HEX log.
    #[must_use]
    pub fn serial_hex_log_bytes(&self) -> usize {
        self.serial_hex_log
            .iter()
            .map(|entry| entry.bytes.len())
            .sum()
    }

    /// Number of rendered lines the current HEX log would produce.
    #[must_use]
    pub fn serial_hex_log_lines(&self) -> usize {
        self.serial_hex_log
            .iter()
            .map(|entry| entry.bytes.len().div_ceil(SERIAL_HEX_BYTES_PER_LINE))
            .sum()
    }

    /// Appends one raw RX/TX run to the bounded serial HEX log.
    ///
    /// Only serial runtimes record anything; empty runs are ignored. The log
    /// is bounded by both raw bytes ([`SERIAL_HEX_LOG_MAX_BYTES`]) and rendered
    /// lines ([`SERIAL_HEX_LOG_MAX_LINES`]): the oldest whole entries are
    /// dropped until both bounds hold. A single run larger than the byte cap
    /// keeps its newest bytes.
    fn record_serial_hex(&mut self, direction: SerialHexDirection, bytes: &[u8]) {
        if self.transport_kind != TransportKind::Serial || bytes.is_empty() {
            return;
        }
        let bytes = if bytes.len() > SERIAL_HEX_LOG_MAX_BYTES {
            &bytes[bytes.len() - SERIAL_HEX_LOG_MAX_BYTES..]
        } else {
            bytes
        };
        self.serial_hex_log.push_back(SerialHexEntry {
            direction,
            bytes: bytes.to_vec(),
        });
        while self.serial_hex_log_bytes() > SERIAL_HEX_LOG_MAX_BYTES
            || self.serial_hex_log_lines() > SERIAL_HEX_LOG_MAX_LINES
        {
            if self.serial_hex_log.pop_front().is_none() {
                break;
            }
        }
    }

    /// Formats the bounded RX/TX log for the serial HEX view.
    ///
    /// One entry starts a line with `RX ` / `TX `, bytes are uppercase
    /// two-digit hex separated by spaces, and runs wrap every 16 bytes with a
    /// three-space continuation prefix so direction columns stay aligned.
    /// Empty when the log has no data.
    #[must_use]
    pub fn serial_hex_text(&self) -> String {
        let mut lines: Vec<String> = Vec::new();
        for entry in &self.serial_hex_log {
            let mut first_line = true;
            for chunk in entry.bytes.chunks(SERIAL_HEX_BYTES_PER_LINE) {
                let mut line = String::with_capacity(4 + chunk.len() * 3);
                if first_line {
                    line.push_str(entry.direction.label());
                    line.push(' ');
                    first_line = false;
                } else {
                    line.push_str("   ");
                }
                for (index, byte) in chunk.iter().enumerate() {
                    if index > 0 {
                        line.push(' ');
                    }
                    let _ = write!(&mut line, "{byte:02X}");
                }
                lines.push(line);
            }
        }
        lines.join("\n")
    }

    /// Writes one raw serial payload (parsed HEX bytes plus the chosen newline)
    /// directly through `ShellSession::write_raw_input`, bypassing terminal
    /// newline conversion, local echo, the terminal parser, the codec and the
    /// terminal transcript log.
    ///
    /// On success the exact bytes are recorded as `TX` in the bounded serial HEX
    /// log and a non-empty write lights the input dataflow indicator. A
    /// transport failure is returned unchanged and adds no `TX` entry; the
    /// transport marks itself disconnected and keeps its disconnect reason.
    pub(crate) fn write_serial_raw_bytes(&mut self, bytes: &[u8]) -> Result<(), SshError> {
        if !self.is_serial() {
            return Err(SshError::new(
                SshErrorKind::Unsupported,
                "The active session is not a serial session.",
            ));
        }
        if self.state != SessionState::Connected || self.shell_session.is_none() {
            return Err(SshError::new(
                SshErrorKind::Channel,
                "The serial session is not connected.",
            ));
        }
        self.mark_mcp_input_watermark();
        let shell_session = self.shell_session.as_mut().ok_or_else(|| {
            SshError::new(
                SshErrorKind::Channel,
                "The serial session is not connected.",
            )
        })?;
        shell_session.write_raw_input(bytes)?;
        self.record_serial_hex(SerialHexDirection::Tx, bytes);
        if !bytes.is_empty() {
            self.last_input_activity = Some(Instant::now());
        }
        // Drain any immediately available device output. The HEX payload itself
        // never enters the terminal parser/codec or the terminal transcript log.
        let _ = self.poll_shell_output();
        Ok(())
    }

    pub fn resize_shell_pty(
        &mut self,
        columns: u16,
        rows: u16,
    ) -> Result<Vec<Vec<u8>>, yshell_ssh::SshError> {
        let size = PtySize {
            columns,
            rows,
            pixel_width: 0,
            pixel_height: 0,
        };
        self.ssh_config.pty.size = size;
        // The renderer grid must follow the PTY size even before a shell is
        // attached, otherwise the first frame would not match the viewport.
        self.terminal_grid.resize(columns, rows);
        self.clamp_view_state();
        self.frame_id = self.frame_id.wrapping_add(1);
        let Some(shell_session) = self.shell_session.as_mut() else {
            return Ok(Vec::new());
        };
        shell_session.resize_pty(size)?;
        self.poll_shell_output()
    }

    pub fn current_pty_size(&self) -> PtySize {
        self.ssh_config.pty.size
    }

    pub fn disconnect_shell(&mut self) -> Result<(), yshell_ssh::SshError> {
        let Some(shell_session) = self.shell_session.as_mut() else {
            return Ok(());
        };
        shell_session.disconnect()?;
        self.shell_session = None;
        self.shell_poll_failure = None;
        if self.is_serial() {
            self.serial_hex_log.clear();
            self.serial_advanced_error.clear();
            self.serial_newline_suppress_lf = false;
        }
        self.terminal_grid.set_reported_cwd(None);
        Ok(())
    }

    /// Releases the plugin proxy for the current connection attempt/session.
    /// Idempotent; safe from the Host main loop because the close RPC runs on
    /// a background thread.
    pub fn release_plugin_proxy(&mut self) {
        if let Some(lease) = self.plugin_proxy_lease.take() {
            lease.close();
        }
    }

    pub fn record_transfer(
        &mut self,
        operation: &str,
        local_path: &Path,
        remote_path: &Path,
        bytes: u64,
    ) {
        let result = if let Some(logger) = self.transfer_logger.as_mut() {
            logger
                .record_transfer(operation, local_path, remote_path, bytes)
                .err()
        } else {
            None
        };
        if let Some(error) = result {
            self.set_logging_notice(format!(
                "transfer logging failed for `{operation}`: {error}"
            ));
        }
    }

    pub fn take_logging_notice(&mut self) -> Option<String> {
        self.logging_notice.take()
    }

    pub fn to_session_profile(&self, profile_id: String) -> SessionProfile {
        if self.transport_kind == TransportKind::Local {
            let mut profile = SessionProfile::new_local(profile_id, self.display_name.clone());
            profile.encoding = Encoding::Utf8;
            return profile;
        }
        if self.transport_kind == TransportKind::Telnet {
            let mut profile = SessionProfile::new_telnet(
                profile_id,
                self.display_name.clone(),
                self.ssh_config.host.clone(),
                self.ssh_config.port,
            );
            profile.encoding = self.encoding;
            profile.telnet = self.telnet_config.clone();
            return profile;
        }
        if self.transport_kind == TransportKind::Serial {
            let serial = self.serial_config.clone().unwrap_or_default();
            let mut profile =
                SessionProfile::new_serial(profile_id, self.display_name.clone(), serial);
            profile.encoding = self.encoding;
            return profile;
        }
        let mut profile = SessionProfile::new(
            profile_id,
            self.display_name.clone(),
            self.ssh_config.host.clone(),
        );
        profile.port = self.ssh_config.port;
        profile.username = Some(self.ssh_config.username().to_owned());
        profile.host_key_policy = Some(crate::runtime::runtime_host_key_policy_to_config(
            &self.ssh_config.host_key_policy,
        ));
        profile.encoding = self.encoding;
        profile.algorithms = Some(self.ssh_config.algorithms.clone());
        profile
    }

    fn record_transcript_chunk(
        &mut self,
        direction: TranscriptDirection,
        bytes: &[u8],
        decoded_text: Option<&str>,
    ) {
        // 输出始终写入当前日志；输入只在手动日志勾选"记录本地输入"时写入。
        if direction == TranscriptDirection::Input && !self.manual_logging_includes_input() {
            return;
        }
        if self.session_logger.is_none() {
            return;
        }
        // Raw keeps the exact transport bytes. Sanitized (text) records decoded
        // Unicode: output/remote input callers pass the decoded text, local
        // shells already deliver UTF-8 text.
        let payload: Cow<'_, [u8]> = match self.session_log_format {
            TranscriptFormat::Raw => Cow::Borrowed(bytes),
            TranscriptFormat::Sanitized => {
                decoded_text.map_or(Cow::Borrowed(bytes), |text| Cow::Borrowed(text.as_bytes()))
            }
        };
        let failed = match self.session_logger.as_mut() {
            Some(logger) => logger.record(direction, &payload).is_err(),
            None => false,
        };
        if failed {
            self.stop_logging_after_write_failure();
        }
    }

    /// N6：写失败 → 自动停止日志（保留已写内容），并把 `last_error` 折进日志
    /// 提示（状态栏在下一个 tick 折叠显示）。
    fn stop_logging_after_write_failure(&mut self) {
        let (path_text, last_error) = match self.session_logger.as_ref() {
            Some(logger) => (
                logger.path().display().to_string(),
                logger.last_error().map(ToString::to_string),
            ),
            None => (String::new(), None),
        };
        // 释放失败的文件句柄；写入内容已在每次 record 时 flush 落盘。
        self.session_logger = None;
        self.manual_logging = None;
        if !path_text.is_empty() {
            self.last_logging_path = Some(PathBuf::from(&path_text));
        }
        let detail = last_error.unwrap_or_else(|| "unknown write failure".to_owned());
        // 写失败是当前最需要反馈的信息：覆盖可能存在的旧提示。
        self.logging_notice = Some(format!(
            "session logging stopped after a write failure at `{path_text}`: {detail}"
        ));
    }

    fn set_logging_notice(&mut self, notice: String) {
        if self.logging_notice.is_none() {
            self.logging_notice = Some(notice);
        }
    }
}

/// N6：运行时手动日志开关（弹窗 → 会话；右键菜单/状态栏/REC 接线在 Phase 2）。
///
/// 设计：`docs/product/archive/yshell-next-n6-logging-ui.md` §3。手动日志优先——同一
/// 会话同一时刻只有一个 [`SessionLogger`] 输出，开启手动日志会暂停自动日志，
/// 且停止后不自动恢复（见 `auto_logging_suppressed`）。
///
/// Phase 1 只交付模块与单测，接线前该 impl 允许 dead_code（Phase 2 接线完成
/// 后删除此属性）。
#[allow(dead_code)]
impl SessionRuntime {
    /// N6：运行时开启到指定文件的手动日志。
    ///
    /// 新文件先打开、成功后再替换当前输出，因此打开失败时既有的（自动）日志
    /// 不受影响。返回实际打开的日志文件路径。
    pub fn start_logging(
        &mut self,
        options: SessionLogOptions,
        include_input: bool,
    ) -> io::Result<PathBuf> {
        let format = options.format;
        let logger = SessionLogger::open_with(options)?;
        let path = logger.path().clone();
        if let Some(previous) = self.session_logger.take() {
            if let Err(error) = previous.close() {
                self.set_logging_notice(format!(
                    "previous logging output could not be closed cleanly: {error}"
                ));
            }
        }
        self.manual_logging = Some(ManualLoggingOptions { include_input });
        self.auto_logging_suppressed = true;
        self.last_logging_path = Some(path.clone());
        self.session_log_format = format;
        self.session_logger = Some(logger);
        Ok(path)
    }

    /// N6：停止当前日志输出（手动或自动）并 flush。
    ///
    /// * `Ok(None)`：当前没有活动日志输出。
    /// * `Ok(Some(path))`：已 flush 并关闭，返回日志文件路径。
    /// * `Err(error)`：flush/关闭失败；已写内容保留，文件路径见
    ///   [`Self::last_logging_path`]。
    pub fn stop_logging(&mut self) -> io::Result<Option<PathBuf>> {
        self.manual_logging = None;
        let Some(logger) = self.session_logger.take() else {
            return Ok(None);
        };
        let path = logger.path().clone();
        self.last_logging_path = Some(path.clone());
        logger.close().map(|()| Some(path))
    }

    /// N6：当前是否有日志输出（自动或手动）。
    #[must_use]
    pub const fn logging_active(&self) -> bool {
        self.session_logger.is_some()
    }

    /// N6：当前输出是否由手动日志开启。
    #[must_use]
    pub const fn manual_logging_active(&self) -> bool {
        self.manual_logging.is_some()
    }

    /// N6：当前输出类型（REC 指示 / 菜单启用条件）。
    #[must_use]
    pub const fn logging_mode(&self) -> SessionLoggingMode {
        if self.manual_logging.is_some() {
            SessionLoggingMode::Manual
        } else if self.session_logger.is_some() {
            SessionLoggingMode::Auto
        } else {
            SessionLoggingMode::Off
        }
    }

    /// N6：活动日志文件路径。
    #[must_use]
    pub fn logging_path(&self) -> Option<&Path> {
        self.session_logger
            .as_ref()
            .map(|logger| logger.path().as_path())
    }

    /// N6：最近一次日志文件路径（停止/写失败后保留）。
    #[must_use]
    pub fn last_logging_path(&self) -> Option<&Path> {
        self.last_logging_path.as_deref()
    }

    /// N6：手动日志期间是否记录本地输入（R-106）。
    #[must_use]
    pub const fn manual_logging_includes_input(&self) -> bool {
        match &self.manual_logging {
            Some(options) => options.include_input,
            None => false,
        }
    }
}

fn logging_root(config_dir: &Path, logging: &LoggingProfile) -> PathBuf {
    let configured = logging
        .directory
        .as_deref()
        .filter(|value| !value.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("logs"));
    if configured.is_absolute() {
        configured
    } else {
        config_dir.join(configured)
    }
}

fn transcript_format(logging: &LoggingProfile) -> TranscriptFormat {
    if logging.format.eq_ignore_ascii_case("raw") {
        TranscriptFormat::Raw
    } else {
        TranscriptFormat::Sanitized
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use yshell_terminal::TerminalCell;

    use super::*;

    fn cells_text(cells: &[TerminalCell]) -> String {
        cells
            .iter()
            .filter(|cell| !cell.wide_continuation)
            .map(|cell| cell.grapheme.as_str())
            .collect::<String>()
            .trim_end()
            .to_owned()
    }

    fn runtime_with_output(columns: u16, rows: u16, output: &str) -> SessionRuntime {
        let mut runtime = SessionRuntime::draft(1);
        runtime
            .resize_shell_pty(columns, rows)
            .expect("resize draft grid");
        // Start from an empty grid: shrinking the screen now saves rows above
        // the cursor into scrollback, and these tests measure only the output
        // they feed themselves.
        runtime.terminal_grid = TerminalGrid::with_limits(
            columns,
            rows,
            DEFAULT_SCROLLBACK_LINES,
            DEFAULT_SCROLLBACK_MAX_CELLS,
        );
        runtime.terminal_parser = TerminalParser::new();
        let normalized = output.replace("\r\n", "\n").replace('\n', "\r\n");
        runtime
            .terminal_parser
            .advance(&mut runtime.terminal_grid, normalized.as_bytes());
        runtime
    }

    #[test]
    fn resize_shell_pty_resizes_the_render_grid_without_a_shell() {
        let mut runtime = SessionRuntime::draft(1);
        runtime
            .terminal_parser
            .advance(&mut runtime.terminal_grid, b"hello\r\nworld");
        let before = runtime.frame_id();

        runtime.resize_shell_pty(140, 40).expect("resize");

        assert_eq!(runtime.terminal_grid.columns, 140);
        assert_eq!(runtime.terminal_grid.rows, 40);
        // D1：应用内状态不再写终端网格，只有远端输出留在网格里。
        assert_eq!(runtime.terminal_grid.line_text(0), "hello");
        assert_eq!(runtime.terminal_grid.line_text(1), "world");
        assert!(runtime.frame_id() > before);
        assert_eq!(runtime.current_pty_size().columns, 140);
        assert_eq!(runtime.current_pty_size().rows, 40);
    }

    #[test]
    fn resize_shell_pty_resizes_the_grid_with_a_test_shell_attached() {
        let mut runtime = SessionRuntime::draft(1);
        let shell = yshell_test_support::TestShellSession::open(&runtime.ssh_config)
            .expect("open test shell");
        runtime.attach_shell_session(Box::new(shell));
        runtime.poll_shell_output().expect("banner");

        runtime.resize_shell_pty(64, 20).expect("resize");

        assert_eq!(runtime.terminal_grid.columns, 64);
        assert_eq!(runtime.terminal_grid.rows, 20);
        assert!(runtime
            .visible_text()
            .contains("test-shell resized to 64x20"));
    }

    /// End-to-end Host data flow for the reported bottom-dock bug: 30 rows
    /// with 10 lines of output, a prompt/cursor on row 10 and blank rows below
    /// shrink to 20 rows. The render snapshot handed to the Shell must carry
    /// exactly 20 rows, with all 10 lines and the prompt still on top and the
    /// remaining rows blank (no collapse to the cursor line).
    #[test]
    fn bottom_dock_shrink_keeps_output_and_snapshots_the_smaller_grid() {
        let mut runtime = SessionRuntime::draft(1);
        runtime
            .resize_shell_pty(20, 30)
            .expect("seed a 30-row grid");
        let mut output = String::new();
        for index in 0..10 {
            output.push_str(&format!("line {index}\r\n"));
        }
        output.push_str("$ ");
        runtime
            .terminal_parser
            .advance(&mut runtime.terminal_grid, output.as_bytes());
        assert_eq!(runtime.terminal_grid.rows, 30);
        assert_eq!(runtime.terminal_grid.cursor_row, 10);
        assert_eq!(runtime.terminal_grid.scrollback_len(), 0);

        // Bottom dock opens: the viewport shrinks 30 -> 20 rows.
        runtime.resize_shell_pty(20, 20).expect("shrink");

        assert_eq!(runtime.terminal_grid.columns, 20);
        assert_eq!(runtime.terminal_grid.rows, 20);
        assert_eq!(runtime.terminal_grid.scrollback_len(), 0);
        assert_eq!(runtime.terminal_grid.cursor_row, 10);
        let snapshot = runtime.terminal_render_snapshot().expect("snapshot");
        assert_eq!(
            snapshot.lines.len(),
            20,
            "the renderer must receive the shrunk row count"
        );
        for (index, line) in snapshot.lines.iter().enumerate().take(10) {
            assert_eq!(cells_text(line), format!("line {index}"));
        }
        assert_eq!(cells_text(&snapshot.lines[10]), "$");
        for (row, line) in snapshot.lines.iter().enumerate().skip(11) {
            assert_eq!(cells_text(line), "", "row {row} stays blank");
        }
        assert_eq!(snapshot.cursor, Some((2, 10)));

        // Closing the dock restores 30 rows with the same content on top.
        runtime.resize_shell_pty(20, 30).expect("grow");
        let snapshot = runtime.terminal_render_snapshot().expect("snapshot");
        assert_eq!(snapshot.lines.len(), 30);
        for (index, line) in snapshot.lines.iter().enumerate().take(10) {
            assert_eq!(cells_text(line), format!("line {index}"));
        }
        assert_eq!(cells_text(&snapshot.lines[10]), "$");
        assert_eq!(cells_text(&snapshot.lines[29]), "");
        assert_eq!(snapshot.cursor, Some((2, 10)));
    }

    #[test]
    fn scrollback_offsets_clamp_and_drive_the_render_snapshot() {
        let mut runtime = runtime_with_output(10, 2, "one\ntwo\nthree\nfour");

        assert_eq!(runtime.terminal_grid.scrollback_len(), 2);
        assert!(runtime.cursor_in_viewport());
        assert!(runtime.scroll_terminal(1));
        assert_eq!(runtime.viewport_offset(), 1);
        assert!(runtime.terminal_grid.modes().cursor_visible);
        assert!(!runtime.cursor_in_viewport());
        let snapshot = runtime.terminal_render_snapshot().expect("snapshot");
        assert_eq!(cells_text(&snapshot.lines[0]), "two");
        assert_eq!(cells_text(&snapshot.lines[1]), "three");
        assert_eq!(snapshot.cursor, None);
        assert!(runtime.scroll_terminal(-5), "scrolls back to the bottom");
        assert_eq!(runtime.viewport_offset(), 0);
        assert!(runtime.cursor_in_viewport());
        assert!(!runtime.scroll_terminal(-1), "already at the bottom");
        assert!(runtime.scroll_terminal(99));
        assert_eq!(runtime.viewport_offset(), 2);
        assert!(!runtime.scroll_terminal(1), "already clamped at the top");
        assert!(runtime.scroll_terminal_to_bottom());
        let snapshot = runtime.terminal_render_snapshot().expect("snapshot");
        assert_eq!(snapshot.cursor, Some((4, 1)));
        runtime
            .terminal_parser
            .advance(&mut runtime.terminal_grid, b"\x1b[?25l");
        assert!(!runtime.terminal_grid.modes().cursor_visible);
        assert!(!runtime.cursor_in_viewport());
        assert_eq!(
            runtime.terminal_render_snapshot().expect("snapshot").cursor,
            None
        );
    }

    #[test]
    fn absolute_selection_text_spans_scrollback_and_viewport() {
        let mut runtime = runtime_with_output(10, 2, "one\ntwo\nthree\nfour");

        runtime.begin_terminal_selection(GridPoint { column: 0, row: 1 });
        runtime.update_terminal_selection(GridPoint { column: 2, row: 2 });

        assert!(runtime.terminal_selection_active());
        assert_eq!(runtime.terminal_selection_text(), "two\nthr");

        runtime.select_all_terminal();
        assert_eq!(runtime.terminal_selection_text(), "one\ntwo\nthree\nfour");

        runtime.scroll_terminal(1);
        let snapshot = runtime.terminal_render_snapshot().expect("snapshot");
        let selection = snapshot.selection.expect("viewport selection");
        assert_eq!(selection.start, GridPoint { column: 0, row: 0 });
        assert_eq!(selection.end.row, 1);
        assert_eq!(selection.end.column, 9);
    }

    #[test]
    fn terminal_selection_summary_counts_characters_and_display_rows() {
        let mut runtime = runtime_with_output(10, 2, "one\ntwo\nthree\nfour");
        // No selection yet: no summary (the status chip stays hidden).
        assert_eq!(runtime.terminal_selection_summary(), None);

        // Single-line drag: three characters on one display row.
        runtime.begin_terminal_selection(GridPoint { column: 0, row: 1 });
        assert_eq!(runtime.terminal_selection_summary(), None);
        runtime.update_terminal_selection(GridPoint { column: 2, row: 1 });
        assert_eq!(runtime.terminal_selection_text(), "two");
        assert_eq!(runtime.terminal_selection_summary(), Some((3, 1)));

        // Multi-line drag across scrollback + viewport: the newline characters
        // are part of the copied text, so "two\nthree\nfo" is 12 characters on
        // three inclusive display rows (the end column is inclusive: 0..=1).
        runtime.begin_terminal_selection(GridPoint { column: 0, row: 1 });
        runtime.update_terminal_selection(GridPoint { column: 1, row: 3 });
        assert_eq!(runtime.terminal_selection_text(), "two\nthree\nfo");
        assert_eq!(
            runtime.terminal_selection_summary(),
            Some((runtime.terminal_selection_text().chars().count(), 3))
        );
        assert_eq!(runtime.terminal_selection_summary(), Some((12, 3)));
        // A finished drag keeps the same summary.
        runtime.finish_terminal_selection();
        assert_eq!(runtime.terminal_selection_summary(), Some((12, 3)));

        // A plain click clears the selection: the summary disappears again.
        runtime.begin_terminal_selection(GridPoint { column: 1, row: 1 });
        assert_eq!(runtime.terminal_selection_summary(), None);
        runtime.update_terminal_selection(GridPoint { column: 1, row: 1 });
        runtime.finish_terminal_selection();
        assert_eq!(runtime.terminal_selection_summary(), None);

        // Word selection: one row, the word's character count.
        assert!(runtime.select_word_at(GridPoint { column: 2, row: 0 }));
        assert_eq!(runtime.terminal_selection_summary(), Some((3, 1)));
    }

    #[test]
    fn terminal_selection_summary_counts_blank_and_soft_wrapped_rows() {
        // Row 0 "one", row 1 blank, row 2 "three", row 3 "four".
        let mut runtime = runtime_with_output(10, 4, "one\n\nthree\nfour");

        // Selecting row 0 through row 2 includes the blank middle row: the
        // copied text has an empty line, and the row count includes it.
        runtime.begin_terminal_selection(GridPoint { column: 0, row: 0 });
        runtime.update_terminal_selection(GridPoint { column: 2, row: 2 });
        assert_eq!(runtime.terminal_selection_text(), "one\n\nthr");
        assert_eq!(runtime.terminal_selection_summary(), Some((8, 3)));

        // Selecting only the blank row is still a real multi-cell selection:
        // zero characters but one display row.
        runtime.begin_terminal_selection(GridPoint { column: 0, row: 1 });
        runtime.update_terminal_selection(GridPoint { column: 9, row: 1 });
        assert!(runtime.terminal_selection_active());
        assert_eq!(runtime.terminal_selection_text(), "");
        assert_eq!(runtime.terminal_selection_summary(), Some((0, 1)));

        // A single blank cell is not an active selection (same rule as
        // `terminal_selection_active`), so there is no summary.
        runtime.begin_terminal_selection(GridPoint { column: 4, row: 1 });
        runtime.update_terminal_selection(GridPoint { column: 4, row: 1 });
        runtime.finish_terminal_selection();
        assert_eq!(runtime.terminal_selection_summary(), None);

        // Soft-wrapped logical line: triple-click selects all three display
        // rows; the copied text joins them without newlines (25 characters).
        let mut wrapped = runtime_with_output(10, 2, "abcdefghijklmnopqrstuvwxy");
        assert_eq!(wrapped.terminal_grid.scrollback_len(), 1);
        assert!(wrapped.select_line_at(GridPoint { column: 2, row: 2 }));
        assert_eq!(
            wrapped.terminal_selection_text(),
            "abcdefghijklmnopqrstuvwxy"
        );
        assert_eq!(wrapped.terminal_selection_summary(), Some((25, 3)));

        // Select-all includes scrollback + viewport rows.
        let all = wrapped.select_all_terminal();
        assert!(all);
        let rows = wrapped.terminal_grid.total_lines();
        let characters = wrapped.terminal_selection_text().chars().count();
        assert_eq!(
            wrapped.terminal_selection_summary(),
            Some((characters, rows))
        );
    }

    #[test]
    fn viewport_metrics_describe_the_scrolled_window() {
        let mut runtime = runtime_with_output(10, 2, "one\ntwo\nthree\nfour");
        let metrics = runtime.terminal_viewport_metrics();
        assert_eq!(metrics.columns, 10);
        assert_eq!(metrics.rows, 2);
        assert_eq!(metrics.top_absolute_row, 2);
        assert_eq!(metrics.viewport_offset, 0);
        assert!(!runtime.terminal_selection_active());

        runtime.scroll_terminal(1);
        let metrics = runtime.terminal_viewport_metrics();
        assert_eq!(metrics.top_absolute_row, 1);
        assert_eq!(metrics.viewport_offset, 1);
    }

    #[test]
    fn word_selection_uses_absolute_lines() {
        let mut runtime = runtime_with_output(16, 2, "git commit\nsecond line");

        let word = runtime.select_word_at(GridPoint { column: 2, row: 1 });
        assert!(word);
        assert_eq!(runtime.terminal_selection_text(), "second");
        assert!(runtime.terminal_selection_active());
        assert!(!runtime.select_word_at(GridPoint { column: 3, row: 0 }));
        assert!(!runtime.terminal_selection_active());
    }

    #[test]
    fn line_selection_uses_absolute_lines_and_clears_previous_drag_state() {
        let mut runtime = runtime_with_output(16, 2, "git commit\nsecond line\nthird row");
        assert_eq!(runtime.terminal_viewport_metrics().top_absolute_row, 1);

        // Triple-click on the live viewport row (absolute row 2).
        assert!(runtime.select_line_at(GridPoint { column: 4, row: 2 }));
        assert_eq!(runtime.terminal_selection_text(), "third row");
        assert!(runtime.terminal_selection_active());
        // The range covers the full row, including the blank tail.
        let selection = runtime.selection.expect("selection");
        assert_eq!(selection.start, GridPoint { column: 0, row: 2 });
        assert_eq!(selection.end, GridPoint { column: 15, row: 2 });

        // Triple-click on a scrollback row (absolute row 0).
        assert!(runtime.select_line_at(GridPoint { column: 1, row: 0 }));
        assert_eq!(runtime.terminal_selection_text(), "git commit");

        // A finished word/line selection is not left armed as a drag anchor.
        runtime.update_terminal_selection(GridPoint { column: 3, row: 0 });
        assert_eq!(runtime.terminal_selection_text(), "git commit");
        // Out-of-range row clears the selection instead of panicking.
        assert!(!runtime.select_line_at(GridPoint { column: 0, row: 99 }));
        assert!(!runtime.terminal_selection_active());
    }

    #[test]
    fn line_selection_merges_a_wrapped_logical_line_across_scrollback() {
        // 10 columns, 2 rows: 25 chars wrap over three rows. Writing the 21st
        // char scrolls the wrapped head ("abcdefghij") into scrollback;
        // "klmnopqrst" + "uvwxy" stay visible.
        let mut runtime = runtime_with_output(10, 2, "abcdefghijklmnopqrstuvwxy");
        assert_eq!(runtime.terminal_grid.scrollback_len(), 1);
        assert!(runtime.terminal_grid.line_wraps_from_prev(1));
        assert!(runtime.terminal_grid.line_wraps_from_prev(2));

        // Triple-click on the last visible row (absolute row 2) selects the
        // whole logical line: absolute rows 0..=2, not just the visual row.
        assert!(runtime.select_line_at(GridPoint { column: 2, row: 2 }));
        let selection = runtime.selection.expect("selection");
        assert_eq!(selection.start, GridPoint { column: 0, row: 0 });
        assert_eq!(selection.end, GridPoint { column: 9, row: 2 });
        assert!(runtime.terminal_selection_active());
        assert_eq!(
            runtime.terminal_selection_text(),
            "abcdefghijklmnopqrstuvwxy",
            "wrapped rows copy back without inserted newlines"
        );
        // The viewport selection snapshot is clamped to the visible rows: the
        // scrollback head is not painted, the visible wrapped rows 0..=1 are.
        let snapshot = runtime.terminal_render_snapshot().expect("snapshot");
        let viewport = snapshot.selection.expect("viewport selection");
        assert_eq!(viewport.start, GridPoint { column: 0, row: 0 });
        assert_eq!(viewport.end, GridPoint { column: 9, row: 1 });

        // A hard newline keeps the next logical line separate.
        let mut runtime = runtime_with_output(8, 3, "abcdefghij\r\ntail");
        assert!(runtime.select_line_at(GridPoint { column: 1, row: 2 }));
        assert_eq!(runtime.terminal_selection_text(), "tail");
        assert!(runtime.select_line_at(GridPoint { column: 1, row: 1 }));
        assert_eq!(runtime.terminal_selection_text(), "abcdefghij");
    }

    #[test]
    fn plain_click_clears_selection_without_leaving_a_cell_highlight() {
        let mut runtime = runtime_with_output(10, 2, "hello\nworld");
        runtime.begin_terminal_selection(GridPoint { column: 0, row: 0 });
        runtime.update_terminal_selection(GridPoint { column: 4, row: 0 });
        assert!(runtime.terminal_selection_active());
        assert_eq!(runtime.terminal_selection_text(), "hello");

        // Click without leaving the cell: dismiss only — no one-cell flash.
        runtime.begin_terminal_selection(GridPoint { column: 1, row: 1 });
        assert!(!runtime.terminal_selection_active());
        assert!(runtime
            .terminal_render_snapshot()
            .expect("snapshot")
            .selection
            .is_none());
        runtime.update_terminal_selection(GridPoint { column: 1, row: 1 });
        runtime.finish_terminal_selection();
        assert!(!runtime.terminal_selection_active());
        assert!(runtime
            .terminal_render_snapshot()
            .expect("snapshot")
            .selection
            .is_none());
    }

    #[test]
    fn drag_away_and_back_keeps_a_single_cell_selection() {
        let mut runtime = runtime_with_output(10, 1, "hello");
        runtime.begin_terminal_selection(GridPoint { column: 1, row: 0 });
        runtime.update_terminal_selection(GridPoint { column: 2, row: 0 });
        runtime.update_terminal_selection(GridPoint { column: 1, row: 0 });
        runtime.finish_terminal_selection();
        assert!(runtime.terminal_selection_active());
        assert_eq!(runtime.terminal_selection_text(), "e");
    }

    #[test]
    fn configure_terminal_limits_applies_immediately_and_survives_clear() {
        let mut runtime = SessionRuntime::draft(1);
        runtime.configure_terminal_limits(&TerminalProfile {
            scrollback_lines: 2,
            scrollback_max_cells: 100_000,
            ..TerminalProfile::default()
        });

        let mut output = String::new();
        for index in 0..40 {
            output.push_str(&format!("line {index}\r\n"));
        }
        runtime
            .terminal_parser
            .advance(&mut runtime.terminal_grid, output.as_bytes());

        assert_eq!(runtime.terminal_grid.scrollback_len(), 2);
        assert!(runtime
            .terminal_grid
            .line_text_absolute(0)
            .expect("oldest line")
            .starts_with("line "));
        assert!(runtime
            .terminal_grid
            .line_text_absolute(1)
            .expect("newest line")
            .starts_with("line "));

        runtime.clear_visible_terminal();

        assert_eq!(runtime.terminal_grid.scrollback_limits(), (2, 100_000));
        assert_eq!(runtime.terminal_grid.scrollback_len(), 0);

        runtime.resize_shell_pty(96, 24).expect("resize draft grid");

        assert_eq!(runtime.terminal_grid.scrollback_limits(), (2, 100_000));
    }

    #[test]
    fn selection_and_render_snapshot_span_scrollback_after_resize() {
        let mut runtime = runtime_with_output(10, 3, "one\ntwo\nthree\nfour\nfive");
        assert_eq!(runtime.terminal_grid.scrollback_len(), 2);

        runtime.resize_shell_pty(6, 2).expect("resize");

        assert_eq!(runtime.terminal_grid.scrollback_len(), 3);
        assert_eq!(
            runtime.terminal_grid.line_text_absolute(0).as_deref(),
            Some("one")
        );

        runtime.select_all_terminal();
        assert_eq!(
            runtime.terminal_selection_text(),
            "one\ntwo\nthree\nfour\nfive"
        );

        runtime.scroll_terminal(2);
        let snapshot = runtime.terminal_render_snapshot().expect("snapshot");
        assert_eq!(cells_text(&snapshot.lines[0]), "two");
        assert_eq!(cells_text(&snapshot.lines[1]), "three");
    }

    #[test]
    fn render_snapshot_normalizes_mixed_width_scrollback_without_truncating_narrow_rows() {
        let mut runtime = runtime_with_output(4, 2, "hi\na1\na2");
        runtime.resize_shell_pty(12, 2).expect("widen grid");
        runtime.terminal_parser.advance(
            &mut runtime.terminal_grid,
            b"\r\n1234567890AB\r\nnext\r\ntail",
        );
        runtime.resize_shell_pty(6, 2).expect("narrow grid");

        runtime.scroll_terminal(10);
        let snapshot = runtime.terminal_render_snapshot().expect("snapshot");
        assert!(snapshot.lines.iter().all(|line| line.len() == 6));
        assert_eq!(snapshot.lines[0][0].grapheme, "h");
        assert_eq!(cells_text(&snapshot.lines[0]), "hi");

        // Scroll down to where the 12-col scrollback row ("1234567890AB") is visible
        // and confirm every row is normalized to 6 cols with the wide row truncated.
        let mut saw_truncated_wide = false;
        for offset in 0..=runtime.terminal_grid.scrollback_len() {
            runtime.viewport_offset = offset;
            let snap = runtime.terminal_render_snapshot().expect("snapshot");
            assert!(snap.lines.iter().all(|line| line.len() == 6));
            if snap.lines.iter().any(|line| cells_text(line) == "123456") {
                saw_truncated_wide = true;
            }
        }
        assert!(
            saw_truncated_wide,
            "expected 12-col scrollback row truncated to 6 cols"
        );
    }

    #[test]
    fn set_wide_line_mode_wraps_and_unwraps_mixed_width_scrollback() {
        let mut runtime = runtime_with_output(8, 2, "12345678\nAB\nCD");
        runtime.resize_shell_pty(4, 2).expect("narrow grid");
        assert_eq!(runtime.terminal_grid.scrollback_len(), 1);

        runtime.scroll_terminal(5);
        let truncated = runtime.terminal_render_snapshot().expect("truncated");
        assert_eq!(cells_text(&truncated.lines[0]), "1234");
        assert_eq!(truncated.lines[0].len(), 4);

        runtime.set_wide_line_mode(true);
        assert!(runtime.terminal_grid.scrollback_len() >= 2);
        runtime.scroll_terminal(5);
        let wrapped = runtime.terminal_render_snapshot().expect("wrapped");
        assert_eq!(cells_text(&wrapped.lines[0]), "1234");
        assert_eq!(cells_text(&wrapped.lines[1]), "5678");

        runtime.set_wide_line_mode(false);
        assert_eq!(runtime.terminal_grid.scrollback_len(), 1);
        runtime.scroll_terminal(5);
        let restored = runtime.terminal_render_snapshot().expect("restored");
        assert_eq!(cells_text(&restored.lines[0]), "1234");
    }

    #[test]
    fn terminal_dataflow_tracks_io_bytes_and_decays_without_counting_zero_bytes() {
        let mut runtime = SessionRuntime::draft(1);
        assert_eq!(runtime.terminal_dataflow_at(Instant::now()), (false, false));

        let shell = yshell_test_support::TestShellSession::open(&runtime.ssh_config)
            .expect("open test shell");
        runtime.attach_shell_session(Box::new(shell));

        // Initial banner bytes are real output.
        runtime.poll_shell_output().expect("banner");
        assert_eq!(runtime.terminal_dataflow_at(Instant::now()), (false, true));
        let expired = Instant::now() + TERMINAL_ACTIVITY_HOLD + Duration::from_millis(1);
        assert_eq!(runtime.terminal_dataflow_at(expired), (false, false));

        // A zero-byte poll is not output: no new output activity is stamped.
        runtime.poll_shell_output().expect("idle poll");
        assert_eq!(runtime.terminal_dataflow_at(expired), (false, false));

        // A zero-byte input write is not input activity. The test shell still
        // echoes it as output, so only the input direction stays off.
        runtime.write_terminal_input(b"").expect("empty write");
        let (input, output) = runtime.terminal_dataflow_at(Instant::now());
        assert!(!input, "0-byte input must not light the input arrow");
        assert!(output, "the test shell's echo is real output");

        // Non-empty input lights input; the test shell echo lights output.
        runtime.write_terminal_input(b"pwd\n").expect("input");
        assert_eq!(runtime.terminal_dataflow_at(Instant::now()), (true, true));
        let expired = Instant::now() + TERMINAL_ACTIVITY_HOLD + Duration::from_millis(1);
        assert_eq!(runtime.terminal_dataflow_at(expired), (false, false));

        // Pure window helper: one millisecond before the hold is active, the
        // exact boundary is already idle.
        let at = Instant::now();
        assert!(terminal_activity_within_hold(
            Some(at),
            at + TERMINAL_ACTIVITY_HOLD - Duration::from_millis(1)
        ));
        assert!(!terminal_activity_within_hold(
            Some(at),
            at + TERMINAL_ACTIVITY_HOLD
        ));
    }

    fn serial_runtime_for_test(profile: SerialProfile) -> SessionRuntime {
        SessionRuntime::from_serial(
            1,
            "COM_TEST 115200 8N1".to_owned(),
            profile,
            Encoding::Utf8,
            SessionSource::Manual,
        )
    }

    #[test]
    fn serial_runtime_initializes_advanced_state_from_profile_and_syncs_changes() {
        let profile = SerialProfile {
            port: "COM_TEST".to_owned(),
            hex_display: true,
            hex_send_newline: SerialNewline::CrLf,
            ..SerialProfile::default()
        };
        let mut runtime = serial_runtime_for_test(profile);
        assert!(runtime.is_serial());
        assert!(runtime.serial_hex_display());
        assert_eq!(runtime.serial_hex_send_newline(), SerialNewline::CrLf);
        assert!(runtime.serial_advanced_error().is_empty());

        runtime.set_serial_hex_display(false);
        assert!(!runtime.serial_hex_display());
        assert!(
            !runtime
                .serial_config
                .as_ref()
                .expect("serial profile")
                .hex_display
        );

        // Runtime choices stay on the profile so reconnect/save keep them.
        runtime.set_serial_hex_send_newline(SerialNewline::Lf);
        assert_eq!(runtime.serial_hex_send_newline(), SerialNewline::Lf);
        assert_eq!(
            runtime
                .serial_config
                .as_ref()
                .expect("serial profile")
                .hex_send_newline,
            SerialNewline::Lf
        );

        runtime.set_serial_advanced_error("bad hex");
        assert_eq!(runtime.serial_advanced_error(), "bad hex");
        runtime.clear_serial_advanced_error();
        assert!(runtime.serial_advanced_error().is_empty());
    }

    #[test]
    fn serial_hex_log_is_bounded_formats_rx_tx_and_never_touches_the_terminal() {
        let mut runtime = serial_runtime_for_test(SerialProfile::default());
        runtime
            .terminal_parser
            .advance(&mut runtime.terminal_grid, b"hello\r\nworld");
        let grid_before = runtime.visible_text();

        runtime.record_serial_hex(SerialHexDirection::Rx, b"Hello");
        runtime.record_serial_hex(SerialHexDirection::Tx, &[0x00, 0xFF]);
        assert_eq!(runtime.serial_hex_text(), "RX 48 65 6C 6C 6F\nTX 00 FF");
        // The parser/grid only ever saw the ordinary terminal output.
        assert_eq!(runtime.visible_text(), grid_before);

        // A single oversized run keeps its newest bytes; the total stays
        // within both the byte and rendered-line bounds.
        let large = vec![0xAB_u8; SERIAL_HEX_LOG_MAX_BYTES + 1024];
        runtime.record_serial_hex(SerialHexDirection::Rx, &large);
        assert!(runtime.serial_hex_log_bytes() <= SERIAL_HEX_LOG_MAX_BYTES);
        assert!(runtime.serial_hex_log_lines() <= SERIAL_HEX_LOG_MAX_LINES);

        // Many tiny runs drop the oldest whole entries once the caps are hit.
        for index in 0..2000u32 {
            runtime.record_serial_hex(SerialHexDirection::Tx, &[index as u8]);
        }
        assert!(runtime.serial_hex_log_bytes() <= SERIAL_HEX_LOG_MAX_BYTES);
        assert!(runtime.serial_hex_log_lines() <= SERIAL_HEX_LOG_MAX_LINES);
        assert!(!runtime.serial_hex_text().is_empty());

        // Long runs wrap every 16 bytes with an aligned continuation prefix.
        runtime.clear_serial_hex_log();
        runtime.record_serial_hex(SerialHexDirection::Rx, &[0x01; 17]);
        let text = runtime.serial_hex_text();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 2);
        assert!(lines[0].starts_with("RX 01 01"));
        assert!(lines[1].starts_with("   "));

        // Clearing the HEX log leaves the terminal grid/scrollback untouched.
        runtime.clear_serial_hex_log();
        assert!(runtime.serial_hex_text().is_empty());
        assert_eq!(runtime.serial_hex_log_bytes(), 0);
        assert_eq!(runtime.visible_text(), grid_before);

        // Non-serial runtimes never record HEX traffic.
        let mut draft = SessionRuntime::draft(1);
        draft.record_serial_hex(SerialHexDirection::Rx, b"ignored");
        assert!(draft.serial_hex_text().is_empty());
    }

    #[derive(Debug)]
    struct RawRecordingShell {
        raw_writes: Arc<Mutex<Vec<Vec<u8>>>>,
        input_writes: Arc<Mutex<Vec<Vec<u8>>>>,
        fail_raw: bool,
        connected: bool,
    }

    impl ShellSession for RawRecordingShell {
        fn is_connected(&self) -> bool {
            self.connected
        }

        fn poll_output(&mut self) -> yshell_ssh::SshResult<Vec<u8>> {
            Ok(Vec::new())
        }

        fn write_input(&mut self, bytes: &[u8]) -> yshell_ssh::SshResult<()> {
            self.input_writes
                .lock()
                .expect("input writes lock")
                .push(bytes.to_vec());
            Ok(())
        }

        fn write_raw_input(&mut self, bytes: &[u8]) -> yshell_ssh::SshResult<()> {
            if self.fail_raw {
                self.connected = false;
                return Err(yshell_ssh::SshError::new(
                    yshell_ssh::SshErrorKind::Io,
                    "simulated serial write failed",
                ));
            }
            self.raw_writes
                .lock()
                .expect("raw writes lock")
                .push(bytes.to_vec());
            Ok(())
        }

        fn resize_pty(&mut self, _size: yshell_ssh::PtySize) -> yshell_ssh::SshResult<()> {
            Ok(())
        }

        fn disconnect(&mut self) -> yshell_ssh::SshResult<()> {
            self.connected = false;
            Ok(())
        }
    }

    /// Recorded write payloads shared between a test shell and its assertions.
    type RecordedWrites = Arc<Mutex<Vec<Vec<u8>>>>;

    fn raw_recording_runtime(fail_raw: bool) -> (SessionRuntime, RecordedWrites, RecordedWrites) {
        let profile = SerialProfile {
            port: "COM_TEST".to_owned(),
            newline: SerialNewline::Cr,
            local_echo: true,
            ..SerialProfile::default()
        };
        let mut runtime = serial_runtime_for_test(profile);
        let raw_writes: Arc<Mutex<Vec<Vec<u8>>>> = Arc::new(Mutex::new(Vec::new()));
        let input_writes: Arc<Mutex<Vec<Vec<u8>>>> = Arc::new(Mutex::new(Vec::new()));
        let shell = RawRecordingShell {
            raw_writes: raw_writes.clone(),
            input_writes: input_writes.clone(),
            fail_raw,
            connected: true,
        };
        runtime.attach_shell_session(Box::new(shell));
        runtime.set_state(SessionState::Connected);
        (runtime, raw_writes, input_writes)
    }

    #[test]
    fn serial_raw_write_sends_exact_bytes_and_records_tx_once() {
        let (mut runtime, raw_writes, input_writes) = raw_recording_runtime(false);
        // Ordinary-input converter carry-over must stay untouched so the Host
        // mirror remains in sync with the transport.
        runtime.serial_newline_suppress_lf = true;
        let grid_before = runtime.visible_text();
        let payload = b"\r\nA\r";
        runtime
            .write_serial_raw_bytes(payload)
            .expect("raw serial write");
        assert_eq!(
            raw_writes.lock().expect("raw writes lock").as_slice(),
            &[payload.to_vec()]
        );
        assert!(
            input_writes.lock().expect("input writes lock").is_empty(),
            "raw bytes must not fall back to terminal write_input"
        );
        assert_eq!(runtime.serial_hex_text(), "TX 0D 0A 41 0D");
        assert_eq!(runtime.visible_text(), grid_before);
        assert!(
            runtime.serial_newline_suppress_lf,
            "raw writes must not change ordinary newline state"
        );
        assert!(runtime.terminal_dataflow_at(Instant::now()).0);
    }

    #[test]
    fn serial_raw_write_returns_transport_failure_without_tx_or_activity() {
        let (mut runtime, raw_writes, input_writes) = raw_recording_runtime(true);
        runtime.serial_newline_suppress_lf = true;
        let error = runtime
            .write_serial_raw_bytes(b"\r\nA")
            .expect_err("raw write failures must reach the Host");
        assert_eq!(error.kind, yshell_ssh::SshErrorKind::Io);
        assert!(error.message.contains("simulated serial write failed"));
        assert!(raw_writes.lock().expect("raw writes lock").is_empty());
        assert!(input_writes.lock().expect("input writes lock").is_empty());
        assert!(runtime.serial_hex_text().is_empty());
        assert_eq!(runtime.terminal_dataflow_at(Instant::now()), (false, false));
        assert!(runtime.serial_newline_suppress_lf);
        assert_eq!(runtime.shell_is_connected(), Some(false));
    }

    #[test]
    fn serial_raw_write_requires_a_connected_serial_runtime() {
        let mut pending = serial_runtime_for_test(SerialProfile::default());
        let error = pending
            .write_serial_raw_bytes(b"x")
            .expect_err("a pending serial runtime cannot write");
        assert_eq!(error.kind, yshell_ssh::SshErrorKind::Channel);
        assert!(error.message.contains("not connected"));

        let (mut idle, _raw_writes, _input_writes) = raw_recording_runtime(false);
        idle.set_state(SessionState::Idle);
        let error = idle
            .write_serial_raw_bytes(b"x")
            .expect_err("an attached shell still needs a Connected runtime state");
        assert_eq!(error.kind, yshell_ssh::SshErrorKind::Channel);
        assert!(error.message.contains("not connected"));

        let mut draft = SessionRuntime::draft(1);
        let error = draft
            .write_serial_raw_bytes(b"x")
            .expect_err("a non-serial runtime cannot use serial raw writes");
        assert_eq!(error.kind, yshell_ssh::SshErrorKind::Unsupported);
        assert!(error.message.contains("not a serial session"));
    }

    #[derive(Debug)]
    enum PollStep {
        Output(Vec<u8>),
        Error,
    }

    /// Scripted shell: returns queued chunks/errors and exposes an optional
    /// one-shot local echo queue, without ever changing its `connected` flag on
    /// a poll error (proves the Host itself tracks the disconnect).
    #[derive(Debug)]
    struct ScriptedPollShell {
        steps: VecDeque<PollStep>,
        local_echo: Vec<u8>,
        connected: bool,
        poll_calls: Arc<Mutex<usize>>,
    }

    impl ShellSession for ScriptedPollShell {
        fn is_connected(&self) -> bool {
            self.connected
        }

        fn poll_output(&mut self) -> yshell_ssh::SshResult<Vec<u8>> {
            *self.poll_calls.lock().expect("poll call counter") += 1;
            match self.steps.pop_front() {
                Some(PollStep::Output(bytes)) => Ok(bytes),
                Some(PollStep::Error) => {
                    Err(SshError::new(SshErrorKind::Io, "simulated read failure"))
                }
                None => Ok(Vec::new()),
            }
        }

        fn take_local_echo(&mut self) -> Vec<u8> {
            std::mem::take(&mut self.local_echo)
        }

        fn write_input(&mut self, _bytes: &[u8]) -> yshell_ssh::SshResult<()> {
            Ok(())
        }

        fn resize_pty(&mut self, _size: PtySize) -> yshell_ssh::SshResult<()> {
            Ok(())
        }

        fn disconnect(&mut self) -> yshell_ssh::SshResult<()> {
            self.connected = false;
            Ok(())
        }
    }

    /// Always returns one non-empty chunk: continuous output that must be
    /// bounded by the Host poll budget and resumed on the next tick.
    #[derive(Debug)]
    struct ContinuousPollShell {
        chunk: Vec<u8>,
        poll_calls: Arc<Mutex<usize>>,
    }

    impl ShellSession for ContinuousPollShell {
        fn is_connected(&self) -> bool {
            true
        }

        fn poll_output(&mut self) -> yshell_ssh::SshResult<Vec<u8>> {
            *self.poll_calls.lock().expect("poll call counter") += 1;
            Ok(self.chunk.clone())
        }

        fn write_input(&mut self, _bytes: &[u8]) -> yshell_ssh::SshResult<()> {
            Ok(())
        }

        fn resize_pty(&mut self, _size: PtySize) -> yshell_ssh::SshResult<()> {
            Ok(())
        }

        fn disconnect(&mut self) -> yshell_ssh::SshResult<()> {
            Ok(())
        }
    }

    #[test]
    fn poll_error_after_output_keeps_payload_and_reports_disconnect_once() {
        let temp = tempfile::tempdir().expect("tempdir");
        let log_path = temp.path().join("poll-after-error.log");
        let mut runtime = serial_runtime_for_test(SerialProfile::default());
        runtime.set_state(SessionState::Connected);
        runtime
            .start_logging(
                SessionLogOptions::new(log_path.clone()).with_format(TranscriptFormat::Sanitized),
                false,
            )
            .expect("start sanitized logging");
        let calls = Arc::new(Mutex::new(0usize));
        runtime.attach_shell_session(Box::new(ScriptedPollShell {
            steps: VecDeque::from(vec![PollStep::Output(b"abc".to_vec()), PollStep::Error]),
            local_echo: Vec::new(),
            connected: true,
            poll_calls: calls.clone(),
        }));

        let chunks = runtime
            .poll_shell_output()
            .expect("payload collected before the read error must be kept");
        assert_eq!(chunks, vec![b"abc".to_vec()]);
        assert_eq!(
            runtime.visible_text().trim(),
            "abc",
            "the collected payload reaches the grid before the disconnect is handled"
        );
        assert_eq!(runtime.serial_hex_text(), "RX 61 62 63");
        assert_eq!(
            runtime.shell_is_connected(),
            Some(false),
            "a poll error after payload still marks the shell closed for the tab fallback"
        );
        assert_eq!(
            runtime.shell_disconnect_reason().as_deref(),
            Some("Io: simulated read failure")
        );
        assert_eq!(runtime.terminal_dataflow_at(Instant::now()), (false, true));

        runtime.stop_logging().expect("stop logging");
        let log = std::fs::read_to_string(&log_path).expect("read transcript");
        assert_eq!(
            log.matches("output\tabc").count(),
            1,
            "payload must be logged exactly once: {log:?}"
        );

        // The failure is recorded, so later ticks are harmless no-ops: no
        // re-poll, no duplicate RX HEX, no duplicate transcript/render.
        let next = runtime
            .poll_shell_output()
            .expect("next tick after recorded failure");
        assert!(next.is_empty());
        assert_eq!(
            *calls.lock().expect("poll call counter"),
            2,
            "the loop stops at the error and never polls the dead shell again"
        );
        assert_eq!(runtime.serial_hex_log_bytes(), 3);
        assert_eq!(runtime.serial_hex_text(), "RX 61 62 63");
        assert_eq!(runtime.visible_text().trim(), "abc");
    }

    #[test]
    fn local_echo_is_displayed_without_rx_hex_transcript_or_output_activity() {
        let temp = tempfile::tempdir().expect("tempdir");
        let log_path = temp.path().join("local-echo.log");
        let mut runtime = serial_runtime_for_test(SerialProfile {
            port: "COM_TEST".to_owned(),
            local_echo: true,
            ..SerialProfile::default()
        });
        runtime.set_state(SessionState::Connected);
        runtime
            .start_logging(
                SessionLogOptions::new(log_path.clone()).with_format(TranscriptFormat::Sanitized),
                false,
            )
            .expect("start sanitized logging");
        let calls = Arc::new(Mutex::new(0usize));
        runtime.attach_shell_session(Box::new(ScriptedPollShell {
            steps: VecDeque::from(vec![PollStep::Output(b"real".to_vec())]),
            local_echo: b"local".to_vec(),
            connected: true,
            poll_calls: calls.clone(),
        }));
        runtime.reset_terminal_activity_for_testing();

        let chunks = runtime.poll_shell_output().expect("poll output");
        assert_eq!(
            chunks,
            vec![b"real".to_vec()],
            "only real received output is returned; local echo is display-only"
        );
        assert_eq!(
            runtime.visible_text().trim(),
            "localreal",
            "local echo renders first, before newly received output"
        );
        assert_eq!(
            runtime.serial_hex_text(),
            "RX 72 65 61 6C",
            "local echo must not enter the RX HEX log"
        );
        let (input, output) = runtime.terminal_dataflow_at(Instant::now());
        assert!(!input, "local echo is not input activity");
        assert!(output, "the real received chunk lights output activity");

        runtime.stop_logging().expect("stop logging");
        let log = std::fs::read_to_string(&log_path).expect("read transcript");
        assert!(log.contains("output\treal"), "{log:?}");
        assert!(
            !log.contains("local"),
            "local echo must not become transcript Output: {log:?}"
        );
    }

    #[test]
    fn local_echo_only_poll_updates_the_grid_without_activity_or_rx() {
        let mut runtime = serial_runtime_for_test(SerialProfile::default());
        runtime.set_state(SessionState::Connected);
        let calls = Arc::new(Mutex::new(0usize));
        runtime.attach_shell_session(Box::new(ScriptedPollShell {
            steps: VecDeque::new(),
            local_echo: b"typed".to_vec(),
            connected: true,
            poll_calls: calls.clone(),
        }));
        runtime.reset_terminal_activity_for_testing();
        let frame_before = runtime.frame_id();

        let chunks = runtime.poll_shell_output().expect("echo-only poll");
        assert!(chunks.is_empty(), "no real output was received");
        assert!(runtime.frame_id() > frame_before, "the echo must repaint");
        assert_eq!(runtime.visible_text().trim(), "typed");
        assert!(runtime.serial_hex_text().is_empty());
        assert_eq!(
            runtime.terminal_dataflow_at(Instant::now()),
            (false, false),
            "display-only local echo lights neither dataflow direction"
        );

        // The echo tail was consumed; the next idle poll does not duplicate it.
        let next = runtime.poll_shell_output().expect("idle poll");
        assert!(next.is_empty());
        assert_eq!(runtime.visible_text().trim(), "typed");
    }

    #[test]
    fn poll_shell_output_bounds_continuous_output_by_chunks_and_bytes() {
        // Chunk budget: one-byte chunks stop at MAX_SHELL_POLL_CHUNKS.
        let mut runtime = serial_runtime_for_test(SerialProfile::default());
        runtime.set_state(SessionState::Connected);
        let calls = Arc::new(Mutex::new(0usize));
        runtime.attach_shell_session(Box::new(ContinuousPollShell {
            chunk: vec![b'x'],
            poll_calls: calls.clone(),
        }));
        let first = runtime.poll_shell_output().expect("bounded poll");
        assert_eq!(first.len(), MAX_SHELL_POLL_CHUNKS);
        assert_eq!(
            *calls.lock().expect("poll call counter"),
            MAX_SHELL_POLL_CHUNKS
        );
        let second = runtime
            .poll_shell_output()
            .expect("the next tick resumes remaining output");
        assert_eq!(second.len(), MAX_SHELL_POLL_CHUNKS);
        assert_eq!(
            *calls.lock().expect("poll call counter"),
            MAX_SHELL_POLL_CHUNKS * 2,
            "remaining output stays queued for subsequent ticks"
        );

        // Byte budget: large chunks stop once MAX_SHELL_POLL_BYTES is reached.
        let mut wide = serial_runtime_for_test(SerialProfile::default());
        wide.set_state(SessionState::Connected);
        let calls = Arc::new(Mutex::new(0usize));
        let chunk_bytes = 64 * 1024;
        wide.attach_shell_session(Box::new(ContinuousPollShell {
            chunk: vec![b'y'; chunk_bytes],
            poll_calls: calls.clone(),
        }));
        let first = wide.poll_shell_output().expect("bounded by bytes");
        assert_eq!(first.len(), MAX_SHELL_POLL_BYTES / chunk_bytes);
        assert!(first.iter().map(Vec::len).sum::<usize>() <= MAX_SHELL_POLL_BYTES);
        assert_eq!(*calls.lock().expect("poll call counter"), first.len());
    }

    #[test]
    fn sanitized_transcript_logs_decoded_gbk_output_without_lossy_bytes() {
        let temp = tempfile::tempdir().expect("tempdir");
        let log_path = temp.path().join("gbk-output.log");
        let mut runtime = SessionRuntime::draft(1);
        runtime.set_encoding(Encoding::Gbk);
        let mut shell =
            yshell_test_support::TestShellSession::open(&runtime.ssh_config).expect("test shell");
        shell.clear_pending_output();
        // GBK bytes for "中文\r\n".
        shell.push_pending_output(vec![0xD6_u8, 0xD0, 0xCE, 0xC4, b'\r', b'\n']);
        runtime.attach_shell_session(Box::new(shell));
        runtime.set_state(SessionState::Connected);
        runtime
            .start_logging(
                SessionLogOptions::new(log_path.clone()).with_format(TranscriptFormat::Sanitized),
                false,
            )
            .expect("start sanitized logging");
        runtime.poll_shell_output().expect("poll output");
        runtime.stop_logging().expect("stop logging");

        let log = std::fs::read_to_string(&log_path).expect("sanitized log is UTF-8 text");
        assert!(log.contains("output\t中文"), "{log:?}");
        assert!(
            !log.contains('\u{fffd}'),
            "lossy decode leaked into transcript: {log:?}"
        );
    }

    #[test]
    fn transcript_input_uses_decoded_unicode_for_sanitized_and_raw_bytes_for_raw() {
        let temp = tempfile::tempdir().expect("tempdir");
        let sanitized_path = temp.path().join("gbk-input-sanitized.log");
        // GBK bytes for "中文\n".
        let gbk_text = [0xD6_u8, 0xD0, 0xCE, 0xC4, b'\n'];
        let (mut runtime, _raw_writes, input_writes) = raw_recording_runtime(false);
        runtime.set_encoding(Encoding::Gbk);
        runtime
            .start_logging(
                SessionLogOptions::new(sanitized_path.clone())
                    .with_format(TranscriptFormat::Sanitized),
                true,
            )
            .expect("start sanitized logging");
        runtime
            .write_terminal_input(&gbk_text)
            .expect("write GBK input");
        runtime.stop_logging().expect("stop sanitized logging");

        let log = std::fs::read_to_string(&sanitized_path).expect("sanitized log is UTF-8 text");
        assert!(log.contains("input\t中文"), "{log:?}");
        assert!(
            !log.contains('\u{fffd}'),
            "lossy decode leaked into transcript: {log:?}"
        );
        assert_eq!(
            input_writes.lock().expect("input writes lock").as_slice(),
            &[gbk_text.to_vec()],
            "the transport must receive the already-encoded GBK bytes"
        );

        let raw_path = temp.path().join("gbk-input-raw.log");
        let raw_request =
            SessionLogOptions::new(raw_path.clone()).with_format(TranscriptFormat::Raw);
        runtime
            .start_logging(raw_request, true)
            .expect("start raw logging");
        runtime
            .write_terminal_input(&gbk_text)
            .expect("write raw-logged input");
        runtime.stop_logging().expect("stop raw logging");

        let raw_log = std::fs::read(&raw_path).expect("read raw log");
        assert!(
            raw_log
                .windows(gbk_text.len())
                .any(|window| window == gbk_text.as_slice()),
            "raw transcript must keep the original GBK bytes: {raw_log:?}"
        );
    }

    #[derive(Debug)]
    struct NoticeProbeShell {
        connected: bool,
        output: VecDeque<Vec<u8>>,
        writes: Arc<Mutex<Vec<Vec<u8>>>>,
    }

    impl NoticeProbeShell {
        fn new(connected: bool, output: &[&str]) -> (Self, RecordedWrites) {
            let writes: RecordedWrites = Arc::new(Mutex::new(Vec::new()));
            (
                Self {
                    connected,
                    output: output
                        .iter()
                        .map(|chunk| chunk.as_bytes().to_vec())
                        .collect(),
                    writes: writes.clone(),
                },
                writes,
            )
        }
    }

    impl ShellSession for NoticeProbeShell {
        fn is_connected(&self) -> bool {
            self.connected
        }

        fn poll_output(&mut self) -> yshell_ssh::SshResult<Vec<u8>> {
            Ok(self.output.pop_front().unwrap_or_default())
        }

        fn write_input(&mut self, bytes: &[u8]) -> yshell_ssh::SshResult<()> {
            self.writes
                .lock()
                .expect("notice probe writes lock")
                .push(bytes.to_vec());
            Ok(())
        }

        fn resize_pty(&mut self, _size: PtySize) -> yshell_ssh::SshResult<()> {
            Ok(())
        }

        fn disconnect(&mut self) -> yshell_ssh::SshResult<()> {
            self.connected = false;
            Ok(())
        }
    }

    fn notice_count(text: &str, line: &str) -> usize {
        text.lines().filter(|candidate| *candidate == line).count()
    }

    #[test]
    fn connection_notices_are_local_once_and_precede_remote_output_without_transcript_or_hex() {
        let temp = tempfile::tempdir().expect("tempdir");
        let log_path = temp.path().join("connection-notices.log");
        let profile = SerialProfile {
            port: "COM3".to_owned(),
            baud_rate: 115_200,
            data_bits: 8,
            parity: yshell_config::SerialParity::None,
            stop_bits: yshell_config::SerialStopBits::One,
            ..SerialProfile::default()
        };
        let mut runtime = serial_runtime_for_test(profile);
        runtime.resize_shell_pty(100, 30).expect("seed grid");
        let (shell, writes) = NoticeProbeShell::new(true, &["banner\r\n"]);
        runtime.attach_shell_session(Box::new(shell));
        runtime.set_state(SessionState::Connected);
        runtime
            .start_logging(
                SessionLogOptions::new(log_path.clone()).with_format(TranscriptFormat::Sanitized),
                false,
            )
            .expect("start sanitized logging");

        assert!(runtime.begin_connection_notice());
        assert!(
            !runtime.begin_connection_notice(),
            "Connecting must appear once per attempt"
        );
        assert!(runtime.queue_connection_established_notice());
        assert!(!runtime.queue_connection_established_notice());
        runtime.poll_shell_output().expect("poll banner");
        runtime.stop_logging().expect("stop logging");

        let connecting = "Connecting to COM3 115200 8N1...";
        let established = "Connection established.";
        let hint = "To escape to local shell, press 'Ctrl+Alt+]'.";
        let text = runtime.visible_text();
        assert_eq!(notice_count(&text, connecting), 1, "{text}");
        assert_eq!(notice_count(&text, established), 1, "{text}");
        assert_eq!(notice_count(&text, hint), 1, "{text}");
        let connecting_at = text.find(connecting).expect("connecting line");
        let established_at = text.find(established).expect("established line");
        let hint_at = text.find(hint).expect("hint line");
        let banner_at = text.find("banner").expect("remote banner");
        assert!(connecting_at < established_at, "{text}");
        assert!(established_at < hint_at, "{text}");
        assert!(hint_at < banner_at, "{text}");
        assert!(
            writes.lock().expect("writes lock").is_empty(),
            "notices must never be sent to the remote shell"
        );

        // Repeated ticks / retries of the same runtime stay silent.
        assert!(!runtime.begin_connection_notice());
        assert!(!runtime.queue_connection_established_notice());
        runtime.poll_shell_output().expect("idle poll");
        let text = runtime.visible_text();
        assert_eq!(notice_count(&text, connecting), 1, "{text}");
        assert_eq!(notice_count(&text, established), 1, "{text}");
        assert_eq!(notice_count(&text, hint), 1, "{text}");

        let log = std::fs::read_to_string(&log_path).expect("read transcript");
        assert!(!log.contains("Connecting to"), "{log:?}");
        assert!(!log.contains("Connection established"), "{log:?}");
        assert!(!log.contains("Ctrl+Alt+]"), "{log:?}");
        assert!(
            log.contains("banner"),
            "remote output is still logged: {log:?}"
        );
        assert_eq!(
            runtime.serial_hex_text(),
            "RX 62 61 6E 6E 65 72 0D 0A",
            "notices must not enter the serial RX HEX log"
        );
    }

    #[test]
    fn connection_notice_targets_format_ssh_telnet_and_serial_and_skip_sftp() {
        let target = QuickConnectTarget {
            username: Some("alice".to_owned()),
            host: "10.0.0.8".to_owned(),
            port: 22,
        };
        let mut ssh = SessionRuntime::from_quick_connect(target.clone(), 1);
        assert!(ssh.begin_connection_notice());
        let text = ssh.visible_text();
        assert!(text.contains("Connecting to 10.0.0.8:22..."), "{text}");
        assert!(!text.contains("alice"), "no username prefix: {text}");

        let mut telnet = SessionRuntime::from_telnet(
            2,
            "10.0.0.9:23".to_owned(),
            "10.0.0.9".to_owned(),
            23,
            TelnetLocalEcho::Auto,
            Encoding::Utf8,
            SessionSource::Manual,
        );
        assert!(telnet.begin_connection_notice());
        assert!(telnet
            .visible_text()
            .contains("Connecting to 10.0.0.9:23..."));

        let profile = SerialProfile {
            port: "COM3".to_owned(),
            baud_rate: 115_200,
            data_bits: 8,
            parity: yshell_config::SerialParity::None,
            stop_bits: yshell_config::SerialStopBits::One,
            ..SerialProfile::default()
        };
        let mut serial = SessionRuntime::from_serial(
            3,
            "COM3".to_owned(),
            profile,
            Encoding::Utf8,
            SessionSource::Manual,
        );
        assert!(serial.begin_connection_notice());
        assert!(serial
            .visible_text()
            .contains("Connecting to COM3 115200 8N1..."));

        let mut sftp = SessionRuntime::from_quick_connect(target, 4);
        sftp.set_view_mode(SessionViewMode::Sftp);
        assert!(!sftp.begin_connection_notice());
        assert!(!sftp.connection_notice_connecting_shown());
        assert!(sftp.visible_text().is_empty());
    }

    #[test]
    fn connection_notices_retry_once_and_a_new_attempt_appends_again_after_carried_screen() {
        let target = QuickConnectTarget {
            username: Some("alice".to_owned()),
            host: "example.com".to_owned(),
            port: 22,
        };
        let mut first = SessionRuntime::from_quick_connect(target.clone(), 1);
        first.resize_shell_pty(100, 30).expect("seed grid");
        let (shell, _writes) = NoticeProbeShell::new(true, &["motd-one\r\n"]);
        first.attach_shell_session(Box::new(shell));
        assert!(first.begin_connection_notice());
        assert!(first.queue_connection_established_notice());
        first.poll_shell_output().expect("first banner");
        assert!(first.connection_notice_established_shown());

        // Prompt retry on the same runtime (host-key/auth retry): parser is
        // reset and a new shell attaches, but it is the same attempt.
        first.keep_terminal_screen_for_reattach("same attempt retry");
        let (retry_shell, _writes) = NoticeProbeShell::new(true, &["retry-output\r\n"]);
        first.attach_shell_session(Box::new(retry_shell));
        assert!(!first.begin_connection_notice());
        assert!(!first.queue_connection_established_notice());
        first.poll_shell_output().expect("retry output");
        let first_text = first.visible_text();
        assert_eq!(
            notice_count(&first_text, "Connecting to example.com:22..."),
            1,
            "{first_text}"
        );
        assert_eq!(
            notice_count(&first_text, "Connection established."),
            1,
            "{first_text}"
        );
        assert!(first_text.contains("retry-output"), "{first_text}");
        assert!(
            first_text
                .find("Connection established.")
                .expect("established")
                < first_text.find("retry-output").expect("retry output"),
            "retry output follows the single success notice: {first_text}"
        );

        // New attempt (reconnect/new tab) carries the old screen and appends
        // its own Connecting/established notices exactly once, in order.
        let screen = first.snapshot_terminal_screen_for_rebind();
        let mut second = SessionRuntime::from_quick_connect(target, 2);
        second.resize_shell_pty(100, 30).expect("seed grid");
        second.restore_terminal_screen(screen);
        let (shell2, _writes) = NoticeProbeShell::new(true, &["motd-two\r\n"]);
        second.attach_shell_session(Box::new(shell2));
        assert!(second.begin_connection_notice());
        assert!(second.queue_connection_established_notice());
        second.poll_shell_output().expect("second banner");
        let text = second.visible_text();
        assert_eq!(
            notice_count(&text, "Connecting to example.com:22..."),
            2,
            "{text}"
        );
        assert_eq!(notice_count(&text, "Connection established."), 2, "{text}");
        assert_eq!(
            notice_count(&text, "To escape to local shell, press 'Ctrl+Alt+]'."),
            2,
            "{text}"
        );
        let old_tail = text.find("retry-output").expect("old tail kept");
        let new_connecting = text
            .rfind("Connecting to example.com:22...")
            .expect("new connecting");
        let new_established = text
            .rfind("Connection established.")
            .expect("new established");
        let new_motd = text.find("motd-two").expect("new banner");
        assert!(old_tail < new_connecting, "{text}");
        assert!(new_connecting < new_established, "{text}");
        assert!(new_established < new_motd, "{text}");
    }

    #[test]
    fn failed_or_cancelled_attempt_keeps_only_connecting_on_fallback_screen() {
        let target = QuickConnectTarget {
            username: Some("alice".to_owned()),
            host: "example.com".to_owned(),
            port: 22,
        };
        let mut attempt = SessionRuntime::from_quick_connect(target.clone(), 1);
        attempt.resize_shell_pty(100, 30).expect("seed grid");
        assert!(attempt.begin_connection_notice());
        // No queue/established: auth failed or the user cancelled.
        assert!(!attempt.connection_notice_established_shown());
        let screen = attempt.snapshot_terminal_screen_for_rebind();
        let (local_shell, _writes) = NoticeProbeShell::new(true, &[]);
        let mut fallback = SessionRuntime::from_local(1, "pwsh".to_owned(), Box::new(local_shell));
        fallback.resize_shell_pty(100, 30).expect("fallback grid");
        fallback.restore_terminal_screen(screen);
        let text = fallback.visible_text();
        assert!(
            text.lines()
                .any(|line| line == "Connecting to example.com:22..."),
            "failed attempt keeps only Connecting: {text}"
        );
        assert!(!text.contains("Connection established."), "{text}");
        assert!(!text.contains("Ctrl+Alt+]"), "{text}");

        // Even a queued success notice is dropped if the shell is already dead.
        let mut dead = SessionRuntime::from_quick_connect(target, 2);
        dead.resize_shell_pty(100, 30).expect("seed dead grid");
        let (dead_shell, _writes) = NoticeProbeShell::new(false, &[]);
        dead.attach_shell_session(Box::new(dead_shell));
        assert!(dead.begin_connection_notice());
        assert!(dead.queue_connection_established_notice());
        dead.poll_shell_output().expect("dead shell poll");
        assert!(!dead.connection_notice_established_shown());
        assert!(!dead.visible_text().contains("Connection established."));
    }
}
