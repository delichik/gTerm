//! Real SSH + SFTP test fixture managed from `tools/tests/ssh-sftp-fixture`.
//!
//! This is **test / CI infrastructure only**. The Go server in
//! `tools/tests/ssh-sftp-fixture` is a real SSH server (`golang.org/x/crypto/ssh`)
//! with a real SFTP v3 subsystem (`github.com/pkg/sftp`), rooted in a scratch
//! directory under `target/fixture/runtime`. It is never linked into, spawned
//! by, or shipped with the product, and `cargo xtask dist` never includes it.
//!
//! The harness:
//! * builds the Go binary from the vendored sources (`-mod=vendor`, no module
//!   downloads), into `target/fixture/bin`;
//! * seeds a disposable runtime tree (remote root + local pane directory +
//!   copies of the test-only keys) under `target/fixture/runtime` (gitignored);
//! * starts the server on `127.0.0.1:0` and reads the OS-picked port from the
//!   fixture's port file, then writes a matching `known_hosts.toml` for manual
//!   app runs;
//! * either runs the fixture's built-in real SSH+SFTP self-test and stops the
//!   server (`--selftest`, the default), or serves until Ctrl+C (`--serve`).
//!
//! Boundary: the fixture shell is a deterministic stand-in (the same fixture
//! used for the GPUI SFTP E2E), not an OS PTY. The repo-level live tests that
//! expect a full POSIX shell (`cargo xtask test --live`) still target a real
//! sshd (see `scripts/test-ssh/`); this harness does not replace them.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{bail, Context as _, Result};

use crate::context::{self, Context};

pub struct FixtureOptions {
    /// Run the fixture's built-in SSH + SFTP self-test (default action).
    pub selftest: bool,
    /// Start the fixture and keep it running until Ctrl+C.
    pub serve: bool,
    /// Reuse an already-built fixture binary instead of invoking Go.
    pub no_build: bool,
    /// Fixed loopback port; default `0` lets the OS pick a free port.
    pub port: Option<u16>,
}

struct FixturePaths {
    source: PathBuf,
    bin: PathBuf,
    base: PathBuf,
    root: PathBuf,
    localdir: PathBuf,
    keys: PathBuf,
    logs: PathBuf,
    out: PathBuf,
    config: PathBuf,
}

impl FixturePaths {
    fn new(ctx: &Context) -> Self {
        let target = ctx.target_dir().join("fixture");
        let base = target.join("runtime");
        Self {
            source: ctx
                .root
                .join("tools")
                .join("tests")
                .join("ssh-sftp-fixture"),
            bin: target.join("bin").join(if cfg!(windows) {
                "ssh-sftp-fixture.exe"
            } else {
                "ssh-sftp-fixture"
            }),
            root: base.join("root"),
            localdir: base.join("localdir"),
            keys: base.join("keys"),
            logs: base.join("logs"),
            out: base.join("out"),
            config: base.join("config"),
            base,
        }
    }
}

/// Initial remote tree served as `/` by the fixture. The first two files are
/// also required by the fixture's own self-test (`/welcome.txt` content and
/// `/data/readme.txt` readability).
const REMOTE_FILES: &[(&str, &str)] = &[
    (
        "welcome.txt",
        "Welcome to the yshell GPUI E2E SFTP fixture.\n\
         This file is served by a real Go SSH+SFTP server (pkg/sftp v1.13.13).\n",
    ),
    (
        "data/readme.txt",
        "data/readme.txt from the SFTP fixture.\n\
         Used to check remote directory navigation and download.\n",
    ),
    ("data/notes.txt", "fixture notes\n"),
    ("data/sub/nested.txt", "nested file under /data/sub\n"),
    ("中文目录/说明.txt", "中文目录中的中文文件\n"),
    ("delete-me.txt", "delete me through the SFTP panel\n"),
];

/// Initial local pane tree (`localdir/`) for manual E2E runs.
const LOCAL_FILES: &[(&str, &str)] = &[
    ("docs/local-doc.txt", "local docs dir\n"),
    ("upload-from-local.txt", "hello from local fixture upload\n"),
    ("中文本地上传.txt", "本地上传文件内容\n"),
];

const LARGE_FILE_BYTES: usize = 8 * 1024 * 1024;

/// Build the Go fixture binary from the vendored module tree.
fn build(paths: &FixturePaths) -> Result<()> {
    if !paths.source.join("go.mod").is_file() {
        bail!(
            "fixture source is missing at {} (expected tools/tests/ssh-sftp-fixture)",
            paths.source.display()
        );
    }
    let go = go_tool()?;
    if let Some(parent) = paths.bin.parent() {
        fs::create_dir_all(parent)
            .with_context(|| format!("failed to create {}", parent.display()))?;
    }
    let mut command = Command::new(&go);
    command.current_dir(&paths.source);
    command.args(["build", "-mod=vendor", "-trimpath", "-o"]);
    command.arg(&paths.bin);
    command.arg(".");
    // The module's dependencies are vendored, so the build is fully offline:
    // never consult the module proxy or checksum database.
    command.env("CGO_ENABLED", "0");
    command.env("GOFLAGS", "-mod=vendor");
    command.env("GOPROXY", "off");
    command.env("GOSUMDB", "off");
    context::run(command)
}

/// Locate a Go toolchain: `YSHELL_GO`, then `go` on PATH, then the local SDK.
///
/// Shared with `cargo xtask doctor` so the diagnostics agree with what
/// `cargo xtask fixture` actually uses.
pub(crate) fn go_tool() -> Result<PathBuf> {
    if let Some(explicit) = env::var_os("YSHELL_GO").filter(|value| !value.is_empty()) {
        let path = PathBuf::from(explicit);
        if path.is_file() {
            return Ok(path);
        }
        bail!(
            "YSHELL_GO points to {}, which is not a file",
            path.display()
        );
    }
    if let Some(found) = context::which("go") {
        return Ok(found);
    }
    #[cfg(windows)]
    {
        let sdk = PathBuf::from(r"D:\SDK\go\bin\go.exe");
        if sdk.is_file() {
            return Ok(sdk);
        }
    }
    bail!(
        "Go toolchain not found: install Go >= 1.26 (`go` on PATH), or set YSHELL_GO. \
         The fixture vendor tree means no module downloads are needed, only the Go compiler"
    )
}

fn write_seed_file(base: &Path, relative: &str, contents: &str) -> Result<()> {
    let path = base.join(relative);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .with_context(|| format!("failed to create {}", parent.display()))?;
    }
    fs::write(&path, contents).with_context(|| format!("failed to write {}", path.display()))
}

fn large_blob() -> Vec<u8> {
    (0..LARGE_FILE_BYTES)
        .map(|index| (index % 251) as u8)
        .collect()
}

/// Reset the scratch remote root + local pane directory and seed the fixture
/// tree. Everything lives under `target/fixture/runtime` (gitignored).
fn seed(paths: &FixturePaths) -> Result<()> {
    for dir in [&paths.root, &paths.localdir] {
        if dir.exists() {
            fs::remove_dir_all(dir)
                .with_context(|| format!("failed to clean {}", dir.display()))?;
        }
        fs::create_dir_all(dir).with_context(|| format!("failed to create {}", dir.display()))?;
    }
    for (relative, contents) in REMOTE_FILES {
        write_seed_file(&paths.root, relative, contents)?;
    }
    for (relative, contents) in LOCAL_FILES {
        write_seed_file(&paths.localdir, relative, contents)?;
    }
    for directory in ["upload", "downloads"] {
        fs::create_dir_all(paths.root.join(directory))
            .with_context(|| format!("failed to create remote {directory} dir"))?;
    }
    let blob = large_blob();
    fs::write(paths.root.join("downloads").join("big-download.bin"), &blob)
        .context("failed to write remote big-download.bin")?;
    fs::write(paths.localdir.join("big-upload.bin"), &blob)
        .context("failed to write local big-upload.bin")?;

    // Copies of the committed, test-only fixture keys (never real credentials;
    // see tools/tests/ssh-sftp-fixture/README.md).
    fs::create_dir_all(&paths.keys)
        .with_context(|| format!("failed to create {}", paths.keys.display()))?;
    for name in [
        "gpui_e2e_service",
        "gpui_e2e_service.pub",
        "gpui_e2e_access",
        "gpui_e2e_access.pub",
    ] {
        let from = paths.source.join("keys").join(name);
        let to = paths.keys.join(name);
        fs::copy(&from, &to)
            .with_context(|| format!("failed to copy fixture key {}", from.display()))?;
    }
    for directory in [&paths.logs, &paths.out, &paths.config] {
        fs::create_dir_all(directory)
            .with_context(|| format!("failed to create {}", directory.display()))?;
    }
    Ok(())
}

struct RunningFixture {
    child: Child,
    port: u16,
    fingerprint_line: String,
}

impl RunningFixture {
    /// Stop the server if it is still alive. Safe to call more than once.
    fn stop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for RunningFixture {
    fn drop(&mut self) {
        self.stop();
    }
}

fn start_server(paths: &FixturePaths, requested_port: u16) -> Result<RunningFixture> {
    let port_file = paths.out.join("port.txt");
    let fingerprint_file = paths.out.join("fingerprint.txt");
    let _ = fs::remove_file(&port_file);
    let _ = fs::remove_file(&fingerprint_file);

    let stdout = fs::File::create(paths.logs.join("server-stdout.log"))
        .context("failed to create fixture stdout log")?;
    let stderr = fs::File::create(paths.logs.join("server-stderr.log"))
        .context("failed to create fixture stderr log")?;
    let authorized_keys = format!(
        "{},{}",
        paths.keys.join("gpui_e2e_access.pub").display(),
        paths.keys.join("gpui_e2e_service.pub").display()
    );

    let mut command = Command::new(&paths.bin);
    command
        .arg("-root")
        .arg(&paths.root)
        .arg("-listen")
        .arg(format!("127.0.0.1:{requested_port}"))
        .arg("-user")
        .arg("gpui-test")
        .arg("-password")
        .arg("hunter2")
        .arg("-host-key")
        .arg(paths.keys.join("gpui_e2e_service"))
        .arg("-authorized-keys")
        .arg(authorized_keys)
        .arg("-log")
        .arg(paths.logs.join("server.log"))
        .arg("-port-file")
        .arg(&port_file)
        .arg("-pid-file")
        .arg(paths.out.join("server.pid"))
        .arg("-fingerprint-file")
        .arg(&fingerprint_file)
        .stdin(Stdio::null())
        .stdout(Stdio::from(stdout))
        .stderr(Stdio::from(stderr));
    println!("==> {}", context::command_line(&command));
    let mut child = command
        .spawn()
        .with_context(|| format!("failed to start fixture binary {}", paths.bin.display()))?;

    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        if let Ok(text) = fs::read_to_string(&port_file) {
            if let Ok(port) = text.trim().parse::<u16>() {
                if port > 0 {
                    let fingerprint_line = fs::read_to_string(&fingerprint_file)
                        .unwrap_or_default()
                        .trim()
                        .to_owned();
                    return Ok(RunningFixture {
                        child,
                        port,
                        fingerprint_line,
                    });
                }
            }
        }
        if let Ok(Some(status)) = child.try_wait() {
            let stderr =
                fs::read_to_string(paths.logs.join("server-stderr.log")).unwrap_or_default();
            bail!(
                "fixture exited before reporting its port ({status}); stderr: {}",
                stderr.trim()
            );
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            bail!(
                "timed out waiting for the fixture port file at {}",
                port_file.display()
            );
        }
        thread::sleep(Duration::from_millis(50));
    }
}

/// Write a matching `known_hosts.toml` (and a minimal `config.toml` when the
/// scratch config dir has none yet) so the real app can connect to the fixture
/// with `gpui-test@127.0.0.1:<port>` and password `hunter2`.
fn write_client_config(paths: &FixturePaths, running: &RunningFixture) -> Result<()> {
    fs::create_dir_all(paths.config.join("sessions"))
        .with_context(|| format!("failed to create {}", paths.config.display()))?;
    if let Some((algorithm, fingerprint)) = running.fingerprint_line.split_once(' ') {
        let known_hosts = format!(
            "[entries]\n\"127.0.0.1:{port}\" = {{ algorithm = \"{algorithm}\", fingerprint = \"{fingerprint}\" }}\n",
            port = running.port
        );
        fs::write(paths.config.join("known_hosts.toml"), known_hosts)
            .context("failed to write fixture known_hosts.toml")?;
    } else {
        eprintln!(
            "warning: fixture did not report a host key fingerprint; known_hosts.toml was not written"
        );
    }
    let config_path = paths.config.join("config.toml");
    if !config_path.is_file() {
        let local = paths.localdir.display().to_string().replace('\\', "/");
        let config = format!("schema_version = 2\n\n[ui]\nlocal_directory = \"{local}\"\n");
        fs::write(&config_path, config).context("failed to write fixture config.toml")?;
    }
    Ok(())
}

fn run_selftest(paths: &FixturePaths, port: u16) -> Result<()> {
    let mut command = Command::new(&paths.bin);
    command
        .arg("-selftest")
        .arg("-selftest-addr")
        .arg(format!("127.0.0.1:{port}"))
        .arg("-user")
        .arg("gpui-test")
        .arg("-password")
        .arg("hunter2")
        .arg("-root")
        .arg(&paths.root)
        .arg("-selftest-key")
        .arg(paths.keys.join("gpui_e2e_access"));
    context::run(command)
}

/// `cargo xtask fixture`: build, seed, start (OS-picked port) and either run
/// the fixture's real SSH+SFTP self-test or serve until Ctrl+C.
pub fn run(ctx: &Context, options: &FixtureOptions) -> Result<()> {
    if options.serve && options.selftest {
        bail!("`--serve` and `--selftest` are mutually exclusive");
    }
    let paths = FixturePaths::new(ctx);
    if options.no_build {
        if !paths.bin.is_file() {
            bail!(
                "fixture binary is missing at {}; run `cargo xtask fixture` without `--no-build` first",
                paths.bin.display()
            );
        }
    } else {
        build(&paths)?;
    }
    seed(&paths)?;
    let mut running = start_server(&paths, options.port.unwrap_or(0))?;
    write_client_config(&paths, &running)?;

    let port = running.port;
    println!();
    println!("==> real SSH+SFTP fixture ready on 127.0.0.1:{port} (test-only, never shipped)");
    println!("    account  : gpui-test@127.0.0.1:{port}  password: hunter2  (or key keys/gpui_e2e_access)");
    println!("    config   : {}", paths.config.display());
    println!("    remote   : {}  (served as /)", paths.root.display());
    println!("    localdir : {}", paths.localdir.display());
    println!("    logs     : {}", paths.logs.join("server.log").display());
    println!("    runtime  : {}", paths.base.display());

    if options.serve {
        println!("    serving until Ctrl+C; the server stops with the same interrupt");
        let status = running
            .child
            .wait()
            .context("failed to wait for the fixture server")?;
        running.stop();
        if !status.success() {
            bail!("fixture server exited with {status}");
        }
        println!("==> fixture stopped");
        return Ok(());
    }

    let result = run_selftest(&paths, port);
    running.stop();
    match result {
        Ok(()) => {
            println!("==> fixture self-test passed (password + public-key auth, fixture shell, real pkg/sftp v3 subsystem on 127.0.0.1:{port})");
            Ok(())
        }
        Err(error) => {
            let stderr =
                fs::read_to_string(paths.logs.join("server-stderr.log")).unwrap_or_default();
            let server_log = paths.logs.join("server.log");
            eprintln!("==> fixture self-test failed: {error:#}");
            if !stderr.trim().is_empty() {
                eprintln!("--- fixture stderr ---\n{}", stderr.trim());
            }
            eprintln!("--- fixture operation log: {} ---", server_log.display());
            Err(error)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixture_source_is_committed_with_vendored_modules_and_test_keys() {
        let ctx = Context::discover().expect("context");
        let paths = FixturePaths::new(&ctx);
        for relative in [
            "main.go",
            "go.mod",
            "go.sum",
            "README.md",
            "vendor/golang.org/x/crypto/ssh",
            "vendor/github.com/pkg/sftp",
            "keys/gpui_e2e_service",
            "keys/gpui_e2e_service.pub",
            "keys/gpui_e2e_access",
            "keys/gpui_e2e_access.pub",
        ] {
            assert!(
                paths.source.join(relative).exists(),
                "fixture repository source is missing {relative} under {}",
                paths.source.display()
            );
        }
        assert!(
            paths
                .source
                .starts_with(ctx.root.join("tools").join("tests")),
            "the fixture belongs under tools/tests, not in the product crates"
        );
    }

    #[test]
    fn fixture_runtime_lives_under_target_and_never_in_git_or_the_source_tree() {
        let ctx = Context::discover().expect("context");
        let paths = FixturePaths::new(&ctx);
        assert!(
            paths.base.starts_with(ctx.target_dir()),
            "fixture runtime must live under the gitignored target/ directory: {}",
            paths.base.display()
        );
        assert_eq!(paths.base, ctx.target_dir().join("fixture").join("runtime"));
        assert!(
            !paths.base.starts_with(&paths.source),
            "runtime data must never be written into the committed fixture source"
        );
        assert!(paths.bin.starts_with(ctx.target_dir()));
        assert!(
            paths
                .bin
                .file_name()
                .is_some_and(|name| name.to_string_lossy().starts_with("ssh-sftp-fixture")),
            "unexpected fixture binary name: {}",
            paths.bin.display()
        );
    }
}
