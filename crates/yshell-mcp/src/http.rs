//! Standard MCP HTTP transport server (Streamable HTTP `/mcp` + Legacy HTTP/SSE `/sse`).
//!
//! Exposes gTerm's MCP tools over HTTP/1.1 without extra runtime dependencies:
//! - Streamable HTTP (MCP 2025-03-26): `POST /mcp`, `GET /mcp`, `DELETE /mcp`
//! - Legacy HTTP+SSE (MCP 2024-11-05): `GET /sse`, `POST /messages?sessionId=<id>`
//! - Optional API key authentication (`Authorization: Bearer <key>`, `X-API-Key`, or `?api_key=`)

use std::collections::HashMap;
use std::io::{self, BufRead, BufReader, Write};
use std::net::TcpStream;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};

use crate::protocol::{
    IpcRequest, IpcResponse, IpcResult, OutputMode, MCP_BOUNDARIES_TEXT, METHOD_CONNECT_SAVED,
    METHOD_DISCONNECT_SESSION, METHOD_DUPLICATE_SESSION, METHOD_GET_MCP_INFO, METHOD_GET_SESSION,
    METHOD_LIST_SAVED, METHOD_LIST_SESSIONS, METHOD_RECONNECT_SESSION, METHOD_RELEASE_CONTROL,
    METHOD_REQUEST_CONTROL, METHOD_SESSION_INPUT, METHOD_SESSION_OUTPUT, METHOD_SESSION_SCREENSHOT,
    METHOD_SESSION_SCROLL, METHOD_SESSION_SEND_KEY, METHOD_SESSION_STATUS, METHOD_SFTP_DOWNLOAD,
    METHOD_SFTP_UPLOAD,
};

const MAX_HEADER_LINES: usize = 128;
const MAX_BODY_BYTES: usize = 4 * 1024 * 1024;
const SSE_POLL_INTERVAL: Duration = Duration::from_millis(200);
const SSE_KEEPALIVE_INTERVAL: Duration = Duration::from_secs(15);
const MAX_CLIENT_IDENTITY_NAME_CHARS: usize = 80;
const MAX_CLIENT_ICON_KEY_BYTES: usize = 64;
const MAX_CLIENT_ICON_DATA_URI_BYTES: usize = 256 * 1024;

type RequestHandler = Arc<dyn Fn(IpcRequest) -> IpcResponse + Send + Sync>;
type DisconnectHandler = Arc<dyn Fn(String) + Send + Sync>;

/// Identity advertised by an MCP client in `initialize.clientInfo`.
#[derive(Debug, Clone, Default)]
struct ClientIdentity {
    agent_name: Option<String>,
    agent_icon: Option<String>,
}

/// Shared state across HTTP/SSE connections handled by the MCP daemon.
#[derive(Clone)]
pub struct McpHttpState {
    internal_token: String,
    api_key: String,
    next_id: Arc<AtomicU64>,
    next_session: Arc<AtomicU64>,
    sse_sessions: Arc<Mutex<HashMap<String, mpsc::Sender<String>>>>,
    clients: Arc<Mutex<HashMap<String, ClientIdentity>>>,
    on_request: RequestHandler,
    on_disconnect: DisconnectHandler,
}

impl McpHttpState {
    /// Create shared MCP HTTP/SSE state.
    ///
    /// - `internal_token`: secret attached to [`IpcRequest::token`] when forwarding to Host.
    /// - `api_key`: optional HTTP client secret; empty disables HTTP auth.
    pub fn new<F, D>(
        internal_token: String,
        api_key: String,
        on_request: F,
        on_disconnect: D,
    ) -> Self
    where
        F: Fn(IpcRequest) -> IpcResponse + Send + Sync + 'static,
        D: Fn(String) + Send + Sync + 'static,
    {
        Self {
            internal_token,
            api_key: api_key.trim().to_owned(),
            next_id: Arc::new(AtomicU64::new(1)),
            next_session: Arc::new(AtomicU64::new(1)),
            sse_sessions: Arc::new(Mutex::new(HashMap::new())),
            clients: Arc::new(Mutex::new(HashMap::new())),
            on_request: Arc::new(on_request),
            on_disconnect: Arc::new(on_disconnect),
        }
    }

    fn mint_session_id(&self) -> String {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        let seq = self.next_session.fetch_add(1, Ordering::SeqCst);
        format!("mcp-{now}-{seq}")
    }
}

fn parse_client_identity(params: &Value) -> ClientIdentity {
    let Some(info) = params.get("clientInfo").and_then(Value::as_object) else {
        return ClientIdentity::default();
    };
    let agent_name = ["title", "name"]
        .iter()
        .filter_map(|key| info.get(*key).and_then(Value::as_str))
        .map(str::trim)
        .find(|value| !value.is_empty())
        .map(|value| value.chars().take(MAX_CLIENT_IDENTITY_NAME_CHARS).collect());
    let agent_icon = info
        .get("icons")
        .and_then(Value::as_array)
        .and_then(|icons| icons.first())
        .and_then(|icon| icon.get("src").and_then(Value::as_str))
        .and_then(sanitize_client_icon);
    ClientIdentity {
        agent_name,
        agent_icon,
    }
}

fn sanitize_client_icon(raw: &str) -> Option<String> {
    let src = raw.trim();
    if src.is_empty() {
        return None;
    }
    const DATA_URI_PREFIXES: [&str; 5] = [
        "data:image/png;base64,",
        "data:image/jpeg;base64,",
        "data:image/jpg;base64,",
        "data:image/webp;base64,",
        "data:image/gif;base64,",
    ];
    if src
        .get(..11)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("data:image/"))
    {
        let supported = DATA_URI_PREFIXES.iter().any(|prefix| {
            src.get(..prefix.len())
                .is_some_and(|head| head.eq_ignore_ascii_case(prefix))
        });
        if supported && src.len() <= MAX_CLIENT_ICON_DATA_URI_BYTES {
            return Some(src.to_owned());
        }
        return None;
    }
    if src.len() <= MAX_CLIENT_ICON_KEY_BYTES
        && !src.contains("://")
        && !src.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return Some(src.to_owned());
    }
    None
}

struct HttpRequest {
    method: String,
    path: String,
    query: HashMap<String, String>,
    headers: HashMap<String, String>,
    body: Vec<u8>,
}

fn wants_keep_alive(req: &HttpRequest) -> bool {
    req.headers
        .get("connection")
        .is_some_and(|v| v.to_ascii_lowercase().contains("keep-alive"))
}

/// Handle one accepted TCP connection speaking HTTP/1.1 for MCP Streamable HTTP / SSE.
pub fn handle_http_connection(
    stream: TcpStream,
    state: &McpHttpState,
    shutdown: &AtomicBool,
) -> io::Result<()> {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_nodelay(true);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(30)));

    let mut reader = BufReader::new(stream.try_clone()?);
    let mut writer = stream;

    while !shutdown.load(Ordering::SeqCst) {
        let req = match read_http_request(&mut reader) {
            Ok(Some(req)) => req,
            Ok(None) => break,
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                ) =>
            {
                break;
            }
            Err(error) => return Err(error),
        };

        let keep_alive = wants_keep_alive(&req);

        if req.method == "OPTIONS" {
            write_cors_preflight(&mut writer, keep_alive)?;
            if keep_alive {
                continue;
            }
            break;
        }

        if req.method == "GET" && req.path == "/health" {
            write_json_response(
                &mut writer,
                200,
                "OK",
                &[],
                &json!({ "status": "ok", "transports": ["streamable-http", "sse"] }),
                keep_alive,
            )?;
            if keep_alive {
                continue;
            }
            break;
        }

        if !is_authorized(&state.api_key, &req.headers, &req.query) {
            write_json_response(
                &mut writer,
                401,
                "Unauthorized",
                &[("WWW-Authenticate", "Bearer")],
                &json!({ "error": "unauthorized: invalid or missing API key" }),
                false,
            )?;
            break;
        }

        let continue_conn = match (req.method.as_str(), req.path.as_str()) {
            // Streamable HTTP (MCP 2025-03-26)
            ("POST", "/mcp" | "/") => handle_streamable_post(&req, state, &mut writer, keep_alive)?,
            ("DELETE", "/mcp" | "/") => {
                handle_streamable_delete(&req, state, &mut writer, keep_alive)?;
                keep_alive
            }
            ("GET", "/mcp") => {
                handle_streamable_get(&mut writer, shutdown)?;
                false
            }
            // Legacy HTTP + SSE (MCP 2024-11-05)
            ("GET", "/sse") => {
                handle_legacy_sse(state, &mut writer, shutdown)?;
                false
            }
            ("POST", "/messages" | "/message") => {
                handle_legacy_message(&req, state, &mut writer, keep_alive)?
            }
            _ => {
                write_json_response(
                    &mut writer,
                    404,
                    "Not Found",
                    &[],
                    &json!({ "error": format!("unknown endpoint: {} {}", req.method, req.path) }),
                    false,
                )?;
                false
            }
        };
        if !continue_conn {
            break;
        }
    }
    Ok(())
}

fn handle_streamable_post(
    req: &HttpRequest,
    state: &McpHttpState,
    writer: &mut TcpStream,
    keep_alive: bool,
) -> io::Result<bool> {
    let message: Value = match serde_json::from_slice(&req.body) {
        Ok(value) => value,
        Err(error) => {
            write_json_response(
                writer,
                400,
                "Bad Request",
                &[],
                &json!({
                    "jsonrpc": "2.0",
                    "id": Value::Null,
                    "error": { "code": -32700, "message": format!("invalid JSON: {error}") }
                }),
                false,
            )?;
            return Ok(false);
        }
    };

    let method = message
        .get("method")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let is_notification = message.get("id").is_none() || method.starts_with("notifications/");
    if is_notification {
        write_empty_response(writer, 202, "Accepted", &[], keep_alive)?;
        return Ok(keep_alive);
    }

    let existing_session = req.headers.get("mcp-session-id").cloned();
    let session_id = if method == "initialize" {
        existing_session.unwrap_or_else(|| state.mint_session_id())
    } else {
        existing_session.unwrap_or_else(|| "mcp-default".to_owned())
    };

    let response = dispatch_jsonrpc(state, &session_id, &message);
    let extra_headers = [("Mcp-Session-Id", session_id.as_str())];
    write_json_response(writer, 200, "OK", &extra_headers, &response, keep_alive)?;
    Ok(keep_alive)
}

fn handle_streamable_delete(
    req: &HttpRequest,
    state: &McpHttpState,
    writer: &mut TcpStream,
    keep_alive: bool,
) -> io::Result<()> {
    if let Some(session_id) = req.headers.get("mcp-session-id") {
        if !session_id.is_empty() {
            (state.on_disconnect)(session_id.clone());
        }
    }
    write_empty_response(writer, 204, "No Content", &[], keep_alive)
}

fn peer_disconnected(stream: &TcpStream) -> bool {
    let mut probe = [0u8; 1];
    match stream.peek(&mut probe) {
        Ok(0) => true,
        Ok(_) => false,
        Err(error)
            if error.kind() == io::ErrorKind::WouldBlock
                || error.kind() == io::ErrorKind::TimedOut
                || error.kind() == io::ErrorKind::Interrupted =>
        {
            false
        }
        Err(_) => true,
    }
}

fn handle_streamable_get(writer: &mut TcpStream, shutdown: &AtomicBool) -> io::Result<()> {
    let _ = writer.set_read_timeout(Some(Duration::from_millis(1)));
    let _ = writer.set_write_timeout(Some(Duration::from_secs(10)));
    write_sse_headers(writer)?;
    let mut last_keepalive = Instant::now();
    while !shutdown.load(Ordering::SeqCst) {
        thread::sleep(SSE_POLL_INTERVAL);
        if shutdown.load(Ordering::SeqCst) || peer_disconnected(writer) {
            break;
        }
        if last_keepalive.elapsed() >= SSE_KEEPALIVE_INTERVAL {
            if writer.write_all(b": keepalive\n\n").is_err() || writer.flush().is_err() {
                break;
            }
            last_keepalive = Instant::now();
        }
    }
    Ok(())
}

fn handle_legacy_sse(
    state: &McpHttpState,
    writer: &mut TcpStream,
    shutdown: &AtomicBool,
) -> io::Result<()> {
    let _ = writer.set_read_timeout(Some(Duration::from_millis(1)));
    let _ = writer.set_write_timeout(Some(Duration::from_secs(10)));
    let session_id = state.mint_session_id();
    let (tx, rx) = mpsc::channel::<String>();
    if let Ok(mut guard) = state.sse_sessions.lock() {
        guard.insert(session_id.clone(), tx);
    }

    let endpoint_url = format!("/messages?sessionId={session_id}");
    if write_sse_headers(writer).is_ok()
        && write_sse_event(writer, "endpoint", &endpoint_url).is_ok()
    {
        let mut last_keepalive = Instant::now();
        while !shutdown.load(Ordering::SeqCst) {
            match rx.recv_timeout(SSE_POLL_INTERVAL) {
                Ok(payload) => {
                    if write_sse_event(writer, "message", &payload).is_err() {
                        break;
                    }
                    last_keepalive = Instant::now();
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    if peer_disconnected(writer) {
                        break;
                    }
                    if last_keepalive.elapsed() >= SSE_KEEPALIVE_INTERVAL {
                        if writer.write_all(b": keepalive\n\n").is_err() || writer.flush().is_err()
                        {
                            break;
                        }
                        last_keepalive = Instant::now();
                    }
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }
    }

    if let Ok(mut guard) = state.sse_sessions.lock() {
        guard.remove(&session_id);
    }
    (state.on_disconnect)(session_id);
    Ok(())
}

fn handle_legacy_message(
    req: &HttpRequest,
    state: &McpHttpState,
    writer: &mut TcpStream,
    keep_alive: bool,
) -> io::Result<bool> {
    let Some(session_id) = req
        .query
        .get("sessionId")
        .or_else(|| req.query.get("session_id"))
        .cloned()
        .filter(|s| !s.is_empty())
    else {
        write_json_response(
            writer,
            400,
            "Bad Request",
            &[],
            &json!({ "error": "missing sessionId query parameter" }),
            false,
        )?;
        return Ok(false);
    };

    let sender = state
        .sse_sessions
        .lock()
        .ok()
        .and_then(|guard| guard.get(&session_id).cloned());
    let Some(tx) = sender else {
        write_json_response(
            writer,
            404,
            "Not Found",
            &[],
            &json!({ "error": format!("unknown or expired SSE session `{session_id}`") }),
            false,
        )?;
        return Ok(false);
    };

    let message: Value = match serde_json::from_slice(&req.body) {
        Ok(value) => value,
        Err(error) => {
            write_json_response(
                writer,
                400,
                "Bad Request",
                &[],
                &json!({ "error": format!("invalid JSON: {error}") }),
                false,
            )?;
            return Ok(false);
        }
    };

    let method = message
        .get("method")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let is_notification = message.get("id").is_none() || method.starts_with("notifications/");
    if !is_notification {
        let state = state.clone();
        let _ = thread::Builder::new()
            .name("yshell-mcp-sse-rpc".into())
            .spawn(move || {
                let response = dispatch_jsonrpc(&state, &session_id, &message);
                if let Ok(serialized) = serde_json::to_string(&response) {
                    let _ = tx.send(serialized);
                }
            });
    }

    write_text_response(writer, 202, "Accepted", "Accepted", keep_alive)?;
    Ok(keep_alive)
}

fn dispatch_jsonrpc(state: &McpHttpState, client_id: &str, message: &Value) -> Value {
    let id = message.get("id").cloned().unwrap_or(Value::Null);
    let method = message
        .get("method")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let params = message.get("params").cloned().unwrap_or_else(|| json!({}));

    match method {
        "initialize" => {
            let requested = params
                .get("protocolVersion")
                .and_then(Value::as_str)
                .unwrap_or("2025-03-26");
            let protocol_version = match requested {
                "2024-11-05" => "2024-11-05",
                _ => "2025-03-26",
            };
            if let Ok(mut clients) = state.clients.lock() {
                clients.insert(client_id.to_owned(), parse_client_identity(&params));
            }
            json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "protocolVersion": protocol_version,
                    "capabilities": { "tools": {} },
                    "serverInfo": {
                        "name": "gterm",
                        "version": env!("CARGO_PKG_VERSION"),
                        "description": format!(
                            "gTerm terminal control over HTTP/SSE. {}",
                            MCP_BOUNDARIES_TEXT
                        )
                    }
                }
            })
        }
        "ping" => json!({ "jsonrpc": "2.0", "id": id, "result": {} }),
        "tools/list" => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": { "tools": tool_descriptors() }
        }),
        "tools/call" => {
            let name = params
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let arguments = params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));
            match dispatch_tool(state, client_id, name, &arguments) {
                Ok(content) => json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": {
                        "content": content,
                        "isError": false
                    }
                }),
                Err(error) => json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": {
                        "content": [{
                            "type": "text",
                            "text": error.to_json().to_string()
                        }],
                        "isError": true
                    }
                }),
            }
        }
        other => json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": { "code": -32601, "message": format!("method not found: {other}") }
        }),
    }
}

/// Structured MCP tool error. Protocol-level failures keep `code`, and
/// connection failures add the Host-authoritative `state` / `blocker` / `tab_id`.
#[derive(Debug, Clone)]
struct ToolError {
    code: String,
    message: String,
    state: Option<String>,
    blocker: Option<String>,
    tab_id: Option<String>,
}

impl ToolError {
    fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
            state: None,
            blocker: None,
            tab_id: None,
        }
    }

    fn from_ipc(error: crate::protocol::IpcErrorBody) -> Self {
        Self {
            code: error.code,
            message: error.message,
            state: error.state,
            blocker: error.blocker,
            tab_id: error.tab_id,
        }
    }

    fn to_json(&self) -> Value {
        let mut object = serde_json::Map::new();
        object.insert(
            "error".to_owned(),
            Value::String(format!("{}: {}", self.code, self.message)),
        );
        object.insert("message".to_owned(), Value::String(self.message.clone()));
        object.insert("code".to_owned(), Value::String(self.code.clone()));
        if let Some(state) = &self.state {
            object.insert("state".to_owned(), Value::String(state.clone()));
        }
        if let Some(blocker) = &self.blocker {
            object.insert("blocker".to_owned(), Value::String(blocker.clone()));
        }
        if let Some(tab_id) = &self.tab_id {
            object.insert("tab_id".to_owned(), Value::String(tab_id.clone()));
        }
        Value::Object(object)
    }
}

fn dispatch_tool(
    state: &McpHttpState,
    client_id: &str,
    name: &str,
    arguments: &Value,
) -> Result<Vec<Value>, ToolError> {
    let method = match name {
        "get_mcp_info" => METHOD_GET_MCP_INFO,
        "list_saved_sessions" => METHOD_LIST_SAVED,
        "list_sessions" | "list_connected_sessions" => METHOD_LIST_SESSIONS,
        "get_session" => METHOD_GET_SESSION,
        "request_control" => METHOD_REQUEST_CONTROL,
        "release_control" => METHOD_RELEASE_CONTROL,
        "reconnect_session" => METHOD_RECONNECT_SESSION,
        "session_input" => METHOD_SESSION_INPUT,
        "session_output" => METHOD_SESSION_OUTPUT,
        "session_status" => METHOD_SESSION_STATUS,
        "session_scroll" => METHOD_SESSION_SCROLL,
        "session_screenshot" => METHOD_SESSION_SCREENSHOT,
        "session_send_key" => METHOD_SESSION_SEND_KEY,
        "connect_saved" => METHOD_CONNECT_SAVED,
        "disconnect_session" => METHOD_DISCONNECT_SESSION,
        "duplicate_session" => METHOD_DUPLICATE_SESSION,
        "sftp_upload" => METHOD_SFTP_UPLOAD,
        "sftp_download" => METHOD_SFTP_DOWNLOAD,
        other => {
            return Err(ToolError::new(
                "unknown_tool",
                format!("unknown tool: {other}"),
            ))
        }
    };

    if name == "session_output" {
        let mode = arguments
            .get("mode")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if OutputMode::parse(mode).is_none() {
            return Err(ToolError::new(
                "invalid_arguments",
                format!("invalid mode `{mode}`"),
            ));
        }
    }
    if name == "session_screenshot" {
        if let Some(format) = arguments.get("format").and_then(Value::as_str) {
            if !matches!(format, "ansi" | "png") {
                return Err(ToolError::new(
                    "invalid_arguments",
                    format!("invalid screenshot format `{format}`"),
                ));
            }
        }
    }

    let params = ipc_params_with_client_identity(state, client_id, name, arguments);
    let request = IpcRequest {
        id: state.next_id.fetch_add(1, Ordering::SeqCst),
        method: method.to_owned(),
        params,
        token: state.internal_token.clone(),
        client_id: client_id.to_owned(),
    };
    let response = (state.on_request)(request);
    if let Some(error) = response.error {
        return Err(ToolError::from_ipc(error));
    }
    let Some(result) = response.result else {
        return Err(ToolError::new("empty_result", "empty MCP result"));
    };
    Ok(result_content(&result))
}

fn ipc_params_with_client_identity(
    state: &McpHttpState,
    client_id: &str,
    tool_name: &str,
    arguments: &Value,
) -> Value {
    let mut params = match arguments {
        Value::Object(map) => Value::Object(map.clone()),
        _ => json!({}),
    };
    if !matches!(
        tool_name,
        "request_control" | "connect_saved" | "duplicate_session"
    ) {
        return params;
    }
    let identity = state
        .clients
        .lock()
        .ok()
        .and_then(|clients| clients.get(client_id).cloned());
    let Some(identity) = identity else {
        return params;
    };
    let Some(object) = params.as_object_mut() else {
        return params;
    };
    if let Some(agent_name) = identity.agent_name {
        if !object.contains_key("agent_name") {
            object.insert("agent_name".to_owned(), Value::String(agent_name));
        }
    }
    if let Some(agent_icon) = identity.agent_icon {
        if !object.contains_key("agent_icon") {
            object.insert("agent_icon".to_owned(), Value::String(agent_icon));
        }
    }
    params
}

fn is_authorized(
    expected_api_key: &str,
    headers: &HashMap<String, String>,
    query: &HashMap<String, String>,
) -> bool {
    if expected_api_key.is_empty() {
        return true;
    }
    if let Some(auth) = headers.get("authorization") {
        let trimmed = auth.trim();
        if let Some(rest) = trimmed
            .strip_prefix("Bearer ")
            .or_else(|| trimmed.strip_prefix("bearer "))
        {
            if rest.trim() == expected_api_key {
                return true;
            }
        }
    }
    if headers
        .get("x-api-key")
        .is_some_and(|key| key.trim() == expected_api_key)
    {
        return true;
    }
    query
        .get("api_key")
        .is_some_and(|key| key.trim() == expected_api_key)
}

fn read_http_request<R: BufRead>(reader: &mut R) -> io::Result<Option<HttpRequest>> {
    let mut request_line = String::new();
    let n = reader.read_line(&mut request_line)?;
    if n == 0 {
        return Ok(None);
    }
    let mut parts = request_line.split_whitespace();
    let Some(method) = parts.next() else {
        return Ok(None);
    };
    let Some(target) = parts.next() else {
        return Ok(None);
    };
    let (path, query) = split_target(target);

    let mut headers = HashMap::new();
    for _ in 0..MAX_HEADER_LINES {
        let mut line = String::new();
        let read = reader.read_line(&mut line)?;
        if read == 0 {
            break;
        }
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if trimmed.is_empty() {
            break;
        }
        if let Some((name, value)) = trimmed.split_once(':') {
            headers.insert(name.trim().to_ascii_lowercase(), value.trim().to_owned());
        }
    }

    let is_chunked = headers
        .get("transfer-encoding")
        .is_some_and(|v| v.to_ascii_lowercase().contains("chunked"));
    let body = if is_chunked {
        read_chunked_body(reader)?
    } else if let Some(len_str) = headers.get("content-length") {
        let len: usize = len_str
            .parse()
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "invalid Content-Length"))?;
        if len > MAX_BODY_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "request body too large",
            ));
        }
        let mut buf = vec![0u8; len];
        reader.read_exact(&mut buf)?;
        buf
    } else {
        Vec::new()
    };

    Ok(Some(HttpRequest {
        method: method.to_ascii_uppercase(),
        path,
        query,
        headers,
        body,
    }))
}

fn read_chunked_body<R: BufRead>(reader: &mut R) -> io::Result<Vec<u8>> {
    let mut out = Vec::new();
    loop {
        let mut size_line = String::new();
        if reader.read_line(&mut size_line)? == 0 {
            break;
        }
        let size_hex = size_line
            .trim()
            .split(';')
            .next()
            .unwrap_or_default()
            .trim();
        let size = usize::from_str_radix(size_hex, 16)
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "invalid chunk size"))?;
        if size == 0 {
            // Drain optional trailer headers and the terminating blank CRLF line.
            loop {
                let mut trailer = String::new();
                if reader.read_line(&mut trailer)? == 0 {
                    break;
                }
                if trailer.trim_end_matches(['\r', '\n']).is_empty() {
                    break;
                }
            }
            break;
        }
        if out.len().saturating_add(size) > MAX_BODY_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "chunked body too large",
            ));
        }
        let start = out.len();
        out.resize(start + size, 0);
        reader.read_exact(&mut out[start..])?;
        let mut crlf = [0u8; 2];
        reader.read_exact(&mut crlf)?;
    }
    Ok(out)
}

fn split_target(target: &str) -> (String, HashMap<String, String>) {
    let (path, query_str) = match target.split_once('?') {
        Some((p, q)) => (p, q),
        None => (target, ""),
    };
    let mut query = HashMap::new();
    for pair in query_str.split('&') {
        if pair.is_empty() {
            continue;
        }
        if let Some((k, v)) = pair.split_once('=') {
            query.insert(percent_decode(k), percent_decode(v));
        } else {
            query.insert(percent_decode(pair), String::new());
        }
    }
    (path.to_owned(), query)
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < bytes.len() => {
                if let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                    out.push((hi << 4) | lo);
                    i += 3;
                } else {
                    out.push(bytes[i]);
                    i += 1;
                }
            }
            other => {
                out.push(other);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn write_cors_preflight(writer: &mut impl Write, keep_alive: bool) -> io::Result<()> {
    let conn = if keep_alive { "keep-alive" } else { "close" };
    write!(
        writer,
        "HTTP/1.1 204 No Content\r\n\
         Access-Control-Allow-Origin: *\r\n\
         Access-Control-Allow-Methods: GET, POST, DELETE, OPTIONS\r\n\
         Access-Control-Allow-Headers: Content-Type, Authorization, X-API-Key, Mcp-Session-Id, Accept\r\n\
         Access-Control-Expose-Headers: Mcp-Session-Id\r\n\
         Content-Length: 0\r\n\
         Connection: {conn}\r\n\r\n"
    )?;
    writer.flush()
}

fn write_sse_headers(writer: &mut impl Write) -> io::Result<()> {
    write!(
        writer,
        "HTTP/1.1 200 OK\r\n\
         Content-Type: text/event-stream\r\n\
         Cache-Control: no-cache\r\n\
         Connection: keep-alive\r\n\
         Access-Control-Allow-Origin: *\r\n\
         Access-Control-Expose-Headers: Mcp-Session-Id\r\n\r\n"
    )?;
    writer.flush()
}

fn write_sse_event(writer: &mut impl Write, event: &str, data: &str) -> io::Result<()> {
    writeln!(writer, "event: {event}")?;
    for line in data.lines() {
        writeln!(writer, "data: {line}")?;
    }
    writeln!(writer)?;
    writer.flush()
}

fn write_json_response(
    writer: &mut impl Write,
    status: u16,
    reason: &str,
    extra_headers: &[(&str, &str)],
    body: &Value,
    keep_alive: bool,
) -> io::Result<()> {
    let payload = serde_json::to_vec(body)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    let conn = if keep_alive { "keep-alive" } else { "close" };
    write!(
        writer,
        "HTTP/1.1 {status} {reason}\r\n\
         Content-Type: application/json\r\n\
         Access-Control-Allow-Origin: *\r\n\
         Access-Control-Expose-Headers: Mcp-Session-Id\r\n\
         Content-Length: {}\r\n\
         Connection: {conn}\r\n",
        payload.len()
    )?;
    for (name, value) in extra_headers {
        write!(writer, "{name}: {value}\r\n")?;
    }
    write!(writer, "\r\n")?;
    writer.write_all(&payload)?;
    writer.flush()
}

fn write_text_response(
    writer: &mut impl Write,
    status: u16,
    reason: &str,
    body: &str,
    keep_alive: bool,
) -> io::Result<()> {
    let conn = if keep_alive { "keep-alive" } else { "close" };
    write!(
        writer,
        "HTTP/1.1 {status} {reason}\r\n\
         Content-Type: text/plain; charset=utf-8\r\n\
         Access-Control-Allow-Origin: *\r\n\
         Content-Length: {}\r\n\
         Connection: {conn}\r\n\r\n{}",
        body.len(),
        body
    )?;
    writer.flush()
}

fn write_empty_response(
    writer: &mut impl Write,
    status: u16,
    reason: &str,
    extra_headers: &[(&str, &str)],
    keep_alive: bool,
) -> io::Result<()> {
    let conn = if keep_alive { "keep-alive" } else { "close" };
    write!(
        writer,
        "HTTP/1.1 {status} {reason}\r\n\
         Access-Control-Allow-Origin: *\r\n\
         Access-Control-Expose-Headers: Mcp-Session-Id\r\n\
         Content-Length: 0\r\n\
         Connection: {conn}\r\n"
    )?;
    for (name, value) in extra_headers {
        write!(writer, "{name}: {value}\r\n")?;
    }
    write!(writer, "\r\n")?;
    writer.flush()
}

/// Tool schema list advertised by `tools/list`.
#[must_use]
pub fn tool_descriptors() -> Vec<Value> {
    vec![
        tool(
            "get_mcp_info",
            "gTerm MCP status, product boundaries, and endpoint config hint. No control required. Covers terminal sessions and SFTP file transfer on connected SSH tabs (not tunnels); passwords and host keys stay in the GUI.",
            json!({ "type": "object", "properties": {} }),
        ),
        tool(
            "list_saved_sessions",
            "List saved session profiles from the running gTerm app. No control required.",
            json!({ "type": "object", "properties": {} }),
        ),
        tool(
            "list_sessions",
            "List open terminal tabs. Each entry includes state and blocker (none|password|host_key|connecting|…). Wait for state=\"connected\", connected=true, and blocker=\"none\" before sending input or keys. SFTP view tabs are out of scope.",
            json!({ "type": "object", "properties": {} }),
        ),
        tool(
            "list_connected_sessions",
            "Alias of list_sessions.",
            json!({ "type": "object", "properties": {} }),
        ),
        tool(
            "get_session",
            "Get one terminal tab by tab_id, including state and blocker.",
            json!({
                "type": "object",
                "properties": { "tab_id": { "type": "string" } },
                "required": ["tab_id"]
            }),
        ),
        tool(
            "request_control",
            "Request AI control for one connected session. Approval is scoped to this session and this conversation. In the same conversation, calling request_control again for the same session within the session approval TTL (configured on the server) skips the manual confirmation dialog, even after release_control. The agent must still call request_control before mutating tools. A disconnected tab with an existing valid approval can also be requested and then reconnected with reconnect_session. To begin, call get_session/list_sessions to choose tab_id. The first request shows a dialog unless auto-approve is enabled.",
            json!({
                "type": "object",
                "properties": {
                    "tab_id": {
                        "type": "string",
                        "description": "Target terminal tab id from list_sessions/get_session."
                    },
                    "conversation_id": {
                        "type": "string",
                        "description": "Same conversation identity across MCP reconnects; defaults to the MCP session/client id."
                    },
                    "agent_name": {
                        "type": "string",
                        "description": "Harness name to display in the consent dialog."
                    },
                    "agent_icon": {
                        "type": "string",
                        "description": "Embedded icon name or a small data:image png/jpeg/webp/gif base64 URI."
                    }
                },
                "required": ["tab_id"]
            }),
        ),
        tool(
            "release_control",
            "Release active control of a tab but keep the temporary session approval, so the same conversation can call request_control again within the approval TTL without a manual dialog. The user's Exit action may revoke approvals.",
            json!({
                "type": "object",
                "properties": {
                    "tab_id": {
                        "type": "string",
                        "description": "Optional tab whose active control should be released."
                    }
                }
            }),
        ),
        tool(
            "reconnect_session",
            "Reconnect a disconnected tab from its retained target. Requires that you first obtained control for this tab via request_control (a valid temporary approval can skip the manual dialog, even while the tab is disconnected). Returns the tab state/blocker. A dropped session alone does not open a new authorization popup.",
            json!({
                "type": "object",
                "properties": { "tab_id": { "type": "string" } },
                "required": ["tab_id"]
            }),
        ),
        tool(
            "session_input",
            "Type literal text into a terminal tab as simulated keyboard input, one character at a time, encoded with the target session's current encoding/key mode. This never appends Enter and never runs or waits for a command; to act like a person, call session_input with the text, then call session_send_key with \"enter\" (or \"tab\", arrows, \"ctrl+c\", ...). Control characters are rejected in text; unmappable characters reject the whole batch and send nothing. First check get_session/list_sessions: only a connected session (blocker=\"none\") accepts input; connecting, password/host-key prompts, disconnected, and failed sessions return a structured not_connected error with state/blocker. Requires active control of that tab (call request_control with its tab_id; a valid approval for this conversation+session may skip the manual dialog); does not steal focus or broadcast input.",
            json!({
                "type": "object",
                "properties": {
                    "tab_id": { "type": "string" },
                    "text": {
                        "type": "string",
                        "description": "Literal text to type; do not include newlines or other control characters."
                    }
                },
                "required": ["tab_id", "text"]
            }),
        ),
        tool(
            "session_output",
            "One-shot terminal read (no wait; never runs commands). Read the screen after typing with session_input and pressing keys with session_send_key. Modes: visible = always the live bottom screen (ignores session_scroll offset); viewport = currently displayed scrolled viewport at viewport_offset (matches session_scroll and session_screenshot; equals visible only when viewport_offset is 0); since_input = lines since last input watermark; last_line = last buffer line; last_n = trailing n buffer lines (default 20). Requires active control of that tab (call request_control with its tab_id; a valid approval for this conversation+session may skip the manual dialog).",
            json!({
                "type": "object",
                "properties": {
                    "tab_id": { "type": "string" },
                    "mode": {
                        "type": "string",
                        "enum": ["since_input", "last_line", "last_n", "visible", "viewport"],
                        "description": "visible: live bottom screen (ignores scrollback offset); viewport: currently scrolled viewport (use after session_scroll to read scrolled history); since_input: lines since last input; last_line: final buffer line; last_n: trailing n buffer lines."
                    },
                    "n": {
                        "type": "integer",
                        "minimum": 1,
                        "description": "Number of trailing lines to read when mode=\"last_n\" (default 20)."
                    }
                },
                "required": ["tab_id", "mode"]
            }),
        ),
        tool(
            "session_status",
            "Inspect live terminal dimensions, cursor position/visibility (cursor_visible = terminal DECTCEM cursor display mode; cursor_in_viewport = whether the cursor actually appears in the current viewport, false when scrolled up or hidden), viewport/scrollback metrics, alternate screen, and application cursor mode without mutating state. Requires active control of that tab (call request_control with its tab_id; a valid approval for this conversation+session may skip the manual dialog).",
            json!({
                "type": "object",
                "properties": { "tab_id": { "type": "string" } },
                "required": ["tab_id"]
            }),
        ),
        tool(
            "session_scroll",
            "Scroll the local terminal scrollback viewport without sending keys to the remote shell (positive delta scrolls up into scrollback; or pass to_line / to_bottom). Read the scrolled view with session_output(mode=\"viewport\") or session_screenshot (note: session_output(mode=\"visible\") ignores scroll offset).",
            json!({
                "type": "object",
                "properties": {
                    "tab_id": { "type": "string" },
                    "delta": { "type": "integer" },
                    "to_line": { "type": "integer", "minimum": 0 },
                    "to_bottom": { "type": "boolean" }
                },
                "required": ["tab_id"]
            }),
        ),
        tool(
            "session_screenshot",
            "Capture the current terminal viewport (respecting session_scroll / viewport_offset, matching session_output(mode=\"viewport\")) as ANSI SGR text (format=\"ansi\", default) or base64-encoded PNG image (format=\"png\"). Metadata reports both cursor_visible (terminal mode) and cursor_in_viewport (whether the cursor is actually drawn in this viewport). Requires active control of that tab (call request_control with its tab_id; a valid approval for this conversation+session may skip the manual dialog).",
            json!({
                "type": "object",
                "properties": {
                    "tab_id": { "type": "string" },
                    "format": {
                        "type": "string",
                        "enum": ["ansi", "png"],
                        "default": "ansi"
                    }
                },
                "required": ["tab_id"]
            }),
        ),
        tool(
            "session_send_key",
            "Press one simulated key on a terminal tab: enter, tab, escape, backspace, up/down/left/right, home/end, pageup/pagedown, f1-f12, insert, space, or chords such as ctrl+c / ctrl+d / alt+…. Use this after session_input to submit typed text or to control the remote program; it never types text on its own. Check connection state first: only connected sessions (blocker=\"none\") accept keys; connecting, password/host-key prompts, disconnected, and failed sessions return a structured not_connected error with state/blocker. Requires active control of that tab (call request_control with its tab_id; a valid approval for this conversation+session may skip the manual dialog).",
            json!({
                "type": "object",
                "properties": {
                    "tab_id": { "type": "string" },
                    "key": { "type": "string" }
                },
                "required": ["tab_id", "key"]
            }),
        ),
        tool(
            "connect_saved",
            "Create a saved profile as a new tab. Returns tab_id plus state/blocker; password and host-key prompts stay in the GUI. If the agent does not already have approval for this new session, the user gets a session-scoped authorization dialog; on Allow the current agent automatically gets control of the new session. With no window open, creating a session opens one.",
            json!({
                "type": "object",
                "properties": {
                    "profile_id": { "type": "string" },
                    "conversation_id": {
                        "type": "string",
                        "description": "Same conversation identity across MCP reconnects; defaults to the MCP session/client id."
                    },
                    "agent_name": {
                        "type": "string",
                        "description": "Harness name to display in the consent dialog."
                    },
                    "agent_icon": {
                        "type": "string",
                        "description": "Embedded icon name or a small data:image png/jpeg/webp/gif base64 URI."
                    }
                },
                "required": ["profile_id"]
            }),
        ),
        tool(
            "disconnect_session",
            "Disconnect the session for a tab and close the tab by default (set close_tab=false to keep the disconnected tab open). Requires active control of that tab (call request_control with its tab_id; a valid approval for this conversation+session may skip the manual dialog).",
            json!({
                "type": "object",
                "properties": {
                    "tab_id": { "type": "string" },
                    "close_tab": { "type": "boolean", "default": true }
                },
                "required": ["tab_id"]
            }),
        ),
        tool(
            "duplicate_session",
            "Duplicate a tab's connection into a new tab. Returns tab_id plus state/blocker; password and host-key prompts stay in the GUI. Creating the duplicate asks for session-scoped authorization for the new session; on Allow the current agent automatically gets control of the new session.",
            json!({
                "type": "object",
                "properties": {
                    "tab_id": { "type": "string" },
                    "conversation_id": {
                        "type": "string",
                        "description": "Same conversation identity across MCP reconnects; defaults to the MCP session/client id."
                    },
                    "agent_name": {
                        "type": "string",
                        "description": "Harness name to display in the consent dialog."
                    },
                    "agent_icon": {
                        "type": "string",
                        "description": "Embedded icon name or a small data:image png/jpeg/webp/gif base64 URI."
                    }
                },
                "required": ["tab_id"]
            }),
        ),
        tool(
            "sftp_upload",
            "Upload one local file to an explicit absolute remote path over SFTP on a connected SSH tab. Requires active control of that tab (call request_control with its tab_id; a valid approval for this conversation+session may skip the manual dialog). Only real connected SSH sessions are accepted; local, telnet, serial, provider, and not-connected tabs are rejected with structured errors (code/state/blocker/tab_id). Wait for get_session state=\"connected\" and blocker=\"none\" first. The existing SFTP worker/transfer queue handles the transfer: this tool returns a transfer_id and its real queue status (queued/running; not a completion claim) plus the local/remote paths, and completion is visible in the gTerm Transfers drawer. Existing remote files are never overwritten unless overwrite=true (default false uses the SFTP skip policy).",
            json!({
                "type": "object",
                "properties": {
                    "tab_id": { "type": "string" },
                    "local_path": { "type": "string", "description": "Existing local file path to upload." },
                    "remote_path": { "type": "string", "description": "Absolute remote destination file path." },
                    "overwrite": {
                        "type": "boolean",
                        "default": false,
                        "description": "Explicitly allow replacing an existing remote file. Default false never overwrites."
                    }
                },
                "required": ["tab_id", "local_path", "remote_path"]
            }),
        ),
        tool(
            "sftp_download",
            "Download one remote file from an explicit absolute remote path to an explicit local path over SFTP on a connected SSH tab. Requires active control of that tab (call request_control with its tab_id; a valid approval for this conversation+session may skip the manual dialog). Only real connected SSH sessions are accepted; local, telnet, serial, provider, and not-connected tabs are rejected with structured errors (code/state/blocker/tab_id). Wait for get_session state=\"connected\" and blocker=\"none\" first. The existing SFTP worker/transfer queue handles the transfer: this tool returns a transfer_id and its real queue status (queued/running; not a completion claim) plus the remote/local paths, and completion is visible in the gTerm Transfers drawer. Existing local files are never overwritten unless overwrite=true (default false uses the SFTP skip policy).",
            json!({
                "type": "object",
                "properties": {
                    "tab_id": { "type": "string" },
                    "remote_path": { "type": "string", "description": "Absolute remote source file path." },
                    "local_path": { "type": "string", "description": "Local destination file path." },
                    "overwrite": {
                        "type": "boolean",
                        "default": false,
                        "description": "Explicitly allow replacing an existing local file. Default false never overwrites."
                    }
                },
                "required": ["tab_id", "remote_path", "local_path"]
            }),
        ),
    ]
}

fn tool(name: &str, description: &str, input_schema: Value) -> Value {
    json!({
        "name": name,
        "description": description,
        "inputSchema": input_schema
    })
}

fn result_content(result: &IpcResult) -> Vec<Value> {
    match result {
        IpcResult::SessionScreenshotImage {
            tab_id,
            mime_type,
            data_base64,
            width,
            height,
            columns,
            rows,
            cursor_column,
            cursor_row,
            cursor_visible,
            cursor_in_viewport,
            alternate_screen,
        } => {
            let meta = json!({
                "tab_id": tab_id,
                "format": "png",
                "width": width,
                "height": height,
                "columns": columns,
                "rows": rows,
                "cursor_column": cursor_column,
                "cursor_row": cursor_row,
                "cursor_visible": cursor_visible,
                "cursor_in_viewport": cursor_in_viewport,
                "alternate_screen": alternate_screen,
            });
            vec![
                json!({
                    "type": "image",
                    "data": data_base64,
                    "mimeType": mime_type,
                }),
                json!({
                    "type": "text",
                    "text": meta.to_string(),
                }),
            ]
        }
        other => vec![json!({
            "type": "text",
            "text": result_json(other).to_string(),
        })],
    }
}

fn result_json(result: &IpcResult) -> Value {
    match result {
        IpcResult::Ok => json!({ "ok": true }),
        IpcResult::ControlGranted => json!({ "ok": true, "control": true }),
        IpcResult::McpInfo {
            enabled,
            status,
            control,
            boundaries,
            host_config,
        } => json!({
            "enabled": enabled,
            "status": status,
            "control": control,
            "boundaries": boundaries,
            "host_config": host_config,
        }),
        IpcResult::SavedSessions { sessions } => json!({ "sessions": sessions }),
        IpcResult::ConnectedSessions { sessions } => json!({ "sessions": sessions }),
        IpcResult::SessionInfo { session } => json!({ "session": session }),
        IpcResult::SessionOutput { text, mode } => json!({ "text": text, "mode": mode }),
        IpcResult::SftpTransfer {
            tab_id,
            direction,
            transfer_id,
            status,
            local_path,
            remote_path,
            overwrite,
            policy,
            completed,
        } => json!({
            "tab_id": tab_id,
            "direction": direction,
            "transfer_id": transfer_id,
            "status": status,
            "local_path": local_path,
            "remote_path": remote_path,
            "overwrite": overwrite,
            "policy": policy,
            "completed": completed,
        }),
        IpcResult::TabOpened {
            tab_id,
            session_id,
            state,
            blocker,
        } => json!({
            "tab_id": tab_id,
            "session_id": session_id,
            "state": state,
            "blocker": blocker,
        }),
        IpcResult::SessionScroll {
            tab_id,
            top_line,
            viewport_offset,
            scrollback_lines,
            total_lines,
            rows,
        } => json!({
            "tab_id": tab_id,
            "top_line": top_line,
            "viewport_offset": viewport_offset,
            "scrollback_lines": scrollback_lines,
            "total_lines": total_lines,
            "rows": rows,
        }),
        IpcResult::SessionScreenshotText {
            tab_id,
            format,
            text,
            columns,
            rows,
            cursor_column,
            cursor_row,
            cursor_visible,
            cursor_in_viewport,
            alternate_screen,
        } => json!({
            "tab_id": tab_id,
            "format": format,
            "text": text,
            "columns": columns,
            "rows": rows,
            "cursor_column": cursor_column,
            "cursor_row": cursor_row,
            "cursor_visible": cursor_visible,
            "cursor_in_viewport": cursor_in_viewport,
            "alternate_screen": alternate_screen,
        }),
        IpcResult::SessionScreenshotImage {
            tab_id,
            mime_type,
            width,
            height,
            columns,
            rows,
            cursor_column,
            cursor_row,
            cursor_visible,
            cursor_in_viewport,
            alternate_screen,
            ..
        } => json!({
            "tab_id": tab_id,
            "mime_type": mime_type,
            "width": width,
            "height": height,
            "columns": columns,
            "rows": rows,
            "cursor_column": cursor_column,
            "cursor_row": cursor_row,
            "cursor_visible": cursor_visible,
            "cursor_in_viewport": cursor_in_viewport,
            "alternate_screen": alternate_screen,
        }),
    }
}

#[cfg(test)]
mod tests {
    use std::io::Read;
    use std::net::TcpListener;

    use super::*;

    type TestServer = (
        u16,
        Arc<AtomicBool>,
        Arc<Mutex<Option<String>>>,
        thread::JoinHandle<()>,
    );

    fn spawn_test_server(api_key: &str) -> TestServer {
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind");
        listener.set_nonblocking(true).expect("nonblocking");
        let port = listener.local_addr().expect("addr").port();
        let shutdown = Arc::new(AtomicBool::new(false));
        let holder: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));

        let req_holder = Arc::clone(&holder);
        let disc_holder = Arc::clone(&holder);
        let state = McpHttpState::new(
            "internal-tok".to_owned(),
            api_key.to_owned(),
            move |req| {
                assert_eq!(req.token, "internal-tok");
                match req.method.as_str() {
                    METHOD_REQUEST_CONTROL => {
                        *req_holder.lock().expect("lock") = Some(req.client_id);
                        IpcResponse::ok(req.id, IpcResult::ControlGranted)
                    }
                    METHOD_SESSION_OUTPUT => {
                        let current = req_holder.lock().expect("lock").clone();
                        if current.as_deref() != Some(req.client_id.as_str()) {
                            return IpcResponse::err(
                                req.id,
                                "control_required",
                                "call request_control first",
                            );
                        }
                        let mode = req
                            .params
                            .get("mode")
                            .and_then(Value::as_str)
                            .unwrap_or("visible")
                            .to_owned();
                        IpcResponse::ok(
                            req.id,
                            IpcResult::SessionOutput {
                                text: "terminal output ok".to_owned(),
                                mode,
                            },
                        )
                    }
                    METHOD_SESSION_INPUT => IpcResponse::err_body(
                        req.id,
                        crate::protocol::IpcErrorBody {
                            code: "not_connected".to_owned(),
                            message: "wait for the connection to complete".to_owned(),
                            state: Some("connecting".to_owned()),
                            blocker: Some("password".to_owned()),
                            tab_id: Some("t1".to_owned()),
                        },
                    ),
                    METHOD_SFTP_UPLOAD | METHOD_SFTP_DOWNLOAD => {
                        let direction = if req.method.as_str() == METHOD_SFTP_UPLOAD {
                            "upload"
                        } else {
                            "download"
                        };
                        IpcResponse::ok(
                            req.id,
                            IpcResult::SftpTransfer {
                                tab_id: req
                                    .params
                                    .get("tab_id")
                                    .and_then(Value::as_str)
                                    .unwrap_or("t1")
                                    .to_owned(),
                                direction: direction.to_owned(),
                                transfer_id: "sftp-transfer-1".to_owned(),
                                status: "running".to_owned(),
                                local_path: req
                                    .params
                                    .get("local_path")
                                    .and_then(Value::as_str)
                                    .unwrap_or_default()
                                    .to_owned(),
                                remote_path: req
                                    .params
                                    .get("remote_path")
                                    .and_then(Value::as_str)
                                    .unwrap_or_default()
                                    .to_owned(),
                                overwrite: req
                                    .params
                                    .get("overwrite")
                                    .and_then(Value::as_bool)
                                    .unwrap_or(false),
                                policy: "skip".to_owned(),
                                completed: false,
                            },
                        )
                    }
                    METHOD_SESSION_STATUS => IpcResponse::ok(
                        req.id,
                        IpcResult::SessionInfo {
                            session: crate::protocol::ConnectedSessionInfo {
                                tab_id: "t1".to_owned(),
                                session_id: "s1".to_owned(),
                                title: "demo".to_owned(),
                                state: "connected".to_owned(),
                                connected: true,
                                kind: "ssh".to_owned(),
                                blocker: "none".to_owned(),
                                columns: 80,
                                rows: 24,
                                cursor_column: 5,
                                cursor_row: 3,
                                cursor_visible: true,
                                cursor_in_viewport: false,
                                top_line: 10,
                                viewport_offset: 4,
                                scrollback_lines: 14,
                                total_lines: 38,
                                alternate_screen: false,
                                application_cursor: true,
                            },
                        },
                    ),
                    METHOD_SESSION_SCROLL => IpcResponse::ok(
                        req.id,
                        IpcResult::SessionScroll {
                            tab_id: "t1".to_owned(),
                            top_line: 2,
                            viewport_offset: 12,
                            scrollback_lines: 14,
                            total_lines: 38,
                            rows: 24,
                        },
                    ),
                    METHOD_SESSION_SCREENSHOT => {
                        if req.params.get("format").and_then(Value::as_str) == Some("png") {
                            IpcResponse::ok(
                                req.id,
                                IpcResult::SessionScreenshotImage {
                                    tab_id: "t1".to_owned(),
                                    mime_type: "image/png".to_owned(),
                                    data_base64: "iVBORw0KGgo=".to_owned(),
                                    width: 640,
                                    height: 384,
                                    columns: 80,
                                    rows: 24,
                                    cursor_column: 5,
                                    cursor_row: 3,
                                    cursor_visible: true,
                                    cursor_in_viewport: false,
                                    alternate_screen: false,
                                },
                            )
                        } else {
                            IpcResponse::ok(
                                req.id,
                                IpcResult::SessionScreenshotText {
                                    tab_id: "t1".to_owned(),
                                    format: "ansi".to_owned(),
                                    text: "\x1b[31mhi\x1b[0m".to_owned(),
                                    columns: 80,
                                    rows: 24,
                                    cursor_column: 5,
                                    cursor_row: 3,
                                    cursor_visible: true,
                                    cursor_in_viewport: false,
                                    alternate_screen: false,
                                },
                            )
                        }
                    }
                    other => IpcResponse::err(req.id, "method_not_found", other),
                }
            },
            move |client_id| {
                let mut guard = disc_holder.lock().expect("lock");
                if guard.as_deref() == Some(client_id.as_str()) {
                    *guard = None;
                }
            },
        );

        let loop_shutdown = Arc::clone(&shutdown);
        let handle = thread::spawn(move || {
            while !loop_shutdown.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let state = state.clone();
                        let conn_shutdown = Arc::clone(&loop_shutdown);
                        thread::spawn(move || {
                            let _ = handle_http_connection(stream, &state, &conn_shutdown);
                        });
                    }
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(10));
                    }
                    Err(_) => break,
                }
            }
        });
        (port, shutdown, holder, handle)
    }

    type CaptureServer = (
        u16,
        Arc<AtomicBool>,
        Arc<Mutex<Vec<(String, Value)>>>,
        thread::JoinHandle<()>,
    );

    fn captured_params<'a>(calls: &'a [(String, Value)], method: &str) -> &'a Value {
        calls
            .iter()
            .find(|(captured_method, _)| captured_method == method)
            .map(|(_, params)| params)
            .expect("captured request params")
    }

    fn spawn_capture_server() -> CaptureServer {
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind");
        listener.set_nonblocking(true).expect("nonblocking");
        let port = listener.local_addr().expect("addr").port();
        let shutdown = Arc::new(AtomicBool::new(false));
        let captured: Arc<Mutex<Vec<(String, Value)>>> = Arc::new(Mutex::new(Vec::new()));

        let capture_requests = Arc::clone(&captured);
        let state = McpHttpState::new(
            "internal-tok".to_owned(),
            String::new(),
            move |req| {
                assert_eq!(req.token, "internal-tok");
                capture_requests
                    .lock()
                    .expect("lock")
                    .push((req.method.clone(), req.params.clone()));
                match req.method.as_str() {
                    METHOD_REQUEST_CONTROL => IpcResponse::ok(req.id, IpcResult::ControlGranted),
                    METHOD_CONNECT_SAVED | METHOD_DUPLICATE_SESSION | METHOD_RECONNECT_SESSION => {
                        IpcResponse::ok(
                            req.id,
                            IpcResult::TabOpened {
                                tab_id: "t-target".to_owned(),
                                session_id: Some("s-target".to_owned()),
                                state: "connecting".to_owned(),
                                blocker: "none".to_owned(),
                            },
                        )
                    }
                    other => IpcResponse::err(req.id, "method_not_found", other),
                }
            },
            |_client_id| {},
        );

        let loop_shutdown = Arc::clone(&shutdown);
        let handle = thread::spawn(move || {
            while !loop_shutdown.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let state = state.clone();
                        let conn_shutdown = Arc::clone(&loop_shutdown);
                        thread::spawn(move || {
                            let _ = handle_http_connection(stream, &state, &conn_shutdown);
                        });
                    }
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(10));
                    }
                    Err(_) => break,
                }
            }
        });
        (port, shutdown, captured, handle)
    }

    fn http_exchange(
        port: u16,
        method: &str,
        target: &str,
        extra_headers: &[(&str, &str)],
        body: &str,
    ) -> (u16, HashMap<String, String>, String) {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("connect");
        write!(
            stream,
            "{method} {target} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n",
            body.len()
        )
        .expect("write");
        for (k, v) in extra_headers {
            write!(stream, "{k}: {v}\r\n").expect("header");
        }
        write!(stream, "\r\n{body}").expect("body");
        stream.flush().expect("flush");

        let mut raw = String::new();
        stream.read_to_string(&mut raw).expect("read");
        let (head, resp_body) = raw.split_once("\r\n\r\n").expect("http split");
        let mut lines = head.lines();
        let status_line = lines.next().expect("status line");
        let status: u16 = status_line
            .split_whitespace()
            .nth(1)
            .expect("status code")
            .parse()
            .expect("u16");
        let mut headers = HashMap::new();
        for line in lines {
            if let Some((k, v)) = line.split_once(':') {
                headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_owned());
            }
        }
        (status, headers, resp_body.to_owned())
    }

    #[test]
    fn streamable_http_enforces_api_key_keeps_control_and_releases_on_delete() {
        let (port, shutdown, holder, server) = spawn_test_server("secret-key");

        // Missing API key -> 401.
        let (status, _, _) = http_exchange(
            port,
            "POST",
            "/mcp",
            &[],
            &json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}).to_string(),
        );
        assert_eq!(status, 401);

        // Initialize with Bearer token -> 200 + Mcp-Session-Id.
        let auth = [("Authorization", "Bearer secret-key")];
        let (status, headers, body) = http_exchange(
            port,
            "POST",
            "/mcp",
            &auth,
            &json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26"}}).to_string(),
        );
        assert_eq!(status, 200);
        let session_id = headers
            .get("mcp-session-id")
            .expect("Mcp-Session-Id header")
            .clone();
        let init_json: Value = serde_json::from_str(&body).expect("json");
        assert_eq!(init_json["result"]["protocolVersion"], "2025-03-26");

        // Call request_control with Mcp-Session-Id.
        let session_headers = [
            ("Authorization", "Bearer secret-key"),
            ("Mcp-Session-Id", session_id.as_str()),
        ];
        let (status, _, body) = http_exchange(
            port,
            "POST",
            "/mcp",
            &session_headers,
            &json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"request_control","arguments":{}}}).to_string(),
        );
        assert_eq!(status, 200);
        let rc_json: Value = serde_json::from_str(&body).expect("json");
        assert_eq!(rc_json["result"]["isError"], Value::Bool(false));

        // Subsequent POST on a brand-new HTTP connection with same Mcp-Session-Id keeps control!
        let (status, _, body) = http_exchange(
            port,
            "POST",
            "/mcp",
            &session_headers,
            &json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"session_output","arguments":{"tab_id":"t1","mode":"visible"}}}).to_string(),
        );
        assert_eq!(status, 200);
        let out_json: Value = serde_json::from_str(&body).expect("json");
        assert_eq!(out_json["result"]["isError"], Value::Bool(false));
        assert!(out_json["result"]["content"][0]["text"]
            .as_str()
            .expect("text")
            .contains("terminal output ok"));

        // DELETE /mcp releases control.
        let (status, _, _) = http_exchange(port, "DELETE", "/mcp", &session_headers, "");
        assert_eq!(status, 204);
        assert!(holder.lock().expect("lock").is_none());

        shutdown.store(true, Ordering::SeqCst);
        server.join().expect("server");
    }

    #[test]
    fn legacy_sse_delivers_endpoint_and_messages_and_releases_on_disconnect() {
        let (port, shutdown, holder, server) = spawn_test_server("");

        // Open GET /sse stream.
        let mut sse_stream = TcpStream::connect(("127.0.0.1", port)).expect("connect sse");
        sse_stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .expect("timeout");
        write!(
            sse_stream,
            "GET /sse HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAccept: text/event-stream\r\n\r\n"
        )
        .expect("write");
        sse_stream.flush().expect("flush");

        let mut reader = BufReader::new(sse_stream);
        // Skip HTTP headers.
        loop {
            let mut line = String::new();
            reader.read_line(&mut line).expect("header line");
            if line == "\r\n" || line == "\n" || line.is_empty() {
                break;
            }
        }
        // Read endpoint event.
        let mut event_line = String::new();
        let mut data_line = String::new();
        let mut blank = String::new();
        reader.read_line(&mut event_line).expect("event");
        reader.read_line(&mut data_line).expect("data");
        reader.read_line(&mut blank).expect("blank");
        assert_eq!(event_line.trim(), "event: endpoint");
        let messages_path = data_line
            .trim()
            .strip_prefix("data: ")
            .expect("data prefix")
            .to_owned();
        assert!(messages_path.starts_with("/messages?sessionId="));

        // POST request_control to /messages?sessionId=...
        let (status, _, _) = http_exchange(
            port,
            "POST",
            &messages_path,
            &[],
            &json!({"jsonrpc":"2.0","id":10,"method":"tools/call","params":{"name":"request_control","arguments":{}}}).to_string(),
        );
        assert_eq!(status, 202);

        // Read SSE message response.
        event_line.clear();
        data_line.clear();
        blank.clear();
        reader.read_line(&mut event_line).expect("event");
        reader.read_line(&mut data_line).expect("data");
        reader.read_line(&mut blank).expect("blank");
        assert_eq!(event_line.trim(), "event: message");
        let msg: Value =
            serde_json::from_str(data_line.trim().strip_prefix("data: ").expect("data"))
                .expect("json");
        assert_eq!(msg["id"], 10);
        assert_eq!(msg["result"]["isError"], Value::Bool(false));
        assert!(holder.lock().expect("lock").is_some());

        // POST session_output over the same SSE session.
        let (status, _, _) = http_exchange(
            port,
            "POST",
            &messages_path,
            &[],
            &json!({"jsonrpc":"2.0","id":11,"method":"tools/call","params":{"name":"session_output","arguments":{"tab_id":"t1","mode":"visible"}}}).to_string(),
        );
        assert_eq!(status, 202);
        event_line.clear();
        data_line.clear();
        blank.clear();
        reader.read_line(&mut event_line).expect("event");
        reader.read_line(&mut data_line).expect("data");
        reader.read_line(&mut blank).expect("blank");
        let msg: Value =
            serde_json::from_str(data_line.trim().strip_prefix("data: ").expect("data"))
                .expect("json");
        assert_eq!(msg["id"], 11);
        assert!(msg["result"]["content"][0]["text"]
            .as_str()
            .expect("text")
            .contains("terminal output ok"));

        // Dropping SSE stream releases control via disconnect detection even before shutdown.
        drop(reader);
        let deadline = Instant::now() + Duration::from_secs(2);
        while holder.lock().expect("lock").is_some() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(20));
        }
        assert!(holder.lock().expect("lock").is_none());

        shutdown.store(true, Ordering::SeqCst);
        server.join().expect("server");
    }

    fn read_framed_http_response(
        reader: &mut BufReader<TcpStream>,
    ) -> (u16, HashMap<String, String>, String) {
        let mut status_line = String::new();
        let n = reader.read_line(&mut status_line).expect("status line");
        assert!(n > 0, "unexpected EOF reading status line");
        let status: u16 = status_line
            .split_whitespace()
            .nth(1)
            .expect("status code")
            .parse()
            .expect("u16 status");
        let mut headers = HashMap::new();
        loop {
            let mut line = String::new();
            let n = reader.read_line(&mut line).expect("header line");
            assert!(n > 0, "unexpected EOF in headers");
            if line == "\r\n" || line == "\n" {
                break;
            }
            if let Some((k, v)) = line.split_once(':') {
                headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_owned());
            }
        }
        let content_length: usize = headers
            .get("content-length")
            .expect("Content-Length header")
            .parse()
            .expect("usize content-length");
        let mut buf = vec![0u8; content_length];
        reader.read_exact(&mut buf).expect("read exact body");
        (status, headers, String::from_utf8(buf).expect("utf8 body"))
    }

    #[test]
    fn session_status_scroll_viewport_and_screenshot_mcp_blocks() {
        let (port, shutdown, _holder, server) = spawn_test_server("secret-key");
        let auth = [("Authorization", "Bearer secret-key")];

        let (status, headers, _) = http_exchange(
            port,
            "POST",
            "/mcp",
            &auth,
            &json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26"}}).to_string(),
        );
        assert_eq!(status, 200);
        let session_id = headers.get("mcp-session-id").expect("session id").clone();
        let session_headers = [
            ("Authorization", "Bearer secret-key"),
            ("Mcp-Session-Id", session_id.as_str()),
        ];

        let (status, _, _) = http_exchange(
            port,
            "POST",
            "/mcp",
            &session_headers,
            &json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"request_control","arguments":{}}}).to_string(),
        );
        assert_eq!(status, 200);

        let (status, _, body) = http_exchange(
            port,
            "POST",
            "/mcp",
            &session_headers,
            &json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"session_status","arguments":{"tab_id":"t1"}}}).to_string(),
        );
        assert_eq!(status, 200);
        let status_json: Value = serde_json::from_str(&body).expect("status json");
        assert_eq!(status_json["result"]["isError"], Value::Bool(false));
        let status_payload: Value = serde_json::from_str(
            status_json["result"]["content"][0]["text"]
                .as_str()
                .expect("text"),
        )
        .expect("payload");
        assert_eq!(status_payload["session"]["columns"], 80);
        assert_eq!(status_payload["session"]["cursor_visible"], true);
        assert_eq!(status_payload["session"]["cursor_in_viewport"], false);
        assert_eq!(status_payload["session"]["application_cursor"], true);

        let (status, _, body) = http_exchange(
            port,
            "POST",
            "/mcp",
            &session_headers,
            &json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"session_scroll","arguments":{"tab_id":"t1","delta":5}}}).to_string(),
        );
        assert_eq!(status, 200);
        let scroll_json: Value = serde_json::from_str(&body).expect("scroll json");
        let scroll_payload: Value = serde_json::from_str(
            scroll_json["result"]["content"][0]["text"]
                .as_str()
                .expect("text"),
        )
        .expect("payload");
        assert_eq!(scroll_payload["viewport_offset"], 12);

        let (status, _, body) = http_exchange(
            port,
            "POST",
            "/mcp",
            &session_headers,
            &json!({"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"session_output","arguments":{"tab_id":"t1","mode":"viewport"}}}).to_string(),
        );
        assert_eq!(status, 200);
        let out_json: Value = serde_json::from_str(&body).expect("out json");
        let out_payload: Value = serde_json::from_str(
            out_json["result"]["content"][0]["text"]
                .as_str()
                .expect("text"),
        )
        .expect("payload");
        assert_eq!(out_payload["mode"], "viewport");

        let (status, _, body) = http_exchange(
            port,
            "POST",
            "/mcp",
            &session_headers,
            &json!({"jsonrpc":"2.0","id":6,"method":"tools/call","params":{"name":"session_screenshot","arguments":{"tab_id":"t1","format":"ansi"}}}).to_string(),
        );
        assert_eq!(status, 200);
        let ansi_json: Value = serde_json::from_str(&body).expect("ansi json");
        let ansi_payload: Value = serde_json::from_str(
            ansi_json["result"]["content"][0]["text"]
                .as_str()
                .expect("text"),
        )
        .expect("payload");
        assert_eq!(ansi_payload["format"], "ansi");
        assert_eq!(ansi_payload["text"], "\x1b[31mhi\x1b[0m");
        assert_eq!(ansi_payload["cursor_visible"], true);
        assert_eq!(ansi_payload["cursor_in_viewport"], false);

        let (status, _, body) = http_exchange(
            port,
            "POST",
            "/mcp",
            &session_headers,
            &json!({"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"session_screenshot","arguments":{"tab_id":"t1","format":"png"}}}).to_string(),
        );
        assert_eq!(status, 200);
        let png_json: Value = serde_json::from_str(&body).expect("png json");
        assert_eq!(png_json["result"]["isError"], Value::Bool(false));
        assert_eq!(png_json["result"]["content"][0]["type"], "image");
        assert_eq!(png_json["result"]["content"][0]["mimeType"], "image/png");
        assert_eq!(png_json["result"]["content"][0]["data"], "iVBORw0KGgo=");
        assert_eq!(png_json["result"]["content"][1]["type"], "text");
        let meta: Value = serde_json::from_str(
            png_json["result"]["content"][1]["text"]
                .as_str()
                .expect("meta"),
        )
        .expect("meta json");
        assert_eq!(meta["width"], 640);
        assert_eq!(meta["height"], 384);
        assert_eq!(meta["columns"], 80);
        assert_eq!(meta["rows"], 24);
        assert_eq!(meta["cursor_visible"], true);
        assert_eq!(meta["cursor_in_viewport"], false);

        shutdown.store(true, Ordering::SeqCst);
        server.join().expect("server");
    }

    #[test]
    fn tool_descriptors_clarify_visible_vs_viewport_and_cursor_visibility() {
        let tools = tool_descriptors();
        let find_tool = |name: &str| -> &Value {
            tools
                .iter()
                .find(|entry| entry["name"].as_str() == Some(name))
                .expect("tool descriptor")
        };

        let output_tool = find_tool("session_output");
        let output_desc = output_tool["description"].as_str().expect("description");
        assert!(output_desc.contains("visible"));
        assert!(output_desc.contains("viewport"));
        assert!(output_desc.contains("ignores session_scroll"));
        let mode_desc = output_tool["inputSchema"]["properties"]["mode"]["description"]
            .as_str()
            .expect("mode description");
        assert!(mode_desc.contains("ignores scrollback offset"));
        assert!(mode_desc.contains("scrolled viewport"));

        let status_desc = find_tool("session_status")["description"]
            .as_str()
            .expect("status desc");
        assert!(status_desc.contains("cursor_visible"));
        assert!(status_desc.contains("cursor_in_viewport"));

        let screenshot_desc = find_tool("session_screenshot")["description"]
            .as_str()
            .expect("screenshot desc");
        assert!(screenshot_desc.contains("cursor_visible"));
        assert!(screenshot_desc.contains("cursor_in_viewport"));

        assert!(tools
            .iter()
            .all(|entry| entry["name"].as_str() != Some("session_run")));
        let input_tool = find_tool("session_input");
        let input_desc = input_tool["description"].as_str().expect("input desc");
        assert!(input_desc.contains("never appends Enter"));
        assert!(input_desc.contains("session_send_key"));
        assert!(input_desc.contains("not_connected"));
        assert!(input_tool["inputSchema"]["properties"]
            .get("append_newline")
            .is_none());
        assert!(!output_desc.contains("session_run"));
        let key_desc = find_tool("session_send_key")["description"]
            .as_str()
            .expect("key desc");
        assert!(key_desc.contains("session_input"));
        assert!(key_desc.contains("not_connected"));

        let upload = find_tool("sftp_upload");
        let upload_desc = upload["description"].as_str().expect("upload desc");
        assert!(upload_desc.contains("transfer_id"));
        assert!(upload_desc.contains("overwrite=true"));
        let upload_required = upload["inputSchema"]["required"]
            .as_array()
            .expect("upload required");
        assert!(upload_required.iter().any(|v| v.as_str() == Some("tab_id")));
        assert!(upload_required
            .iter()
            .any(|v| v.as_str() == Some("local_path")));
        assert!(upload_required
            .iter()
            .any(|v| v.as_str() == Some("remote_path")));
        let download = find_tool("sftp_download");
        let download_desc = download["description"].as_str().expect("download desc");
        assert!(download_desc.contains("Only real connected SSH"));
        assert!(download_desc.contains("overwrite=true"));
    }

    #[test]
    fn tool_descriptors_cover_session_authorization_reconnect_and_control_wording() {
        let tools = tool_descriptors();
        let find_tool = |name: &str| -> &Value {
            tools
                .iter()
                .find(|entry| entry["name"].as_str() == Some(name))
                .expect("tool descriptor")
        };
        assert!(tools
            .iter()
            .all(|entry| entry["name"].as_str() != Some("session_run")));

        let request_control = find_tool("request_control");
        let request_desc = request_control["description"]
            .as_str()
            .expect("request_control desc");
        assert!(request_desc.contains("one connected session"));
        assert!(request_desc.contains("scoped to this session and this conversation"));
        assert!(request_desc.contains("approval TTL"));
        assert!(request_desc.contains("skips the manual confirmation dialog"));
        assert!(request_desc.contains("even after release_control"));
        assert!(request_desc.contains("must still call request_control"));
        assert!(request_desc.contains("disconnected tab"));
        assert!(request_desc.contains("reconnect_session"));
        assert!(request_desc.contains("get_session/list_sessions"));
        assert!(request_desc.contains("auto-approve"));
        let request_required = request_control["inputSchema"]["required"]
            .as_array()
            .expect("request_control required");
        assert_eq!(request_required.len(), 1);
        assert_eq!(request_required[0].as_str(), Some("tab_id"));
        let request_props = request_control["inputSchema"]["properties"]
            .as_object()
            .expect("request_control props");
        for prop in ["tab_id", "conversation_id", "agent_name", "agent_icon"] {
            assert!(request_props.contains_key(prop), "missing property {prop}");
        }

        let release_control = find_tool("release_control");
        let release_desc = release_control["description"]
            .as_str()
            .expect("release_control desc");
        assert!(release_desc.contains("keep the temporary session approval"));
        assert!(release_desc.contains("Exit"));
        assert!(release_control["inputSchema"]["properties"]
            .get("tab_id")
            .is_some());
        assert!(release_control["inputSchema"].get("required").is_none());

        let reconnect = find_tool("reconnect_session");
        let reconnect_desc = reconnect["description"]
            .as_str()
            .expect("reconnect_session desc");
        assert!(reconnect_desc.contains("disconnected tab"));
        assert!(reconnect_desc.contains("request_control"));
        assert!(reconnect_desc.contains("temporary approval"));
        assert!(!reconnect_desc.contains("Requires control"));
        assert_eq!(reconnect["inputSchema"]["required"], json!(["tab_id"]));

        let connect_saved = find_tool("connect_saved");
        let connect_desc = connect_saved["description"]
            .as_str()
            .expect("connect_saved desc");
        assert!(!connect_desc.contains("Requires control"));
        assert!(connect_desc.contains("session-scoped authorization dialog"));
        assert!(connect_desc.contains("automatically gets control"));
        assert!(connect_desc.contains("With no window open"));
        let connect_props = connect_saved["inputSchema"]["properties"]
            .as_object()
            .expect("connect_saved props");
        for prop in ["profile_id", "conversation_id", "agent_name", "agent_icon"] {
            assert!(connect_props.contains_key(prop), "missing property {prop}");
        }
        assert_eq!(
            connect_saved["inputSchema"]["required"],
            json!(["profile_id"])
        );

        let duplicate = find_tool("duplicate_session");
        let duplicate_desc = duplicate["description"]
            .as_str()
            .expect("duplicate_session desc");
        assert!(!duplicate_desc.contains("Requires control"));
        assert!(duplicate_desc.contains("session-scoped authorization"));
        assert!(duplicate_desc.contains("automatically gets control"));
        let duplicate_props = duplicate["inputSchema"]["properties"]
            .as_object()
            .expect("duplicate_session props");
        for prop in ["tab_id", "conversation_id", "agent_name", "agent_icon"] {
            assert!(
                duplicate_props.contains_key(prop),
                "missing property {prop}"
            );
        }
        assert_eq!(duplicate["inputSchema"]["required"], json!(["tab_id"]));

        for name in [
            "session_input",
            "session_output",
            "session_status",
            "session_screenshot",
            "session_send_key",
            "sftp_upload",
            "sftp_download",
            "disconnect_session",
        ] {
            let desc = find_tool(name)["description"].as_str().expect("desc");
            assert!(
                desc.contains("Requires active control of that tab"),
                "{name} missing active control wording"
            );
            assert!(
                desc.contains("a valid approval for this conversation+session"),
                "{name} missing session approval wording"
            );
            assert!(!desc.contains("Requires control"), "{name} old wording");
        }

        let list_saved_desc = find_tool("list_saved_sessions")["description"]
            .as_str()
            .expect("list_saved_sessions desc");
        assert!(list_saved_desc.contains("No control required"));

        assert!(MCP_BOUNDARIES_TEXT.contains("temporary session approval"));
        assert!(MCP_BOUNDARIES_TEXT.contains("session-scoped authorization"));
        assert!(MCP_BOUNDARIES_TEXT.contains("reconnect"));
        assert!(MCP_BOUNDARIES_TEXT.contains("with no window open"));
        assert!(MCP_BOUNDARIES_TEXT
            .contains("Cannot: control a session without calling request_control"));
        assert!(MCP_BOUNDARIES_TEXT.contains("use one session's approval to control another"));
        assert!(MCP_BOUNDARIES_TEXT.contains("let multiple clients hold active control"));
    }

    #[test]
    fn sftp_tools_forward_sftp_transfer_results_and_structured_connection_errors() {
        let (port, shutdown, _holder, server) = spawn_test_server("secret-key");
        let auth = [("Authorization", "Bearer secret-key")];
        let (status, headers, _) = http_exchange(
            port,
            "POST",
            "/mcp",
            &auth,
            &json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26"}}).to_string(),
        );
        assert_eq!(status, 200);
        let session_id = headers
            .get("mcp-session-id")
            .expect("Mcp-Session-Id header")
            .clone();
        let session_headers = [
            ("Authorization", "Bearer secret-key"),
            ("Mcp-Session-Id", session_id.as_str()),
        ];
        let (status, _, _) = http_exchange(
            port,
            "POST",
            "/mcp",
            &session_headers,
            &json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"request_control","arguments":{}}}).to_string(),
        );
        assert_eq!(status, 200);

        let (status, _, body) = http_exchange(
            port,
            "POST",
            "/mcp",
            &session_headers,
            &json!({
                "jsonrpc":"2.0",
                "id":3,
                "method":"tools/call",
                "params":{
                    "name":"sftp_upload",
                    "arguments":{
                        "tab_id":"t1",
                        "local_path":"C:/tmp/a.txt",
                        "remote_path":"/home/u/a.txt",
                        "overwrite":false
                    }
                }
            })
            .to_string(),
        );
        assert_eq!(status, 200);
        let upload_json: Value = serde_json::from_str(&body).expect("upload json");
        assert_eq!(upload_json["result"]["isError"], Value::Bool(false));
        let payload: Value = serde_json::from_str(
            upload_json["result"]["content"][0]["text"]
                .as_str()
                .expect("upload payload text"),
        )
        .expect("upload payload json");
        assert_eq!(payload["transfer_id"], "sftp-transfer-1");
        assert_eq!(payload["status"], "running");
        assert_eq!(payload["completed"], false);
        assert_eq!(payload["policy"], "skip");
        assert_eq!(payload["local_path"], "C:/tmp/a.txt");
        assert_eq!(payload["remote_path"], "/home/u/a.txt");

        let (status, _, body) = http_exchange(
            port,
            "POST",
            "/mcp",
            &session_headers,
            &json!({
                "jsonrpc":"2.0",
                "id":4,
                "method":"tools/call",
                "params":{
                    "name":"session_input",
                    "arguments":{"tab_id":"t1","text":"pwd"}
                }
            })
            .to_string(),
        );
        assert_eq!(status, 200);
        let input_json: Value = serde_json::from_str(&body).expect("input json");
        assert_eq!(input_json["result"]["isError"], Value::Bool(true));
        let error: Value = serde_json::from_str(
            input_json["result"]["content"][0]["text"]
                .as_str()
                .expect("error payload text"),
        )
        .expect("error payload json");
        assert_eq!(error["code"], "not_connected");
        assert_eq!(error["state"], "connecting");
        assert_eq!(error["blocker"], "password");
        assert_eq!(error["tab_id"], "t1");

        shutdown.store(true, Ordering::SeqCst);
        server.join().expect("server");
    }

    #[test]
    fn http_keep_alive_serves_multiple_requests_on_one_socket() {
        let (port, shutdown, _holder, server) = spawn_test_server("secret-key");
        let stream = TcpStream::connect(("127.0.0.1", port)).expect("connect");
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .expect("timeout");
        let mut reader = BufReader::new(stream);

        {
            let w = reader.get_mut();
            write!(
                w,
                "GET /health HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: keep-alive\r\n\r\n"
            )
            .expect("write health");
            w.flush().expect("flush");
        }
        let (status, headers, body) = read_framed_http_response(&mut reader);
        assert_eq!(status, 200);
        assert_eq!(
            headers.get("connection").map(String::as_str),
            Some("keep-alive")
        );
        assert!(body.contains("\"status\":\"ok\""));

        let init_body = json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26"}}).to_string();
        {
            let w = reader.get_mut();
            write!(
                w,
                "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer secret-key\r\nConnection: keep-alive\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{init_body}",
                init_body.len()
            )
            .expect("write init");
            w.flush().expect("flush");
        }
        let (status, headers, body) = read_framed_http_response(&mut reader);
        assert_eq!(status, 200);
        assert_eq!(
            headers.get("connection").map(String::as_str),
            Some("keep-alive")
        );
        let init_json: Value = serde_json::from_str(&body).expect("init json");
        assert_eq!(init_json["result"]["protocolVersion"], "2025-03-26");

        {
            let w = reader.get_mut();
            write!(
                w,
                "GET /health HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n"
            )
            .expect("write close");
            w.flush().expect("flush");
        }
        let (status, headers, _) = read_framed_http_response(&mut reader);
        assert_eq!(status, 200);
        assert_eq!(headers.get("connection").map(String::as_str), Some("close"));
        let mut eof_check = [0u8; 1];
        assert_eq!(reader.read(&mut eof_check).expect("eof read"), 0);

        shutdown.store(true, Ordering::SeqCst);
        server.join().expect("server");
    }

    #[test]
    fn chunked_request_with_trailers_keeps_keepalive_stream_aligned() {
        let (port, shutdown, _holder, server) = spawn_test_server("secret-key");
        let stream = TcpStream::connect(("127.0.0.1", port)).expect("connect");
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .expect("timeout");
        let mut reader = BufReader::new(stream);

        let init_body = json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26"}}).to_string();
        {
            let w = reader.get_mut();
            write!(
                w,
                "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer secret-key\r\nConnection: keep-alive\r\nTransfer-Encoding: chunked\r\nContent-Type: application/json\r\n\r\n{:x}\r\n{init_body}\r\n0\r\nX-Trailer-One: a\r\nX-Trailer-Two: b\r\n\r\n",
                init_body.len()
            )
            .expect("write chunked with trailers");
            w.flush().expect("flush");
        }
        let (status, _, body) = read_framed_http_response(&mut reader);
        assert_eq!(status, 200);
        let init_json: Value = serde_json::from_str(&body).expect("init json");
        assert_eq!(init_json["result"]["protocolVersion"], "2025-03-26");

        {
            let w = reader.get_mut();
            write!(
                w,
                "GET /health HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n"
            )
            .expect("write follow-up health");
            w.flush().expect("flush");
        }
        let (status, _, health_body) = read_framed_http_response(&mut reader);
        assert_eq!(status, 200);
        assert!(health_body.contains("\"status\":\"ok\""));

        shutdown.store(true, Ordering::SeqCst);
        server.join().expect("server");
    }

    #[test]
    fn initialize_client_identity_is_injected_and_explicit_arguments_override() {
        let (port, shutdown, captured, server) = spawn_capture_server();
        let init_body = json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {
                "protocolVersion": "2025-03-26",
                "clientInfo": {
                    "name": "Claude Code",
                    "icons": [{ "src": "data:image/png;base64,iVBORw0KGgo=" }]
                }
            }
        });
        let (status, headers, _) = http_exchange(port, "POST", "/mcp", &[], &init_body.to_string());
        assert_eq!(status, 200);
        let session_id = headers
            .get("mcp-session-id")
            .expect("Mcp-Session-Id header")
            .clone();
        let session_headers = [("Mcp-Session-Id", session_id.as_str())];

        let (status, _, body) = http_exchange(
            port,
            "POST",
            "/mcp",
            &session_headers,
            &json!({
                "jsonrpc":"2.0",
                "id":2,
                "method":"tools/call",
                "params":{"name":"request_control","arguments":{"tab_id":"t1"}}
            })
            .to_string(),
        );
        assert_eq!(status, 200);
        let rc_json: Value = serde_json::from_str(&body).expect("request_control json");
        assert_eq!(rc_json["result"]["isError"], Value::Bool(false));

        let (status, _, body) = http_exchange(
            port,
            "POST",
            "/mcp",
            &session_headers,
            &json!({
                "jsonrpc":"2.0",
                "id":3,
                "method":"tools/call",
                "params":{
                    "name":"connect_saved",
                    "arguments":{
                        "profile_id":"profile-1",
                        "agent_name":"Explicit Harness",
                        "agent_icon":"terminal"
                    }
                }
            })
            .to_string(),
        );
        assert_eq!(status, 200);
        let connect_json: Value = serde_json::from_str(&body).expect("connect_saved json");
        assert_eq!(connect_json["result"]["isError"], Value::Bool(false));

        let (status, _, body) = http_exchange(
            port,
            "POST",
            "/mcp",
            &session_headers,
            &json!({
                "jsonrpc":"2.0",
                "id":4,
                "method":"tools/call",
                "params":{"name":"reconnect_session","arguments":{"tab_id":"t1"}}
            })
            .to_string(),
        );
        assert_eq!(status, 200);
        let reconnect_json: Value = serde_json::from_str(&body).expect("reconnect json");
        assert_eq!(reconnect_json["result"]["isError"], Value::Bool(false));

        // A second client prefers `title` over `name` and does not accept an
        // https icon URL (no network fetch).
        let titled_init = json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {
                "protocolVersion": "2025-03-26",
                "clientInfo": {
                    "name": "Fallback Name",
                    "title": "Titled Harness",
                    "icons": [{ "src": "https://example.com/icon.png" }]
                }
            }
        });
        let (status, headers, _) =
            http_exchange(port, "POST", "/mcp", &[], &titled_init.to_string());
        assert_eq!(status, 200);
        let titled_session_id = headers
            .get("mcp-session-id")
            .expect("Mcp-Session-Id header")
            .clone();
        let titled_headers = [("Mcp-Session-Id", titled_session_id.as_str())];
        let (status, _, body) = http_exchange(
            port,
            "POST",
            "/mcp",
            &titled_headers,
            &json!({
                "jsonrpc":"2.0",
                "id":5,
                "method":"tools/call",
                "params":{"name":"duplicate_session","arguments":{"tab_id":"t1"}}
            })
            .to_string(),
        );
        assert_eq!(status, 200);
        let duplicate_json: Value = serde_json::from_str(&body).expect("duplicate json");
        assert_eq!(duplicate_json["result"]["isError"], Value::Bool(false));

        let calls = captured.lock().expect("lock");
        let request_control = captured_params(calls.as_slice(), METHOD_REQUEST_CONTROL);
        assert_eq!(request_control["tab_id"], "t1");
        assert_eq!(request_control["agent_name"], "Claude Code");
        assert_eq!(
            request_control["agent_icon"],
            "data:image/png;base64,iVBORw0KGgo="
        );

        let connect_saved = captured_params(calls.as_slice(), METHOD_CONNECT_SAVED);
        assert_eq!(connect_saved["profile_id"], "profile-1");
        assert_eq!(connect_saved["agent_name"], "Explicit Harness");
        assert_eq!(connect_saved["agent_icon"], "terminal");

        let duplicate = captured_params(calls.as_slice(), METHOD_DUPLICATE_SESSION);
        assert_eq!(duplicate["tab_id"], "t1");
        assert_eq!(duplicate["agent_name"], "Titled Harness");
        assert!(duplicate.get("agent_icon").is_none());

        let reconnect = captured_params(calls.as_slice(), METHOD_RECONNECT_SESSION);
        assert_eq!(reconnect["tab_id"], "t1");
        drop(calls);

        shutdown.store(true, Ordering::SeqCst);
        server.join().expect("server");
    }
}
