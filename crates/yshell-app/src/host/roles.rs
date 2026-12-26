//! Process-role entrypoints (`--host`, `--shell`, `--session-worker`, `--mcp-daemon`).
//!
//! The GUI Shell launched by the current release is the GPUI `gterm-ui-gpui`
//! binary (see [`super::ensure`]). `ProcessRole::Shell` / the `gterm-ui` name
//! below belong to the legacy Slint Shell, which is kept buildable for
//! development only and is no longer shipped or launched by the Host.

use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use yshell_mcp::IpcResponse;

use crate::error::{AppError, AppResult};
use crate::mcp_server::{start_mcp_server, McpInbox, McpJob};
use crate::runtime::AppRuntime;

use super::api::ProcessRole;
use super::bridge::HostBridgeClient;
use super::liveness::{current_pid, process_is_alive};

/// CLI payload for `--session-worker`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionWorkerArgs {
    pub config_dir: PathBuf,
    pub session_id: String,
    pub generation: u64,
    pub parent_pid: u32,
    pub ipc_port: u16,
    pub ipc_token: String,
}

/// CLI payload for `--mcp-daemon`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpDaemonArgs {
    pub config_dir: PathBuf,
    pub bind_host: String,
    pub port: u16,
    pub token: String,
    pub api_key: String,
    pub generation: u64,
    pub parent_pid: u32,
}

/// File name of the executable implementing `role` (without `.exe`).
///
/// `Host` maps to the user-facing `gterm` entry itself: the Host is the entry
/// process now, not a separate `gterm-host` binary.
#[must_use]
pub fn role_exe_name(role: ProcessRole) -> &'static str {
    match role {
        ProcessRole::Host => "gterm",
        // Legacy Slint Shell binary (dev-only; not shipped or launched by the Host).
        ProcessRole::Shell => "gterm-ui",
        ProcessRole::SessionWorker => "gterm-session-worker",
        ProcessRole::McpDaemon => "gterm-mcp-daemon",
    }
}

/// Executable that should run `role`.
///
/// Release bundles ship one thin executable per role next to the user-facing
/// `gterm` entry, so a sibling lookup keeps every role in the same directory
/// (fonts / themes are resolved relative to the executable directory). When the
/// sibling is missing — unit tests, `cargo run`, partial builds — fall back to
/// the current executable, which still understands every role argv flag.
///
/// The Host's GUI launch path does not use this helper: it resolves only the
/// GPUI sibling via [`super::ensure::shell_launch_candidates_for`]. Resolving
/// `ProcessRole::Shell` here still targets the legacy Slint `gterm-ui` binary
/// for development use.
#[must_use]
pub fn role_exe(role: ProcessRole) -> PathBuf {
    role_exe_for(role, std::env::current_exe().ok().as_deref())
}

/// Pure form of [`role_exe`]: resolve `role` relative to a given current
/// executable (or the bare role name when there is none).
#[must_use]
pub fn role_exe_for(role: ProcessRole, current: Option<&Path>) -> PathBuf {
    if let Some(current) = current {
        if let Some(dir) = current.parent() {
            // Mirror the current executable's extension (`.exe` on Windows).
            let file_name = match current.extension() {
                Some(extension) => {
                    format!("{}.{}", role_exe_name(role), extension.to_string_lossy())
                }
                None => role_exe_name(role).to_owned(),
            };
            let sibling = dir.join(file_name);
            if sibling.is_file() {
                return sibling;
            }
        }
    }
    // Last resort: the current executable (or, if even that is unavailable,
    // the role name so spawning fails with the OS error for the right file).
    current
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from(role_exe_name(role)))
}

/// Headless Host supervisor loop — owns AppRuntime (D38 Phase 4).
///
/// `spawn_shell` is true for the default `yshell` entry: the Host spawns one GUI
/// Shell child, waits for it to attach and shuts down when the last window closes
/// (or when the Shell dies). `--host` runs with `spawn_shell = false`.
///
/// A GUI Host (`spawn_shell = true`) shows the Windows tray icon for its whole
/// lifetime. With `[ui] resident_in_tray` enabled, the last window closing (the
/// Shell exiting) no longer ends the Host: it stays in the tray and keeps an
/// enabled MCP endpoint serving, and the tray re-launches the Shell on demand.
/// Explicit quits (tray “退出 gTerm” / application Quit) still shut the Host
/// down. `--host` (headless debug, `spawn_shell = false`) shows no tray and
/// keeps the old behaviour.
pub fn run_host_headless(config_dir: PathBuf, spawn_shell: bool) -> AppResult<()> {
    let runtime = AppRuntime::new(config_dir)?;
    // The Host is the only process that owns configuration state; give it a
    // file-backed log so startup/shutdown problems are diagnosable even when it
    // was spawned detached (stdlib stderr is /dev/null in that case). This also
    // publishes the cross-process debug-logging switch.
    if let Err(error) = crate::logging_setup::init_logging_for_runtime(&runtime) {
        eprintln!("yshell: host logging initialisation failed: {error}");
    }
    let host = super::service::HostService::start(runtime)?;
    // 只有带托盘的 GUI 入口（gterm / gterm --shell）才能常驻，且托盘仅 Windows：
    // `gterm --host` headless 调试入口不显示托盘，即使配置里开了常驻也保持旧行为；
    // 非 Windows 没有托盘，同样不常驻（配置值仅保存偏好，不改变生命周期）。
    host.borrow_mut()
        .set_tray_host(spawn_shell && cfg!(windows));
    tracing::info!(
        generation = host.borrow().generation(),
        pid = current_pid(),
        role = ProcessRole::Host.as_str(),
        spawn_shell,
        "host supervisor started"
    );
    writeln!(
        io::stdout(),
        "yshell host generation={} pid={} role={}",
        host.borrow().generation(),
        current_pid(),
        ProcessRole::Host.as_str()
    )
    .ok();

    // The Host entry owns the GUI Shell: spawn it after the bridge is published
    // and supervise it. The Job Object (Win) / PDEATHSIG (Linux) / parent-pid
    // watchdog (macOS) guarantee that the Shell dies with the Host.
    if spawn_shell {
        if let Err(error) = host.borrow_mut().spawn_shell_process() {
            tracing::error!(%error, "failed to start the GPUI GUI Shell");
            let _ = host.borrow_mut().begin_shutdown();
            return Err(error);
        }
    }
    // 正常 GUI Host（`gterm` / `gterm --shell`）在整个 Host 生命周期显示托盘；
    // `--host` headless 调试入口（spawn_shell = false）不显示，保持原行为。
    // 托盘线程只通过线程安全的 TrayBridge（ShellInbox + HostWakeup + 原子退出
    // 标志）与 Host 交互，绝不触碰非 Send 的 HostService。
    let tray = if spawn_shell {
        Some(super::tray::TrayHandle::start(host.borrow().tray_bridge()))
    } else {
        None
    };

    // 等待一次 Shell 启动附着：Some(30s 期限)。附着成功后清空；托盘重新拉起
    // Shell 时在下面重新计时。附着前就退出或超时都是启动失败（即使常驻也必须
    // 报错退出，不能静默挂起）。
    let mut attach_deadline = spawn_shell.then(|| Instant::now() + Duration::from_secs(30));
    let mut saw_shell = false;
    let result: AppResult<()> = loop {
        let tick_shutdown = match host.borrow_mut().supervisor_tick() {
            Ok(shutdown) => shutdown,
            Err(error) => {
                tracing::error!(%error, "host supervisor tick failed");
                let _ = host.borrow_mut().begin_shutdown();
                break Err(error);
            }
        };
        if host.borrow().shell_registry_shell_count() > 0 {
            saw_shell = true;
            attach_deadline = None;
        } else if attach_deadline.is_none() && host.borrow().shell_spawn_pending() {
            // 托盘“打开 gTerm”/第二次启动要求重新拉起 Shell：给它一个新的期限。
            attach_deadline = Some(Instant::now() + Duration::from_secs(30));
        }
        // 托盘“退出 gTerm”：显式退出，常驻与否都必须真正 begin_shutdown。
        if host.borrow().take_tray_quit_request() {
            tracing::info!("tray requested gTerm quit");
            if let Err(error) = host
                .borrow_mut()
                .dispatch(super::api::HostCommand::RequestShutdown)
            {
                tracing::error!(%error, "failed to dispatch the tray shutdown request");
                break Err(error);
            }
        }
        // 已经真正进入关机序列（显式退出 / 非常驻下窗口自然关完）→ 正常退出。
        // 放在启动失败判断之前：用户已要求退出时，不再把并发的 Shell 退出报成错误。
        if tick_shutdown || host.borrow().shutdown_requested() {
            break Ok(());
        }
        if host.borrow().shell_spawn_failed() {
            tracing::error!("GPUI GUI Shell exited before attaching to the Host");
            let _ = host.borrow_mut().begin_shutdown();
            break Err(AppError::new(
                "GPUI GUI Shell exited before attaching to the Host",
            ));
        }
        if let Some(deadline) = attach_deadline {
            if Instant::now() >= deadline {
                tracing::error!("GPUI GUI Shell did not attach within 30s");
                let _ = host.borrow_mut().begin_shutdown();
                break Err(AppError::new(
                    "timed out waiting for the GPUI GUI Shell to attach",
                ));
            }
        }
        // 非常驻：Shell 已附着过、现在没有 Shell 也没有窗口（最后一个窗口自然
        // 关完）→ 结束 Host，保持旧行为。常驻：Host 留在托盘里继续跑。
        if !host.borrow().resident_in_tray()
            && saw_shell
            && host.borrow().shell_registry_shell_count() == 0
            && host.borrow().window_count() == 0
        {
            host.borrow_mut().begin_shutdown()?;
            break Ok(());
        }
        let wakeup = host.borrow().wakeup();
        wakeup.wait_timeout(Duration::from_millis(16));
    };
    // Stop the tray thread / remove the icon before the Host reports exit.
    drop(tray);
    tracing::info!(saw_shell, "host supervisor loop exited");
    result
}

/// Session worker process — owns SSH/PTY for one session (D38 Phase 2).
pub fn run_session_worker(args: SessionWorkerArgs) -> AppResult<()> {
    // Validate before touching the config directory: a bare / misconfigured
    // worker exits with a clear error and must not create log files.
    if args.ipc_port == 0 || args.ipc_token.is_empty() {
        return Err(AppError::new(
            "session-worker requires --ipc-port and --ipc-token (Host-spawned only)",
        ));
    }
    if let Err(error) =
        crate::logging_setup::init_logging_for_role(&args.config_dir, ProcessRole::SessionWorker)
    {
        eprintln!("yshell: session-worker logging initialisation failed: {error}");
    }
    tracing::info!(
        session_id = %args.session_id,
        generation = args.generation,
        parent_pid = args.parent_pid,
        ipc_port = args.ipc_port,
        "session worker starting"
    );

    super::session_ipc::run_session_worker_ipc(
        args.config_dir,
        args.session_id,
        args.generation,
        args.parent_pid,
        args.ipc_port,
        args.ipc_token,
    )
}

/// Standalone MCP TCP listener — real OS process.
pub fn run_mcp_daemon(args: McpDaemonArgs) -> AppResult<()> {
    if let Err(error) =
        crate::logging_setup::init_logging_for_role(&args.config_dir, ProcessRole::McpDaemon)
    {
        eprintln!("yshell: mcp-daemon logging initialisation failed: {error}");
    }
    tracing::info!(
        bind_host = %args.bind_host,
        port = args.port,
        generation = args.generation,
        parent_pid = args.parent_pid,
        "mcp daemon starting"
    );
    if args.parent_pid != 0 && !process_is_alive(args.parent_pid) {
        tracing::error!(
            parent_pid = args.parent_pid,
            "mcp daemon parent host is not alive"
        );
        return Err(AppError::new("mcp-daemon parent host is not alive"));
    }

    let bridge = match HostBridgeClient::connect(&args.config_dir) {
        Ok(bridge) => bridge,
        Err(error) => {
            tracing::error!(%error, "mcp daemon could not connect to the Host bridge");
            return Err(error);
        }
    };
    if bridge.info().generation != 0 && bridge.info().generation != args.generation {
        tracing::error!(
            bridge_generation = bridge.info().generation,
            daemon_generation = args.generation,
            "mcp daemon generation does not match the Host"
        );
        return Err(AppError::new(format!(
            "host bridge generation {} != daemon generation {}",
            bridge.info().generation,
            args.generation
        )));
    }

    let inbox = McpInbox::new();
    let handle = start_mcp_server(
        &args.bind_host,
        args.port,
        args.token.clone(),
        args.api_key.clone(),
        inbox.clone(),
    )?;
    tracing::info!(
        port = handle.port,
        bridge_host = %bridge.info().host,
        bridge_port = bridge.info().port,
        "mcp daemon ready"
    );

    writeln!(
        io::stdout(),
        "yshell mcp-daemon ready port={} generation={} pid={} bridge={}:{}",
        handle.port,
        args.generation,
        current_pid(),
        bridge.info().host,
        bridge.info().port
    )
    .ok();

    let parent_pid = args.parent_pid;
    loop {
        // The bridge/daemon connection is the liveness signal; the parent pid is
        // a cheap secondary check for the standalone (Host-spawned) daemon.
        if parent_pid != 0 && !process_is_alive(parent_pid) {
            break;
        }
        if let Some(job) = inbox.wait_pop(Duration::from_millis(100)) {
            forward_mcp_job(&bridge, job);
            while let Some(next) = inbox.try_pop() {
                forward_mcp_job(&bridge, next);
            }
        }
    }
    tracing::info!("mcp daemon exiting");
    drop(handle);
    Ok(())
}

fn forward_mcp_job(bridge: &HostBridgeClient, job: McpJob) {
    match job {
        McpJob::Handle { request, reply } => {
            tracing::debug!(
                request_id = request.id,
                method = %request.method,
                client_id = %request.client_id,
                "mcp daemon forwarding request to the Host"
            );
            let response = match bridge.mcp_handle(request.clone()) {
                Ok(response) => response,
                Err(error) => {
                    tracing::warn!(method = %request.method, %error, "mcp request failed in the Host bridge");
                    IpcResponse::err(request.id, "host_bridge", error.to_string())
                }
            };
            let _ = reply.send(response);
        }
        McpJob::BeginControl {
            client_id,
            endpoint_token,
            reply,
        } => {
            tracing::debug!(%client_id, "mcp daemon requesting request-control");
            let bridge = bridge.clone();
            let spawned = thread::Builder::new()
                .name("yshell-mcp-consent".into())
                .spawn(move || {
                    let result = bridge
                        .mcp_begin_control(client_id, endpoint_token)
                        .map_err(|error| error.to_string());
                    if let Err(error) = &result {
                        tracing::warn!(%error, "mcp request-control was denied");
                    }
                    let _ = reply.send(result);
                });
            if let Err(error) = spawned {
                tracing::warn!(%error, "failed to spawn mcp consent forwarder");
            }
        }
        McpJob::ReleaseClient { client_id } => {
            tracing::debug!(%client_id, "mcp daemon releasing request-control");
            let _ = bridge.mcp_release_client(client_id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn role_exe_falls_back_to_the_current_executable_in_dev() {
        // `cargo test` runs the harness from `target/<profile>/deps`, where the
        // role binaries are not siblings: the fallback must still resolve to a
        // real, runnable executable (the current process).
        let executable = role_exe(ProcessRole::Host);
        assert!(
            executable.is_file(),
            "role_exe should resolve to an existing file, got {}",
            executable.display()
        );
        let current = std::env::current_exe().expect("current executable");
        let is_sibling = executable
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.starts_with(role_exe_name(ProcessRole::Host)));
        assert!(
            executable == current || is_sibling,
            "expected the current executable fallback or a role sibling, got {}",
            executable.display()
        );
    }
}
