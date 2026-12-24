//! Manual smoke probe: attach to a **real** yshell Host and run the same
//! startup / tick / shutdown sequence as the GPUI worker.
//!
//! Usage:
//! 1. Start a Host-only instance in a throwaway config dir:
//!    `gterm.exe --host --config-dir <dir>`
//! 2. `cargo run --offline --manifest-path crates/yshell-gpui-host/Cargo.toml --example attach_probe -- <dir> [gterm.exe]`
//!
//! If the optional `gterm.exe` path is given, the probe also launches a second
//! `gterm` against the same config dir to ask the running Host for another
//! window, then verifies that the asynchronous `OpenWindow` notice arrives on
//! the next `host_tick()`. The probe never fakes SSH/SFTP: it only exercises
//! the existing Shell IPC.

use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::json;
use yshell_gpui_host::HostShellClient;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let config_dir = args
        .next()
        .expect("usage: attach_probe <config-dir> [second-launch-exe]");
    let second_launch = args.next();

    let client =
        HostShellClient::connect_when_ready(Path::new(&config_dir), Duration::from_secs(10))?;
    client.attach(1)?;
    for method in [
        "prepare_desktop_startup_projection",
        "prepare_desktop_startup_workspace",
        "request_master_password_unlock",
    ] {
        client.ui_call_null(method, json!([]))?;
        println!("ui_call {method}: ok");
    }
    client.ui_call_null("register_window", json!([0u64]))?;
    client.ui_call_null("focus_window", json!([0u64]))?;
    println!("registered + focused window 0");

    let projection = client.get_projection(0)?;
    println!(
        "get_projection(0): object keys = {}",
        projection.as_object().map_or(0, serde_json::Map::len)
    );
    let snapshot = client.get_terminal_snapshot(0, false)?;
    println!("get_terminal_snapshot(0): present = {}", snapshot.is_some());
    client.set_window_count(1)?;

    for index in 0..3 {
        let tick = client.host_tick()?;
        println!(
            "tick {index}: dirty={} window_count={} shutdown={}",
            tick.dirty, tick.window_count, tick.shutdown
        );
        if index == 0 {
            client.heartbeat(1)?;
        }
        std::thread::sleep(Duration::from_millis(60));
    }

    if let Some(second_launch) = second_launch {
        let mut child = Command::new(&second_launch)
            .arg("--config-dir")
            .arg(&config_dir)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        let deadline = Instant::now() + Duration::from_secs(5);
        let status = loop {
            if let Some(status) = child.try_wait()? {
                break Some(status);
            }
            if Instant::now() >= deadline {
                let _ = child.kill();
                break None;
            }
            std::thread::sleep(Duration::from_millis(20));
        };
        println!("second launch exit: {status:?}");
        if status.is_none() {
            return Err("second launch did not exit within 5 s".into());
        }
        // The Host shell-IPC thread drains its inbox between requests, so one
        // more request is needed to receive the async OpenWindow notice.
        let tick = client.host_tick()?;
        println!(
            "tick after second launch: dirty={} window_count={} shutdown={}",
            tick.dirty, tick.window_count, tick.shutdown
        );
        let open_window = client.take_open_window();
        println!("OpenWindow notice received: {open_window}");
        if !open_window {
            return Err("OpenWindow notice was not delivered".into());
        }
    }

    let after = client.get_projection(0)?;
    println!(
        "projection after ticks: object keys = {}",
        after.as_object().map_or(0, serde_json::Map::len)
    );

    client.set_window_count(0)?;
    let detach = client.detach();
    println!("detach: {detach:?}");
    client.shutdown();
    println!("OK");
    Ok(())
}
