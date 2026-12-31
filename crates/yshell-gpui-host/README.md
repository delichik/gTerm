# yshell-gpui-host

> 2026-12-30: the official UI binary is `gterm-ui`; the legacy Slint source has been removed. Historical references below to the Slint transport/role now describe only the Host IPC protocol.

Blocking, transport-only client for the **existing** Host Shell IPC (the same
loopback NDJSON protocol the Slint Shell speaks in
`crates/yshell-app/src/host/shell_ipc.rs`). It is the GPUI spike's replacement
for the transport half of `yshell_app::host::shell_ipc::HostShellClient`; the
Host process is not modified, no Slint/GPUI/async runtime is linked, and no
fake SSH/SFTP backend exists.

Dependencies: `serde`, `serde_json`, `yshell-terminal` (snapshot color/font
types). `Cargo.toml` has a trailing empty `[workspace]` table so the crate can
be built/tested standalone; remove that table if the crate is added to the
root workspace.

The consumer of this crate is the GPUI shell's single I/O worker,
`crates/yshell-gpui/src/host_worker.rs`; it implements the startup/tick/
shutdown policy described below and is covered by its own loopback tests
(`cargo test --manifest-path crates/yshell-gpui/Cargo.toml --bin gterm-ui
host_worker::tests`).

## What the GPUI lead must do to launch / attach

1. **Start the Host with the Shell role disabled.** In `--host` mode the
   existing Host publishes `{config_dir}/host-bridge.json` (`host`, `port`,
   `token`, `generation`) and does not auto-spawn the Slint Shell, so a GPUI
   shell can attach. This crate does **not** spawn a Host: the existing
   `ensure_host` / spawn helpers live in `yshell-app` and depend on Slint.
   Either have the GPUI entry point spawn `yshell-app --host` (or add a
   Host-only entry/role), or let the lead wire an equivalent ensure step. The
   bridge file appears only once the Host is listening; poll with
   `HostShellClient::connect_when_ready(config_dir, Duration::from_secs(15))`.
2. **Run all IPC on one I/O worker**, never on the GPUI UI thread. Every method
   except `shutdown`, `is_closed`, `take_open_window`, `config_dir` blocks:
   `attach` up to 10 s, `ui_call` up to 60 s, `host_tick` up to 5 s,
   projection/snapshot up to 15 s. Calls are serialized by an internal mutex
   and the Host handles requests serially, so one worker owning an
   `Arc<HostShellClient>` is the intended model. Pass results to the UI through
   a channel / foreground task. `shutdown()` is the exception: it never waits
   for the state lock, and it shuts down a cloned handle of the live socket so
   an in-flight `read()`/`write()` wakes at once and returns `Closed`.
3. **Startup sequence** (mirrors the Slint Shell in `remote_shell.rs`):
   `connect_when_ready(15 s)` → `attach(1)` → `ui_call_null` for
   `prepare_desktop_startup_projection`, `prepare_desktop_startup_workspace`,
   `request_master_password_unlock` → `ui_call_null("register_window", [0])`
   → `ui_call_null("focus_window", [0])` → `get_projection(0)` +
   `get_terminal_snapshot(0, false)` → `set_window_count(1)`. The count is
   published only after the first frame was requested, like Slint's
   `create_remote_window` → `publish_window_count`.
   The worker's connect wait is **cancellable**: it polls `connect` every 50 ms
   while watching its command channel, so a `Shutdown` during startup does not
   block the UI for 15 s (commands other than `Shutdown` are deferred, not
   dropped). `HostShellClient::connect_when_ready` remains for callers that do
   not need cancellation.
4. **Tick loop** (~16 ms, on the worker):
   - `host_tick()`; `take_open_window()` means the Host forwarded an
     `OpenWindow` notice (second `yshell` launch). The Host only notifies; it
     never creates windows.
   - if `tick.shutdown` break out and close.
   - refresh `get_projection(0)` + `get_terminal_snapshot(0, false)` when
     `tick.dirty`, after a failed refresh, after any UiCall (success or
     failure), and after a recovered tick failure (even if `dirty` is false) —
     the same "always re-project after a call / reconnect" behaviour as Slint.
   - send `heartbeat(window_count)` on the first successful tick and then
     roughly every 2 s (Slint cadence; the Host's stale-shell pruner is 45 s).
     `set_window_count`/`heartbeat` are one-way: a successful write can still
     precede a Host close, so the next request discovers it and reconnects.
   - **Host restart vs. same-Host reconnect**: after any successful tick compare
     `client.attached_host()` (`Attached { generation, host_pid }`) with the
     value from startup. A changed generation/host pid means a **restarted
     Host**: run the window bootstrap (`prepare_*`,
     `request_master_password_unlock`, `register_window [0]`, `focus_window
     [0]`) *before* the refresh, then re-publish `set_window_count(1)`. This is
     detected even when the reconnect happened inside one successful
     `host_tick` (no worker-level failure at all). A reconnect that reports the
     same Host process only refreshes (Slint's `was_failing` parity, no
     bootstrap). A failed bootstrap is reported and retried on the next tick.
5. **Shutdown (bounded, idempotent)**: graceful exit is
   `stop_all_session_logging` → `set_window_count(0)` → `detach()` →
   `shutdown()` (Slint's `shutdown_shell`). `HostWorker::shutdown(&self)` sends
   `HostCommand::Shutdown` and gives the worker up to 1 s to finish that
   sequence (an idle worker only needs ≤ one 16 ms tick). If a slow UI call has
   not finished by then, the worker's `Arc<HostShellClient>` is `shutdown()`ed:
   the blocked read wakes immediately and the worker exits within a few ms
   without a detach — the Host auto-detaches on EOF, so nothing is leaked. A
   dial already in flight cannot be interrupted (~2 s for a refused loopback
   connect on Windows) and gets a further 2.6 s; if it still has not exited the
   join handle is dropped so the UI thread returns anyway (the thread exits as
   soon as the dial returns). Repeat calls and `Drop` are no-ops. This replaces
   the old unbounded `join()` that could freeze the UI thread for up to a 60 s
   `ui_call` timeout (or the 15 s connect wait).
   After 3 consecutive `host_tick` failures (each after the client's own
   one-retry reconnect), call `shutdown()` only and exit: the Host is the single
   owner, so do not redial, `detach`, or make further UiCalls while tearing down.
   `shutdown()` is non-blocking and safe from the UI thread; `detach` sends
   `Detach` best-effort and closes locally. Once the Host has no attached Shell
   it shuts down, so do not recreate a window after `shutdown`.

### Single-window boundary of the current GPUI worker

The GPUI spike owns only window `0`; it cannot open the second OS window that
`OpenWindow` asks for. The worker therefore does **not** call `allocate_window`,
does not register/query another window id, keeps the Host's `window_count` at
`1` (re-publishing `set_window_count(1)` when the notice arrives), and reports
the limitation to the UI as a `HostEvent::Error` status line. Full multi-window
support requires the GPUI window manager; until then a second `yshell` launch
does not produce a second window.

## Parity notes vs. the Slint Shell (`remote_shell.rs`)

- **Protocol**: unchanged. `token\nshell\n` handshake, `Attach{pid,
  window_count}` → `Attached{generation, host_pid}`, `UiCall{id, method, args}`
  → `UiCallResult`, `HostTick{id}` → `HostTickResult{dirty, window_count,
  shutdown}`, `GetProjection`, `GetTerminalSnapshot`, one-way
  `SetWindowCount` / `Heartbeat` / `Detach`; `OpenWindow` is an async notice
  that may precede any reply (the client skips it during `Attach`/requests and
  exposes `take_open_window()`).
- **Errors**: Host error replies (`Err{message}`, `host tick timed out`,
  `get projection timed out`, `get snapshot timed out`) carry **no request
  id**. They map to `HostClientError::Remote` immediately (no retry) and keep
  the connection. A mismatched reply id is `Protocol` and keeps the
  connection. Read/write failures, decode failures, and timeouts are
  reconnected + re-attached **once**, using the last `window_count` from
  `attach` / `set_window_count` / `heartbeat`.
- **Tick failure policy belongs to the caller** (as in the Slint shell): the
  Slint shell warns on the first tick failure and after 3 consecutive failures
  calls `shutdown()` and exits, because the Host is the sole owner. This crate
  only returns errors; the GPUI worker implements that counter/policy (and
  mirrors Slint's refresh-after-recovery behaviour) in `host_worker.rs`.
- **Timeouts differ from Host-side waits** and are intentional: client
  `ui_call` 60 s (Host waits 120 s), `host_tick` 5 s (Host waits 30 s),
  queries 15 s, attach 10 s. Override with `connect_with_timeouts`.
- **Reconnect to a restarted Host — a deliberate GPUI improvement over Slint.**
  `start_shell_timer` only sets `was_failing` and refreshes on a successful
  tick; it never re-runs `prepare_*` / `register_window` / `focus_window`.
  That is fine for a reconnect to the *same* Host process (state is still
  there) and the worker keeps that behaviour. It is **not** fine after a Host
  restart: the fresh Host's runtime is empty. Measured with the real
  `target/debug/gterm.exe --host` (`examples/host_restart_probe.rs baseline`):
  after kill + restart the re-attached Shell's `get_projection(0)` returns
  `tabs=0 active_tab_id=""`, `get_terminal_snapshot(0)` is `None` and
  `host_tick` still reports `window_count=1, shutdown=false`; after re-running
  the five bootstrap calls `get_projection(0)` returns `tabs=1` and the next
  tick is `dirty=true`. The worker therefore re-bootstraps only when
  `attached_host()` changed. Every bootstrap call is idempotent on a live Host
  (`prepare_desktop_startup_workspace` only adds a New Tab when there is none;
  `request_master_password_unlock` only opens the prompt while locked;
  `register_window` is `windows.entry(id).or_default()`; `focus_window` only
  focuses a registered window), and a real-Host test covers the restart path.
- **Reconnect attachment identity — also a GPUI fix the Slint client lacks.**
  The Host's `handle_shell_stream` records `attached_pid` per connection and
  pushes `ShellJob::Detach { pid }` whenever that connection ends; the Host's
  `ShellRegistry` is keyed by that pid. If a connection is abandoned after a
  client timeout and the client re-attaches while the Host is still alive and
  serving the old connection, the old handler's teardown lands **after** the
  new `Attach`. Reusing the OS pid (Slint, and this crate before Phase 2) makes
  that stale `Detach` remove the replacement attachment: the registry empties
  (`shell_count == 0`, `total_windows == 0`), the Host dispatches
  `SetWindowCount { count: 0 }`, runs `begin_shutdown` (removes
  `host-bridge.json`) and exits. The client now gives every redial its own
  attachment identity (the first connection still uses the OS pid, so the
  normal wire shape is unchanged); `Heartbeat` and `Detach` name the current
  attachment. `Attach { pid }` is documented here as the Host's *attachment
  identity*, not a liveness probe: the Host uses it only as the registry key.
  Tested by `tests/reattach_race.rs` and against the real Host: with a 1 ms
  `host_tick` timeout while the Host supervisor loop is busy (six helper
  connections each running `save_settings_all`, ~10 ms each), the old client
  ended with the bridge file gone and the Host exiting (2/2 runs); after the
  fix the reconnect tick returns `window_count=1, shutdown=false` (~39–40 ms),
  follow-up ticks stay OK, `get_projection(0)` still shows `tabs=1` with the
  same active tab, and the Host only exits 0 after the normal teardown (2/2
  runs). A Host-side fix (per-connection id or "detach only the connection's
  own attachment" in `serve_shell`) would be the cleaner long-term solution;
  until then the identity derivation lives entirely in this crate.
- **Shutdown blocking**: Slint's `shutdown_shell` runs its three synchronous
  IPC calls on the UI thread and can block for the reply timeout(s). The GPUI
  worker keeps those calls on the I/O thread and `HostWorker::shutdown` bounds
  the UI-thread wait (see item 5 above), so a stuck `ui_call` cannot freeze
  window close for 60 s.
- **Returned data**: `get_projection` returns raw JSON (owned by Host runtime);
  `window_terminal_appearance` / `get_terminal_snapshot` are typed
  (`WireTerminalAppearance`, `WireTerminalSnapshot`); `ui_call_bool` returns
  `false` for non-bool values like `call_bool`. `WireTerminalSnapshot` accepts
  both semantic and legacy `[r,g,b]` colors and validates `columns * rows ==
  cells.len()` via `validate_dimensions()`.

## Tests

`tests/local_socket.rs` runs a loopback TCP fixture that decodes real
`ShellToHost` lines and writes `HostToShell` NDJSON, with no fake backend. It
covers: handshake + full request sequence + one-way messages + detach;
open-window interleaving; reconnect + re-attach after dropped request; remote
errors / mismatched id / decode failure / timeout; bad token; missing bridge
file; `connect_when_ready`; non-blocking `shutdown()` that interrupts a blocked
request promptly (5 s tick timeout, wakes in ms, no redial); attachment
identity per redial (OS pid first, distinct non-OS-pid identities afterwards;
heartbeat/detach use the current one); `attached_host()` across attach /
same-process reconnect / restarted-Host reconnect / shutdown.

`tests/reattach_race.rs` is a stateful loopback fixture that models the Host's
pid-keyed `ShellRegistry`, a delayed first `host_tick`, the abandoned
connection's teardown running after the new `Attach`, and Host shutdown when
the registry empties. It asserts the replacement attachment survives and that
the normal `detach` still removes it and flags Host shutdown.

The fixture's temp directory name includes a monotonic counter, so tests that
start fixtures in the same clock tick cannot collide and delete each other's
bridge directory (this was a real flake on Windows before the fix).

`examples/host_restart_probe.rs` is a manual real-Host probe (not an automated
test): `baseline` starts `gterm.exe --host`, bootstraps window 0, kills it,
restarts a fresh Host on the same config dir, keeps ticking like a recovering
worker and prints `get_projection(0)` before/after the re-bootstrap; `race`
reproduces the timeout-reconnect scenario above; `latency` measures tick and
ui_call costs. All temporary config dirs live under the system temp directory
and are never committed. Only real `gterm.exe --host` and existing Shell IPC are
used — no fake SSH/SFTP backend.

The worker's tests (`host_worker::tests`) now also cover:

- `host_restart_reruns_window_bootstrap_before_refreshing_and_republishes_count`:
  a restarted fixture Host (new `Attached` generation + empty runtime) yields a
  fresh `host_tick` inside the same call (no worker-level failure), then the
  exact startup bootstrap, refresh with `tabs=1` (`tab-8`), `set_window_count(1)`
  and the normal teardown; same-Host reconnects in
  `recovered_tick_refreshes_even_when_the_host_reports_clean` assert the
  bootstrap is **not** re-run (5 bootstrap calls total) and every redial uses a
  distinct identity.
- `shutdown_is_bounded_while_a_ui_call_is_blocked_and_is_idempotent`: a fixture
  `slow_call` that takes 10 s; `HostWorker::shutdown()` returns after
  ~`SHUTDOWN_GRACE` (1 s) + a few ms, second call and `Drop` are immediate, one
  `Exited`, no errors, no detach/teardown requests, one handshake.
- `shutdown_during_the_host_connect_wait_is_prompt_and_quiet`: no bridge at all;
  shutdown returns in < 600 ms (not the 15 s connect wait), only `Exited`, no
  spurious "Host connect failed".
- `real_host_restart_recover_with_the_real_worker` (`#[ignore]`, manual): runs
  the actual worker against real `target/debug/gterm.exe --host`, kills Host A,
  restarts Host B, and asserts the refreshed projection carries Host B's new
  New Tab (only possible if the bootstrap re-ran), Host B stays alive with its
  bridge listening, and the worker's graceful teardown makes Host B exit 0.
  Run it with `-- --ignored --nocapture`; it locates the Host at
`../../target/debug/gterm.exe` (override with `YSHELL_TEST_GPUI_REAL_HOST_EXE`).
  Observed 8/8 clean passes in a row after the fix (one transient `host tick:
  connect refused` error is expected: the first tick after the kill hits the
  dead bridge and the next tick reconnects; a transient `get_projection`
  transport error right after restart is likewise retried on the next tick).

Run from the repo root (build artifacts stay in the crates' own `target/`
directories; do not point `CARGO_TARGET_DIR` outside the repo):

```powershell
$env:CARGO_HOME='D:\SDK\cargo-home'; $env:RUSTUP_HOME='D:\SDK\rustup'
$env:PATH='D:\SDK\rustup\toolchains\stable-x86_64-pc-windows-gnu\bin;D:\SDK\msys64\ucrt64\bin;D:\SDK\msys64\usr\bin;' + $env:PATH
& 'D:\SDK\rustup\toolchains\stable-x86_64-pc-windows-gnu\bin\cargo.exe' test --offline --manifest-path crates\yshell-gpui-host\Cargo.toml
```

The worker loop tests live in the GPUI binary (`host_worker::tests`) and need
`GPUI_FXC_PATH` because the GPUI crate is compiled (12 tests run by default;
the real-Host one is `#[ignore]`d and run with `-- --ignored --nocapture`):

```powershell
$env:GPUI_FXC_PATH='D:\SDK\win-sdk-fxc\fxc.exe'
& 'D:\SDK\rustup\toolchains\stable-x86_64-pc-windows-gnu\bin\cargo.exe' test --offline --manifest-path crates\yshell-gpui\Cargo.toml --bin gterm-ui host_worker::tests
```

`crates/yshell-gpui-host` currently has 5 unit + 8 `local_socket` + 1
`reattach_race` + 1 doctest tests; all pass.
