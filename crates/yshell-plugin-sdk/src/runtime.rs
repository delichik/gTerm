//! Connection runtime: handshake, NDJSON reader thread, serialized writer, and
//! request dispatch.

use std::collections::HashMap;
use std::io::{self, BufRead, BufReader, Write};
use std::net::{Shutdown, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use serde_json::Value;
use yshell_plugin_wire::{PluginMessage, UiAnswer, MAX_FRAME_BYTES, PROTOCOL_VERSION};

use crate::args::LaunchArgs;
use crate::context::{RequestContext, UiOutcome};
use crate::error::PluginError;
use crate::handler::{dispatch, PluginHandler};

/// How long the SDK waits for the loopback connection to the Host.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// How long the SDK waits for `welcome` after sending `hello`.
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(15);
/// Per-write socket timeout so a dead Host cannot block the handler forever.
const WRITE_TIMEOUT: Duration = Duration::from_secs(10);

/// First request id the SDK uses for plugin to Host `ui.request` frames.
///
/// Host to plugin request ids start at 1 and grow upwards. The SDK starts its
/// own request ids at `1 << 63`, so the two directions cannot collide in
/// practice. Handlers never choose these ids; [`RequestContext::ui_request`]
/// allocates them.
pub const UI_REQUEST_ID_BASE: u64 = 1 << 63;

#[derive(Default)]
struct Routing {
    /// UI request id -> channel receiving the Host's answer.
    pending_ui: HashMap<u64, Sender<UiOutcome>>,
    /// Host request id -> UI request ids currently waiting on it.
    active_ui: HashMap<u64, Vec<u64>>,
    /// Live Host request id -> cooperative cancellation flag.
    requests: HashMap<u64, Arc<AtomicBool>>,
    /// Set once the connection ended; the value explains why.
    closed: Option<String>,
}

/// State shared between the handler thread, the reader thread, and
/// [`RequestContext`].
pub(crate) struct Shared {
    writer: Mutex<TcpStream>,
    routing: Mutex<Routing>,
    next_ui_id: AtomicU64,
}

impl Shared {
    fn new(writer: TcpStream) -> Self {
        Self {
            writer: Mutex::new(writer),
            routing: Mutex::new(Routing::default()),
            next_ui_id: AtomicU64::new(UI_REQUEST_ID_BASE),
        }
    }

    /// Encodes and writes one frame under the writer lock.
    pub(crate) fn send(&self, message: &PluginMessage) -> Result<(), String> {
        let mut writer = self
            .writer
            .lock()
            .map_err(|_| "the plugin writer is unavailable".to_owned())?;
        write_message(&mut writer, message)
    }

    /// Shuts the socket down in both directions to unblock the reader thread.
    pub(crate) fn shutdown(&self) {
        if let Ok(writer) = self.writer.lock() {
            let _ = writer.shutdown(Shutdown::Both);
        }
    }

    pub(crate) fn is_connected(&self) -> bool {
        self.routing
            .lock()
            .is_ok_and(|routing| routing.closed.is_none())
    }

    pub(crate) fn close_reason(&self) -> Option<String> {
        self.routing
            .lock()
            .ok()
            .and_then(|routing| routing.closed.clone())
    }

    /// Registers a UI request waiter and allocates its id.
    ///
    /// The closed and cancelled checks happen under the routing lock, the same
    /// lock the reader takes to cancel a request, so a cancel cannot fall
    /// between the check and the registration.
    pub(crate) fn begin_ui_request(
        &self,
        host_request_id: u64,
        cancelled: &AtomicBool,
    ) -> Result<(u64, Receiver<UiOutcome>), PluginError> {
        let mut routing = self
            .routing
            .lock()
            .map_err(|_| PluginError::internal("the plugin connection state is unavailable"))?;
        if let Some(reason) = &routing.closed {
            return Err(PluginError::internal(format!(
                "the host connection is closed: {reason}"
            )));
        }
        if cancelled.load(Ordering::SeqCst) {
            return Err(PluginError::cancelled(
                "the request was cancelled by the host",
            ));
        }
        let ui_id = self.next_ui_id.fetch_add(1, Ordering::SeqCst);
        let (sender, receiver) = mpsc::channel();
        routing.pending_ui.insert(ui_id, sender);
        routing
            .active_ui
            .entry(host_request_id)
            .or_default()
            .push(ui_id);
        Ok((ui_id, receiver))
    }

    /// Drops a UI waiter that returned without receiving an outcome.
    pub(crate) fn forget_ui(&self, host_request_id: u64, ui_id: u64) {
        let Ok(mut routing) = self.routing.lock() else {
            return;
        };
        routing.pending_ui.remove(&ui_id);
        forget_active_ui(&mut routing, host_request_id, ui_id);
    }

    /// Clears all routing entries for a finished Host request.
    fn complete_request(&self, id: u64) {
        let Ok(mut routing) = self.routing.lock() else {
            return;
        };
        routing.requests.remove(&id);
        if let Some(ui_ids) = routing.active_ui.remove(&id) {
            for ui_id in ui_ids {
                routing.pending_ui.remove(&ui_id);
            }
        }
    }
}

fn forget_active_ui(routing: &mut Routing, host_request_id: u64, ui_id: u64) {
    let mut remove_entry = false;
    if let Some(ui_ids) = routing.active_ui.get_mut(&host_request_id) {
        ui_ids.retain(|candidate| *candidate != ui_id);
        remove_entry = ui_ids.is_empty();
    }
    if remove_entry {
        routing.active_ui.remove(&host_request_id);
    }
}

/// Messages the reader thread hands to the handler thread.
enum Inbound {
    Request {
        id: u64,
        method: String,
        params: Value,
        cancelled: Arc<AtomicBool>,
    },
    Closed(String),
}

/// Connects to the Host described by `args`, performs the handshake, and
/// serves requests with `handler` until the connection ends.
///
/// Returns a human-readable error when validation, the manifest, the
/// connection, the handshake, framing, or the protocol fails, and when the
/// Host closes the connection (including a normal Host-side shutdown). The
/// SDK itself never panics on malformed input; panics inside a handler are
/// not caught.
pub fn run_with_args<H: PluginHandler>(args: &LaunchArgs, mut handler: H) -> Result<(), String> {
    args.validate()?;
    let manifest = args.load_manifest()?;
    let plugin_id = manifest.id;

    let stream = TcpStream::connect_timeout(&args.endpoint, CONNECT_TIMEOUT).map_err(|error| {
        format!(
            "failed to connect to the host at {}: {error}",
            args.endpoint
        )
    })?;
    let _ = stream.set_nodelay(true);
    stream
        .set_read_timeout(Some(HANDSHAKE_TIMEOUT))
        .map_err(|error| format!("failed to configure the host connection: {error}"))?;
    stream
        .set_write_timeout(Some(WRITE_TIMEOUT))
        .map_err(|error| format!("failed to configure the host connection: {error}"))?;
    let mut writer = stream
        .try_clone()
        .map_err(|error| format!("failed to clone the host connection: {error}"))?;
    let mut reader = BufReader::new(stream);
    handshake(&mut reader, &mut writer, &plugin_id, &args.token)?;
    reader
        .get_ref()
        .set_read_timeout(None)
        .map_err(|error| format!("failed to configure the host connection: {error}"))?;

    let shared = Arc::new(Shared::new(writer));
    let (inbound_tx, inbound_rx) = mpsc::channel::<Inbound>();
    let reader_shared = Arc::clone(&shared);
    let reader_thread = thread::Builder::new()
        .name("yshell-plugin-reader".to_owned())
        .spawn(move || {
            let mut reader = reader;
            reader_loop(&mut reader, &reader_shared, inbound_tx);
        })
        .map_err(|error| format!("failed to start the plugin reader thread: {error}"))?;

    let result = {
        let _shutdown = ShutdownOnDrop(&shared);
        handle_inbound(&mut handler, &shared, &plugin_id, &inbound_rx)
    };
    shared.shutdown();
    let _ = reader_thread.join();
    result
}

/// Shuts the socket down if serving unwinds, so the reader thread cannot stay
/// blocked forever after a handler panic.
struct ShutdownOnDrop<'a>(&'a Shared);

impl Drop for ShutdownOnDrop<'_> {
    fn drop(&mut self) {
        self.0.shutdown();
    }
}

fn handshake(
    reader: &mut BufReader<TcpStream>,
    writer: &mut TcpStream,
    plugin_id: &str,
    token: &str,
) -> Result<(), String> {
    let hello = PluginMessage::Hello {
        protocol: PROTOCOL_VERSION,
        plugin_id: plugin_id.to_owned(),
        token: token.to_owned(),
    };
    write_message(writer, &hello).map_err(|error| format!("failed to send hello: {error}"))?;
    let line = match read_ndjson_line(reader, MAX_FRAME_BYTES) {
        Ok(Some(line)) => line,
        Ok(None) => return Err("the host closed the connection before sending welcome".to_owned()),
        Err(error) => {
            if matches!(
                error.kind(),
                io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
            ) {
                return Err(format!(
                    "timed out after {}s waiting for the host's welcome",
                    HANDSHAKE_TIMEOUT.as_secs()
                ));
            }
            return Err(format!("failed to read the host's welcome: {error}"));
        }
    };
    let message: PluginMessage = serde_json::from_slice(&line)
        .map_err(|error| format!("the host's welcome was not valid JSON: {error}"))?;
    match message {
        PluginMessage::Welcome {
            protocol,
            plugin_id: welcomed_id,
        } => {
            if protocol != PROTOCOL_VERSION {
                return Err(format!(
                    "protocol version mismatch: the host speaks protocol {protocol}, this plugin speaks protocol {PROTOCOL_VERSION}"
                ));
            }
            if welcomed_id != plugin_id {
                return Err(format!(
                    "plugin id mismatch: the host welcomed `{welcomed_id}`, this plugin is `{plugin_id}`"
                ));
            }
            Ok(())
        }
        PluginMessage::Refuse { reason } => Err(format!("the host refused the plugin: {reason}")),
        other => Err(format!(
            "the host sent an unexpected message during the handshake: {}",
            message_name(&other)
        )),
    }
}

fn message_name(message: &PluginMessage) -> &'static str {
    match message {
        PluginMessage::Hello { .. } => "hello",
        PluginMessage::Welcome { .. } => "welcome",
        PluginMessage::Request { .. } => "request",
        PluginMessage::Response { .. } => "response",
        PluginMessage::Cancel { .. } => "cancel",
        PluginMessage::Refuse { .. } => "refuse",
    }
}

fn reader_loop(reader: &mut BufReader<TcpStream>, shared: &Shared, inbound: Sender<Inbound>) {
    loop {
        let line = match read_ndjson_line(reader, MAX_FRAME_BYTES) {
            Ok(Some(line)) => line,
            Ok(None) => {
                fail_connection(
                    shared,
                    &inbound,
                    "the host closed the connection".to_owned(),
                );
                return;
            }
            Err(error) => {
                fail_connection(
                    shared,
                    &inbound,
                    format!("failed to read from the host: {error}"),
                );
                return;
            }
        };
        let message: PluginMessage = match serde_json::from_slice(&line) {
            Ok(message) => message,
            Err(error) => {
                fail_connection(
                    shared,
                    &inbound,
                    format!("invalid JSON frame from the host: {error}"),
                );
                return;
            }
        };
        match message {
            PluginMessage::Request { id, method, params } => {
                if !queue_request(shared, &inbound, id, method, params) {
                    return;
                }
            }
            PluginMessage::Response {
                id,
                ok,
                result,
                error,
            } => deliver_response(shared, id, ok, result, error),
            PluginMessage::Cancel { id } => cancel_request(shared, id),
            PluginMessage::Refuse { reason } => {
                fail_connection(
                    shared,
                    &inbound,
                    format!("the host refused the plugin: {reason}"),
                );
                return;
            }
            PluginMessage::Hello { .. } | PluginMessage::Welcome { .. } => {
                fail_connection(
                    shared,
                    &inbound,
                    "the host sent an unexpected handshake message".to_owned(),
                );
                return;
            }
        }
    }
}

/// Queues one Host request for the handler thread. Returns `false` when the
/// reader should stop.
fn queue_request(
    shared: &Shared,
    inbound: &Sender<Inbound>,
    id: u64,
    method: String,
    params: Value,
) -> bool {
    let cancelled = Arc::new(AtomicBool::new(false));
    {
        let Ok(mut routing) = shared.routing.lock() else {
            fail_connection(
                shared,
                inbound,
                "the plugin connection state is unavailable".to_owned(),
            );
            return false;
        };
        if routing.closed.is_some() {
            return false;
        }
        if routing.requests.contains_key(&id) {
            drop(routing);
            fail_connection(
                shared,
                inbound,
                format!("the host reused live request id {id}"),
            );
            return false;
        }
        routing.requests.insert(id, Arc::clone(&cancelled));
    }
    inbound
        .send(Inbound::Request {
            id,
            method,
            params,
            cancelled,
        })
        .is_ok()
}

/// Delivers a Host `response` to the UI waiter it answers, if any. A response
/// for a timed-out or cancelled UI request is ignored.
fn deliver_response(
    shared: &Shared,
    id: u64,
    ok: bool,
    result: Value,
    error: Option<yshell_plugin_wire::WireError>,
) {
    let waiter = {
        let Ok(mut routing) = shared.routing.lock() else {
            return;
        };
        let waiter = routing.pending_ui.remove(&id);
        for ui_ids in routing.active_ui.values_mut() {
            ui_ids.retain(|ui_id| *ui_id != id);
        }
        routing.active_ui.retain(|_, ui_ids| !ui_ids.is_empty());
        waiter
    };
    let Some(sender) = waiter else {
        return;
    };
    let outcome = if ok {
        match serde_json::from_value::<UiAnswer>(result) {
            Ok(answer) => match answer.validate() {
                Ok(()) => UiOutcome::Answer(answer),
                Err(error) => UiOutcome::Error(PluginError::internal(format!(
                    "the host returned an invalid ui.answer: {error}"
                ))),
            },
            Err(error) => UiOutcome::Error(PluginError::internal(format!(
                "the host returned an invalid ui.answer: {error}"
            ))),
        }
    } else {
        UiOutcome::Error(match error {
            Some(wire) => PluginError::new(wire.code, wire.message),
            None => PluginError::internal(
                "the host returned a failed ui.request response without an error",
            ),
        })
    };
    let _ = sender.send(outcome);
}

/// Marks a Host request cancelled and wakes every UI request waiting on it.
fn cancel_request(shared: &Shared, id: u64) {
    let senders: Vec<Sender<UiOutcome>> = {
        let Ok(mut routing) = shared.routing.lock() else {
            return;
        };
        if let Some(cancelled) = routing.requests.get(&id) {
            cancelled.store(true, Ordering::SeqCst);
        }
        let ui_ids = routing.active_ui.remove(&id).unwrap_or_default();
        let mut senders = Vec::with_capacity(ui_ids.len());
        for ui_id in ui_ids {
            if let Some(sender) = routing.pending_ui.remove(&ui_id) {
                senders.push(sender);
            }
        }
        senders
    };
    for sender in senders {
        let _ = sender.send(UiOutcome::Cancelled);
    }
}

/// Records why the connection ended, wakes every waiter, and asks the handler
/// thread to stop.
fn fail_connection(shared: &Shared, inbound: &Sender<Inbound>, reason: String) {
    let waiters: HashMap<u64, Sender<UiOutcome>> = {
        let Ok(mut routing) = shared.routing.lock() else {
            let _ = inbound.send(Inbound::Closed(
                "the plugin connection state is unavailable".to_owned(),
            ));
            return;
        };
        if routing.closed.is_none() {
            routing.closed = Some(reason.clone());
        }
        routing.active_ui.clear();
        std::mem::take(&mut routing.pending_ui)
    };
    for (_, sender) in waiters {
        let _ = sender.send(UiOutcome::Disconnected(reason.clone()));
    }
    let _ = inbound.send(Inbound::Closed(reason));
}

fn handle_inbound<H: PluginHandler>(
    handler: &mut H,
    shared: &Arc<Shared>,
    plugin_id: &str,
    inbound: &Receiver<Inbound>,
) -> Result<(), String> {
    loop {
        let Ok(event) = inbound.recv() else {
            return Err(shared
                .close_reason()
                .unwrap_or_else(|| "the host connection ended".to_owned()));
        };
        match event {
            Inbound::Closed(reason) => return Err(reason),
            Inbound::Request {
                id,
                method,
                params,
                cancelled,
            } => {
                if let Some(reason) = shared.close_reason() {
                    return Err(reason);
                }
                let mut ctx = RequestContext::new(
                    Arc::clone(shared),
                    plugin_id.to_owned(),
                    id,
                    method.clone(),
                    cancelled,
                );
                let result = dispatch(handler, &mut ctx, &method, params);
                shared.complete_request(id);
                let response = match result {
                    Ok(value) => PluginMessage::Response {
                        id,
                        ok: true,
                        result: value,
                        error: None,
                    },
                    Err(error) => PluginMessage::Response {
                        id,
                        ok: false,
                        result: Value::Null,
                        error: Some(error.into_wire()),
                    },
                };
                if let Err(error) = shared.send(&response) {
                    return Err(shared.close_reason().unwrap_or(error));
                }
            }
        }
    }
}

/// Encodes one message as an NDJSON frame, enforcing [`MAX_FRAME_BYTES`] on
/// the JSON text (excluding the trailing newline).
fn encode_frame(message: &PluginMessage) -> Result<Vec<u8>, String> {
    let mut text = serde_json::to_string(message)
        .map_err(|error| format!("failed to encode a plugin message: {error}"))?;
    if text.len() > MAX_FRAME_BYTES {
        return Err(format!(
            "plugin message exceeds the {MAX_FRAME_BYTES}-byte NDJSON frame limit"
        ));
    }
    text.push('\n');
    Ok(text.into_bytes())
}

fn write_message(stream: &mut TcpStream, message: &PluginMessage) -> Result<(), String> {
    let frame = encode_frame(message)?;
    stream
        .write_all(&frame)
        .map_err(|error| format!("failed to write to the host: {error}"))?;
    stream
        .flush()
        .map_err(|error| format!("failed to flush to the host: {error}"))
}

/// Reads one NDJSON line bounded by `max_bytes` (excluding the newline).
fn read_ndjson_line(
    reader: &mut BufReader<TcpStream>,
    max_bytes: usize,
) -> io::Result<Option<Vec<u8>>> {
    let mut line: Vec<u8> = Vec::new();
    loop {
        let (newline, consume) = {
            let available = reader.fill_buf()?;
            if available.is_empty() {
                if line.is_empty() {
                    return Ok(None);
                }
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "the host stream ended in the middle of a frame",
                ));
            }
            let newline = available.iter().position(|byte| *byte == b'\n');
            let take = newline.unwrap_or(available.len());
            if line.len().saturating_add(take) > max_bytes {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("NDJSON frame exceeds the {max_bytes}-byte limit"),
                ));
            }
            line.extend_from_slice(&available[..take]);
            (newline, if newline.is_some() { take + 1 } else { take })
        };
        if consume > 0 {
            reader.consume(consume);
        }
        if newline.is_some() {
            if line.last() == Some(&b'\r') {
                line.pop();
            }
            return Ok(Some(line));
        }
    }
}
