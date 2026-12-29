//! Local loopback TCP fixture speaking the existing Host Shell IPC wire format.
//!
//! No fake SSH/SFTP backend: this only stands in for the Host bridge socket to
//! exercise the client's handshake, request/response pairing, one-way sends,
//! reconnect/re-attach, timeout and shutdown behaviour.

use std::collections::HashMap;
use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use yshell_gpui_host::{
    AttachedHost, BridgeInfo, HostClientError, HostShellClient, HostToShell, ShellToHost, Timeouts,
    HOST_BRIDGE_FILE_NAME,
};

/// Monotonic suffix so two tests creating a fixture in the same clock tick
/// cannot share (and then delete) each other's config directory. Windows'
/// `SystemTime::now()` can be coarse enough for concurrent tests to collide.
static FIXTURE_SEQ: AtomicUsize = AtomicUsize::new(0);

/// Minimal Host bridge fixture.
///
/// Accepts the `token\nshell\n` handshake (rejecting a wrong token the way the
/// real Host does), then reads NDJSON `ShellToHost` and answers with scripted
/// or automatic replies. Every accepted connection records the raw handshake
/// and decoded requests for assertions.
struct Fixture {
    config_dir: PathBuf,
    addr: SocketAddr,
    stop: Arc<AtomicBool>,
    accepts: Arc<AtomicUsize>,
    handshakes: Arc<Mutex<Vec<String>>>,
    requests: Arc<Mutex<Vec<Value>>>,
    /// Scripted reply batches keyed by request `type` (one entry = all lines
    /// written for the next request of that type); when the queue is empty the
    /// default handler answers (`Attached`, `UiCallResult ok`, etc.).
    scripted: Arc<Mutex<HashMap<String, VecDeque<Vec<String>>>>>,
    /// Request `type` for which the server closes the connection after reading
    /// it without replying (simulates Host death mid-request).
    drop_next: Arc<Mutex<Option<String>>>,
    /// When true, the server never answers (for timeout tests).
    silent: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl Fixture {
    fn start(token: &str) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
        listener
            .set_nonblocking(true)
            .expect("nonblocking listener");
        let addr = listener.local_addr().expect("local addr");
        let token = token.to_owned();

        let config_dir = std::env::temp_dir().join(format!(
            "yshell-gpui-host-fixture-{}-{}-{}",
            std::process::id(),
            FIXTURE_SEQ.fetch_add(1, Ordering::SeqCst),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("clock")
                .as_nanos()
        ));
        std::fs::create_dir_all(&config_dir).expect("create fixture config dir");
        let info = BridgeInfo {
            host: "127.0.0.1".into(),
            port: addr.port(),
            token: token.clone(),
            generation: 7,
        };
        std::fs::write(
            config_dir.join(HOST_BRIDGE_FILE_NAME),
            serde_json::to_vec_pretty(&info).expect("encode bridge info"),
        )
        .expect("write bridge file");

        let stop = Arc::new(AtomicBool::new(false));
        let accepts = Arc::new(AtomicUsize::new(0));
        let handshakes = Arc::new(Mutex::new(Vec::new()));
        let requests = Arc::new(Mutex::new(Vec::new()));
        let scripted = Arc::new(Mutex::new(HashMap::new()));
        let drop_next = Arc::new(Mutex::new(None));
        let silent = Arc::new(AtomicBool::new(false));

        let fixture = Self {
            config_dir,
            addr,
            stop: Arc::clone(&stop),
            accepts: Arc::clone(&accepts),
            handshakes: Arc::clone(&handshakes),
            requests: Arc::clone(&requests),
            scripted: Arc::clone(&scripted),
            drop_next: Arc::clone(&drop_next),
            silent: Arc::clone(&silent),
            handle: None,
        };

        let handle = thread::spawn(move || {
            while !stop.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((stream, _peer)) => {
                        accepts.fetch_add(1, Ordering::SeqCst);
                        let _ = stream.set_nonblocking(false);
                        let _ = stream.set_nodelay(true);
                        let _ = stream.set_read_timeout(Some(Duration::from_millis(200)));
                        let stop = Arc::clone(&stop);
                        let token = token.clone();
                        let handshakes = Arc::clone(&handshakes);
                        let requests = Arc::clone(&requests);
                        let scripted = Arc::clone(&scripted);
                        let drop_next = Arc::clone(&drop_next);
                        let silent = Arc::clone(&silent);
                        thread::spawn(move || {
                            serve_connection(
                                stream,
                                &token,
                                &stop,
                                &handshakes,
                                &requests,
                                &scripted,
                                &drop_next,
                                &silent,
                            );
                        });
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(5));
                    }
                    Err(_) => break,
                }
            }
        });
        let mut fixture = fixture;
        fixture.handle = Some(handle);
        fixture
    }

    fn push_raw_reply(&self, request_type: &str, line: &str) {
        self.scripted
            .lock()
            .expect("scripted reply lock")
            .entry(request_type.to_owned())
            .or_default()
            .push_back(vec![line.to_owned()]);
    }

    /// Queue several lines to be written together in response to one request
    /// (e.g. an async `open_window` followed by the real `attached` reply).
    fn push_replies(&self, request_type: &str, replies: &[HostToShell]) {
        self.scripted
            .lock()
            .expect("scripted reply lock")
            .entry(request_type.to_owned())
            .or_default()
            .push_back(
                replies
                    .iter()
                    .map(|reply| serde_json::to_string(reply).expect("encode reply"))
                    .collect(),
            );
    }

    fn requests(&self) -> Vec<Value> {
        self.requests.lock().expect("requests lock").clone()
    }

    /// Drop the next request of `request_type` without replying.
    fn drop_request(&self, request_type: &str) {
        *self.drop_next.lock().expect("drop_next lock") = Some(request_type.to_owned());
    }

    fn wait_for_requests(&self, count: usize) -> Vec<Value> {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let requests = self.requests();
            if requests.len() >= count || Instant::now() >= deadline {
                return requests;
            }
            thread::sleep(Duration::from_millis(5));
        }
    }

    fn wait_for_handshake(&self) -> Vec<String> {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let handshakes = self.handshakes.lock().expect("handshake lock").clone();
            if !handshakes.is_empty() || Instant::now() >= deadline {
                return handshakes;
            }
            thread::sleep(Duration::from_millis(5));
        }
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        // Wake the non-blocking accept loop.
        let _ = TcpStream::connect(self.addr);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
        let _ = std::fs::remove_dir_all(&self.config_dir);
    }
}

#[allow(clippy::too_many_arguments)]
fn serve_connection(
    stream: TcpStream,
    token: &str,
    stop: &AtomicBool,
    handshakes: &Mutex<Vec<String>>,
    requests: &Mutex<Vec<Value>>,
    scripted: &Mutex<HashMap<String, VecDeque<Vec<String>>>>,
    drop_next: &Mutex<Option<String>>,
    silent: &AtomicBool,
) {
    let mut writer = match stream.try_clone() {
        Ok(writer) => writer,
        Err(_) => return,
    };
    let mut reader = BufReader::new(stream);
    let mut first = String::new();
    let mut second = String::new();
    if reader.read_line(&mut first).is_err() || reader.read_line(&mut second).is_err() {
        return;
    }
    let presented = first.trim_end().to_owned();
    let role = second.trim_end().to_owned();
    handshakes
        .lock()
        .expect("handshake lock")
        .push(format!("{presented}|{role}"));
    if presented != token {
        let _ = writeln!(
            writer,
            "{}",
            json!({"type": "err", "message": "invalid host bridge token"})
        );
        let _ = writer.flush();
        return;
    }

    loop {
        if stop.load(Ordering::SeqCst) {
            return;
        }
        let mut line = String::new();
        match reader.read_line(&mut line) {
            Ok(0) => return,
            Ok(_) => {}
            Err(error)
                if error.kind() == std::io::ErrorKind::WouldBlock
                    || error.kind() == std::io::ErrorKind::TimedOut =>
            {
                continue;
            }
            Err(_) => return,
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let request: Value = match serde_json::from_str(trimmed) {
            Ok(value) => value,
            Err(_) => return,
        };
        let decoded: ShellToHost = match serde_json::from_value(request.clone()) {
            Ok(decoded) => decoded,
            Err(_) => return,
        };
        requests
            .lock()
            .expect("requests lock")
            .push(request.clone());
        {
            let mut guard = drop_next.lock().expect("drop_next lock");
            if guard.as_deref() == request["type"].as_str() {
                *guard = None;
                return;
            }
        }
        if silent.load(Ordering::SeqCst) {
            // Swallow requests until the client disconnects.
            continue;
        }
        let scripted_replies = scripted
            .lock()
            .expect("scripted reply lock")
            .get_mut(request["type"].as_str().unwrap_or_default())
            .and_then(VecDeque::pop_front);
        if let Some(replies) = scripted_replies {
            for reply in replies {
                let _ = writeln!(writer, "{reply}");
            }
            let _ = writer.flush();
            continue;
        }
        let reply = match decoded {
            ShellToHost::Attach { .. } => {
                json!({"type": "attached", "generation": 7, "host_pid": std::process::id()})
            }
            ShellToHost::UiCall {
                id, method, args, ..
            } => {
                let value = match method.as_str() {
                    "window_terminal_appearance" => json!({
                        "font_size": 14.0,
                        "palette": {
                            "foreground": [1, 2, 3],
                            "background": [4, 5, 6],
                            "cursor": [7, 8, 9],
                            "selection": [10, 11, 12],
                            "ansi": [[0, 0, 0], [0, 0, 0], [0, 0, 0], [0, 0, 0], [0, 0, 0], [0, 0, 0], [0, 0, 0], [0, 0, 0],
                                     [0, 0, 0], [0, 0, 0], [0, 0, 0], [0, 0, 0], [0, 0, 0], [0, 0, 0], [0, 0, 0], [0, 0, 0]]
                        },
                        "font": {"primary": {"kind": "bundled_deja_vu"}, "fallback_files": []}
                    }),
                    "projection_for_window" => json!({"tabs": []}),
                    _ => json!({"echo": method}),
                };
                let value = if method == "window_terminal_appearance"
                    && args.get(0).and_then(Value::as_u64) != Some(0)
                {
                    Value::Null
                } else {
                    value
                };
                json!({"type": "ui_call_result", "id": id, "ok": true, "value": value, "error": null})
            }
            ShellToHost::HostTick { id } => {
                json!({"type": "host_tick_result", "id": id, "dirty": true, "window_count": 1, "shutdown": false})
            }
            ShellToHost::GetProjection { id, window_id } => {
                json!({"type": "projection", "id": id, "window_id": window_id, "projection": {"tabs": [{"id": 1}]}})
            }
            ShellToHost::GetTerminalSnapshot { id, window_id, .. } => {
                let snapshot = if window_id == 0 {
                    json!({
                        "session_key": "s1",
                        "frame_id": 4,
                        "columns": 2,
                        "rows": 1,
                        "cursor": [1, 0],
                        "cells": [
                            {"grapheme": "a", "fg": [1, 2, 3], "bg": {"kind": "default"}, "bold": false, "italic": false, "underline": false, "wide_continuation": false},
                            {"grapheme": " ", "fg": [1, 2, 3], "bg": {"kind": "default"}, "bold": false, "italic": false, "underline": false, "wide_continuation": false}
                        ]
                    })
                } else {
                    Value::Null
                };
                json!({"type": "terminal_snapshot", "id": id, "snapshot": snapshot})
            }
            ShellToHost::GetPaneTerminalSnapshot {
                id,
                window_id,
                pane_id,
            } => {
                // Stage F (Q7): per-split-leaf snapshot; session/frame marker
                // derives from the requested pane id so a wrong-pane frame
                // would be visible to the client test.
                let snapshot = if window_id == 0 {
                    json!({
                        "session_key": format!("pane-{pane_id}"),
                        "frame_id": 10 + pane_id,
                        "columns": 1,
                        "rows": 1,
                        "cursor": [0, 0],
                        "cells": [
                            {"grapheme": "p", "fg": [1, 2, 3], "bg": {"kind": "default"}, "bold": false, "italic": false, "underline": false, "wide_continuation": false}
                        ]
                    })
                } else {
                    Value::Null
                };
                json!({"type": "pane_terminal_snapshot", "id": id, "pane_id": pane_id, "snapshot": snapshot})
            }
            ShellToHost::SetWindowCount { .. }
            | ShellToHost::Heartbeat { .. }
            | ShellToHost::Detach { .. } => continue,
        };
        let _ = writeln!(writer, "{reply}");
        let _ = writer.flush();
    }
}

#[test]
fn connect_attach_tick_query_and_one_way_messages_match_existing_wire() {
    let fixture = Fixture::start("secret-token");
    let client = HostShellClient::connect(&fixture.config_dir).expect("connect");

    // Handshake: token then role `shell`.
    assert_eq!(fixture.wait_for_handshake(), ["secret-token|shell"]);
    assert!(fixture.requests().is_empty(), "connect must not attach");

    client.attach(1).expect("attach");
    client
        .ui_call_null("register_window", json!([0u64]))
        .expect("register_window");
    client
        .ui_call_null("focus_window", json!([0u64]))
        .expect("focus_window");
    // Non-bool replies map to `false` like `RemoteRuntimeClient::call_bool`.
    assert!(!client
        .ui_call_bool("mcp_enabled", json!([]))
        .expect("call_bool"));
    assert_eq!(
        client
            .ui_call("custom_method", json!({"a": 1}))
            .expect("arbitrary ui_call"),
        json!({"echo": "custom_method"})
    );
    assert_eq!(
        client.projection_for_window(0).expect("projection ui_call"),
        json!({"tabs": []})
    );
    let appearance = client
        .window_terminal_appearance(0)
        .expect("typed appearance")
        .expect("some appearance");
    assert_eq!(appearance.font_size, 14.0);
    assert_eq!(appearance.palette.background, [4, 5, 6]);
    assert!(client
        .window_terminal_appearance(9)
        .expect("null appearance is Ok(None)")
        .is_none());

    let tick = client.host_tick().expect("tick");
    assert_eq!(
        tick,
        yshell_gpui_host::HostTick {
            dirty: true,
            window_count: 1,
            shutdown: false
        }
    );
    assert_eq!(tick.into_tuple(), (true, 1, false));

    let projection = client.get_projection(0).expect("projection");
    assert_eq!(projection, json!({"tabs": [{"id": 1}]}));

    let snapshot = client
        .get_terminal_snapshot(0, false)
        .expect("snapshot")
        .expect("snapshot present");
    assert_eq!(snapshot.frame_id, 4);
    assert_eq!(snapshot.cells.len(), 2);
    assert_eq!(snapshot.validate_dimensions(), Ok(()));
    assert!(client
        .get_terminal_snapshot(3, false)
        .expect("null snapshot is Ok(None)")
        .is_none());

    // Stage F (Q7): a split leaf's snapshot is resolved by its own pane id;
    // each pane gets its own session/frame marker, another window has none.
    let pane_snapshot = client
        .get_pane_terminal_snapshot(0, 3)
        .expect("pane snapshot")
        .expect("pane snapshot present");
    assert_eq!(pane_snapshot.session_key, "pane-3");
    assert_eq!(pane_snapshot.frame_id, 13);
    assert_eq!(pane_snapshot.validate_dimensions(), Ok(()));
    let other_pane = client
        .get_pane_terminal_snapshot(0, 4)
        .expect("other pane snapshot")
        .expect("other pane present");
    assert_eq!(other_pane.session_key, "pane-4");
    assert_ne!(pane_snapshot.frame_id, other_pane.frame_id);
    assert!(client
        .get_pane_terminal_snapshot(9, 3)
        .expect("null pane snapshot is Ok(None)")
        .is_none());

    client.set_window_count(2).expect("set_window_count");
    client.heartbeat(2).expect("heartbeat");
    client.detach().expect("detach");
    assert!(client.is_closed());
    let error = client.host_tick().expect_err("closed client refuses calls");
    assert!(matches!(error, HostClientError::Closed));
    assert!(error.is_closed());
    assert_eq!(
        fixture.accepts.load(Ordering::SeqCst),
        1,
        "no reconnect after detach"
    );

    let requests = fixture.wait_for_requests(18);
    let types: Vec<&str> = requests
        .iter()
        .map(|request| request["type"].as_str().expect("type"))
        .collect();
    assert_eq!(
        types,
        [
            "attach",
            "ui_call",
            "ui_call",
            "ui_call",
            "ui_call",
            "ui_call",
            "ui_call",
            "ui_call",
            "host_tick",
            "get_projection",
            "get_terminal_snapshot",
            "get_terminal_snapshot",
            "get_pane_terminal_snapshot",
            "get_pane_terminal_snapshot",
            "get_pane_terminal_snapshot",
            "set_window_count",
            "heartbeat",
            "detach",
        ]
    );
    // Attach carries this process pid and the requested window count.
    assert_eq!(requests[0]["pid"], json!(std::process::id()));
    assert_eq!(requests[0]["window_count"], json!(1));
    // Request ids are monotonic and paired with the reply.
    let ids: Vec<u64> = requests
        .iter()
        .filter_map(|request| request.get("id").and_then(Value::as_u64))
        .collect();
    assert_eq!(ids, (1..=14).collect::<Vec<_>>());
    assert_eq!(requests[1]["method"], json!("register_window"));
    assert_eq!(requests[1]["args"], json!([0u64]));
    assert_eq!(requests[2]["method"], json!("focus_window"));
    assert_eq!(requests[8]["type"], json!("host_tick"));
    assert_eq!(requests[9]["window_id"], json!(0));
    assert_eq!(requests[10]["secondary"], json!(false));
    assert_eq!(requests[11]["secondary"], json!(false));
    assert_eq!(requests[12]["window_id"], json!(0));
    assert_eq!(requests[12]["pane_id"], json!(3));
    assert_eq!(requests[13]["window_id"], json!(0));
    assert_eq!(requests[13]["pane_id"], json!(4));
    assert_eq!(requests[14]["window_id"], json!(9));
    assert_eq!(requests[14]["pane_id"], json!(3));
    assert_eq!(requests[15]["count"], json!(2));
    assert_eq!(requests[16]["pid"], json!(std::process::id()));
    assert_eq!(requests[16]["window_count"], json!(2));
    assert_eq!(requests[17]["type"], json!("detach"));
    assert_eq!(
        requests[17]["pid"],
        json!(std::process::id()),
        "the first connection identifies itself with the OS pid"
    );

    // A closed client refuses calls without ever redialing.
    let _ = client
        .host_tick()
        .expect_err("detached client stays closed");
    assert_eq!(fixture.accepts.load(Ordering::SeqCst), 1);
}

#[test]
fn transport_failure_reconnects_and_reattaches_with_last_window_count() {
    let fixture = Fixture::start("secret-token");
    let client = HostShellClient::connect(&fixture.config_dir).expect("connect");
    client.attach(1).expect("attach");
    client.set_window_count(2).expect("window count");

    // Host drops the next request (host_tick) without a reply.
    fixture.drop_request("host_tick");
    let tick = client.host_tick().expect("retried tick");
    assert_eq!(tick.window_count, 1);
    assert_eq!(fixture.accepts.load(Ordering::SeqCst), 2);

    let requests = fixture.requests();
    // Original: attach, set_window_count(2), host_tick(dropped) -> redial:
    // attach(2) then host_tick again.
    let attach_locations: Vec<usize> = requests
        .iter()
        .enumerate()
        .filter(|(_, request)| request["type"] == "attach")
        .map(|(index, _)| index)
        .collect();
    assert_eq!(attach_locations, [0, 3]);
    assert_eq!(
        requests[3]["window_count"],
        json!(2),
        "re-attach uses last window count"
    );
    assert_eq!(requests[4]["type"], json!("host_tick"));
    assert_eq!(requests.len(), 5);
    // The first attachment uses the OS pid (Slint parity) ...
    assert_eq!(requests[0]["pid"], json!(std::process::id()));
    // ... while the redial gets its own attachment identity. Reusing the OS pid
    // here would let the abandoned first connection's teardown (`Detach { pid }`,
    // queued by the Host handler when it notices EOF) remove the *new*
    // attachment from the pid-keyed Shell registry.
    let first_identity = requests[3]["pid"].as_u64().expect("re-attach pid");
    assert_ne!(
        first_identity,
        u64::from(std::process::id()),
        "a re-attach must not reuse the OS pid as its registry identity"
    );
    assert_ne!(first_identity, 0);

    // A heartbeat updates the count remembered for the next re-attach; a later
    // request whose connection fails redials and attaches with count 3.
    client.heartbeat(3).expect("heartbeat");
    fixture.drop_request("host_tick");
    let tick = client.host_tick().expect("tick after dropped heartbeat");
    assert_eq!(tick.window_count, 1, "re-attached attempt succeeded");
    assert_eq!(fixture.accepts.load(Ordering::SeqCst), 3);
    let requests = fixture.wait_for_requests(9);
    let tail = &requests[5..];
    assert_eq!(tail[0]["type"], json!("heartbeat"));
    assert_eq!(tail[0]["window_count"], json!(3));
    assert_eq!(
        tail[0]["pid"], requests[3]["pid"],
        "the heartbeat names the attachment it travels on"
    );
    assert_eq!(tail[1]["type"], json!("host_tick"));
    assert_eq!(tail[2]["type"], json!("attach"));
    assert_eq!(
        tail[2]["window_count"],
        json!(3),
        "re-attach uses the window count from the last heartbeat"
    );
    let second_identity = tail[2]["pid"].as_u64().expect("second re-attach pid");
    assert_ne!(second_identity, 0);
    assert_ne!(second_identity, u64::from(std::process::id()));
    assert_ne!(
        second_identity, first_identity,
        "every redial needs a fresh identity so an older teardown cannot hit it"
    );
    assert_eq!(tail[3]["type"], json!("host_tick"));
    assert!(!client.take_open_window());

    // The graceful detach names the attachment of the live connection.
    client.detach().expect("detach after reconnects");
    let requests = fixture.wait_for_requests(10);
    assert_eq!(requests.len(), 10);
    assert_eq!(requests[9]["type"], json!("detach"));
    assert_eq!(requests[9]["pid"], json!(second_identity));
    assert!(client.attached_host().is_none());
}

/// `attached_host()` exposes the Host process reported by the latest `Attached`
/// reply: it is `None` before attaching / after shutdown, stays the same across
/// a same-process reconnect, and changes when the Host process was restarted.
#[test]
fn attached_host_tracks_the_attach_reply_and_changes_on_a_new_host_process() {
    let fixture = Fixture::start("secret-token");
    let client = HostShellClient::connect(&fixture.config_dir).expect("connect");
    assert_eq!(client.attached_host(), None, "no attachment before attach");

    client.attach(1).expect("attach");
    let first = AttachedHost {
        generation: 7,
        host_pid: std::process::id(),
    };
    assert_eq!(client.attached_host(), Some(first));

    // Transport failure -> the client redials and re-attaches; this time the
    // fixture answers like a freshly started Host (new generation + host pid).
    fixture.push_replies(
        "attach",
        &[HostToShell::Attached {
            generation: 8,
            host_pid: 4242,
        }],
    );
    fixture.drop_request("host_tick");
    let tick = client.host_tick().expect("tick after reconnect");
    assert_eq!(tick.window_count, 1);
    assert_eq!(fixture.accepts.load(Ordering::SeqCst), 2);
    let second = AttachedHost {
        generation: 8,
        host_pid: 4242,
    };
    assert_ne!(first, second);
    assert_eq!(client.attached_host(), Some(second));

    let requests = fixture.wait_for_requests(4);
    assert_eq!(requests[0]["type"], json!("attach"));
    assert_eq!(requests[0]["pid"], json!(std::process::id()));
    assert_eq!(requests[1]["type"], json!("host_tick"));
    assert_eq!(requests[2]["type"], json!("attach"));
    assert_ne!(
        requests[2]["pid"], requests[0]["pid"],
        "the re-attach after a Host restart uses a fresh attachment identity"
    );
    assert_eq!(requests[3]["type"], json!("host_tick"));

    // A second reconnect that reaches the same Host process keeps the value.
    fixture.push_replies(
        "attach",
        &[HostToShell::Attached {
            generation: 8,
            host_pid: 4242,
        }],
    );
    fixture.drop_request("host_tick");
    client.host_tick().expect("tick after same-Host reconnect");
    assert_eq!(
        client.attached_host(),
        Some(second),
        "a reconnect to the same Host process must not look like a restart"
    );

    client.shutdown();
    assert_eq!(
        client.attached_host(),
        None,
        "a closed client has no live attachment"
    );
}

#[test]
fn open_window_notifications_are_consumed_once_and_skipped_during_requests() {
    let fixture = Fixture::start("secret-token");
    let client = HostShellClient::connect(&fixture.config_dir).expect("connect");
    fixture.push_replies(
        "attach",
        &[
            HostToShell::OpenWindow,
            HostToShell::Attached {
                generation: 7,
                host_pid: 1,
            },
        ],
    );
    client.attach(1).expect("attach with open_window first");
    assert!(client.take_open_window());
    assert!(!client.take_open_window());

    fixture.push_replies(
        "host_tick",
        &[
            HostToShell::OpenWindow,
            HostToShell::HostTickResult {
                id: 1,
                dirty: false,
                ui_dirty: None,
                terminal_dirty: None,
                window_count: 1,
                shutdown: false,
            },
        ],
    );
    let tick = client
        .host_tick()
        .expect("tick with open_window interleaved");
    assert!(!tick.dirty);
    assert!(client.take_open_window());
    assert!(!client.take_open_window());
}

#[test]
fn errors_replies_timeouts_and_bad_lines_are_reported_without_changing_state() {
    let fixture = Fixture::start("secret-token");
    let timeouts = Timeouts {
        reply: Duration::from_millis(300),
        tick: Duration::from_millis(300),
        query: Duration::from_millis(300),
        attach: Duration::from_millis(300),
    };
    let client =
        HostShellClient::connect_with_timeouts(&fixture.config_dir, timeouts).expect("connect");
    client.attach(1).expect("attach");

    // ui_call ok:false becomes a remote error and keeps the connection.
    fixture.push_raw_reply(
        "ui_call",
        &json!({"type": "ui_call_result", "id": 1, "ok": false, "value": null, "error": "denied"})
            .to_string(),
    );
    let error = client.ui_call("x", json!([])).expect_err("remote ui error");
    assert!(matches!(&error, HostClientError::Remote(message) if message == "denied"));
    assert!(error.is_remote());
    assert!(!error.is_retriable());

    // Host `err` reply to a tick is also immediate (connection kept).
    fixture.push_raw_reply(
        "host_tick",
        &json!({"type": "err", "message": "host tick timed out"}).to_string(),
    );
    let error = client.host_tick().expect_err("remote tick error");
    assert!(matches!(&error, HostClientError::Remote(message) if message == "host tick timed out"));

    // Wrong reply id is a protocol error (connection kept, no retry).
    fixture.push_raw_reply(
        "get_projection",
        &json!({"type": "projection", "id": 999, "window_id": 0, "projection": {}}).to_string(),
    );
    let error = client.get_projection(0).expect_err("mismatched id");
    assert!(matches!(&error, HostClientError::Protocol(message) if message.contains("unexpected")));
    let accepts_before = fixture.accepts.load(Ordering::SeqCst);
    assert_eq!(
        accepts_before, 1,
        "remote/protocol errors must not reconnect"
    );

    // Decode errors are treated as transport failures: the request retries by
    // redialing + re-attaching once, then surfaces the last decode error.
    // Queue a bad line for the first get_projection and for its retry.
    fixture.push_raw_reply("get_projection", "not json");
    fixture.push_raw_reply("get_projection", "not json");
    let error = client.get_projection(0).expect_err("decode failure");
    assert!(matches!(&error, HostClientError::Decode { .. }));
    assert!(error.is_transport());
    assert_eq!(
        fixture.accepts.load(Ordering::SeqCst),
        2,
        "one redial after the first decode error; the retry re-attaches"
    );

    // Timeout waiting for a silent Host: attach/read timeouts surface instead
    // of hanging; the fixture never replies until silent is cleared.
    fixture.silent.store(true, Ordering::SeqCst);
    let start = Instant::now();
    let error = client.host_tick().expect_err("timeout");
    assert!(
        matches!(&error, HostClientError::Timeout { .. }),
        "got {error:?}"
    );
    assert!(
        start.elapsed() >= Duration::from_millis(300),
        "at least one 300ms wait"
    );
    assert!(start.elapsed() < Duration::from_secs(5), "must not hang");
    fixture.silent.store(false, Ordering::SeqCst);

    // After timeouts a later call redials + reattaches and succeeds.
    let tick = client.host_tick().expect("recovered tick");
    assert_eq!(tick.window_count, 1);
}

#[test]
fn shutdown_is_non_blocking_and_interrupts_a_blocked_request_promptly_without_redial() {
    let fixture = Fixture::start("secret-token");
    let client = Arc::new(
        HostShellClient::connect_with_timeouts(
            &fixture.config_dir,
            Timeouts {
                // Deliberately long: without prompt interruption the blocked
                // tick would not return for 5 s (+ a 5 s attach retry).
                tick: Duration::from_secs(5),
                attach: Duration::from_secs(5),
                ..Timeouts::default()
            },
        )
        .expect("connect"),
    );
    client.attach(1).expect("attach");
    // The fixture reads requests but never replies. Its read timeout polls so
    // it can notice the client closing the socket.
    fixture.silent.store(true, Ordering::SeqCst);

    // Block one worker thread inside `read_message` while holding the state
    // lock, exactly like a slow `host_tick` would.
    let worker_client = Arc::clone(&client);
    let worker = thread::spawn(move || worker_client.host_tick());
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if fixture
            .requests()
            .iter()
            .any(|request| request["type"] == "host_tick")
        {
            break;
        }
        assert!(Instant::now() < deadline, "host_tick was never sent");
        thread::sleep(Duration::from_millis(5));
    }

    // `shutdown()` must not wait for the in-flight read or its lock.
    let started = Instant::now();
    client.shutdown();
    assert!(
        started.elapsed() < Duration::from_millis(200),
        "shutdown() must be non-blocking, took {:?}",
        started.elapsed()
    );

    // ... and it wakes the blocked read right away: the worker thread returns
    // Closed long before its 5 s tick timeout instead of hanging `join()`.
    let interrupted_at = Instant::now();
    let error = worker
        .join()
        .expect("worker thread")
        .expect_err("closed client must fail the blocked call");
    let wake_latency = interrupted_at.elapsed();
    assert!(
        wake_latency < Duration::from_millis(500),
        "the blocked request must be interrupted promptly, took {wake_latency:?}"
    );
    assert!(error.is_closed(), "expected Closed, got {error:?}");
    assert!(
        started.elapsed() < Duration::from_secs(1),
        "must not wait for the tick timeout or a retry/attach, took {:?}",
        started.elapsed()
    );
    assert_eq!(
        fixture.accepts.load(Ordering::SeqCst),
        1,
        "a client closed while a request is in flight must never redial"
    );
    assert!(client.host_tick().expect_err("closed").is_closed());
    assert_eq!(fixture.accepts.load(Ordering::SeqCst), 1);
}

#[test]
fn bad_token_and_missing_bridge_file_are_transport_errors_and_shutdown_is_idempotent() {
    let fixture = Fixture::start("expected-token");
    // Publish a wrong token under a second config dir pointing at the fixture.
    let wrong_dir = fixture.config_dir.with_file_name(format!(
        "{}-wrong-token",
        fixture
            .config_dir
            .file_name()
            .expect("dir name")
            .to_string_lossy()
    ));
    std::fs::create_dir_all(&wrong_dir).expect("wrong dir");
    std::fs::write(
        wrong_dir.join(HOST_BRIDGE_FILE_NAME),
        serde_json::to_vec(&BridgeInfo {
            host: "127.0.0.1".into(),
            port: fixture.addr.port(),
            token: "wrong-token".into(),
            generation: 7,
        })
        .expect("encode"),
    )
    .expect("write wrong bridge");

    let client = HostShellClient::connect(&wrong_dir).expect("connect itself only dials");
    let error = client.attach(1).expect_err("attach rejected");
    assert!(
        matches!(&error, HostClientError::Remote(message) if message == "invalid host bridge token"),
        "got {error:?}"
    );
    assert!(error.is_remote());
    client.shutdown();
    client.shutdown(); // idempotent
    let error = client.attach(1).expect_err("closed");
    assert!(error.is_closed());

    let missing_dir = fixture.config_dir.join("does-not-exist");
    let error = HostShellClient::connect(&missing_dir).expect_err("missing bridge file");
    assert!(
        matches!(&error, HostClientError::BridgeFile { .. }),
        "got {error:?}"
    );
    assert!(error.is_transport());
    assert!(error.is_retriable());

    let invalid = Timeouts {
        tick: Duration::ZERO,
        ..Timeouts::default()
    };
    let error = HostShellClient::connect_with_timeouts(&fixture.config_dir, invalid)
        .expect_err("zero timeout rejected");
    assert!(matches!(error, HostClientError::InvalidTimeouts));

    let _ = std::fs::remove_dir_all(&wrong_dir);
}

#[test]
fn connect_when_ready_waits_for_bridge_file_to_appear() {
    let config_dir = std::env::temp_dir().join(format!(
        "yshell-gpui-host-ready-{}-{}-{}",
        std::process::id(),
        FIXTURE_SEQ.fetch_add(1, Ordering::SeqCst),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    std::fs::create_dir_all(&config_dir).expect("create dir");

    // Start the fixture on its own dir, then copy its bridge file into ours
    // after a short delay (simulating Host startup publishing the bridge).
    let fixture = Fixture::start("ready-token");
    let source = fixture.config_dir.clone();
    let target = config_dir.clone();
    let publisher = thread::spawn(move || {
        thread::sleep(Duration::from_millis(150));
        let bytes = std::fs::read(source.join(HOST_BRIDGE_FILE_NAME)).expect("read bridge");
        std::fs::write(target.join(HOST_BRIDGE_FILE_NAME), bytes).expect("publish bridge");
    });

    let started = Instant::now();
    let client = HostShellClient::connect_when_ready(&config_dir, Duration::from_secs(3))
        .expect("eventually connects");
    assert!(started.elapsed() >= Duration::from_millis(100));
    publisher.join().expect("publisher thread");
    client.attach(1).expect("attach");
    client.shutdown();

    // Never-published directory expires with the last error.
    let error = HostShellClient::connect_when_ready(
        Path::new(&config_dir.join("empty")),
        Duration::from_millis(80),
    )
    .expect_err("times out");
    assert!(matches!(error, HostClientError::BridgeFile { .. }));
    let _ = std::fs::remove_dir_all(&config_dir);
}
