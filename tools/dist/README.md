# Portable dist rebuild + verification (Windows x86_64 portable)

## Current state (after Slint-drop, 2026-12-24): rebuild required before release

The archive currently in `dist/` is **still the Stage E archive, not rebuilt
after Stage F or the Slint-drop change**:

- `dist\gterm-0.0.0-dev.c3cc6a8-windows-x86_64-portable.zip`
  35,705,006 B / sha256 `BB0378702A34C8C32FBFFC7FA4BB8573EF2456840CCCFB290D2C20AB5250FD1A`
- 45 entries, **5 exes** including the legacy Slint `gterm-ui.exe`; its Host
  still has the old Slint fallback launch chain.

That archive is historical evidence only. Do **not** publish or upload it as
the current release. `cargo xtask dist --formats portable` has not been re-run
since the Slint-drop (release build is long). Before any release:

1. run the gates on the frozen tree;
2. rebuild with `cargo xtask dist --formats portable`;
3. regenerate `SHA256SUMS.txt` and run `tools/dist/verify-portable.ps1` (it now
   expects **4 exes / 44 entries**: `gterm.exe`, `gterm-ui-gpui.exe`,
   `gterm-session-worker.exe`, `gterm-mcp-daemon.exe`, no `gterm-ui.exe`);
4. record the new zip size/sha256 and the verifier output; an independent
   rebuild/identity + verifier pass is still needed before sign-off.

Owner: **lead** runs the final release build after code freeze (`xtask dist`
release build is long; ~30 min+). `verify-portable.ps1` is the archive verifier.

## What `xtask dist` builds now

`cargo xtask dist --formats portable` builds only the four shipped binaries
(`--bin gterm --bin gterm-ui-gpui --bin gterm-session-worker --bin
gterm-mcp-daemon` for `-p yshell-app -p yshell-gpui`, default features); the
legacy Slint `gterm-ui` source stays on disk but is removed from the build
(no `[[bin]]`/`mod`/Slint dependency) and is not compiled or packaged by
`dist`. Release binaries go to `target/<triple>/release` (with
`RUSTC` set as below the triple is `x86_64-pc-windows-gnu`). The staging list
is explicit in `xtask/src/dist.rs::prepare_portable_staging`, and
`verify-portable.ps1` fails on any archive entry outside the expected set.

Expected staging/inside-zip layout (**44 entries**):

- 4 exes: `gterm.exe`, `gterm-ui-gpui.exe`, `gterm-session-worker.exe`,
  `gterm-mcp-daemon.exe`
- `gterm-portable.cmd`, `BUILD.txt`, `PORTABLE.txt`, `README.md`, `LICENSE`
- 7 files under `fonts/`, 28 TOMLs under `themes/`

`dist` smoke-tests `gterm`, `gterm-session-worker` and `gterm-mcp-daemon`
with `--version`, and deliberately skips `gterm-ui-gpui.exe` (argv-less GPUI
Shell; `--version` would start the GUI event loop). The fixture
(`tools/tests/**`, Go code, vendored modules, test keys, `target/fixture/**`)
is never staged or packaged.

## Commands (same environment as `docs/agents/build-artifacts.md`)

```powershell
$env:CARGO_HOME='D:\SDK\cargo-home'; $env:RUSTUP_HOME='D:\SDK\rustup'
$env:GPUI_FXC_PATH='D:\SDK\win-sdk-fxc\fxc.exe'
$env:PATH='D:\SDK\msys64\ucrt64\bin;D:\SDK\msys64\usr\bin;D:\SDK\win-sdk-fxc;D:\SDK\rustup\toolchains\stable-x86_64-pc-windows-gnu\bin;' + $env:PATH
$env:RUSTC='D:\SDK\rustup\toolchains\stable-x86_64-pc-windows-gnu\bin\rustc.exe'
$env:RUSTDOC='D:\SDK\rustup\toolchains\stable-x86_64-pc-windows-gnu\bin\rustdoc.exe'
$env:CARGO='D:\SDK\rustup\toolchains\stable-x86_64-pc-windows-gnu\bin\cargo.exe'
$env:CARGO_NET_OFFLINE='true'
```

1. Code freeze: all agents stopped; re-run the gates on the frozen tree
   (offline):
   ```powershell
   & $env:CARGO xtask fmt          # workspace format check
   & $env:CARGO xtask lint         # clippy -D warnings
   & $env:CARGO xtask test         # full workspace suite
   & $env:CARGO xtask ci           # fmt + lint + test in one go (optional repeat)
   & $env:CARGO xtask fixture --selftest   # real SSH/SFTP fixture self-test
   ```
2. Rebuild the portable archive from the frozen tree:
   ```powershell
   & $env:CARGO xtask dist --formats portable
   ```
3. Generate the aggregate checksums (optional but recommended for a release-like
   dist; the zip already has its own `.sha256` sidecar):
   ```powershell
   & $env:CARGO xtask checksums --dir dist
   ```
   Note: this scans only `dist/` root release artifacts; unrelated `dist/`
   subdirectories (`brand-proposal/`, `linux-x86_64/`) are ignored.
4. Verify the archive (no build, ~seconds):
   ```powershell
   & .\tools\dist\verify-portable.ps1
   # or: & .\tools\dist\verify-portable.ps1 -Zip dist\gterm-<version>-windows-x86_64-portable.zip
   # or: & .\tools\dist\verify-portable.ps1 -NoSmoke
   ```
   It checks: `.sha256` sidecar (and `SHA256SUMS.txt` when present); exact
   expected entry set (fails on any extra entry incl. fixture/tools/sources/keys/
   logs); executable sizes; `BUILD.txt` version == file-name version, target
   `x86_64-pc-windows-(gnu|msvc)`, rustc, commit == repo HEAD short sha (warns
   on `-dirty`); `PORTABLE.txt` documents `gterm-ui-gpui*` and does not document
   the removed `gterm-ui*`; extracts to `target/dist-verify/<zip stem>`
   (gitignored) and compares each packaged exe byte-for-byte with
   `target/<target>/release/<exe>` when that directory exists (catches a stale/
   hand-copied archive); runs the 3 `--version` smokes and skips the GPUI Shell.
5. Manual product smoke (recommended, not automated here): start the real fixture
   and run the extracted entry against the printed scratch config dir:
   ```powershell
   & $env:CARGO xtask fixture --serve          # terminal A; prints port + config dir
   target\dist-verify\gterm-...-portable\gterm.exe --config-dir target\fixture\runtime\config
   ```
   Expect the GPUI Shell window from the extracted set, login to
   `gpui-test@127.0.0.1:<port>` / password `hunter2` (known_hosts already pinned
   by the harness), SFTP dock listing the seeded remote tree, then clean exit /
   no leftover `gterm*` processes. This is a product-level spot check; the full
   GPUI E2E acceptance stays with the verifier/lead.
6. Record as evidence: zip path, size, sha256, `.sha256` content,
   `SHA256SUMS.txt` content if written, `BUILD.txt` 5 lines, verifier output
   (`VERIFY PASS ...`, 44 entries, 4 exe hashes matched release), and the `dist`
   command output. `git status` should not gain tracked files from
   `target/`/`dist/`.

## Stage E archive (historical)

`dist\gterm-0.0.0-dev.c3cc6a8-windows-x86_64-portable.zip` — 35,705,006 B,
sha256 `BB0378702A34C8C32FBFFC7FA4BB8573EF2456840CCCFB290D2C20AB5250FD1A`,
rebuilt 2026-12-22 16:01:58 after BUG-E1 fix, 45 entries / 5 exes / 4 CLI
`--version` smokes, `verify-portable.ps1` PASS at that time (GPUI smoke skipped
by design). The earlier Stage C archive (`515d376b…`) was overwritten by the
same-named Stage E zip and is kept only as historical context.

## Boundaries

- Only Windows x86_64 GNU is built/verified here. MSI (`WiX` missing on this
  host), Linux deb/rpm, macOS dmg and the MSVC/Linux/macOS CI jobs are prepared
  in workflows but not executed in this environment.
- `dist/.work/` and the staging directory named `gterm-<version>-<platform>-portable/`
  are produced by `xtask dist` inside `dist/`; they are gitignored (`/dist/`)
  and not part of the archive. `xtask clean` removes `.work`, `SHA256SUMS.txt`,
  and `gterm-*` artifacts; keep the verified zip until the report is signed off.
- The archive will carry a `-dirty` commit marker in `BUILD.txt` unless the
  tree is committed first (the user has not asked for a commit; do not commit
  on their behalf just to make `BUILD.txt` clean). `verify-portable.ps1`
  accepts this with a warning.
