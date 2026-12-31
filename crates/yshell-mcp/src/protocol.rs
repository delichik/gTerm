//! Line-delimited JSON IPC between `yshell --mcp` and the GUI process.

use serde::{Deserialize, Serialize};

pub const METHOD_GET_MCP_INFO: &str = "get_mcp_info";
pub const METHOD_LIST_SAVED: &str = "list_saved_sessions";
pub const METHOD_LIST_CONNECTED: &str = "list_connected_sessions";
pub const METHOD_LIST_SESSIONS: &str = "list_sessions";
pub const METHOD_GET_SESSION: &str = "get_session";
pub const METHOD_REQUEST_CONTROL: &str = "request_control";
pub const METHOD_RELEASE_CONTROL: &str = "release_control";
pub const METHOD_RECONNECT_SESSION: &str = "reconnect_session";
pub const METHOD_SESSION_INPUT: &str = "session_input";
pub const METHOD_SESSION_OUTPUT: &str = "session_output";
pub const METHOD_SESSION_SEND_KEY: &str = "session_send_key";
pub const METHOD_SESSION_STATUS: &str = "session_status";
pub const METHOD_SESSION_SCROLL: &str = "session_scroll";
pub const METHOD_SESSION_SCREENSHOT: &str = "session_screenshot";
pub const METHOD_CONNECT_SAVED: &str = "connect_saved";
pub const METHOD_DISCONNECT_SESSION: &str = "disconnect_session";
pub const METHOD_DUPLICATE_SESSION: &str = "duplicate_session";
pub const METHOD_SFTP_UPLOAD: &str = "sftp_upload";
pub const METHOD_SFTP_DOWNLOAD: &str = "sftp_download";

/// Product boundaries shown in Settings and returned by `get_mcp_info`.
pub const MCP_BOUNDARIES_TEXT: &str = "Can: list saved profiles and open terminal tabs; request control of one session at a time, and in the same conversation call request_control again for the same session within the server-configured approval TTL to skip the manual dialog even after release_control (release_control does not delete the temporary session approval); request control for a disconnected tab that already has a valid approval and then reconnect it; create a saved session or duplicate a tab, which first asks for a session-scoped authorization for the new session (with no window open, creating one opens a window) and, on Allow, automatically gives the requesting agent control of the new session; after you approve control, interact with connected terminals like a person with simulated keys (type literal text character by character with session_input, then press keys such as enter, tab, arrows, or Ctrl+C with session_send_key), inspect terminal status/scrollback/screenshots, upload and download files over SFTP on connected SSH tabs, disconnect or duplicate tabs.\nCannot: control a session without calling request_control; use one session's approval to control another session; fill passwords or accept host keys for the user (do that in the gTerm GUI); type into a session that is still connecting or blocked by a password/host-key prompt; have session_input press Enter, run, or wait for a command (use session_send_key for keys); control tunnels or transfer files on local/telnet/serial tabs; run without the GUI; let multiple clients hold active control at the same time.";

/// Host-facing HTTP MCP client config snippet (any MCP client) for the
/// endpoint actually configured in Settings.
///
/// `host` is the configured listen address (`127.0.0.1` for Local, `0.0.0.0`
/// for LAN, mirroring `McpListenMode::bind_host`) and `port` the configured
/// `mcp_port`. The snippet only advertises the Streamable HTTP endpoint
/// `http://{host}:{port}/mcp`; the legacy SSE transport is served on the same
/// host:port at `/sse`, so it follows the same values. This is display/client
/// configuration only: it never binds, enables, or changes the listener.
#[must_use]
pub fn mcp_host_config_snippet(host: &str, port: u16) -> String {
    let config = serde_json::json!({
        "mcpServers": {
            "gterm": {
                "url": format!("http://{host}:{port}/mcp")
            }
        }
    });
    serde_json::to_string_pretty(&config).unwrap_or_default()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IpcRequest {
    pub id: u64,
    pub method: String,
    #[serde(default)]
    pub params: serde_json::Value,
    /// Shared secret from the endpoint file; required on every request.
    pub token: String,
    /// Opaque id for this MCP bridge process (used for lock ownership).
    pub client_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IpcResponse {
    pub id: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<IpcResult>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<IpcErrorBody>,
}

impl IpcResponse {
    #[must_use]
    pub fn ok(id: u64, result: IpcResult) -> Self {
        Self {
            id,
            result: Some(result),
            error: None,
        }
    }

    #[must_use]
    pub fn err(id: u64, code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            id,
            result: None,
            error: Some(IpcErrorBody {
                code: code.into(),
                message: message.into(),
                state: None,
                blocker: None,
                tab_id: None,
            }),
        }
    }

    #[must_use]
    pub fn err_body(id: u64, error: IpcErrorBody) -> Self {
        Self {
            id,
            result: None,
            error: Some(error),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum IpcResult {
    Ok,
    McpInfo {
        enabled: bool,
        status: String,
        control: String,
        boundaries: String,
        host_config: String,
    },
    SavedSessions {
        sessions: Vec<SavedSessionInfo>,
    },
    ConnectedSessions {
        sessions: Vec<ConnectedSessionInfo>,
    },
    SessionInfo {
        session: ConnectedSessionInfo,
    },
    /// Control granted; ownership is the bridge `client_id`, not a separate token.
    ControlGranted,
    SessionOutput {
        text: String,
        mode: String,
    },
    TabOpened {
        tab_id: String,
        session_id: Option<String>,
        state: String,
        blocker: String,
    },
    SessionScroll {
        tab_id: String,
        top_line: usize,
        viewport_offset: usize,
        scrollback_lines: usize,
        total_lines: usize,
        rows: u16,
    },
    SessionScreenshotText {
        tab_id: String,
        format: String,
        text: String,
        columns: u16,
        rows: u16,
        cursor_column: u16,
        cursor_row: u16,
        cursor_visible: bool,
        #[serde(default)]
        cursor_in_viewport: bool,
        alternate_screen: bool,
    },
    SessionScreenshotImage {
        tab_id: String,
        mime_type: String,
        data_base64: String,
        width: u32,
        height: u32,
        columns: u16,
        rows: u16,
        cursor_column: u16,
        cursor_row: u16,
        cursor_visible: bool,
        #[serde(default)]
        cursor_in_viewport: bool,
        alternate_screen: bool,
    },
    SftpTransfer {
        tab_id: String,
        direction: String,
        transfer_id: String,
        status: String,
        local_path: String,
        remote_path: String,
        overwrite: bool,
        policy: String,
        completed: bool,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IpcErrorBody {
    pub code: String,
    pub message: String,
    /// Authoritative Host connection state for `not_connected` /
    /// `unsupported_session` errors.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
    /// Connection blocker (`password`, `host_key`, `connecting`, `local`, ...).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blocker: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tab_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SavedSessionInfo {
    pub id: String,
    pub name: String,
    pub host: String,
    pub port: u16,
    pub username: String,
    pub folder: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConnectedSessionInfo {
    pub tab_id: String,
    pub session_id: String,
    pub title: String,
    pub state: String,
    pub connected: bool,
    pub kind: String,
    /// `none` | `password` | `host_key` | `connecting` | `disconnected` | `failed`
    pub blocker: String,
    #[serde(default)]
    pub columns: u16,
    #[serde(default)]
    pub rows: u16,
    #[serde(default)]
    pub cursor_column: u16,
    #[serde(default)]
    pub cursor_row: u16,
    #[serde(default)]
    pub cursor_visible: bool,
    #[serde(default)]
    pub cursor_in_viewport: bool,
    #[serde(default)]
    pub top_line: usize,
    #[serde(default)]
    pub viewport_offset: usize,
    #[serde(default)]
    pub scrollback_lines: usize,
    #[serde(default)]
    pub total_lines: usize,
    #[serde(default)]
    pub alternate_screen: bool,
    #[serde(default)]
    pub application_cursor: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OutputMode {
    SinceInput,
    LastLine,
    LastN,
    Visible,
    Viewport,
}

impl OutputMode {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "since_input" => Some(Self::SinceInput),
            "last_line" => Some(Self::LastLine),
            "last_n" => Some(Self::LastN),
            "visible" => Some(Self::Visible),
            "viewport" => Some(Self::Viewport),
            _ => None,
        }
    }

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::SinceInput => "since_input",
            Self::LastLine => "last_line",
            Self::LastN => "last_n",
            Self::Visible => "visible",
            Self::Viewport => "viewport",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_config_snippet_default_shape_and_local_url() {
        let snippet = mcp_host_config_snippet("127.0.0.1", 18765);
        // Same pretty-printed shape the Settings block historically showed.
        assert_eq!(
            snippet,
            "{\n  \"mcpServers\": {\n    \"gterm\": {\n      \"url\": \"http://127.0.0.1:18765/mcp\"\n    }\n  }\n}"
        );
        let parsed: serde_json::Value =
            serde_json::from_str(&snippet).expect("snippet is valid JSON");
        assert_eq!(
            parsed["mcpServers"]["gterm"]["url"],
            "http://127.0.0.1:18765/mcp"
        );
    }

    #[test]
    fn host_config_snippet_tracks_configured_port_and_lan_bind_host() {
        let local: serde_json::Value =
            serde_json::from_str(&mcp_host_config_snippet("127.0.0.1", 20123))
                .expect("local snippet is valid JSON");
        assert_eq!(
            local["mcpServers"]["gterm"]["url"],
            "http://127.0.0.1:20123/mcp"
        );

        let lan = mcp_host_config_snippet("0.0.0.0", 20124);
        assert!(lan.contains("http://0.0.0.0:20124/mcp"));
        assert!(!lan.contains("18765"));
        let parsed: serde_json::Value =
            serde_json::from_str(&lan).expect("LAN snippet is valid JSON");
        assert_eq!(
            parsed["mcpServers"]["gterm"]["url"],
            "http://0.0.0.0:20124/mcp"
        );
    }
}
