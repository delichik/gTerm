//! Ensure a Host OS process is running, then attach Shell.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use crate::error::{AppError, AppResult};

use super::api::ProcessRole;
use super::bridge::{load_host_bridge, HostBridgeInfo};
use super::roles::role_exe;

use super::shell_ipc::HostShellClient;

/// Reads a debug/test environment flag (`1` / `true` / `yes` / `on`).
///
/// Only test / diagnostic switches go through here; product configuration must
/// come from the config directory (enforced by `tests/env_config_guard.rs`).
pub(crate) fn env_flag(name: &str) -> bool {
    std::env::var_os(name)
        .and_then(|value| value.to_str().map(str::to_owned))
        .is_some_and(|value| {
            matches!(
                value.trim().to_ascii_lowercase().as_str(),
                "1" | "true" | "yes" | "on"
            )
        })
}

/// Spawn the Host role executable (`yshell --host …`) detached.
///
/// The Host's stderr is appended to `{config_dir}/host-stderr.log`: detached
/// role processes have no console, so a panic or startup error would otherwise
/// be invisible. The file is small (errors only) and helps support diagnose a
/// Host that refuses to stay alive.
pub fn spawn_host(config_dir: &Path) -> AppResult<u32> {
    let exe = role_exe(ProcessRole::Host);
    let stderr = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(config_dir.join("host-stderr.log"))
        .map(Stdio::from)
        .unwrap_or_else(|_| Stdio::null());
    let mut cmd = Command::new(&exe);
    cmd.arg("--config-dir")
        .arg(config_dir)
        .arg("--host")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(stderr);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NEW_PROCESS_GROUP | DETACHED_PROCESS | CREATE_NO_WINDOW);
    }
    #[cfg(unix)]
    {
        // Put the Host in its own process group so a Ctrl-C / SIGHUP aimed at the
        // launching terminal only reaches the Shell, not the Host and sessions.
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    let child = cmd.spawn().map_err(|error| {
        AppError::new(format!(
            "failed to spawn Host process at {}: {error}",
            exe.display()
        ))
    })?;
    Ok(child.id())
}

/// Ensure a live Host owns `config_dir`, waiting until the bridge answers.
pub fn ensure_host_process(config_dir: &Path) -> AppResult<HostBridgeInfo> {
    if let Some(info) = live_host_bridge(config_dir) {
        return Ok(info);
    }
    // Stale run-state without a live host: reclaim happens inside Host::start.
    let _ = spawn_host(config_dir)?;
    let deadline = Instant::now() + Duration::from_secs(30);
    while Instant::now() < deadline {
        if let Some(info) = live_host_bridge(config_dir) {
            return Ok(info);
        }
        thread::sleep(Duration::from_millis(50));
    }
    Err(AppError::new(
        "timed out waiting for yshell Host process to publish host-bridge.json",
    ))
}

fn live_host_bridge(config_dir: &Path) -> Option<HostBridgeInfo> {
    let info = load_host_bridge(config_dir).ok()?;
    // Probe TCP: a successful connect means a Host is serving this config dir.
    if std::net::TcpStream::connect((info.host.as_str(), info.port)).is_ok() {
        Some(info)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn platform_names() -> (&'static str, &'static str, &'static str) {
        if cfg!(windows) {
            ("gterm.exe", "gterm-ui-gpui.exe", "gterm-ui.exe")
        } else {
            ("gterm", "gterm-ui-gpui", "gterm-ui")
        }
    }

    #[test]
    fn gpui_sibling_is_the_only_candidate_even_when_legacy_slint_sibling_exists() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (host_name, gpui_name, slint_name) = platform_names();
        let host = dir.path().join(host_name);
        let gpui = dir.path().join(gpui_name);
        let slint = dir.path().join(slint_name);
        fs::write(&host, b"").expect("write host placeholder");
        fs::write(&gpui, b"").expect("write gpui placeholder");
        fs::write(&slint, b"").expect("write slint placeholder");

        let candidates = shell_launch_candidates_for(Some(&host));
        assert_eq!(
            candidates,
            vec![ShellLaunchCandidate {
                kind: ShellKind::Gpui,
                exe: gpui,
            }],
            "the legacy Slint binary must never become a launch candidate"
        );
    }

    #[test]
    fn missing_gpui_sibling_yields_no_candidates_even_if_legacy_slint_exists() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (host_name, _, slint_name) = platform_names();
        let host = dir.path().join(host_name);
        let slint = dir.path().join(slint_name);
        fs::write(&host, b"").expect("write host placeholder");
        fs::write(&slint, b"").expect("write slint placeholder");

        let candidates = shell_launch_candidates_for(Some(&host));
        assert!(
            candidates.is_empty(),
            "a missing GPUI sibling must fail instead of falling back to Slint or the Host executable: {candidates:?}"
        );
    }

    #[test]
    fn gpui_sibling_mirrors_the_host_executable_extension() {
        let dir = tempfile::tempdir().expect("tempdir");
        let host = dir.path().join("gterm.exe");
        let gpui = dir.path().join("gterm-ui-gpui.exe");
        fs::write(&host, b"").expect("write host placeholder");
        fs::write(&gpui, b"").expect("write gpui placeholder");

        let candidates = shell_launch_candidates_for(Some(&host));
        assert_eq!(candidates.len(), 1);
        assert_eq!(candidates[0].kind, ShellKind::Gpui);
        assert_eq!(candidates[0].exe, gpui);
        assert_eq!(
            candidates[0]
                .exe
                .extension()
                .and_then(|value| value.to_str()),
            Some("exe")
        );
    }

    #[test]
    fn no_host_executable_means_no_gui_shell_candidates() {
        assert!(
            shell_launch_candidates_for(None).is_empty(),
            "without a Host executable there is no GPUI sibling to launch"
        );
    }

    #[test]
    fn candidates_never_resolve_to_the_host_executable() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (host_name, _, _) = platform_names();
        let host = dir.path().join(host_name);
        fs::write(&host, b"").expect("write host placeholder");

        let candidates = shell_launch_candidates_for(Some(&host));
        assert_eq!(
            candidates,
            Vec::<ShellLaunchCandidate>::new(),
            "the Host entry must never be reused as its own GUI Shell"
        );
    }

    #[test]
    fn shell_exit_before_attach_is_a_startup_failure_and_attached_exit_shuts_down() {
        use ShellExitOutcome::{Exhausted, Ignore, Shutdown};

        // The only GUI Shell (GPUI) died before attaching -> startup failed.
        assert_eq!(shell_exit_outcome(false, 0), Exhausted);
        // A Shell that attached and then exited still shuts the Host down.
        assert_eq!(shell_exit_outcome(true, 0), Shutdown);
        assert_eq!(shell_exit_outcome(true, 1), Shutdown);
        // Another live Shell is attached: a dead child does not trigger a
        // shutdown.
        assert_eq!(shell_exit_outcome(false, 1), Ignore);
    }

    /// The old `YSHELL_TEST_INPROCESS_HOST=1` escape hatch (Slint-only in-process
    /// Host facade inside `gterm-ui`) was removed: the GPUI Shell is the only
    /// Host-spawned GUI child, and the legacy Slint binary is not part of the
    /// launch path. Keep it from silently coming back as an alternate
    /// environment-driven product path. Doc comments are allowed to mention
    /// the removed switch.
    #[test]
    fn inprocess_slint_debug_escape_hatch_stays_removed() {
        // Built from pieces so this guard's own source never contains the
        // contiguous removed switch name it is looking for.
        const REMOVED_SWITCH: &str = concat!("YSHELL_TEST_INPROCESS", "_HOST");

        fn scan(dir: &Path, hits: &mut Vec<String>) {
            let Ok(entries) = fs::read_dir(dir) else {
                return;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    scan(&path, hits);
                } else if path.extension().is_some_and(|extension| extension == "rs") {
                    let source = fs::read_to_string(&path).unwrap_or_default();
                    for (index, line) in source.lines().enumerate() {
                        let trimmed = line.trim_start();
                        if trimmed.starts_with("//") {
                            continue;
                        }
                        if line.contains(REMOVED_SWITCH) {
                            hits.push(format!("{}:{}", path.display(), index + 1));
                        }
                    }
                }
            }
        }
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut hits = Vec::new();
        scan(&src, &mut hits);
        assert!(
            hits.is_empty(),
            "{REMOVED_SWITCH} must not be read by product code anymore: {hits:?}"
        );
    }
}

/// Connect a Shell client to the ensured Host.
pub fn connect_shell_client(config_dir: &Path) -> AppResult<HostShellClient> {
    let _ = ensure_host_process(config_dir)?;
    HostShellClient::connect(config_dir)
}

/// Which GUI Shell implementation a launch candidate is.
///
/// The current release launches only GPUI. The legacy Slint `gterm-ui` binary
/// is still buildable for development, but it is never a launch candidate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShellKind {
    /// GPUI Shell: the only GUI Shell `gterm` launches.
    Gpui,
}

impl ShellKind {
    /// Base file name (without the platform executable extension).
    #[must_use]
    pub const fn exe_base_name(self) -> &'static str {
        match self {
            Self::Gpui => "gterm-ui-gpui",
        }
    }
}

/// One resolved GUI Shell executable and its launch priority.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShellLaunchCandidate {
    pub kind: ShellKind,
    pub exe: PathBuf,
}

/// What the Host should do after a spawned Shell process exits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShellExitOutcome {
    /// A Shell attached at some point (or is attached now): the GUI is gone, so
    /// shut the Host down (existing behaviour).
    Shutdown,
    /// The GUI Shell exited before attaching: startup failed.
    Exhausted,
    /// Another Shell is still attached; this child was not the active GUI.
    Ignore,
}

/// Decide how to react to a Shell exit. Pure so the GPUI-only launch policy is
/// unit testable without spawning processes.
#[must_use]
pub fn shell_exit_outcome(ever_attached: bool, attached_now: usize) -> ShellExitOutcome {
    if ever_attached {
        ShellExitOutcome::Shutdown
    } else if attached_now > 0 {
        ShellExitOutcome::Ignore
    } else {
        ShellExitOutcome::Exhausted
    }
}

fn sibling_exe(current: &Path, base: &str) -> PathBuf {
    let file_name = match current.extension() {
        Some(extension) => format!("{base}.{}", extension.to_string_lossy()),
        None => base.to_owned(),
    };
    match current.parent() {
        Some(dir) => dir.join(&file_name),
        None => PathBuf::from(file_name),
    }
}

/// Resolve the GUI Shell launch candidates for a Host executable.
///
/// The only candidate is the `gterm-ui-gpui` sibling next to the Host entry.
/// There is deliberately no fallback to the current Host executable (that
/// would re-enter the Host instead of showing a window) and no fallback to the
/// legacy Slint `gterm-ui` binary. A missing GPUI sibling yields an empty list,
/// which the Host reports as a clear startup error.
#[must_use]
pub fn shell_launch_candidates_for(current_exe: Option<&Path>) -> Vec<ShellLaunchCandidate> {
    let mut candidates = Vec::new();
    if let Some(current) = current_exe {
        let gpui = sibling_exe(current, ShellKind::Gpui.exe_base_name());
        if gpui.is_file() {
            candidates.push(ShellLaunchCandidate {
                kind: ShellKind::Gpui,
                exe: gpui,
            });
        }
    }
    candidates
}

/// Candidates for this Host process (GPUI only).
#[must_use]
pub fn shell_launch_candidates() -> Vec<ShellLaunchCandidate> {
    shell_launch_candidates_for(std::env::current_exe().ok().as_deref())
}

/// Spawn the GPUI GUI Shell candidate with the attach protocol.
///
/// The GPUI Shell is a Host-spawned child and receives
/// `--config-dir <dir> --attach`; stderr is appended to `shell-stderr.log`.
pub fn spawn_shell_candidate(
    config_dir: &Path,
    candidate: &ShellLaunchCandidate,
) -> AppResult<std::process::Child> {
    spawn_shell_exe(config_dir, &candidate.exe)
}

fn spawn_shell_exe(config_dir: &Path, exe: &Path) -> AppResult<std::process::Child> {
    // Never fall back to the Host entry for the Shell role: that would run the
    // GUI inside the Host process. Dev builds must build the role binaries
    // (`cargo xtask build`) or ship them next to the entry.
    if std::env::current_exe()
        .ok()
        .is_some_and(|current| current == exe)
    {
        let name = exe
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| "gterm-ui-gpui".to_owned());
        return Err(AppError::new(format!(
            "GUI Shell binary `{name}` is missing next to the Host entry; \
             build the workspace binaries (`cargo xtask build`) or reinstall"
        )));
    }
    let stderr = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(config_dir.join("shell-stderr.log"))
        .map(Stdio::from)
        .unwrap_or_else(|_| Stdio::null());
    let mut cmd = Command::new(exe);
    cmd.arg("--config-dir")
        .arg(config_dir)
        .arg("--attach")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(stderr);
    super::spawn::configure_child_spawn(&mut cmd);
    cmd.spawn().map_err(|error| {
        AppError::new(format!(
            "failed to spawn GUI Shell process at {}: {error}",
            exe.display()
        ))
    })
}

/// Attach-only Shell client: used by a Host-spawned Shell. It never starts a
/// Host by itself; a missing bridge is an error (the Host will reap this child).
pub fn connect_shell_client_attached(config_dir: &Path) -> AppResult<HostShellClient> {
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        match HostShellClient::connect(config_dir) {
            Ok(client) => return Ok(client),
            Err(error) => {
                if Instant::now() >= deadline {
                    return Err(AppError::new(format!(
                        "cannot attach the Shell to the Host ({error}); is the Host running?"
                    )));
                }
                thread::sleep(Duration::from_millis(50));
            }
        }
    }
}
