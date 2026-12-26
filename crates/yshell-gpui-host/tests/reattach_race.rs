//! Simulated Host reconnect race (transport fixture, no fake SSH/SFTP backend).
//!
//! The real Host's `handle_shell_stream` keeps an `attached_pid` per connection
//! and, whenever that connection ends, enqueues `ShellJob::Detach { pid }` with
//! the pid from its `Attach`. The Host's `ShellRegistry` is keyed by that pid.
//! So when a Shell abandons a connection after a timeout and immediately
//! re-attaches, the old connection's teardown can arrive *after* the new
//! `Attach` and remove the new attachment if both used the same pid.
//!
//! This fixture models exactly that: a pid-keyed window registry, per-connection
//! teardown, a first `host_tick` that is held until the client has re-attached,
//! and the old connection's teardown running after the new `Attach` was
//! processed. `reattach_survives_the_abandoned_connections_teardown` fails with
//! the previous client (both attachments were the OS pid -> the stale Detach
//! emptied the registry, the Host reported `window_count = 0` and `shutdown =
//! true`); it was also reproduced against the real `gterm.exe --host`.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use yshell_gpui_host::{BridgeInfo, HostShellClient, Timeouts, HOST_BRIDGE_FILE_NAME};

static SEQ: AtomicUsize = AtomicUsize::new(0);

#[derive(Debug, Default)]
struct Registry {
    /// Host-side Shell registry: attachment identity -> window count.
    shells: HashMap<u32, u32>,
    /// Every `Attach { pid }` the fixture has processed, in order.
    attaches: Vec<u32>,
    /// Set once the connection that was abandoned after its first tick timed
    /// out has run its end-of-connection teardown (the stale `Detach`).
    stale_teardown_done: bool,
    /// The Host began its shutdown sequence (registry became empty after a
    /// `Detach`, i.e. `HostCommand::SetWindowCount { count: 0 }`).
    shutdown: bool,
    /// The identity the normal (non-stale) detach removed, if any.
    detached: Option<u32>,
}

struct State {
    registry: Mutex<Registry>,
    cv: Condvar,
    accepts: AtomicUsize,
    requests: Mutex<Vec<Value>>,
    stop: AtomicBool,
}

impl State {
    fn total_windows(&self, registry: &Registry) -> u32 {
        registry.shells.values().copied().sum()
    }

    fn teardown(&self, identity: Option<u32>) -> bool {
        let mut registry = self.registry.lock().expect("registry lock");
        if let Some(identity) = identity {
            if registry.shells.remove(&identity).is_some() && registry.shells.is_empty() {
                registry.shutdown = true;
            }
        }
        registry.stale_teardown_done = true;
        self.cv.notify_all();
        registry.shutdown
    }
}

struct Fixture {
    config_dir: PathBuf,
    addr: SocketAddr,
    state: Arc<State>,
    handle: Option<JoinHandle<()>>,
}

impl Fixture {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
        listener
            .set_nonblocking(true)
            .expect("nonblocking listener");
        let addr = listener.local_addr().expect("local addr");
        let config_dir = std::env::temp_dir().join(format!(
            "yshell-gpui-reattach-race-{}-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::SeqCst),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("clock")
                .as_nanos()
        ));
        std::fs::create_dir_all(&config_dir).expect("create fixture config dir");
        std::fs::write(
            config_dir.join(HOST_BRIDGE_FILE_NAME),
            serde_json::to_vec(&BridgeInfo {
                host: "127.0.0.1".into(),
                port: addr.port(),
                token: "race-token".into(),
                generation: 7,
            })
            .expect("encode bridge"),
        )
        .expect("write bridge");

        let state = Arc::new(State {
            registry: Mutex::new(Registry::default()),
            cv: Condvar::new(),
            accepts: AtomicUsize::new(0),
            requests: Mutex::new(Vec::new()),
            stop: AtomicBool::new(false),
        });
        let accept_state = Arc::clone(&state);
        let handle = thread::spawn(move || {
            while !accept_state.stop.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let index = accept_state.accepts.fetch_add(1, Ordering::SeqCst);
                        let _ = stream.set_nonblocking(false);
                        let _ = stream.set_nodelay(true);
                        let conn_state = Arc::clone(&accept_state);
                        thread::spawn(move || serve(stream, conn_state, index));
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(2));
                    }
                    Err(_) => break,
                }
            }
        });
        Self {
            config_dir,
            addr,
            state,
            handle: Some(handle),
        }
    }

    fn requests(&self) -> Vec<Value> {
        self.state.requests.lock().expect("requests lock").clone()
    }

    fn request_types(&self) -> Vec<String> {
        self.requests()
            .iter()
            .map(|request| request["type"].as_str().unwrap_or("").to_owned())
            .collect()
    }

    fn wait_until(&self, timeout: Duration, predicate: impl Fn(&State) -> bool) -> bool {
        let deadline = Instant::now() + timeout;
        loop {
            if predicate(&self.state) {
                return true;
            }
            if Instant::now() >= deadline {
                return false;
            }
            thread::sleep(Duration::from_millis(5));
        }
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        self.state.stop.store(true, Ordering::SeqCst);
        let _ = TcpStream::connect(self.addr);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
        let _ = std::fs::remove_dir_all(&self.config_dir);
    }
}

fn write_line(stream: &mut TcpStream, value: &Value) -> std::io::Result<()> {
    writeln!(stream, "{value}")?;
    stream.flush()
}

fn serve(stream: TcpStream, state: Arc<State>, index: usize) {
    let mut writer = match stream.try_clone() {
        Ok(writer) => writer,
        Err(_) => return,
    };
    let mut reader = BufReader::new(stream);
    let _ = reader
        .get_ref()
        .set_read_timeout(Some(Duration::from_millis(100)));
    let mut first = String::new();
    let mut second = String::new();
    if reader.read_line(&mut first).is_err() || reader.read_line(&mut second).is_err() {
        return;
    }
    if first.trim_end() != "race-token" || second.trim_end() != "shell" {
        return;
    }

    // The identity this connection attached with (the Host's `attached_pid`).
    let mut attached: Option<u32> = None;
    let mut held_first_tick = false;

    loop {
        if state.stop.load(Ordering::SeqCst) {
            break;
        }
        let mut line = String::new();
        match reader.read_line(&mut line) {
            Ok(0) => break,
            Ok(_) => {}
            Err(error)
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) =>
            {
                // An abandoned connection closes its socket; the fixture's
                // "Host handler" notices that only after the second Attach has
                // landed (see the held first tick below).
                if attached.is_some()
                    && index == 0
                    && state.registry.lock().expect("registry lock").attaches.len() >= 2
                {
                    break;
                }
                continue;
            }
            Err(_) => break,
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let request: Value = match serde_json::from_str(trimmed) {
            Ok(request) => request,
            Err(_) => break,
        };
        state
            .requests
            .lock()
            .expect("requests lock")
            .push(request.clone());
        let kind = request["type"].as_str().unwrap_or("");
        let id = request["id"].as_u64().unwrap_or(0);
        let result: std::io::Result<()> = match kind {
            "attach" => {
                let pid = request["pid"].as_u64().unwrap_or(0) as u32;
                let count = request["window_count"].as_u64().unwrap_or(0) as u32;
                attached = Some(pid);
                {
                    let mut registry = state.registry.lock().expect("registry lock");
                    registry.shells.insert(pid, count);
                    registry.attaches.push(pid);
                }
                state.cv.notify_all();
                write_line(
                    &mut writer,
                    &json!({"type": "attached", "generation": 7, "host_pid": std::process::id()}),
                )
            }
            "host_tick" if index == 0 && !held_first_tick => {
                // The Host is alive but busy: this reply is delayed until after
                // the client has timed out and attached again. Then the
                // abandoned connection runs its teardown (stale Detach), just
                // like the real Host handler exiting after EOF.
                held_first_tick = true;
                {
                    let mut registry = state.registry.lock().expect("registry lock");
                    let deadline = Instant::now() + Duration::from_secs(3);
                    while registry.attaches.len() < 2 && Instant::now() < deadline {
                        let remaining = deadline.saturating_duration_since(Instant::now());
                        let (guard, _) = state
                            .cv
                            .wait_timeout(registry, remaining)
                            .expect("registry wait");
                        registry = guard;
                    }
                }
                Ok(())
            }
            "host_tick" => {
                // The new attachment only gets its tick answered once the
                // abandoned connection's stale teardown has been processed.
                {
                    let mut registry = state.registry.lock().expect("registry lock");
                    let deadline = Instant::now() + Duration::from_secs(3);
                    while !registry.stale_teardown_done && Instant::now() < deadline {
                        let remaining = deadline.saturating_duration_since(Instant::now());
                        let (guard, _) = state
                            .cv
                            .wait_timeout(registry, remaining)
                            .expect("registry wait");
                        registry = guard;
                    }
                    let window_count = state.total_windows(&registry);
                    let shutdown = registry.shutdown;
                    drop(registry);
                    write_line(
                        &mut writer,
                        &json!({
                            "type": "host_tick_result",
                            "id": id,
                            "dirty": false,
                            "window_count": window_count,
                            "shutdown": shutdown
                        }),
                    )
                }
            }
            "ui_call" => write_line(
                &mut writer,
                &json!({"type": "ui_call_result", "id": id, "ok": true, "value": null, "error": null}),
            ),
            "get_projection" => write_line(
                &mut writer,
                &json!({"type": "projection", "id": id, "window_id": 0, "projection": {"tabs": []}}),
            ),
            "get_terminal_snapshot" => write_line(
                &mut writer,
                &json!({"type": "terminal_snapshot", "id": id, "snapshot": null}),
            ),
            "set_window_count" | "heartbeat" => {
                let pid = request["pid"].as_u64().unwrap_or(0) as u32;
                let count = if kind == "set_window_count" {
                    request["count"].as_u64().unwrap_or(0) as u32
                } else {
                    request["window_count"].as_u64().unwrap_or(0) as u32
                };
                if let Some(slot) = state
                    .registry
                    .lock()
                    .expect("registry lock")
                    .shells
                    .get_mut(&pid)
                {
                    *slot = count;
                }
                Ok(())
            }
            "detach" => {
                let pid = request["pid"].as_u64().unwrap_or(0) as u32;
                {
                    let mut registry = state.registry.lock().expect("registry lock");
                    if registry.shells.remove(&pid).is_some() && registry.shells.is_empty() {
                        registry.shutdown = true;
                    }
                    registry.detached = Some(pid);
                }
                attached = None;
                break;
            }
            _ => Ok(()),
        };
        if result.is_err() {
            break;
        }
    }

    // End-of-connection teardown: the Host handler pushes `Detach { attached_pid }`
    // no matter what happened on that connection while it was alive.
    if let Some(identity) = attached {
        // Connection 0 was the abandoned one; its teardown is stale and lands
        // after the new Attach. Other connections tear down normally.
        state.teardown(Some(identity));
    }
}

/// The client times out on its first tick while the Host is still alive and
/// serving the old connection, reconnects and re-attaches. The old connection's
/// teardown must not detach the replacement attachment.
#[test]
fn reattach_survives_the_abandoned_connections_teardown() {
    let fixture = Fixture::start();
    let timeouts = Timeouts {
        reply: Duration::from_secs(3),
        tick: Duration::from_millis(150),
        query: Duration::from_secs(3),
        attach: Duration::from_secs(3),
    };
    let client =
        HostShellClient::connect_with_timeouts(&fixture.config_dir, timeouts).expect("connect");
    client.attach(1).expect("attach");
    assert_eq!(fixture.state.accepts.load(Ordering::SeqCst), 1);

    // Attempt 1 times out on the held tick; the client's one retry dials a new
    // connection, attaches, and its tick is answered after the stale teardown.
    let started = Instant::now();
    let tick = client.host_tick().expect("recovered tick");
    let elapsed = started.elapsed();
    assert!(
        elapsed >= Duration::from_millis(120),
        "the first attempt must really have timed out (took {elapsed:?})"
    );
    assert!(
        elapsed < Duration::from_secs(2),
        "the reconnect must not wait for the Host's whole slow period (took {elapsed:?})"
    );
    assert_eq!(
        tick.window_count, 1,
        "the new attachment must still own a window"
    );
    assert!(
        !tick.shutdown,
        "the stale Detach must not trigger Host shutdown"
    );
    assert!(
        !fixture
            .state
            .registry
            .lock()
            .expect("registry lock")
            .shutdown,
        "Host shutdown flag: {:?}",
        *fixture.state.registry.lock().expect("registry lock")
    );

    let requests = fixture.requests();
    let types = fixture.request_types();
    assert_eq!(
        types.iter().filter(|kind| *kind == "attach").count(),
        2,
        "one initial attach + one re-attach: {types:?}"
    );
    assert_eq!(fixture.state.accepts.load(Ordering::SeqCst), 2);
    let attach_pids: Vec<u32> = requests
        .iter()
        .filter(|request| request["type"] == "attach")
        .map(|request| request["pid"].as_u64().expect("attach pid") as u32)
        .collect();
    assert_eq!(
        attach_pids[0],
        std::process::id(),
        "the first attachment keeps the OS pid (Slint parity)"
    );
    assert_ne!(
        attach_pids[1], attach_pids[0],
        "the re-attach must use a fresh attachment identity, otherwise the old connection's \
         Detach removes it from the pid-keyed Host registry"
    );
    {
        let registry = fixture.state.registry.lock().expect("registry lock");
        assert_eq!(
            registry.attaches, attach_pids,
            "the Host processed Attach(old), then Attach(new), then the stale teardown"
        );
        assert_eq!(
            registry.shells.keys().copied().collect::<Vec<_>>(),
            vec![attach_pids[1]],
            "only the new attachment must remain registered: {:?}",
            *registry
        );
        assert!(
            !registry.shutdown,
            "the stale detach of the abandoned attachment must not shut the Host down"
        );
    }

    // A later tick keeps seeing the live attachment.
    let tick = client.host_tick().expect("follow-up tick");
    assert_eq!(tick.window_count, 1);
    assert!(!tick.shutdown);

    // The graceful detach still removes the *current* attachment and lets the
    // Host run its shutdown sequence.
    client.detach().expect("detach");
    assert!(client.attached_host().is_none());
    assert!(
        fixture.wait_until(Duration::from_secs(2), |state| {
            let registry = state.registry.lock().expect("registry lock");
            registry.shells.is_empty() && registry.shutdown
        }),
        "after the Shell detaches, the Host registry must be empty and shutdown flagged: {:?}",
        *fixture.state.registry.lock().expect("registry lock")
    );
    let registry = fixture.state.registry.lock().expect("registry lock");
    assert_eq!(
        registry.detached,
        Some(attach_pids[1]),
        "Detach must name the attachment of the live connection"
    );
    assert!(!registry.stale_teardown_done || registry.shells.is_empty());
}
