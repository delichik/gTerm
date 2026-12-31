//! Manual real-Host lifecycle probe (NOT an automated test; it launches the
//! real `gterm.exe --host` against a throwaway config directory).
//!
//! Usage:
//!   cargo run --offline --manifest-path crates/yshell-gpui-host/Cargo.toml \
//!     --example host_restart_probe -- <mode> <config-dir> <gterm.exe> [arg]
//!
//! Modes:
//!   baseline : start Host A, attach + bootstrap window 0, kill A, restart Host
//!              B, keep ticking like a recovering worker and print what the
//!              fresh Host returns before/after re-running the window bootstrap.
//!   race     : start Host, connect with a tiny `host_tick` timeout so the
//!              client's own timeout triggers a reconnect while the old
//!              connection is still being served (six helper Shell-role
//!              connections keep the Host supervisor loop busy with
//!              `save_settings_all` UiCalls), then print whether the Host
//!              survives / what the new attachment sees. `[arg]` = tick timeout
//!              in microseconds (default 1000 = 1 ms). The same helper UiCalls
//!              also exercise the client's per-connection attachment identity.
//!   latency  : measure 20 normal `host_tick` round trips (default timeouts).
//!
//! The probe only speaks the existing Shell IPC; it never fakes SSH/SFTP and
//! never modifies the Host.

use std::fs::File;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use yshell_gpui_host::{HostClientError, HostShellClient, Timeouts, HOST_BRIDGE_FILE_NAME};

struct Host {
    child: Child,
    pid: u32,
    generation: u64,
    stdout: PathBuf,
    stderr: PathBuf,
}

fn bridge(dir: &Path) -> Option<(u64, u16)> {
    let bytes = std::fs::read(dir.join(HOST_BRIDGE_FILE_NAME)).ok()?;
    let value: Value = serde_json::from_slice(&bytes).ok()?;
    Some((
        value["generation"].as_u64()?,
        value["port"].as_u64()? as u16,
    ))
}

fn bridge_accepts(dir: &Path) -> bool {
    let Some((_, port)) = bridge(dir) else {
        return false;
    };
    TcpStream::connect_timeout(
        &std::net::SocketAddr::from(([127, 0, 0, 1], port)),
        Duration::from_millis(100),
    )
    .is_ok()
}

fn start_host(exe: &Path, dir: &Path, tag: &str) -> Result<Host, Box<dyn std::error::Error>> {
    let stdout = dir.join(format!("probe-host-{tag}-stdout.log"));
    let stderr = dir.join(format!("probe-host-{tag}-stderr.log"));
    let child = Command::new(exe)
        .arg("--host")
        .arg("--config-dir")
        .arg(dir)
        .stdin(Stdio::null())
        .stdout(File::create(&stdout)?)
        .stderr(File::create(&stderr)?)
        .spawn()?;
    let pid = child.id();
    println!("[host {tag}] spawned pid={pid}");
    Ok(Host {
        child,
        pid,
        generation: 0,
        stdout,
        stderr,
    })
}

/// Wait until the bridge file points at a listening Host whose generation is
/// not `exclude` (None = any listening Host).
fn wait_host_ready(
    dir: &Path,
    exclude: Option<u64>,
    timeout: Duration,
) -> Result<(u64, u16), Box<dyn std::error::Error>> {
    let deadline = Instant::now() + timeout;
    loop {
        if let Some((generation, port)) = bridge(dir) {
            if exclude != Some(generation) && bridge_accepts(dir) {
                return Ok((generation, port));
            }
        }
        if Instant::now() >= deadline {
            return Err(format!("Host bridge not ready within {timeout:?}").into());
        }
        std::thread::sleep(Duration::from_millis(25));
    }
}

fn summarize(value: &Value) -> String {
    let tabs = value["tabs"].as_array().map_or(0, Vec::len);
    let active = value["active_tab_id"].as_str().unwrap_or("");
    format!("tabs={tabs} active_tab_id={active:?}")
}

fn bootstrap(client: &HostShellClient) -> Result<(), HostClientError> {
    for method in [
        "prepare_desktop_startup_projection",
        "prepare_desktop_startup_workspace",
        "request_master_password_unlock",
    ] {
        client.ui_call_null(method, json!([]))?;
    }
    client.ui_call_null("register_window", json!([0u64]))?;
    client.ui_call_null("focus_window", json!([0u64]))?;
    Ok(())
}

fn graceful_finish(client: &HostShellClient) {
    let logging = client.ui_call_null("stop_all_session_logging", json!([]));
    let count = client.set_window_count(0);
    let detach = client.detach();
    println!(
        "[finish] stop_all_session_logging={logging:?} set_window_count(0)={count:?} detach={detach:?}"
    );
    client.shutdown();
}

fn wait_child_exit(host: &mut Host, timeout: Duration) -> Option<String> {
    let deadline = Instant::now() + timeout;
    loop {
        match host.child.try_wait() {
            Ok(Some(status)) => return Some(format!("{status}")),
            Ok(None) => {}
            Err(error) => return Some(format!("try_wait error: {error}")),
        }
        if Instant::now() >= deadline {
            return None;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn tail(path: &Path, lines: usize) -> String {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    let all: Vec<&str> = text.lines().collect();
    let start = all.len().saturating_sub(lines);
    all[start..].join("\n")
}

fn baseline(dir: &Path, exe: &Path) -> Result<(), Box<dyn std::error::Error>> {
    std::fs::create_dir_all(dir)?;
    let mut host_a = start_host(exe, dir, "A")?;
    let (gen_a, _) = wait_host_ready(dir, None, Duration::from_secs(20))?;
    host_a.generation = gen_a;
    println!("[host A] ready generation={gen_a} pid={}", host_a.pid);

    let client = HostShellClient::connect_when_ready(dir, Duration::from_secs(10))?;
    client.attach(1)?;
    bootstrap(&client)?;
    let projection = client.get_projection(0)?;
    println!(
        "[A] projection(0) after bootstrap: {}",
        summarize(&projection)
    );
    let snapshot = client.get_terminal_snapshot(0, false)?;
    println!("[A] snapshot(0) present={}", snapshot.is_some());
    client.set_window_count(1)?;
    let tick = client.host_tick()?;
    println!(
        "[A] tick: dirty={} window_count={} shutdown={}",
        tick.dirty, tick.window_count, tick.shutdown
    );
    client.heartbeat(1)?;

    // Measure normal tick latency for reference.
    let mut total = Duration::ZERO;
    for _ in 0..10 {
        let started = Instant::now();
        let tick = client.host_tick()?;
        total += started.elapsed();
        assert!(!tick.shutdown);
    }
    println!("[A] normal tick RTT avg={:?} (10 ticks)", total / 10);

    // Kill Host A and restart a fresh Host B against the same config dir.
    let kill_at = Instant::now();
    host_a.child.kill()?;
    let status = host_a.child.wait()?;
    println!(
        "[A] killed pid={} status={status} after {:?}",
        host_a.pid,
        kill_at.elapsed()
    );
    let mut host_b = start_host(exe, dir, "B")?;

    // Ticks immediately after the kill, mirroring the worker's 3-strike policy.
    let mut worker_failures = 0u32;
    for attempt in 1..=3u32 {
        let started = Instant::now();
        match client.host_tick() {
            Ok(tick) => println!(
                "[after kill] tick #{attempt} OK dirty={} window_count={} shutdown={} in {:?}",
                tick.dirty,
                tick.window_count,
                tick.shutdown,
                started.elapsed()
            ),
            Err(error) => {
                worker_failures += 1;
                println!(
                    "[after kill] tick #{attempt} ERR {error:?} is_transport={} retriable={} in {:?}",
                    error.is_transport(),
                    error.is_retriable(),
                    started.elapsed()
                );
            }
        }
        std::thread::sleep(Duration::from_millis(16));
    }
    println!(
        "[after kill] worker policy (3 consecutive failures) would have exited: failures={worker_failures}"
    );

    // Keep trying beyond the worker's budget until Host B is serving, like a
    // recovering shell would. Record how long the gap actually is.
    let mut extra_failures = 0u32;
    let mut recovered = None;
    let deadline = Instant::now() + Duration::from_secs(20);
    while Instant::now() < deadline {
        match client.host_tick() {
            Ok(tick) => {
                recovered = Some(Instant::now() - kill_at);
                println!(
                    "[B] tick OK after {extra_failures} extra failures, total gap {:?}: dirty={} window_count={} shutdown={}",
                    recovered.unwrap(),
                    tick.dirty,
                    tick.window_count,
                    tick.shutdown
                );
                break;
            }
            Err(error) => {
                extra_failures += 1;
                if extra_failures <= 3 || extra_failures.is_multiple_of(10) {
                    println!(
                        "[B] tick ERR #{extra_failures} {error:?} at {:?} after kill",
                        kill_at.elapsed()
                    );
                }
            }
        }
        std::thread::sleep(Duration::from_millis(16));
    }
    let Some(gap) = recovered else {
        println!("[B] never recovered within 20s");
        let _ = host_b.child.kill();
        return Err("Host B never became reachable through the client".into());
    };
    let (gen_b, _) = wait_host_ready(dir, Some(gen_a), Duration::from_secs(5))?;
    host_b.generation = gen_b;
    println!(
        "[host B] ready generation={gen_b} (was {gen_a}) pid={} recovered-after={gap:?}",
        host_b.pid
    );

    // What does the fresh Host answer WITHOUT re-running the window bootstrap?
    let projection = client.get_projection(0)?;
    println!(
        "[B] projection(0) BEFORE re-bootstrap: {}",
        summarize(&projection)
    );
    let snapshot = client.get_terminal_snapshot(0, false)?;
    println!(
        "[B] snapshot(0) BEFORE re-bootstrap: present={}",
        snapshot.is_some()
    );
    let tick = client.host_tick()?;
    println!(
        "[B] tick: dirty={} window_count={} shutdown={}",
        tick.dirty, tick.window_count, tick.shutdown
    );

    // Re-run the startup window bootstrap against the fresh Host.
    bootstrap(&client)?;
    client.set_window_count(1)?;
    let projection = client.get_projection(0)?;
    println!(
        "[B] projection(0) AFTER re-bootstrap: {}",
        summarize(&projection)
    );
    let tick = client.host_tick()?;
    println!(
        "[B] tick after re-bootstrap: dirty={} window_count={} shutdown={}",
        tick.dirty, tick.window_count, tick.shutdown
    );
    client.heartbeat(1)?;

    // Graceful finish: the fresh Host must accept the teardown and exit.
    graceful_finish(&client);
    let exit = wait_child_exit(&mut host_b, Duration::from_secs(5));
    println!("[host B] exit after graceful finish: {exit:?}");
    if exit.is_none() {
        let _ = host_b.child.kill();
    }
    println!("[host B] stderr tail:\n{}", tail(&host_b.stderr, 8));
    println!("[host A] stdout tail:\n{}", tail(&host_a.stdout, 3));
    Ok(())
}

/// Open a raw second Shell-role connection (distinct pid) that occupies the
/// Host supervisor loop with a slow `save_settings_all` UiCall while the real
/// client's tiny tick timeout fires. This reproduces the "client times out
/// while the Host is alive and still serving the old connection" situation.
fn raw_helper(dir: &Path, raw_pid: u32) -> Result<(TcpStream, String), Box<dyn std::error::Error>> {
    let bytes = std::fs::read(dir.join(HOST_BRIDGE_FILE_NAME))?;
    let value: Value = serde_json::from_slice(&bytes)?;
    let host = value["host"].as_str().unwrap_or("127.0.0.1").to_owned();
    let port = value["port"].as_u64().unwrap_or(0) as u16;
    let token = value["token"].as_str().unwrap_or("").to_owned();
    let mut stream = TcpStream::connect((host.as_str(), port))?;
    stream.set_nodelay(true)?;
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    stream.write_all(format!("{token}\nshell\n").as_bytes())?;
    stream.flush()?;
    let mut reader = BufReader::new(stream.try_clone()?);
    writeln!(
        stream,
        "{}",
        json!({"type": "attach", "pid": raw_pid, "window_count": 0})
    )?;
    stream.flush()?;
    let mut reply = String::new();
    reader.read_line(&mut reply)?;
    Ok((stream, reply))
}

fn race(dir: &Path, exe: &Path, tick_us: u64) -> Result<(), Box<dyn std::error::Error>> {
    std::fs::create_dir_all(dir)?;
    let mut host = start_host(exe, dir, "race")?;
    let (generation, _) = wait_host_ready(dir, None, Duration::from_secs(20))?;
    host.generation = generation;
    println!("[host] ready generation={generation} pid={}", host.pid);

    let timeouts = Timeouts {
        reply: Duration::from_secs(10),
        tick: Duration::from_micros(tick_us),
        query: Duration::from_secs(10),
        attach: Duration::from_secs(5),
    };
    let client = HostShellClient::connect_with_timeouts(dir, timeouts)?;
    client.attach(1)?;
    bootstrap(&client)?;
    let projection = client.get_projection(0)?;
    println!(
        "[race] projection after bootstrap: {}",
        summarize(&projection)
    );
    client.set_window_count(1)?;
    client.heartbeat(1)?;
    println!("[race] tick timeout = {tick_us} us; starting slow helper UiCalls");
    // Each raw helper attaches with its own identity and window_count 0, then
    // queues one `save_settings_all` UiCall. Six of them keep the Host
    // supervisor loop busy for ~60 ms (debug gterm.exe: ~10 ms each), long
    // enough for the client's 1 ms tick timeout to fire while the Host is alive
    // and still serving the old connection.
    // Phase 1: attach all helpers while the Host is idle.
    let mut raws = Vec::new();
    for index in 0..6u32 {
        let raw_pid = 0x7000_0000 + index;
        assert_ne!(raw_pid, std::process::id());
        let (raw, attached) = raw_helper(dir, raw_pid)?;
        println!(
            "[race] raw helper {index} (pid {raw_pid}) attached: {}",
            attached.trim()
        );
        raws.push(raw);
    }
    // Phase 2: queue all slow UiCalls back-to-back, then the client tick.
    for (index, raw) in raws.iter_mut().enumerate() {
        writeln!(
            raw,
            "{}",
            json!({"type": "ui_call", "id": 9001 + index as u64, "method": "save_settings_all", "args": []})
        )?;
        raw.flush()?;
    }
    std::thread::sleep(Duration::from_micros(300));
    let started = Instant::now();
    match client.host_tick() {
        Ok(tick) => println!(
            "[race] tick OK in {:?}: dirty={} window_count={} shutdown={}",
            started.elapsed(),
            tick.dirty,
            tick.window_count,
            tick.shutdown
        ),
        Err(error) => println!(
            "[race] tick ERR in {:?}: {error:?} transport={}",
            started.elapsed(),
            error.is_transport()
        ),
    }
    for attempt in 1..=4u32 {
        std::thread::sleep(Duration::from_millis(80));
        match host.child.try_wait() {
            Ok(Some(status)) => {
                println!("[race] Host exited after attempt #{attempt}: {status}");
                println!("[race] Host stdout:\n{}", tail(&host.stdout, 10));
                println!("[race] Host stderr tail:\n{}", tail(&host.stderr, 10));
                return Ok(());
            }
            Ok(None) => {}
            Err(error) => println!("[race] try_wait error: {error}"),
        }
        let started = Instant::now();
        match client.host_tick() {
            Ok(tick) => println!(
                "[race] follow-up tick #{attempt} OK in {:?}: dirty={} window_count={} shutdown={}",
                started.elapsed(),
                tick.dirty,
                tick.window_count,
                tick.shutdown
            ),
            Err(error) => println!(
                "[race] follow-up tick #{attempt} ERR in {:?}: {error:?}",
                started.elapsed()
            ),
        }
        match client.get_projection(0) {
            Ok(value) => println!("[race] projection: {}", summarize(&value)),
            Err(error) => println!("[race] projection ERR: {error:?}"),
        }
    }
    match host.child.try_wait()? {
        Some(status) => println!("[race] Host exited: {status}"),
        None => println!("[race] Host still alive after 8 ticks"),
    }
    println!("[race] Host stdout:\n{}", tail(&host.stdout, 12));
    println!("[race] Host stderr tail:\n{}", tail(&host.stderr, 12));
    let _ = client.set_window_count(0);
    let _ = client.detach();
    client.shutdown();
    let exit = wait_child_exit(&mut host, Duration::from_secs(3));
    println!("[race] Host exit after teardown attempt: {exit:?}");
    if exit.is_none() {
        let _ = host.child.kill();
    }
    Ok(())
}

fn latency(dir: &Path, exe: &Path) -> Result<(), Box<dyn std::error::Error>> {
    std::fs::create_dir_all(dir)?;
    let mut host = start_host(exe, dir, "latency")?;
    let (generation, _) = wait_host_ready(dir, None, Duration::from_secs(20))?;
    host.generation = generation;
    let client = HostShellClient::connect_when_ready(dir, Duration::from_secs(10))?;
    client.attach(1)?;
    bootstrap(&client)?;
    client.set_window_count(1)?;
    let mut samples = Vec::new();
    for _ in 0..20 {
        let started = Instant::now();
        let tick = client.host_tick()?;
        samples.push(started.elapsed());
        assert!(!tick.shutdown);
        std::thread::sleep(Duration::from_millis(16));
    }
    let min = samples.iter().min().copied().unwrap_or_default();
    let max = samples.iter().max().copied().unwrap_or_default();
    let total: Duration = samples.iter().sum();
    println!(
        "[latency] 20 ticks: min={min:?} avg={:?} max={max:?}",
        total / 20
    );
    for method in [
        "save_settings_all",
        "save_settings_terminal",
        "save_settings_appearance",
        "refresh_saved_sessions",
        "set_debug_logging",
        "generate_mcp_api_key",
        "submit_master_password_unlock",
        "poll_all_terminal_outputs",
        "stop_all_session_logging",
    ] {
        let started = Instant::now();
        let result = client.ui_call(method, json!([]));
        println!(
            "[latency] ui_call {method}: {:?} in {:?}",
            result
                .as_ref()
                .map(|_| "ok")
                .map_err(|error| format!("{error:?}")),
            started.elapsed()
        );
    }
    graceful_finish(&client);
    let exit = wait_child_exit(&mut host, Duration::from_secs(5));
    println!("[latency] Host exit after graceful finish: {exit:?}");
    if exit.is_none() {
        let _ = host.child.kill();
    }
    Ok(())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let mode = args.next().unwrap_or_default();
    let dir = PathBuf::from(args.next().unwrap_or_default());
    let exe = PathBuf::from(args.next().unwrap_or_default());
    if mode.is_empty() || dir.as_os_str().is_empty() || exe.as_os_str().is_empty() {
        return Err(
            "usage: host_restart_probe <baseline|race|latency> <config-dir> <gterm.exe> [tick-ms]"
                .into(),
        );
    }
    match mode.as_str() {
        "baseline" => baseline(&dir, &exe),
        "race" => {
            let tick_us = args
                .next()
                .and_then(|value| value.parse().ok())
                .unwrap_or(1_000);
            race(&dir, &exe, tick_us)
        }
        "latency" => latency(&dir, &exe),
        other => Err(format!("unknown mode {other}").into()),
    }
}
