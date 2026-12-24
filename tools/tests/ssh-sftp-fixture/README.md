# Real SSH + SFTP test fixture

Test / CI infrastructure **only**. Nothing here is linked into, spawned by, or
shipped with yshell: the product, `cargo xtask build`, and `cargo xtask dist`
never touch this tree. The only consumer is `cargo xtask fixture`.

This is a small local SSH server speaking real SSH (`golang.org/x/crypto/ssh`)
with a real SFTP v3 subsystem (`github.com/pkg/sftp` `RequestServer`) rooted in
a scratch OS directory. It was extracted from the Phase 11 GPUI SFTP E2E
fixture so the real-server tests are reproducible from the repository instead
of living only under `%TEMP%`.

## Layout

| Path | Purpose |
|---|---|
| `main.go` | Fixture server **and** its built-in self-test client (`-selftest`) |
| `go.mod`, `go.sum` | Module definition (Go `1.26.0`; local build tested with Go 1.26.10) |
| `vendor/` | Vendored Go dependencies: `golang.org/x/crypto/ssh`, `github.com/pkg/sftp`, `github.com/kr/fs`, `golang.org/x/sys`. **Builds offline; no module downloads.** |
| `keys/` | **Test-only** fixture key pair copies: service host key (`gpui_e2e_service[.pub]`) and client key (`gpui_e2e_access[.pub]`). Fingerprint of the host key: `SHA256:HwKtzq78MLi+9cFo8PGPuqlZlxIMOrUmIS+4GVzRqVA`. Never reuse these for anything real and never treat them as credentials. |

Runtime data never lives in this directory. `cargo xtask fixture` writes it to
`target/fixture/` (already covered by `/target/` in `.gitignore`):

| Runtime path | Purpose |
|---|---|
| `target/fixture/bin/ssh-sftp-fixture[.exe]` | Built binary |
| `target/fixture/runtime/root/` | Remote tree served as SFTP `/` (reset on every run) |
| `target/fixture/runtime/localdir/` | Local pane directory for manual GPUI runs (reset on every run) |
| `target/fixture/runtime/keys/` | Copies of the test-only keys |
| `target/fixture/runtime/out/` | `port.txt`, `server.pid`, `fingerprint.txt` |
| `target/fixture/runtime/logs/` | `server.log` (JSON-lines operation log), stdout/stderr logs |
| `target/fixture/runtime/config/` | Scratch app config dir: `known_hosts.toml` pinned to the picked port + minimal `config.toml` with `local_directory = localdir` |

## Requirements

- **Go >= 1.26** (the `go.mod` directive). Discovery order: `YSHELL_GO`, then
  `go` on `PATH`, then `D:\SDK\go\bin\go.exe` on Windows. Nothing is downloaded:
  dependencies come from the committed `vendor/` tree and the harness forces
  `-mod=vendor`, `GOPROXY=off`, `GOSUMDB=off`, `CGO_ENABLED=0`.
- **Rust toolchain** to build and run `cargo xtask` (the harness is part of
  xtask, like every other repository task). `cargo xtask doctor` prints whether
  `go` is found.
- **No Docker** is needed for this fixture. `scripts/test-ssh/` remains the
  separate dockerised sshd harness for the full POSIX-shell/app live smoke
  tests (`cargo xtask test --live`); this fixture's shell is deterministic, not
  an OS PTY, so it does not replace that.

## Commands

```powershell
# Build, seed, listen on an OS-picked loopback port, run the built-in real
# SSH + SFTP self-test, then stop the server. Default action; used by CI.
cargo xtask fixture --selftest

# Build, seed, serve until Ctrl+C. Prints the account and the scratch config
# dir; the fixture server shares the interrupt and stops with the harness.
cargo xtask fixture --serve

# Reuse an existing target/fixture/bin binary (no Go needed); optional fixed port.
cargo xtask fixture --no-build --port 57501
```

The OS picks the port by default (`-listen 127.0.0.1:0`; the server writes the
actual port to `out/port.txt` and the harness reads it), so no port is
hard-coded and parallel runs do not collide.

For a manual real-app run against a served fixture:

```powershell
cargo xtask fixture --serve
# in another terminal, e.g. the Host entry with the printed config dir:
target\debug\gterm.exe --config-dir target\fixture\runtime\config
```

- account: `gpui-test@127.0.0.1:<port>`; password `hunter2`; or public key
  `target/fixture/runtime/keys/gpui_e2e_access`
- `known_hosts.toml` in the scratch config dir is pinned to the picked port and
  the embedded host key, so the Host can connect without a trust prompt.
- The remote tree seeded as `/`: `welcome.txt`, `delete-me.txt`, `data/readme.txt`,
  `data/notes.txt`, `data/sub/nested.txt`, `downloads/big-download.bin` (8 MiB),
  empty `upload/`, `中文目录/说明.txt`. Local pane: `docs/local-doc.txt`,
  `big-upload.bin` (8 MiB), `upload-from-local.txt`, `中文本地上传.txt`.

## What `--selftest` proves (real network, real client/server, no fakes)

The built-in Go client connects over loopback TCP to the running server and
checks:

- SSH password auth + fixture shell: prompt, echo, `hello`, `rows`/`cols`
  (`pty-req` dimensions), unknown command, `exit`;
- SSH public-key auth with `keys/gpui_e2e_access`;
- real SFTP v3 subsystem: `readdir /`, read `/welcome.txt`, `readdir /data`,
  read `/data/readme.txt`, upload (`WRITE|CREATE|TRUNC` + `WriteAt`, verified on
  disk under `runtime/root`), `mkdir` + `rename`, `chmod` (`SETSTAT`), `remove`
  + `rmdir`.

This is a fixture/protocol proof, not a product-level acceptance run. GPUI
SFTP-panel E2E against a running Host remains a separate manual/verifier step;
the app-level `live_native` tests need POSIX-shell command semantics and the
dockerised sshd (`scripts/test-ssh/`) or an external target, so they are not
run against this fixture's deterministic shell.

## CI

`.github/workflows/ci.yml` → job `fixture` (ubuntu-latest): sets up Go from
`go.mod` (`actions/setup-go@v5`), sets up the Rust toolchain, then runs
`cargo xtask fixture --selftest`. The `test` job in the same workflow runs the
full `cargo xtask test` suite on Windows (blocking) and prepares Ubuntu/macOS
(non-blocking `continue-on-error` until those hosted runs are verified).
`cargo xtask fixture` is also covered by the xtask unit tests for CLI parsing.
