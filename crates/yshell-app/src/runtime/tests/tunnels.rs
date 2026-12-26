//! Stage E / E1 — real Tunnels lifecycle on the Host.
//!
//! The forwarders are real (`yshell_ssh::TunnelManager` in the SessionWorker,
//! proven end-to-end by `crates/yshell-ssh/src/tunnel.rs`'s ignored real
//! fixture test and the Host E2E). These Host-level tests pin:
//!
//! * the honest in-process boundary: an in-process/mock session has no
//!   SessionWorker, so rows stay `idle` with both controls disabled and Start
//!   reports `tunnel-unavailable` — nothing is bound or faked;
//! * the worker-backed lifecycle: `start_tunnel` sends a real `TunnelStart`
//!   command, rows advance only on worker status events (`starting` ->
//!   `active`), `stop_tunnel` sends `TunnelStop`, rows return to `idle` only
//!   when the worker confirms `stopped`, and `failed` carries the real detail;
//! * enablement and cleanup: `can_start` / `can_stop` follow the live state,
//!   detaching (disconnect / reconnect / tab close) clears the controller and
//!   disables both controls, and a dead worker never leaves live-looking rows.

use std::io::{BufRead, BufReader};
use std::net::{TcpListener, TcpStream};
use std::time::Duration;

use serde_json::json;
use tempfile::tempdir;
use yshell_config::{
    ConfigDocument, ConfigStore, FolderProfile, SessionProfile, TunnelForward, TunnelForwardKind,
    TunnelProfile,
};

use super::*;

/// Runtime whose saved-session tree has one tunnel-bearing profile. Returns
/// the runtime and a local port that is free at setup time (the configured
/// local forward's bind port), so a real forwarder would be able to bind it.
/// `enabled` is the forward's "On connect" (`auto_start`) flag.
fn tunnel_runtime_with(config_dir: &std::path::Path, enabled: bool) -> (AppRuntime, u16) {
    let probe = TcpListener::bind(("127.0.0.1", 0)).expect("reserve free local port");
    let bind_port = probe.local_addr().expect("probe addr").port();
    drop(probe);

    let store = ConfigStore::new(config_dir.to_path_buf());
    let mut document = ConfigDocument::default();
    let mut profile = SessionProfile::new("saved-tunnel", "Tunnel Session", "127.0.0.1");
    profile.port = 2222;
    profile.username = Some("ops".to_owned());
    profile.tunnel = Some(TunnelProfile {
        forwards: vec![TunnelForward {
            name: Some("web".to_owned()),
            enabled,
            kind: TunnelForwardKind::Local,
            bind_host: "127.0.0.1".to_owned(),
            bind_port,
            target_host: "service.internal".to_owned(),
            target_port: 8080,
            socks5_username: None,
            socks5_password: None,
        }],
    });
    let mut folder = FolderProfile::new("saved-sessions", "Saved Sessions");
    folder.sessions.push(profile);
    document.folders.push(folder);
    store.save_all(&document).expect("save tunnel config");

    let runtime = AppRuntime::new(config_dir.to_path_buf()).expect("runtime");
    (runtime, bind_port)
}

fn tunnel_runtime(config_dir: &std::path::Path) -> (AppRuntime, u16) {
    tunnel_runtime_with(config_dir, false)
}

fn attach_worker(
    runtime: &mut AppRuntime,
    session_key: &str,
) -> (
    std::sync::Arc<std::sync::atomic::AtomicBool>,
    BufReader<TcpStream>,
) {
    let (handle, peer, connected) = crate::host::session_ipc::test_tunnel_handle();
    runtime.attach_tunnel_session(
        session_key,
        crate::runtime::tunnels::TunnelController::Worker(handle),
    );
    let reader = BufReader::new(peer);
    reader
        .get_ref()
        .set_read_timeout(Some(Duration::from_secs(3)))
        .expect("peer read timeout");
    (connected, reader)
}

fn read_worker_command(
    reader: &mut BufReader<TcpStream>,
) -> crate::host::session_ipc::HostToWorker {
    let mut line = String::new();
    reader.read_line(&mut line).expect("read tunnel command");
    serde_json::from_str(line.trim_end()).expect("decode tunnel command")
}

/// Asserts no tunnel command arrives within `millis` (used to prove that a
/// disabled / explicitly disconnected tunnel is NOT auto-started on attach).
fn assert_no_worker_command(reader: &mut BufReader<TcpStream>, millis: u64) {
    reader
        .get_ref()
        .set_read_timeout(Some(Duration::from_millis(millis)))
        .expect("short read timeout");
    let mut extra = String::new();
    match reader.read_line(&mut extra) {
        Ok(0) => {}
        Err(error)
            if error.kind() == std::io::ErrorKind::WouldBlock
                || error.kind() == std::io::ErrorKind::TimedOut => {}
        other => panic!("expected no worker command, got {other:?} {extra:?}"),
    }
    reader
        .get_ref()
        .set_read_timeout(Some(Duration::from_secs(3)))
        .expect("peer read timeout");
}

#[test]
fn tunnels_report_an_honest_unavailable_boundary_without_a_session_worker() {
    let temp = tempdir().expect("tempdir");
    let (mut runtime, bind_port) = tunnel_runtime(temp.path());

    // Before any session is open the dock has no rows and does not claim the
    // active session has configured tunnels. Start is refused honestly.
    let projection = runtime.projection();
    assert!(
        projection.tunnel_rows.is_empty(),
        "no configured rows are shown without an active session"
    );
    let no_active_kind = projection.tunnels_summary_kind_text.clone();
    assert_ne!(no_active_kind, "rows");
    assert_ne!(no_active_kind, "none");
    let projection = runtime.start_tunnel("tunnel-whatever");
    assert_eq!(projection.status_kind, "tunnel-no-active-session");
    assert!(projection
        .status_text
        .contains("No active session to start a tunnel on."));
    assert!(projection.tunnel_rows.is_empty());
    let projection = runtime.stop_tunnel("tunnel-whatever");
    assert_eq!(projection.status_kind, "tunnel-no-active-session");
    assert!(projection
        .status_text
        .contains("No active session to stop a tunnel on."));

    // Open the saved session through the normal runtime path (the in-process
    // test fixture connects): the configured forward is projected from the
    // session's real SSH config, but this session was NOT opened through a
    // SessionWorker, so there is no forwarder to control.
    let projection = runtime
        .open_saved_session("saved-tunnel")
        .expect("open tunnel session");
    assert_eq!(projection.tunnel_rows.len(), 1);
    let tunnel_id = projection.tunnel_rows[0].id.clone();
    assert!(!tunnel_id.is_empty(), "Host row carries its opaque id");
    {
        let row = &projection.tunnel_rows[0];
        assert_eq!(row.kind_id, "local");
        assert_eq!(row.status_id, "idle");
        assert_eq!(row.status_text, "Idle");
        assert!(row.detail_text.is_empty());
        assert!(row.summary_text.contains(&format!("127.0.0.1:{bind_port}")));
        assert!(
            !row.can_start && !row.can_stop,
            "no SessionWorker controller => no Start/Stop controls"
        );
    }
    let session_key = runtime.active_session_id.clone().expect("active session");

    // Unknown tunnel id: honest status, configured row unchanged.
    let projection = runtime.start_tunnel("tunnel-does-not-exist");
    assert_eq!(projection.status_kind, "tunnel-unknown");
    assert!(projection
        .status_text
        .contains("Unknown tunnel `tunnel-does-not-exist`."));
    assert_eq!(projection.tunnel_rows.len(), 1);
    assert_eq!(projection.tunnel_rows[0].status_id, "idle");

    // Configured tunnel on a connected in-process session: explicit honest
    // unavailable status. No fake "Active" row, no controls, no local socket.
    let projection = runtime.start_tunnel(&tunnel_id);
    assert_eq!(projection.status_kind, "tunnel-unavailable");
    assert!(projection.status_text.contains("unavailable"));
    assert!(projection.status_text.contains("SessionWorker"));
    assert_eq!(projection.tunnel_rows.len(), 1);
    let row = &projection.tunnel_rows[0];
    assert_eq!(row.status_id, "idle");
    assert_eq!(row.status_text, "Idle");
    assert!(!row.can_start);
    assert!(!row.can_stop);
    let probe = TcpListener::bind(("127.0.0.1", bind_port));
    assert!(
        probe.is_ok(),
        "start_tunnel must not bind or fake a forwarder; port {bind_port} is unexpectedly in use"
    );
    drop(probe);

    // Stop on a session with no controller: honest "not running", row unchanged.
    let projection = runtime.stop_tunnel(&tunnel_id);
    assert_eq!(projection.status_kind, "tunnel-not-running");
    assert!(projection.status_text.contains("is not running"));
    assert_eq!(projection.tunnel_rows.len(), 1);
    assert_eq!(projection.tunnel_rows[0].status_id, "idle");
    assert!(!projection.tunnel_rows[0].can_start);
    assert!(!projection.tunnel_rows[0].can_stop);

    // Disconnected session: start refuses with a connect-first hint instead of
    // claiming provisioning; the row is still Idle with no dead controls.
    runtime
        .disconnect_session_by_key(&session_key)
        .expect("disconnect active session");
    let projection = runtime.start_tunnel(&tunnel_id);
    assert_eq!(projection.status_kind, "tunnel-connect-first");
    assert!(projection
        .status_text
        .contains("Connect the session before starting tunnel"));
    assert_eq!(projection.tunnel_rows.len(), 1);
    assert_eq!(projection.tunnel_rows[0].status_id, "idle");
    assert!(!projection.tunnel_rows[0].can_start);
    assert!(!projection.tunnel_rows[0].can_stop);
}

#[test]
fn tunnel_rows_follow_real_worker_status_events_and_route_start_stop_commands() {
    let temp = tempdir().expect("tempdir");
    let (mut runtime, bind_port) = tunnel_runtime(temp.path());
    let projection = runtime
        .open_saved_session("saved-tunnel")
        .expect("open tunnel session");
    let tunnel_id = projection.tunnel_rows[0].id.clone();
    let session_key = runtime.active_session_id.clone().expect("active session");

    // Attach the in-memory worker controller the way `finish_transport_attach`
    // does for a real out-of-process SessionWorker connect. The configured
    // forward is `enabled = false` ("On connect" off), so nothing auto-starts.
    let (connected, mut reader) = attach_worker(&mut runtime, &session_key);
    assert_no_worker_command(&mut reader, 150);

    let projection = runtime.projection();
    let row = &projection.tunnel_rows[0];
    assert_eq!(row.status_id, "idle");
    assert!(
        row.can_start && !row.can_stop,
        "a live worker controller enables Start on an idle configured row"
    );

    // Start: real TunnelStart command with the exact configured endpoints.
    let projection = runtime.start_tunnel(&tunnel_id);
    assert_eq!(projection.status_kind, "tunnel-starting");
    assert_eq!(projection.tunnel_rows[0].status_id, "starting");
    assert_eq!(projection.tunnel_rows[0].status_text, "Starting");
    assert!(!projection.tunnel_rows[0].can_start);
    assert!(projection.tunnel_rows[0].can_stop);
    match read_worker_command(&mut reader) {
        crate::host::session_ipc::HostToWorker::TunnelStart {
            tunnel_id: sent_id,
            kind,
            listen_host,
            listen_port,
            target_host,
            target_port,
            socks5_username,
            socks5_password,
        } => {
            assert_eq!(sent_id, tunnel_id);
            assert_eq!(kind, "local");
            assert_eq!(listen_host, "127.0.0.1");
            assert_eq!(listen_port, bind_port);
            assert_eq!(target_host, "service.internal");
            assert_eq!(target_port, 8080);
            assert_eq!(socks5_username, None, "no SOCKS5 auth configured");
            assert_eq!(socks5_password, None);
        }
        other => panic!("expected TunnelStart, got {other:?}"),
    }

    // A second Start while running is refused and sends no second command.
    let projection = runtime.start_tunnel(&tunnel_id);
    assert_eq!(projection.status_kind, "tunnel-already-running");
    assert_eq!(projection.tunnel_rows[0].status_id, "starting");
    reader
        .get_ref()
        .set_read_timeout(Some(Duration::from_millis(250)))
        .expect("short read timeout");
    let mut extra = String::new();
    match reader.read_line(&mut extra) {
        Ok(0) => {}
        Err(error)
            if error.kind() == std::io::ErrorKind::WouldBlock
                || error.kind() == std::io::ErrorKind::TimedOut => {}
        other => panic!(
            "already-running Start must not send another worker command (got {other:?} {extra:?})"
        ),
    }
    reader
        .get_ref()
        .set_read_timeout(Some(Duration::from_secs(3)))
        .expect("peer read timeout");

    // Worker reports the real bind: the row turns Active with the real bound
    // address and Stop enabled.
    let bound = format!("127.0.0.1:{bind_port}");
    runtime.apply_tunnel_worker_status(
        &session_key,
        &tunnel_id,
        "listening",
        Some(bound.clone()),
        None,
    );
    let projection = runtime.projection();
    assert_eq!(
        projection.status_kind, "tunnel-started",
        "the first real bind replaces the Starting status with the started status"
    );
    assert!(projection.status_text.contains("Started tunnel"));
    let row = &projection.tunnel_rows[0];
    assert_eq!(row.status_id, "active");
    assert_eq!(row.status_text, "Active");
    assert_eq!(row.detail_text, bound);
    assert!(!row.can_start);
    assert!(row.can_stop);

    // A real forwarded connection is reported as `active`; still Active.
    runtime.apply_tunnel_worker_status(
        &session_key,
        &tunnel_id,
        "active",
        Some(bound.clone()),
        None,
    );
    let projection = runtime.projection();
    assert_eq!(projection.tunnel_rows[0].status_id, "active");
    assert_eq!(projection.tunnel_rows[0].detail_text, bound);

    // Stop: real TunnelStop command; the row stays Active until the worker
    // confirms that the listener was actually released.
    let projection = runtime.stop_tunnel(&tunnel_id);
    assert_eq!(projection.status_kind, "tunnel-stopping");
    assert_eq!(projection.tunnel_rows[0].status_id, "active");
    match read_worker_command(&mut reader) {
        crate::host::session_ipc::HostToWorker::TunnelStop { tunnel_id: sent_id } => {
            assert_eq!(sent_id, tunnel_id);
        }
        other => panic!("expected TunnelStop, got {other:?}"),
    }
    runtime.apply_tunnel_worker_status(&session_key, &tunnel_id, "stopped", None, None);
    let projection = runtime.projection();
    assert_eq!(projection.status_kind, "tunnel-stopped");
    assert!(projection.status_text.contains("Stopped tunnel"));
    let row = &projection.tunnel_rows[0];
    assert_eq!(row.status_id, "idle");
    assert_eq!(row.status_text, "Idle");
    assert!(row.detail_text.is_empty());
    assert!(row.can_start && !row.can_stop);

    // A real failure event (e.g. the port is occupied on the worker) surfaces
    // the error detail and still allows a retry.
    let projection = runtime.start_tunnel(&tunnel_id);
    assert_eq!(projection.status_kind, "tunnel-starting");
    assert!(matches!(
        read_worker_command(&mut reader),
        crate::host::session_ipc::HostToWorker::TunnelStart { .. }
    ));
    let reason = format!("cannot bind 127.0.0.1:{bind_port}: address in use");
    runtime.apply_tunnel_worker_status(
        &session_key,
        &tunnel_id,
        "failed",
        None,
        Some(reason.clone()),
    );
    let projection = runtime.projection();
    assert_eq!(projection.status_kind, "tunnel-start-failed");
    assert!(projection.status_text.contains(&reason));
    let row = &projection.tunnel_rows[0];
    assert_eq!(row.status_id, "error");
    assert_eq!(row.status_text, "Failed");
    assert_eq!(row.detail_text, reason);
    assert!(row.can_start && !row.can_stop);
    // Stop on a failed row is an honest "not running" and resets it to Idle
    // without sending a command (nothing is live to stop).
    let projection = runtime.stop_tunnel(&tunnel_id);
    assert_eq!(projection.status_kind, "tunnel-not-running");
    assert_eq!(projection.tunnel_rows[0].status_id, "idle");

    // A retry after failure sends a fresh TunnelStart.
    let projection = runtime.start_tunnel(&tunnel_id);
    assert_eq!(projection.status_kind, "tunnel-starting");
    assert!(matches!(
        read_worker_command(&mut reader),
        crate::host::session_ipc::HostToWorker::TunnelStart { .. }
    ));

    // Detaching the controller (disconnect / reconnect / tab close) asks the
    // worker to stop the running forward and returns the row to Idle with both
    // controls disabled.
    runtime.detach_tunnel_session(&session_key);
    match read_worker_command(&mut reader) {
        crate::host::session_ipc::HostToWorker::TunnelStop { tunnel_id: sent_id } => {
            assert_eq!(sent_id, tunnel_id);
        }
        other => panic!("expected cleanup TunnelStop, got {other:?}"),
    }
    let projection = runtime.projection();
    let row = &projection.tunnel_rows[0];
    assert_eq!(row.status_id, "idle");
    assert!(!row.can_start && !row.can_stop);

    // Re-attach a controller whose worker has exited: rows are Idle and Start
    // reports the honest unavailable boundary instead of writing to a dead IPC.
    let (handle, _peer2, connected_flag) = crate::host::session_ipc::test_tunnel_handle();
    runtime.attach_tunnel_session(
        &session_key,
        crate::runtime::tunnels::TunnelController::Worker(handle),
    );
    connected_flag.store(false, std::sync::atomic::Ordering::SeqCst);
    let projection = runtime.projection();
    assert_eq!(projection.tunnel_rows[0].status_id, "idle");
    assert!(!projection.tunnel_rows[0].can_start);
    assert!(!projection.tunnel_rows[0].can_stop);
    let projection = runtime.start_tunnel(&tunnel_id);
    assert_eq!(projection.status_kind, "tunnel-unavailable");
    let _ = connected;
}

#[test]
fn tunnel_wire_dispatch_routes_to_the_real_runtime_boundary() {
    // `dispatch` + `AppRuntime` need generous debug stack frames.
    std::thread::Builder::new()
        .stack_size(16 * 1024 * 1024)
        .spawn(|| {
            let temp = tempdir().expect("tempdir");
            let (mut runtime, _bind_port) = tunnel_runtime(temp.path());
            let projection = runtime
                .open_saved_session("saved-tunnel")
                .expect("open tunnel session");
            let tunnel_id = projection.tunnel_rows[0].id.clone();
            let dispatch = crate::host::runtime_dispatch::dispatch;

            // In-process test session: no SessionWorker forwarder exists, so the
            // dispatch reports the honest unavailable boundary (no fake Active).
            let value = dispatch(&mut runtime, "start_tunnel", json!([tunnel_id.clone()]))
                .expect("start_tunnel dispatch");
            assert_eq!(value["status_kind"], json!("tunnel-unavailable"));
            assert!(value["status_text"].as_str().is_some());
            assert_eq!(value["tunnel_rows"][0]["status_id"], json!("idle"));
            assert_eq!(value["tunnel_rows"][0]["can_start"], json!(false));
            assert_eq!(value["tunnel_rows"][0]["can_stop"], json!(false));

            let value = dispatch(&mut runtime, "stop_tunnel", json!([tunnel_id]))
                .expect("stop_tunnel dispatch");
            assert_eq!(value["status_kind"], json!("tunnel-not-running"));
            assert_eq!(value["tunnel_rows"][0]["status_id"], json!("idle"));

            // Missing argument is rejected, never silently treated as a tunnel.
            assert!(dispatch(&mut runtime, "start_tunnel", json!([])).is_err());
            assert!(dispatch(&mut runtime, "stop_tunnel", json!([])).is_err());
        })
        .expect("spawn test thread")
        .join()
        .expect("join test thread");
}

/// "On connect" forwards start automatically when a real forwarder attaches
/// and are started again after a reconnect of the same tab — only real
/// `TunnelStart` commands, rows advance from worker-reported events.
#[test]
fn enabled_tunnels_auto_start_after_attach_and_restore_on_reconnect() {
    let temp = tempdir().expect("tempdir");
    let (mut runtime, bind_port) = tunnel_runtime_with(temp.path(), true);
    let projection = runtime
        .open_saved_session("saved-tunnel")
        .expect("open tunnel session");
    let tunnel_id = projection.tunnel_rows[0].id.clone();
    let session_key = runtime.active_session_id.clone().expect("active session");
    // The synchronous test shell has no real forwarder: an "On connect"
    // forward is not started and nothing is fabricated.
    assert_eq!(projection.tunnel_rows[0].status_id, "idle");
    assert!(!projection.tunnel_rows[0].can_start);

    // Real controller attaches (as finish_transport_attach does): the enabled
    // forward is started automatically with a real TunnelStart command.
    let (connected, mut reader) = attach_worker(&mut runtime, &session_key);
    match read_worker_command(&mut reader) {
        crate::host::session_ipc::HostToWorker::TunnelStart {
            tunnel_id: sent_id,
            kind,
            listen_port,
            ..
        } => {
            assert_eq!(
                sent_id, tunnel_id,
                "auto-start targets the configured tunnel"
            );
            assert_eq!(kind, "local");
            assert_eq!(listen_port, bind_port);
        }
        other => panic!("auto-start must send TunnelStart, got {other:?}"),
    }
    let projection = runtime.projection();
    assert_eq!(projection.status_kind, "tunnel-starting");
    assert_eq!(projection.tunnel_rows[0].status_id, "starting");
    assert!(!projection.tunnel_rows[0].can_start);
    assert!(projection.tunnel_rows[0].can_stop);
    let bound = format!("127.0.0.1:{bind_port}");
    runtime.apply_tunnel_worker_status(
        &session_key,
        &tunnel_id,
        "listening",
        Some(bound.clone()),
        None,
    );
    let projection = runtime.projection();
    assert_eq!(projection.tunnel_rows[0].status_id, "active");
    assert_eq!(projection.tunnel_rows[0].detail_text, bound);

    // Reconnect: the old forwarder is asked to stop, then the fresh controller
    // (same tab, new connection) auto-starts the enabled forward again.
    runtime.detach_tunnel_session_for_reconnect(&session_key);
    match read_worker_command(&mut reader) {
        crate::host::session_ipc::HostToWorker::TunnelStop { tunnel_id: sent_id } => {
            assert_eq!(sent_id, tunnel_id);
        }
        other => panic!("reconnect detach must stop the old forward, got {other:?}"),
    }
    let projection = runtime.projection();
    assert_eq!(projection.tunnel_rows[0].status_id, "idle");
    assert!(!projection.tunnel_rows[0].can_start);

    let (_connected2, mut reader2) = attach_worker(&mut runtime, &session_key);
    match read_worker_command(&mut reader2) {
        crate::host::session_ipc::HostToWorker::TunnelStart {
            tunnel_id: sent_id, ..
        } => assert_eq!(
            sent_id, tunnel_id,
            "reconnect auto-starts the enabled tunnel"
        ),
        other => panic!("reconnect must send TunnelStart, got {other:?}"),
    }
    let projection = runtime.projection();
    assert_eq!(projection.status_kind, "tunnel-starting");
    assert_eq!(projection.tunnel_rows[0].status_id, "starting");
    runtime.apply_tunnel_worker_status(&session_key, &tunnel_id, "listening", Some(bound), None);
    assert_eq!(runtime.projection().tunnel_rows[0].status_id, "active");
    let _ = connected;
}

/// A forward the user started manually (not "On connect") is restored after a
/// reconnect, but an explicit disconnect / tab close clears that intent.
#[test]
fn manually_started_tunnel_is_restored_after_reconnect_not_after_disconnect() {
    let temp = tempdir().expect("tempdir");
    let (mut runtime, bind_port) = tunnel_runtime(temp.path());
    let projection = runtime
        .open_saved_session("saved-tunnel")
        .expect("open tunnel session");
    let tunnel_id = projection.tunnel_rows[0].id.clone();
    let session_key = runtime.active_session_id.clone().expect("active session");

    let (_connected, mut reader) = attach_worker(&mut runtime, &session_key);
    // Not enabled -> no auto-start command on attach.
    assert_no_worker_command(&mut reader, 150);

    let projection = runtime.start_tunnel(&tunnel_id);
    assert_eq!(projection.status_kind, "tunnel-starting");
    let request = read_worker_command(&mut reader);
    assert!(matches!(
        request,
        crate::host::session_ipc::HostToWorker::TunnelStart { .. }
    ));
    let bound = format!("127.0.0.1:{bind_port}");
    runtime.apply_tunnel_worker_status(
        &session_key,
        &tunnel_id,
        "listening",
        Some(bound.clone()),
        None,
    );
    assert_eq!(runtime.projection().tunnel_rows[0].status_id, "active");

    // Reconnect restores the manually started forward.
    runtime.detach_tunnel_session_for_reconnect(&session_key);
    match read_worker_command(&mut reader) {
        crate::host::session_ipc::HostToWorker::TunnelStop { tunnel_id: sent_id } => {
            assert_eq!(sent_id, tunnel_id);
        }
        other => panic!("expected cleanup TunnelStop, got {other:?}"),
    }
    let (_connected2, mut reader2) = attach_worker(&mut runtime, &session_key);
    match read_worker_command(&mut reader2) {
        crate::host::session_ipc::HostToWorker::TunnelStart {
            tunnel_id: sent_id, ..
        } => assert_eq!(sent_id, tunnel_id, "reconnect resumes the manual tunnel"),
        other => panic!("expected resumed TunnelStart, got {other:?}"),
    }
    assert_eq!(runtime.projection().tunnel_rows[0].status_id, "starting");
    runtime.apply_tunnel_worker_status(&session_key, &tunnel_id, "listening", Some(bound), None);
    assert_eq!(runtime.projection().tunnel_rows[0].status_id, "active");

    // Explicit disconnect clears the resume intent: the next attach does not
    // start the (disabled) forward.
    runtime.detach_tunnel_session(&session_key);
    match read_worker_command(&mut reader2) {
        crate::host::session_ipc::HostToWorker::TunnelStop { tunnel_id: sent_id } => {
            assert_eq!(sent_id, tunnel_id);
        }
        other => panic!("expected disconnect TunnelStop, got {other:?}"),
    }
    let (_connected3, mut reader3) = attach_worker(&mut runtime, &session_key);
    assert_no_worker_command(&mut reader3, 200);
    let projection = runtime.projection();
    assert_eq!(projection.tunnel_rows[0].status_id, "idle");
    assert!(projection.tunnel_rows[0].can_start);
}

/// SOCKS5 username/password configured on a Dynamic forward is carried on the
/// real `TunnelStart` worker command (the worker then requires RFC 1929 auth
/// on its local SOCKS5 listener).
#[test]
fn dynamic_socks5_credentials_reach_the_worker_command() {
    let temp = tempdir().expect("tempdir");
    let probe = TcpListener::bind(("127.0.0.1", 0)).expect("reserve free local port");
    let bind_port = probe.local_addr().expect("probe addr").port();
    drop(probe);
    let store = ConfigStore::new(temp.path().to_path_buf());
    let mut document = ConfigDocument::default();
    let mut profile = SessionProfile::new("saved-socks-auth", "SOCKS Auth", "127.0.0.1");
    profile.port = 2222;
    profile.username = Some("ops".to_owned());
    profile.tunnel = Some(TunnelProfile {
        forwards: vec![TunnelForward {
            name: Some("socks".to_owned()),
            enabled: false,
            kind: TunnelForwardKind::Dynamic,
            bind_host: "127.0.0.1".to_owned(),
            bind_port,
            target_host: String::new(),
            target_port: 0,
            socks5_username: Some("alice".to_owned()),
            socks5_password: Some("s3cret".to_owned()),
        }],
    });
    let mut folder = FolderProfile::new("saved-sessions", "Saved Sessions");
    folder.sessions.push(profile);
    document.folders.push(folder);
    store.save_all(&document).expect("save tunnel config");

    let mut runtime = AppRuntime::new(temp.path().to_path_buf()).expect("runtime");
    let projection = runtime
        .open_saved_session("saved-socks-auth")
        .expect("open socks session");
    let row = &projection.tunnel_rows[0];
    assert_eq!(row.kind_id, "dynamic");
    // The password is never projected to the Shell.
    let projected = serde_json::to_string(&projection).expect("projection json");
    assert!(
        !projected.contains("s3cret"),
        "SOCKS5 password must not leak into the projection"
    );
    let tunnel_id = row.id.clone();
    let session_key = runtime.active_session_id.clone().expect("active session");
    let (_connected, mut reader) = attach_worker(&mut runtime, &session_key);
    assert_no_worker_command(&mut reader, 150);
    let projection = runtime.start_tunnel(&tunnel_id);
    assert_eq!(projection.status_kind, "tunnel-starting");
    match read_worker_command(&mut reader) {
        crate::host::session_ipc::HostToWorker::TunnelStart {
            tunnel_id: sent_id,
            kind,
            listen_host,
            listen_port,
            target_host,
            target_port,
            socks5_username,
            socks5_password,
        } => {
            assert_eq!(sent_id, tunnel_id);
            assert_eq!(kind, "dynamic");
            assert_eq!(listen_host, "127.0.0.1");
            assert_eq!(listen_port, bind_port);
            assert_eq!(target_host, "");
            assert_eq!(target_port, 0);
            assert_eq!(socks5_username.as_deref(), Some("alice"));
            assert_eq!(socks5_password.as_deref(), Some("s3cret"));
        }
        other => panic!("expected TunnelStart with SOCKS5 auth, got {other:?}"),
    }
}

/// A remote forward refused by the SSH server maps to the dedicated
/// `tunnel-remote-forward-refused` status (explicit: no fallback exists in
/// SSH), while other failures stay on the generic `tunnel-start-failed`.
#[test]
fn remote_forward_refusal_maps_to_the_dedicated_no_fallback_status() {
    let temp = tempdir().expect("tempdir");
    let (mut runtime, _bind_port) = tunnel_runtime(temp.path());
    let projection = runtime
        .open_saved_session("saved-tunnel")
        .expect("open tunnel session");
    let tunnel_id = projection.tunnel_rows[0].id.clone();
    let session_key = runtime.active_session_id.clone().expect("active session");
    let (_connected, mut reader) = attach_worker(&mut runtime, &session_key);
    assert_no_worker_command(&mut reader, 150);

    runtime.start_tunnel(&tunnel_id);
    assert!(matches!(
        read_worker_command(&mut reader),
        crate::host::session_ipc::HostToWorker::TunnelStart { .. }
    ));
    let refused = format!(
        "{} 127.0.0.1:61944: Unable to request TCP forwarding (-9)",
        yshell_ssh::REMOTE_FORWARD_REFUSED_PREFIX
    );
    runtime.apply_tunnel_worker_status(
        &session_key,
        &tunnel_id,
        "failed",
        None,
        Some(refused.clone()),
    );
    let projection = runtime.projection();
    assert_eq!(projection.status_kind, "tunnel-remote-forward-refused");
    assert!(
        projection
            .status_text
            .contains("No fallback forward was attempted."),
        "refusal must say no fallback was attempted: {}",
        projection.status_text
    );
    assert!(projection
        .status_text
        .contains("127.0.0.1:61944: Unable to request TCP forwarding (-9)"));
    let row = &projection.tunnel_rows[0];
    assert_eq!(row.status_id, "error");
    assert_eq!(row.status_text, "Failed");
    assert_eq!(
        row.detail_text, refused,
        "the row keeps the raw forwarder detail"
    );
    assert!(row.can_start, "a refused remote forward may be retried");
    assert!(!row.can_stop);

    // Any other failure keeps the generic start-failed kind.
    runtime.start_tunnel(&tunnel_id);
    assert!(matches!(
        read_worker_command(&mut reader),
        crate::host::session_ipc::HostToWorker::TunnelStart { .. }
    ));
    runtime.apply_tunnel_worker_status(
        &session_key,
        &tunnel_id,
        "failed",
        None,
        Some("cannot bind 127.0.0.1:61941: address in use".to_owned()),
    );
    let projection = runtime.projection();
    assert_eq!(projection.status_kind, "tunnel-start-failed");
    assert_eq!(projection.tunnel_rows[0].status_id, "error");
    assert!(!projection
        .status_text
        .contains("No fallback forward was attempted."));
}
