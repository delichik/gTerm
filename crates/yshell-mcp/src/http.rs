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
    METHOD_LIST_SAVED, METHOD_LIST_SESSIONS, METHOD_RELEASE_CONTROL, METHOD_REQUEST_CONTROL,
    METHOD_SESSION_INPUT, METHOD_SESSION_OUTPUT, METHOD_SESSION_RUN, METHOD_SESSION_SEND_KEY,
};

const MAX_HEADER_LINES: usize = 128;
const MAX_BODY_BYTES: usize = 4 * 1024 * 1024;
const SSE_POLL_INTERVAL: Duration = Duration::from_millis(200);
const SSE_KEEPALIVE_INTERVAL: Duration = Duration::from_secs(15);

type RequestHandler = Arc<dyn Fn(IpcRequest) -> IpcResponse + Send + Sync>;
type DisconnectHandler = Arc<dyn Fn(String) + Send + Sync>;

/// Shared state across HTTP/SSE connections handled by the MCP daemon.
#[derive(Clone)]
pub struct McpHttpState {
    internal_token: String,
    api_key: String,
    next_id: Arc<AtomicU64>,
    next_session: Arc<AtomicU64>,
    sse_sessions: Arc<Mutex<HashMap<String, mpsc::Sender<String>>>>,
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

struct HttpRequest {
    method: String,
    path: String,
    query: HashMap<String, String>,
    headers: HashMap<String, String>,
    body: Vec<u8>,
}

/// Handle one accepted TCP connection speaking HTTP/1.1 for MCP Streamable HTTP / SSE.
pub fn handle_http_connection(
    stream: TcpStream,
    state: &McpHttpState,
    shutdown: &AtomicBool,
) -> io::Result<()> {
    let _ = stream.set_nodelay(true);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(30)));

    let mut reader = BufReader::new(stream.try_clone()?);
    let mut writer = stream;

    let Some(req) = read_http_request(&mut reader)? else {
        return Ok(());
    };

    if req.method == "OPTIONS" {
        return write_cors_preflight(&mut writer);
    }

    if req.method == "GET" && req.path == "/health" {
        return write_json_response(
            &mut writer,
            200,
            "OK",
            &[],
            &json!({ "status": "ok", "transports": ["streamable-http", "sse"] }),
        );
    }

    if !is_authorized(&state.api_key, &req.headers, &req.query) {
        return write_json_response(
            &mut writer,
            401,
            "Unauthorized",
            &[("WWW-Authenticate", "Bearer")],
            &json!({ "error": "unauthorized: invalid or missing API key" }),
        );
    }

    match (req.method.as_str(), req.path.as_str()) {
        // Streamable HTTP (MCP 2025-03-26)
        ("POST", "/mcp" | "/") => handle_streamable_post(&req, state, &mut writer),
        ("DELETE", "/mcp" | "/") => handle_streamable_delete(&req, state, &mut writer),
        ("GET", "/mcp") => handle_streamable_get(&mut writer, shutdown),
        // Legacy HTTP + SSE (MCP 2024-11-05)
        ("GET", "/sse") => handle_legacy_sse(state, &mut writer, shutdown),
        ("POST", "/messages" | "/message") => handle_legacy_message(&req, state, &mut writer),
        _ => write_json_response(
            &mut writer,
            404,
            "Not Found",
            &[],
            &json!({ "error": format!("unknown endpoint: {} {}", req.method, req.path) }),
        ),
    }
}

fn handle_streamable_post(
    req: &HttpRequest,
    state: &McpHttpState,
    writer: &mut TcpStream,
) -> io::Result<()> {
    let message: Value = match serde_json::from_slice(&req.body) {
        Ok(value) => value,
        Err(error) => {
            return write_json_response(
                writer,
                400,
                "Bad Request",
                &[],
                &json!({
                    "jsonrpc": "2.0",
                    "id": Value::Null,
                    "error": { "code": -32700, "message": format!("invalid JSON: {error}") }
                }),
            );
        }
    };

    let method = message
        .get("method")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let is_notification = message.get("id").is_none() || method.starts_with("notifications/");
    if is_notification {
        return write_empty_response(writer, 202, "Accepted", &[]);
    }

    let existing_session = req.headers.get("mcp-session-id").cloned();
    let session_id = if method == "initialize" {
        existing_session.unwrap_or_else(|| state.mint_session_id())
    } else {
        existing_session.unwrap_or_else(|| "mcp-default".to_owned())
    };

    let response = dispatch_jsonrpc(state, &session_id, &message);
    let extra_headers = [("Mcp-Session-Id", session_id.as_str())];
    write_json_response(writer, 200, "OK", &extra_headers, &response)
}

fn handle_streamable_delete(
    req: &HttpRequest,
    state: &McpHttpState,
    writer: &mut TcpStream,
) -> io::Result<()> {
    if let Some(session_id) = req.headers.get("mcp-session-id") {
        if !session_id.is_empty() {
            (state.on_disconnect)(session_id.clone());
        }
    }
    write_empty_response(writer, 204, "No Content", &[])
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
) -> io::Result<()> {
    let Some(session_id) = req
        .query
        .get("sessionId")
        .or_else(|| req.query.get("session_id"))
        .cloned()
        .filter(|s| !s.is_empty())
    else {
        return write_json_response(
            writer,
            400,
            "Bad Request",
            &[],
            &json!({ "error": "missing sessionId query parameter" }),
        );
    };

    let sender = state
        .sse_sessions
        .lock()
        .ok()
        .and_then(|guard| guard.get(&session_id).cloned());
    let Some(tx) = sender else {
        return write_json_response(
            writer,
            404,
            "Not Found",
            &[],
            &json!({ "error": format!("unknown or expired SSE session `{session_id}`") }),
        );
    };

    let message: Value = match serde_json::from_slice(&req.body) {
        Ok(value) => value,
        Err(error) => {
            return write_json_response(
                writer,
                400,
                "Bad Request",
                &[],
                &json!({ "error": format!("invalid JSON: {error}") }),
            );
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

    write_text_response(writer, 202, "Accepted", "Accepted")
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
                Ok(value) => json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": {
                        "content": [{ "type": "text", "text": value.to_string() }],
                        "isError": false
                    }
                }),
                Err(message) => json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": {
                        "content": [{
                            "type": "text",
                            "text": json!({ "error": message }).to_string()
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

fn dispatch_tool(
    state: &McpHttpState,
    client_id: &str,
    name: &str,
    arguments: &Value,
) -> Result<Value, String> {
    let method = match name {
        "get_mcp_info" => METHOD_GET_MCP_INFO,
        "list_saved_sessions" => METHOD_LIST_SAVED,
        "list_sessions" | "list_connected_sessions" => METHOD_LIST_SESSIONS,
        "get_session" => METHOD_GET_SESSION,
        "request_control" => METHOD_REQUEST_CONTROL,
        "release_control" => METHOD_RELEASE_CONTROL,
        "session_input" => METHOD_SESSION_INPUT,
        "session_output" => METHOD_SESSION_OUTPUT,
        "session_run" => METHOD_SESSION_RUN,
        "session_send_key" => METHOD_SESSION_SEND_KEY,
        "connect_saved" => METHOD_CONNECT_SAVED,
        "disconnect_session" => METHOD_DISCONNECT_SESSION,
        "duplicate_session" => METHOD_DUPLICATE_SESSION,
        other => return Err(format!("unknown tool: {other}")),
    };

    if name == "session_output" {
        let mode = arguments
            .get("mode")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if OutputMode::parse(mode).is_none() {
            return Err(format!("invalid mode `{mode}`"));
        }
    }

    let request = IpcRequest {
        id: state.next_id.fetch_add(1, Ordering::SeqCst),
        method: method.to_owned(),
        params: arguments.clone(),
        token: state.internal_token.clone(),
        client_id: client_id.to_owned(),
    };
    let response = (state.on_request)(request);
    if let Some(error) = response.error {
        return Err(format!("{}: {}", error.code, error.message));
    }
    let Some(result) = response.result else {
        return Err("empty MCP result".to_owned());
    };
    Ok(result_json(&result))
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
            // Drain trailing CRLF / optional trailers.
            let mut trailer = String::new();
            let _ = reader.read_line(&mut trailer);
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

fn write_cors_preflight(writer: &mut impl Write) -> io::Result<()> {
    write!(
        writer,
        "HTTP/1.1 204 No Content\r\n\
         Access-Control-Allow-Origin: *\r\n\
         Access-Control-Allow-Methods: GET, POST, DELETE, OPTIONS\r\n\
         Access-Control-Allow-Headers: Content-Type, Authorization, X-API-Key, Mcp-Session-Id, Accept\r\n\
         Access-Control-Expose-Headers: Mcp-Session-Id\r\n\
         Content-Length: 0\r\n\
         Connection: close\r\n\r\n"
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
) -> io::Result<()> {
    let payload = serde_json::to_vec(body)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    write!(
        writer,
        "HTTP/1.1 {status} {reason}\r\n\
         Content-Type: application/json\r\n\
         Access-Control-Allow-Origin: *\r\n\
         Access-Control-Expose-Headers: Mcp-Session-Id\r\n\
         Content-Length: {}\r\n\
         Connection: close\r\n",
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
) -> io::Result<()> {
    write!(
        writer,
        "HTTP/1.1 {status} {reason}\r\n\
         Content-Type: text/plain; charset=utf-8\r\n\
         Access-Control-Allow-Origin: *\r\n\
         Content-Length: {}\r\n\
         Connection: close\r\n\r\n{}",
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
) -> io::Result<()> {
    write!(
        writer,
        "HTTP/1.1 {status} {reason}\r\n\
         Access-Control-Allow-Origin: *\r\n\
         Access-Control-Expose-Headers: Mcp-Session-Id\r\n\
         Content-Length: 0\r\n\
         Connection: close\r\n"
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
            "gTerm MCP status, product boundaries, and endpoint config hint. No control required. Terminal sessions only — not SFTP/tunnels; passwords and host keys stay in the GUI.",
            json!({ "type": "object", "properties": {} }),
        ),
        tool(
            "list_saved_sessions",
            "List saved session profiles from the running gTerm app.",
            json!({ "type": "object", "properties": {} }),
        ),
        tool(
            "list_sessions",
            "List open terminal tabs. Each entry includes state and blocker (none|password|host_key|connecting|…). SFTP tabs are out of scope.",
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
            "Ask the user to grant AI control (consent dialog unless auto-approve is on). Required before mutating tools.",
            json!({ "type": "object", "properties": {} }),
        ),
        tool(
            "release_control",
            "Release AI control after finishing work.",
            json!({ "type": "object", "properties": {} }),
        ),
        tool(
            "session_run",
            "Primary primitive: optionally send text (append newline by default), then wait until quiet, regex match, or timeout. Set cancel_on_timeout=true to send Ctrl+C if timeout_ms is reached. Returns JSON text/timed_out/state/blocker. Requires control.",
            json!({
                "type": "object",
                "properties": {
                    "tab_id": { "type": "string" },
                    "text": { "type": "string" },
                    "append_newline": { "type": "boolean", "default": true },
                    "timeout_ms": { "type": "integer", "minimum": 100, "default": 15000 },
                    "until_quiet_ms": { "type": "integer", "minimum": 0, "default": 400 },
                    "until_regex": { "type": "string" },
                    "cancel_on_timeout": {
                        "type": "boolean",
                        "default": false,
                        "description": "Send Ctrl+C to abort the running remote command if timeout_ms is reached."
                    }
                },
                "required": ["tab_id"]
            }),
        ),
        tool(
            "session_input",
            "Send text to a terminal tab without waiting (advanced). Prefer session_run. Requires control. Does not steal focus sync broadcast.",
            json!({
                "type": "object",
                "properties": {
                    "tab_id": { "type": "string" },
                    "text": { "type": "string" },
                    "append_newline": { "type": "boolean", "default": true }
                },
                "required": ["tab_id", "text"]
            }),
        ),
        tool(
            "session_output",
            "One-shot terminal read (advanced; no wait). Modes: since_input, last_line, last_n, visible. Prefer session_run. Requires control.",
            json!({
                "type": "object",
                "properties": {
                    "tab_id": { "type": "string" },
                    "mode": {
                        "type": "string",
                        "enum": ["since_input", "last_line", "last_n", "visible"]
                    },
                    "n": { "type": "integer", "minimum": 1 }
                },
                "required": ["tab_id", "mode"]
            }),
        ),
        tool(
            "session_send_key",
            "Send a key to a tab: enter, tab, escape, backspace, up/down/left/right, or ctrl+c / ctrl+d / alt+…. Requires control.",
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
            "Open a saved profile as a new tab. Returns tab_id plus state/blocker — password and host-key prompts stay in the GUI. Requires control.",
            json!({
                "type": "object",
                "properties": { "profile_id": { "type": "string" } },
                "required": ["profile_id"]
            }),
        ),
        tool(
            "disconnect_session",
            "Disconnect the session for a tab and close the tab by default (set close_tab=false to keep the disconnected tab open). Requires control.",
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
            "Duplicate a tab's connection into a new tab. Returns state/blocker. Requires control.",
            json!({
                "type": "object",
                "properties": { "tab_id": { "type": "string" } },
                "required": ["tab_id"]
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
        IpcResult::SessionRun {
            text,
            timed_out,
            state,
            blocker,
            tab_id,
        } => json!({
            "text": text,
            "timed_out": timed_out,
            "state": state,
            "blocker": blocker,
            "tab_id": tab_id,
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
                        IpcResponse::ok(
                            req.id,
                            IpcResult::SessionOutput {
                                text: "terminal output ok".to_owned(),
                                mode: "visible".to_owned(),
                            },
                        )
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
}
