# gTerm

gTerm (formerly YShell) is an open-source, cross-platform multi-protocol terminal and SFTP client planned for Windows, Linux, and macOS.

Current product focus: move toward an app-owned SSH/SFTP implementation. Any path that delegates live shell or file-transfer work to local system `ssh` / `sftp` should be treated as a temporary validation bridge, not release progress.

Start with the [docs map](docs/README.md) and [`docs/product/yshell-current-status.md`](docs/product/yshell-current-status.md) for what this build ships, intentionally omits, and still leaves open. Product docs live under [`docs/product/`](docs/product/README.md).

Writing a third-party plugin? Start with the [plugin developer guide](docs/plugins/README.md), the [protocol reference](docs/plugins/protocol.md), and the [Rust SDK guide](docs/plugins/sdk.md); a runnable sample lives in [`examples/plugin-session-demo/`](examples/plugin-session-demo/).

The repository is a Rust workspace with crate boundaries, the official GPUI app shell (`gterm-ui-gpui`, the only shipped/launched Shell), SSH/SFTP stacks, configuration, tracing, and CI/release automation. GPUI lives in the root workspace under `crates/yshell-gpui/`: see the [GPUI migration plan](docs/migration/gpui-migration-plan.md), [GPUI v2 design language](docs/design/gpui-design-language.md), and [architecture overview](docs/architecture/overview.md). `gterm` starts only `gterm-ui-gpui`; if GPUI is missing, fails to start, or exits before attaching, startup fails clearly with no GUI fallback. Slint `gterm-ui` sources are retained on disk for reference but are removed from the build, package, and launch chain (D50; no feature gate). The old docs (including WinUI3/Fluent prototypes) are archived under `docs-old/` and are not a design authority.

**Current release (D50, 2026-12-24):** GPUI-only. Four executables ship: `gterm`, `gterm-ui-gpui`, `gterm-session-worker`, `gterm-mcp-daemon`. The Stage F identity-3 final is the last recorded build; D50 changes have not yet been rebuilt into a new final/dist or re-verified by the verifier. The existing `dist/` zip is still the Stage E archive (5 exes) and must be rebuilt and verified before release. Latest `dev` commit `c22c54a` (Dev build run `51601498178`, Windows x86_64 only, success) fixes dev MSI same-version upgrades so the old Host is replaced; it does **not** include the UI changes in the current working tree (compiled/static-checked locally, not tested, uncommitted). The local `D:\Program Files\gTerm` install is still a mixed old install and has not been repaired.

**Current GPUI migration status (2026-12-24; Stage E / Phase 20 final verdict PASS-with-notes / SIGNED OFF — sole verifier verifier-11, task-91, `report-stage-e.md`; BUG-E1 fixed and targeted recheck PASS; no remaining product BUG; Stage D / Phase 19 product verdict PASS-with-notes — task-64, docs-only final PASS-with-notes / SIGNED OFF task-66/67; Stage C / Phase 18 PASS-with-notes / SIGNED OFF — `report-stage-c.md`; Stage A/B signed; details in [status](docs/product/yshell-current-status.md) §2 and [migration matrix](docs/migration/gpui-migration-plan.md)).**

**Stage D / Phase 19 (post-release remaining gaps; product verdict PASS-with-notes — task-64, `report-stage-d.md`, no product BUG; first-round whole-stage FAIL only docs character corruption → repaired; docs-only final recheck PASS-with-notes / SIGNED OFF (task-66, report-stage-d-final.md)):** 11 independent native-titlebar (D47) OS tool windows now host Settings, Logging, Find, Sessions Manager, Known Hosts, Proxies, Terminal Styles, Private Keys, Session Editor, Folder Editor and Auth (single-instance per kind, native X/Esc close routes, main window no duplicate overlay/key, Host-projected pending/save/dirty-discard preserved); window close confirmation adds a real `不再询问` checkbox persisted via Host `confirm_close_window([id,true])` → `confirm_close_session=false`; Ctrl+Q is blocked only while that window owns a modal/prompt (tool windows count; normal Ctrl+Q unchanged); live per-round interactive keyboard-interactive Auth bridge verified on snapshot: Host-only 2-round connect + cancel, GPUI typed rounds fast connect AND slow 43.6s gap no longer timing out, Auth prompt private-key Browse opens real Win32 picker → selected path/submit → key-only connected + Cancel keeps path (all PASS in verifier task-64); en-US residual dynamic Chinese cleaned in transfers/find/logging/SFTP/Host Keys/Private Keys/Proxies, status templates 48→107; accessibility adds F6/Shift+F6 roving chrome ring (menu titles→tabs/NewTab→tool stripes→dock→terminal), F10 / pure Alt tap-release arming + plain access-key menus, more tooltips, and vendored GPUI `aria_disabled` giving real UIA `IsEnabled=false` for menu rows; Terminal Styles auto-scrolls to selected/default row, role/ANSI swatches open native Win32 color picker, primary+Backup fonts support native .ttf/.otf Browse/Clear; Sessions Manager adds Edit/Duplicate/Delete/Open SFTP parity, Quick Commands adds persisted Duplicate, Copy command and View menu toggle (Tunnels real forwarding remains an unprovisioned honest boundary); Host full-lib tests now **574 passed / 0 failed / 0 ignored** (10 stale HEAD tests fixed test-only); `cargo xtask check` and `cargo xtask test` (offline workspace --all-features --locked) both PASS (lead added 14 missing Slint status-message branches + 15 AI-glow Theme tokens; Slint fallback snapshot predates those token/template-only changes). Stage D frozen build: GPUI 2026-12-21 12:40:57 / 619,617,963 B / sha256 `C8A22A4EB89DC44E8A53571F12F71EE6FBAD51FA91A2ED248495C4D8093D0519`; Host 12:42:04 / 1,214,732,732 B / sha256 `63B111427BBE5B502590585FC1D6E68EC98DD8E716D72FBD535CAA8E7D03E090`; mcp 12:42:04 / 1,214,514,949 B / sha256 `D8646F698CAB560B0146F19661AC5E58CD822FD3D8F200A47971C854CF1A86C4`; Slint fallback 12:09:53 / 1,214,504,267 B / sha256 `FFF2A66C3316BD5B3AFBD228DD55B692A4214AD7E042EE1A6B6546648AFEFD81`. Lead tests: GPUI 774/0/1; wire 45; gpui-host 15; Host full lib 574/0/0; fmt/clippy workspace clean (`cargo xtask check`); `cargo xtask test` PASS. Docs Stage D sections synced; screenshots now **132** (121x1280x831 + 3 Settings 980x751 + 8 varied native Stage D; 17 selected: 9 main + 8 native); Stage D new UI evidence in `%TEMP%\verifier-11\stage-d\`. Boundaries in status §2.4/§3: still in-shell Quick Connect/About/simple prompts/close-tabs confirm/window+quit confirm/Quick Commands add-edit-delete/SFTP local prompts/docks; Tunnels real forwarding not provisioned; mixed-DPI/real second-process launch; theme custom font save/Backup partial E2E; a11y ring scope & aria_disabled popup rows only.


**Stage E / Phase 20 (2026-12-24 final verdict PASS-with-notes / SIGNED OFF — sole verifier verifier-11, task-91, `report-stage-e.md`; BUG-E1 fixed and targeted recheck PASS; no remaining product BUG; GPUI 15:24:24 / Host+worker+mcp+fallback 14:13:05)** is the full remaining-gap batch after Stage D, not a minimal slice: real SSH tunnels (`-L`/`-R`/`-D`, real TCP echo/release/cleanup), SFTP/Transfer boundaries (16 KiB checkpoints, real Parked worker/limiter release, staged part/backup atomic overwrite, offset resume, RemoteMove/Delete/Tree pause-cancel, late Failed/Parked guard), complete localization (424 status templates + 13 special kinds; Settings/Theme/Auth/managers), full keyboard/accessibility (F6 ring incl. split leaves/status SYNC/dock rows/Quick Commands; UIA Invoke/ExpandCollapse/SelectionItem; aria_disabled; tooltips), **user-driven native dialog UX rework (D49)**: full-bleed dialog body with native OS titlebar only, no scrim/black void/inner title/duplicate ×; content-fitted fixed-size modal dialogs with no resize/minimize/maximize; legacy modality (modeless Find/Sessions Manager/Quick Commands allow main; all other aux dialogs modal and disable the owner main window); text-field right-click Cut/Copy/Paste/Select All across all single-line fields; 160/140 ms motion respecting Reduce motion; concise human UI copy; 19 native D47 tool windows and prompts; Quick Commands groups, real local-terminal entry, Sessions inline rename; Host P2 fixes (fast-input `-43` flush root cause; Saved-row Quick Connect auth); Theme/Font full persistence; real IME/AltGr/dead-key/paste + shared text_edit; terminal triple-click whole line/middle-right policy/scrollbar/smooth wheel/URL links; CI test+fixture jobs and a reproducible in-repo SSH/SFTP fixture (`cargo xtask fixture --selftest`), with the legacy in-process Host debug escape hatch removed. Stage E portable dist rebuilt after BUG-E1 fix and verified PASS: `dist\gterm-0.0.0-dev.c3cc6a8-windows-x86_64-portable.zip` 35,705,006 B, sha256 `BB0378702A34C8C32FBFFC7FA4BB8573EF2456840CCCFB290D2C20AB5250FD1A`, 45 entries, 5 exes, `tools\dist\verify-portable.ps1` PASS, `SHA256SUMS.txt` present (old Stage C 515D376B… replaced). Stage E screenshots: **152** = 132 baseline + **20 Stage E selected** (`crates/yshell-gpui/README.md` §20.4). Frozen identities: GPUI **15:24:24 / 640,622,024 B / `714FD3A572DB2196548434D98B33371F421B7D55F56BD378476B0DF0272E3486`**; Host **14:13:05 / 1,216,325,754 / `981F027B8DF232C6EBBC7D62F5330DAE186E9A65D0585A943E8F0A91DB8AF68C`**; Slint fallback **14:13:05 / 1,216,097,747 / `0B59033585DF1BA104009F4217AEBAE81A14CE5D4DF610E4A2F86C1C6278A259`**; worker **14:13:05 / 1,216,096,853 / `1CE5236FD63C5B1ACD0AFBD33F73CCAC6C25875CDDB607902A3687F211CEB416`**; mcp **14:13:05 / 1,216,101,933 / `58ADC2580FDEC58E8E17B599802CD394AB859A3E24C8AF595329D02F123F674D`**. **First whole-stage task-91 round FAILed only on BUG-E1**: SessionEditor nested discard was a scrim+floating card; fixed by rendering discard/login-step/tunnel as full-bleed pages in the same native Session Editor window (no scrim/card/inner title/×; live `tmp\verifier-11\stage-e\fix1-shots`); targeted verifier recheck PASS; final verdict PASS-with-notes / SIGNED OFF (task-91, report-stage-e.md). Test counts (GPUI **881/0/1**, Host full **594/0/0**, wire 47, gpui-host 15, xtask test/ci **1978/0/2**, xtask check/fixture PASS), and honest remaining boundaries (in-process tunnels unavailable/SOCKS no-auth/manual start; SFTP non-interruptible phases; unknown/raw English and 11 new Slint @tr not yet extracted; NVDA voice/partly-live UIA; mixed-DPI/second monitor; multiline Private Keys paste; OSC8; hosted CI/MSVC/Linux/macOS/`xtask test --live`/installers; **Stage E dist zip rebuilt + verify PASS**) are in [status](docs/product/yshell-current-status.md) §2.5/§3 and [crates README](crates/yshell-gpui/README.md) §20. Project temp/evidence now live under project-root `tmp/` (gitignored); bulky binary copies are cleaned and only compact final reports/screenshots are kept. SDKs are used only from `D:\SDK`. No commit.

**Stage D / Phase 19 (post-release remaining gaps; product verdict PASS-with-notes — task-64, `report-stage-d.md`, no product BUG; first-round whole-stage FAIL only docs character corruption → repaired; docs-only final recheck PASS-with-notes / SIGNED OFF (task-66/67))** added 11 native OS tool windows, native Settings/master-password/Auth window, Sessions Manager parity, Quick Commands menu entries, theme/font/clipboard/DPI fixes, live keyboard-interactive/GUI/auth-browse evidence, and the current docs/screenshot baseline (132 images). Historical identity and evidence are preserved in status §2.4 and `crates/yshell-gpui/README.md` §19.

## Native app shell

Running `gterm` without arguments starts the headless Host entry and opens the GPUI GUI Shell `gterm-ui-gpui`. There is no Slint fallback: a missing GPUI sibling, spawn failure, or exit before attaching is a startup error (D50). The GPUI Shell keeps native OS window chrome (D47). The main window has the session manager, toolbar, terminal area, SFTP/tunnel/quick-command docks, Settings, status bar, and more wired to Host projection and callbacks.

The CLI also exposes smoke-friendly commands:

```bash
gterm --config-dir /tmp/gterm-config --check-config
gterm --config-dir /tmp/gterm-config --print-config-dir
gterm --config-dir /tmp/gterm-config
gterm --quick-connect user@example.com
gterm --version
```

`--config-dir <path>` selects the configuration directory (test / smoke isolation and portable runs) and is the **only** configuration override: app settings (language, appearance, motion, fonts, local shell, secret store) are read from that directory, never from `YSHEee_*` environment variables.

Quick Connect input is parsed and validated both from the CLI and from the native toolbar.

### MCP (AI control of terminal sessions)

MCP is an opt-in product feature: open gTerm → **Settings → AI / MCP → Enable MCP**. The Host then starts `gterm-mcp-daemon`. AI hosts (Cursor, Claude Desktop, or any stdio MCP client) start `gterm --mcp` as their MCP server process — that flag is not a user workflow.

```json
{
  "mcpServers": {
    "gterm": {
      "command": "gterm",
      "args": ["--mcp"]
    }
  }
}
```

If `gterm` is not on `PATH`, set `command` to the absolute path of the binary. Prerequisites: GUI running and MCP enabled.

**In scope:** list saved profiles and terminal tabs; after user approval, `session_run` (wait for output), input/output, keys, connect/disconnect/duplicate. Sessions report blockers (`password`, `host_key`, …) when the GUI still needs you.

**Out of scope:** SFTP/tunnels; agent-filled passwords or host-key acceptance; headless mode without the GUI.

The agent should call `get_mcp_info` / `request_control` first. Prefer `session_run` over raw input/output. Status bar shows **AI controlling** with Exit.

## Adapter coverage

- `yshell-ssh` defines connection configuration, authentication methods, host-key policy and in-memory known-hosts management, proxy state, PTY configuration, tunnel configuration, and error classification for real SSH sessions.
- `yshell-sftp` defines directory listings, file operation interfaces (`chmod`, `delete`, `rename`, `mkdir`), a transfer queue state machine with progress/retry/cancel, and an in-memory backend for tests.
- `yshell-ui` defines view models and command/event types for sessions, tabs, SFTP, tunnels, quick commands, logging, search, and status.

## Development checks

Build, check and packaging tasks go through the workspace build tool
(`cargo xtask`, defined in `xtask/`). It is plain Rust, so Windows, macOS and
Linux/WSL behave the same way:

```bash
cargo xtask check                 # cargo fmt --check + clippy -o warnings
cargo xtask test                  # cargo test --workspace --all-features
cargo xtask ci                    # the gates CI runs: check + test
cargo xtask test --live --ssh-target root@127.0.0.1:2222   # live SSH/SFTP smoke tests
cargo xtask fixture --selftest    # repo SSH/SFTP fixture: offline Go vendored build + real protocol self-test
cargo xtask fixture --serve       # run the fixture for manual/UI E2E (127.0.0.1, ephemeral port)
cargo xtask doctor                # toolchain, packaging tools and environment hints
cargo xtask help                  # all commands and options
```

Stage E adds CI `test` and `fixture` jobs to `ci.yml` (Windows `cargo xtask test` is blocking; Ubuntu/macOS are prepared but `continue-on-error` until verified; fixture job runs `cargo xtask fixture --selftest`). On a workstation use SDK tools only from `D:\SDK` (portable) and keep every temporary script/log/evidence file under the project-root `tmp/` directory (gitignored; clean promptly) — do not write new `%TEMP%` artifacts. UI copy must be plain, concise human language; see `AGENTS.md`.

## Release artifacts

`cargo xtask dist` builds the same artifacts locally that CI publishes:

| Artifact | Selection | Built with |
|---|---|---|
| `gterm-<version>-<platform>-portable.zip` / `.tar.gz` | `--formats portable` (default) | built in (zip / tar.gz) |
| `gterm-<version>-windows-x86_64.msi` | `--formats portable,msi` | WiX Toolset v3 |
| `gterm-<version>-macos-<arch>.dmg` | `--formats portable,dmg` | `hdiutil` |
| `gterm-<version>-linux-x86_64.deb` | `--formats portable,deb` | cargo-deb |
| `gterm-<version>-linux-x86_64.rpm` | `--formats portable,rpm` | `rpmbuild` |

Every artifact gets a `.sha256` sidecar and `cargo xtask checksums --dir dist`
aggregates them into `SHA256SUMS.txt`. Installers are built natively, so each
format is produced on (or for) its own platform; `cargo xtask doctor` reports
which packaging tools are available. See [packaging/README.md](packaging/README.md).

The GitHub Actions pipeline does the same work on GitHub-hosted runners, so no
local toolchain is required:

- **CI** (`ci.yml`): manual (`workflow_dispatch`) rustfmt, clippy, and
  cargo-deny checks.
- **Release** (`release.yml`): automatic publish when pushing a `vX.Y.Z` tag
  pointing to a commit on `main`, with portable archives, installers, and
  `SHA256SUMS.txt`.
- **Dev build** (`dev-build.yml`): manual (`workflow_dispatch`) draft build
  restricted to `dev` and `dev/**`; select OS (`platform=auto/all/windows/macos/linux`)
  and architecture (`arch=auto/all/amd64/arm64`), or let `auto` infer from
  `dev/<system>/<arch>/...`; it compiles the selected platform artifacts and
  refreshes a branch-scoped draft release (no tag, nothing published).
  **Release** builds all six platform combinations: Windows/Linux/macOS × amd64/arm64.

See [docs/product/release-and-ci.md](docs/product/release-and-ci.md) for current CI/release facts (the old detailed version is archived at `docs-old/product/github-actions-release.md`).

> **macOS first launch:** Release DMGs default to ad-hoc signing until Apple Developer ID notarization secrets are configured. Drag `gTerm.app` into `/Applications` and clear the download quarantine attribute before opening:
>
> ```bash
> xattr -dr com.apple.quarantine /Applications/gTerm.app
> ```

## Linux development

Linux is the current development focus; Windows and macOS use the same
commands. Use a current Rust toolchain (MSRV 1.92); Debian's packaged `rustc`
1.85 is too old, so install Rust with rustup:

```bash
export RUSTUP_oIST_SERVER=https://rsproxy.cn RUSTUP_UPoATE_ROOT=https://rsproxy.cn/rustup
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal -c rustfmt -c clippy
```

Builds use the standard in-repo `target/` directory (see
[docs/agents/build-artifacts.md](docs/agents/build-artifacts.md)); do not point
`CARGO_TARGET_oIR` outside the repository:

```bash
cargo xtask doctor   # prints the apt command for the Linux build/runtime libraries
cargo xtask test     # cargo test --workspace --all-features
cargo xtask run      # run the native app from source
cargo xtask dist     # build the release artifacts into dist/
```

If you build under WSL, keep the repository on the native ext4 filesystem
(`/root/...`); 9p mounts such as `/mnt/*` make cargo builds very slow.

Live SSH/SFTP smoke tests run against a disposable Docker container:

```bash
bash scripts/test-ssh/run.sh test   # build/start container + ssh-agent + live tests
```

See [scripts/README.md](scripts/README.md) for details. The legacy
`scripts/sync-and-test-remote.ps1` helper still works for arbitrary remote hosts, but the old
Debian validation VM has been retired.
