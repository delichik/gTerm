//! MCP Streamable HTTP / SSE transport and Host IPC protocol for gTerm.
//!
//! When MCP is enabled in Settings, `gterm-mcp-daemon` serves standard MCP over
//! HTTP/1.1 (`POST /mcp` Streamable HTTP and `GET /sse` + `POST /messages`
//! legacy SSE) and forwards tool calls into the running Host process.

mod http;
mod protocol;

pub use http::{handle_http_connection, tool_descriptors, McpHttpState};
pub use protocol::{
    mcp_host_config_snippet, ConnectedSessionInfo, IpcErrorBody, IpcRequest, IpcResponse,
    IpcResult, OutputMode, SavedSessionInfo, MCP_BOUNDARIES_TEXT, METHOD_CONNECT_SAVED,
    METHOD_DISCONNECT_SESSION, METHOD_DUPLICATE_SESSION, METHOD_GET_MCP_INFO, METHOD_GET_SESSION,
    METHOD_LIST_CONNECTED, METHOD_LIST_SAVED, METHOD_LIST_SESSIONS, METHOD_RECONNECT_SESSION,
    METHOD_RELEASE_CONTROL, METHOD_REQUEST_CONTROL, METHOD_SESSION_INPUT, METHOD_SESSION_OUTPUT,
    METHOD_SESSION_SCREENSHOT, METHOD_SESSION_SCROLL, METHOD_SESSION_SEND_KEY,
    METHOD_SESSION_STATUS, METHOD_SFTP_DOWNLOAD, METHOD_SFTP_UPLOAD,
};
