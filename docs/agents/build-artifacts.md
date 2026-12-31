# 构建、产物与目录约定

> 更新：2026-12-24（`spike/gpui-poc`，**Stage F final identity-3 PASS-with-notes；D50：当前版本 GPUI-only，Slint 源码暂留磁盘但已移出编译/发布/启动链（无 feature 开关）**；D50 后尚未重建新 final/dist；Stage E / Phase 20 终审 PASS-with-notes / 已签收）  
> 适用范围：本仓库的本地构建、测试、运行、打包与清理。旧 `docs-old/agents/build-artifacts.md` 仅历史参考；与本文冲突时以本文为准。

## 1. 构建目录：仓库根 `target/`

- Cargo 构建产物统一在**仓库内** `target/`（已 `.gitignore`）。**不要设置 `CARGO_TARGET_DIR` 指向仓库外**，不要按任务另建 `target-*`。
- `CARGO_HOME`（依赖缓存，不是构建目录）可用 `D:\SDK\cargo-home` 或默认 `%USERPROFILE%\.cargo`；它不决定产物位置。
- Stage C 起 `yshell-gpui`、`yshell-gpui-host`、`yshell-gpui-wire` 已在**根 workspace** 的 `members` 与 `default-members` 中；`cargo build/test/clippy --workspace` 和 `cargo xtask build/test/lint` 覆盖 GPUI。命令仍统一带 `--target-dir target`（仓库根 `target/`）。
- 仓库里可能残留早期独立 workspace 的 `crates/yshell-gpui/target/`、`crates/yshell-gpui-host/target/`、`crates/yshell-gpui-wire/target/`；它们**不是**规范产物位置，不要作为验收依据。
- `spikes/gpui-poc/` 是历史 PoC，不参与产品构建。

## 2. 本机 SDK 工具链（Windows）

本机当前用 GNU 工具链 + `fxc.exe`（长期应按 GPUI Windows 文档改 MSVC + Windows SDK）。Stage C 验证使用下列稳妥环境：`ucrt64\bin` 先提供 MSYS2 gcc，但其中也有一个 MSYS2 `rustc 1.99`，所以必须显式设 `RUSTC`/`RUSTDOC` 指向 1.100.1 工具链，否则会与已有编译产物混用并报 E0514；`ucrt64\bin` 放在 `rust-toolchain\bin` 后时，全新 openssl-sys 构建会让 MSYS2 gcc 静默失败（cc-rs `Compiler family detection failed`）。

```powershell
$env:CARGO_HOME='D:\SDK\cargo-home'
$env:RUSTUP_HOME='D:\SDK\rustup'
$env:GPUI_FXC_PATH='D:\SDK\win-sdk-fxc\fxc.exe'
$env:PATH='D:\SDK\msys64\ucrt64\bin;D:\SDK\msys64\usr\bin;D:\SDK\win-sdk-fxc;D:\SDK\rustup\toolchains\stable-x86_64-pc-windows-gnu\bin;' + $env:PATH
$env:RUSTC='D:\SDK\rustup\toolchains\stable-x86_64-pc-windows-gnu\bin\rustc.exe'
$env:RUSTDOC='D:\SDK\rustup\toolchains\stable-x86_64-pc-windows-gnu\bin\rustdoc.exe'
$env:CARGO='D:\SDK\rustup\toolchains\stable-x86_64-pc-windows-gnu\bin\cargo.exe'
& $env:CARGO <subcommand> --offline --target-dir target
```

- 根 `Cargo.toml` 的 `[patch.crates-io]` 指向 `crates/yshell-gpui/vendor/gpui` 与 `crates/yshell-gpui/vendor/gpui-macros`（GNU stable 兼容 trim_prefix patch），以及 Stage E `crates/yshell-gpui/vendor/gpui_platform_windows`（0.3.0 副本：dead-key ToUnicode keydown flag0/keyup 0x4 + D49 WM_SYSCOMMAND SC_MAXIMIZE/SC_MINIMIZE guard + Dialog owner/capability；`PATCHES.md`；Cargo.lock 已更新）。`vendor/gpui/Cargo.toml` 把 `icu_segmenter` 要求从 `2.3.0` 放宽为 `2.2.0`；GPUI 只用 `LineSegmenter::new_for_non_complex_scripts(...).segment_str(...)`，该 API 在 2.2.0 中保持。改用 MSVC 或更新 ICU 前需要重新验证。Slint 已移出编译（D50），其 ICU 依赖图不再参与。
- 离线构建加 `--offline`；依赖在 `D:\SDK\cargo-home` 缓存。GPUI 0.3.0 与 vendor patch 不可改为 Longbridge `gpui-kit`。

## 3. 命令

### 3.1 根 workspace / GPUI

```powershell
# GPUI 行为测试（Stage E: 881 passed / 0 failed / 1 ignored；ignored 为手动真实 Host 重启）
& $env:CARGO test --offline -p yshell-gpui --target-dir target

# Host IPC 客户端 / wire 合同测试（45 + 15）
& $env:CARGO test --offline -p yshell-gpui-wire -p yshell-gpui-host --target-dir target

# GPUI lint 门禁（源码内有文档化 dead_code + 命名的少量 clippy 风格 allow；不得改成 allow(warnings)）
& $env:CARGO clippy --offline -p yshell-gpui -p yshell-gpui-wire -p yshell-gpui-host --all-targets --all-features --target-dir target -- -D warnings

# 全 workspace build / test / lint / 发行打包（Stage C 已含 GPUI）
& $env:CARGO xtask build
& $env:CARGO xtask test
& $env:CARGO xtask lint
& $env:CARGO xtask check
& $env:CARGO xtask dist --target x86_64-pc-windows-gnu --formats portable
```

当前测试快照（2026-12-30，D78–D80）：`cargo check --offline --workspace --all-targets` PASS；`cargo build --offline -p yshell-gpui --bin gterm-ui` 成功；`yshell-ssh` 92+106(1 ignored)、`yshell-config` 11+9+22、`yshell-sftp` 19、`yshell-app --lib` 739、`xtask` 26 通过；GPUI 全量测试 1184 passed / 0 failed / 1 ignored；最终 `cargo test --offline --workspace --locked` 全部通过（1 ignored），`cargo fmt --all -- --check` 通过。旧 D50 快照（Host 576、xtask 30 等）仅历史。**未重建发布物、未实机、未验收。**

### 3.2 运行

```powershell
# 默认入口：Host-as-entry，只启动 GPUI Shell（D50：无 Slint fallback）
target\debug\gterm.exe --config-dir <config-dir>

# 仅 Host（不 spawn GUI）— 供手动 attach / E2E
target\debug\gterm.exe --host --config-dir <config-dir>
target\debug\gterm-ui.exe --config-dir <config-dir>
```

- `gterm` 默认路径只找与自身同目录的 `gterm-ui.exe`（`ShellKind::Ui`）；UI sibling 缺失 → 空候选，Host 报明确错误并退出；spawn 失败 → 报错；附着前退出 → `shell_spawn_failed` → 报错；已附着后退出 → shutdown。**不回退到 Slint 或旧 `gterm-ui-gpui`**；UI 以 `--config-dir <dir> --attach` 由 Host spawn；`--host` 仍不启动 UI。详细实现：`crates/yshell-app/src/host/ensure.rs`、`service.rs`。
- `--config-dir` 是唯一配置覆盖；不要用 `YSHELL_*` 环境变量读配置（仅测试专用 `YSHELL_TEST_*` 允许；legacy `YSHELL_TEST_INPROCESS_HOST` 已移除，env guard 强制）。真实 SSH/SFTP 夹具源码/vendor/test keys 在仓库 `tools/tests/ssh-sftp-fixture`；`cargo xtask fixture --selftest/--serve` 运行，runtime 只写 `target/fixture/`；其它临时 helper/证据只放项目根 `tmp/`（已 gitignore）并及时清理（用户 2026-12-22 规则；不新建 `%TEMP%`）。

## 4. 产物地图

| 产物 | 规范路径 | 说明 |
|---|---|---|
| 官方 UI（GPUI，默认） | `target\debug\gterm-ui.exe` | 由 `gterm` 默认 spawn；旧 `gterm-ui-gpui.exe` 已移除；构建命令 `cargo build --offline -p yshell-gpui --bin gterm-ui` |
| Slint（已移除） | 无 | `.slint` 源码、`yshell-app` Slint-only 模块/旧 bin、专属测试/脚本/翻译与 `xtask contrast` 已全部删除（D79）；保留 `ui/icons/svg` 与仅含 appearance tokens 的 `crates/yshell-ui` |
| Host / 默认入口 | `target\debug\gterm.exe` | Host-as-entry；拥有 runtime/窗口/落盘 |
| SessionWorker / MCP daemon | `target\debug\gterm-session-worker.exe`、`target\debug\gterm-mcp-daemon.exe` | Host spawn 的 role 子进程 |
| release 二进制 | `target\release\` | **4 个发布 exe**：`gterm` + `gterm-ui` + worker + mcp；旧 `gterm-ui-gpui` 与 Slint 不发布；LTO+strip |
| 打包 staging | `target\<triple>\release\` / `dist\.work\` | `cargo xtask dist` 中间目录 |
| 可分发产物 | `dist\` | 只允许最新发布包 + `.sha256` |
| 测试临时配置 | `%TEMP%\yshell-*` / `%TEMP%\verifier-*` | 用完即删；不进仓库 |
| 诊断日志 | `%TEMP%\yshell-logs\` 或配置目录 `logs\` | 不写到仓库根 |

- `cargo xtask dist` 仅 portable 默认格式；Windows 还可用 `--formats portable,msi`（需要 WiX）等。dist 构建显式 4 个 `--bin`（默认 features，无 `--all-features`）；`gterm-ui` 没有 `--version` CLI，`xtask dist` 只跳过它的 `--version` smoke，其余 3 个发布 exe（gterm/worker/mcp）仍 smoke。
- 不手工复制 exe 进 `dist/`；发布物清单以 `xtask/src/dist.rs::ROLE_BINARY_NAMES` 与 `TargetOs::binary_names` 为准。

## 5. 清理与交付

1. 仓库只允许源码 + 被 `.gitignore` 的 `target/`、`dist/`；不提交任何构建产物/测试夹具/临时配置/密钥。
2. `dist/` 只保留最新发布包 + `.sha256`；删除解包目录、`.work/`、evidence、散落 exe；不手工复制 exe 进 `dist/`（只由 `cargo xtask dist` 产出）。
3. 回收空间用仓库内 `cargo clean`（会删整个 `target/`），不要手工搬 `target/`；旧 crate-local `target/` 可单独确认后清理。
4. 交付前：`git status --short`；`git status --ignored --short | Select-String 'target|dist'`；确认没有意外改动（`docs-old/` 是历史归档，只读）。
5. 旧 `docs-old/agents/build-artifacts.md` 中与 `--target-dir target`/GPUI 不符的内容仅历史，不再作为操作依据。


### 3.3 Stage E 新增命令/门禁/临时规则（2026-12-22）

- `cargo xtask fixture --selftest`（离线 Go vendor `tools/tests/ssh-sftp-fixture`；真实 password/pubkey、PTY shell、SFTP v3 selftest；runtime `target/fixture/`）；`--serve` 手工/UI E2E；`cargo xtask doctor` 显示 `go ok`；selftest 日志 `tmp\stage-e-gates\18-fixture-selftest.log`（port 61215 PASS）。
- **Stage E 最终门禁（日志 `tmp\stage-e-gates\`）**：`cargo fmt --all -- --check` exit0；`cargo xtask check` PASS（fmt + clippy workspace all-targets/all-features `--locked -D warnings`）；`cargo test -p yshell-gpui` 881/0/1；Host full lib 594/0/0；wire 42+5；gpui-host15；xtask30；`cargo xtask test` 与 `cargo xtask ci` exit0 **1978 passed / 0 failed / 2 ignored**；0 non-resource warnings（仅 4 条 GNU version resource 提示）。`cargo metadata --offline --locked --no-deps`/`--filter-platform x86_64-pc-windows-gnu` exit0；无 platform-filter metadata 缺 offline accesskit_macos 缓存（online CI 可）。
- **构建/快照**：Stage E GPUI 15:24:24 / 640,622,024 / `714FD3A5…`；Host+fallback+worker+mcp 14:13:05（hashes 见 status §2.0）；`tmp\verifier-11\stage-e\bin`（验收后大二进制副本已清理）。Stage D/E 临时文件规则：项目临时文件/脚本/证据统一放项目根 `tmp/`（`.gitignore` `/tmp/`、`/target/fixture/`），不新建 `%TEMP%`；SDK 仅 `D:\SDK` 便携工具链。
- **Stage E portable dist**：**Stage E portable dist 已重建并 verify PASS（2026-12-22 16:01:58，after BUG-E1 fix）**：`dist\gterm-0.0.0-dev.c3cc6a8-windows-x86_64-portable.zip` **35,705,006 B / sha256 `BB0378702A34C8C32FBFFC7FA4BB8573EF2456840CCCFB290D2C20AB5250FD1A`**；`SHA256SUMS.txt` 已生成；`tools\dist\verify-portable.ps1` PASS（45 entries、5 exes byte-match release、4 个 CLI --version smoke、BUILD/README/PORTABLE 文档；GPUI smoke 故意跳过）；release exe sha256：`gterm.exe 3BE9DF1B…A6FB`、`gterm-ui-gpui.exe 36FE9043…4267`、`gterm-ui.exe 95358826…9B`、`gterm-session-worker.exe 419A244A…5222`、`gterm-mcp-daemon.exe 9E54BEF7…84EF`；日志 `tmp\stage-e-dist\dist-build-fix1.log`、`verify-portable.log`、`checksums.log`。旧 Stage C zip `515D376B…` 已被同名新 zip 替换（历史证据保留）。
- **边界**：hosted CI（Windows blocking；Ubuntu/macOS prepared continue-on-error）未运行；MSVC/Linux/macOS builds 未实跑；`cargo xtask test --live` 需 Docker/POSIX 未跑（Docker 缺）；安装器 MSI/deb/rpm/dmg 未重建（portable 已重建并 verify PASS，新 zip BB037870…；旧 Stage C zip 已被替换）；11 新 Slint `@tr` msgid 未提取 translations pot/zh（GPUI en/zh tables 已覆盖，Slint fallback 可能英文）；旧 `%TEMP%` 项目临时件清理中。

> 以下 3.4/3.5 为 D50/2026-12-24 历史记录；**2026-12-30 D79 已删除 Slint 源码并把 GPUI 正式更名为 `gterm-ui`**，当前事实以本节与 3.6 为准。
### 3.4 D50 Slint-drop（2026-12-24）

- 当前版本 **GPUI-only**；Slint 已移出编译、发布、启动链（**无 feature 开关**；源码暂留磁盘，全量删除可后续）。
- `yshell-app/Cargo.toml`：删除 `slint`（两个 target 表）、`slint-build`、`copypasta`、`rfd`、`raw-window-handle`、`[features]`，`autobins = false`，删除 `gterm-ui` `[[bin]]`；`src/bin/gterm-ui.rs` 与 `bootstrap.rs`/`remote_shell.rs`/`dialog_windows.rs`/`remote_dialogs.rs`/`remote_dialog_wire.rs`/`win_chrome.rs`/`windows.rs`/`role_shell.rs` 保留在磁盘但不再被 `mod`/`[[bin]]` 引用。
- `build.rs` 不再调用 `slint_build`（不再编译 `ui/main_window.slint`）；保留 license/version/winresource。`lib.rs` 不再声明 Slint-only 模块与 `run_shell_role`。`yshell-ui` 保留（纯 Rust，runtime 使用其 appearance）。
- 验证：`cargo tree --offline -p yshell-app -i slint` 报无匹配（依赖图无 Slint）；`cargo metadata --offline --no-deps` 的 yshell-app 无 slint 依赖、bins = `gterm,gterm-session-worker,gterm-mcp-daemon`；Cargo.lock 无 slint/i-slint/rfd/copypasta。
- 构建命令：`cargo build --offline -p yshell-app --bins` 只构建 3 个 bin（gterm/worker/mcp）；`cargo build --offline -p yshell-app --bin gterm-ui` 报 `no bin target named gterm-ui`；GPUI Shell 用 `cargo build --offline -p yshell-gpui --bin gterm-ui-gpui`。
- 发布：`xtask/src/dist.rs` `ROLE_BINARY_NAMES` 3 + `gterm` = **4 exe**；dist 显式 4 个 `--bin` 且不带 `--all-features`；安装器/portable/verify 期望 4 exe / 44 entries / 3 smokes。
- 旧 `dist\gterm-0.0.0-dev.c3cc6a8-windows-x86_64-portable.zip`（Stage E，45 entries/5 exes）**未重建**，仍是旧 Host 启动链，不是当前发布物；发布前需重建并 verify。D50 后尚未重建新 final/identity-4、未 verifier 复验。日志 `tmp/stage-f/slint-drop/`。
- Hosted CI（2026-12-24，`dev` @ `b6f7efa`，Dev build run `51583899084`）：`platform=all, arch=all` 六平台（Windows/macOS/Linux × x86_64/aarch64）全部 success；draft release `dev` 含 14 个包 + `SHA256SUMS.txt`（下载核对 14/14 一致；6 个 portable 均 44 entries / 4 binaries）。`windows-11-arm` 镜像没有预装 WiX v3，workflow 的 “Ensure WiX Toolset v3 (Windows)” 步骤缺失时下载官方 v3.14.1 `wix314-binaries.zip`（SHA256 校验）并加入 PATH。`release.yml` 已显式配置全部 6 平台，未实跑（未建 tag/Release）。

### 3.5 2026-12-24 晚：MSI 同版本升级、GPUI Shell 启动资源与编译/静态检查状态

- **MSI dev 同版本可覆盖**：`packaging/windows/gterm.wxs` `<MajorUpgrade AllowSameVersionUpgrades="yes">`（旧 dev MSI 数字版本均为 0.0.0、ProductCode 每构建变化，默认不允许同版本升级 → 旧 `gterm.exe` 不被替换、旧 Host 仍启动已移除的 Slint `gterm-ui`）；`xtask/src/installers.rs` 加对应测试。提交 `c22c54a` 已 push `dev`；Dev build run `51601498178`（`platform=windows, arch=amd64`）success，draft release 只有 `windows-x86_64`；**只含该 MSI/xtask 修复，不含后续 UI 修复**。旧 run `51583899084` 六平台 success 仍为 `b6f7efa`。
- **GPUI Shell 可执行文件**：新增 `crates/yshell-gpui/build.rs`（`winresource`）嵌入 `assets/icons/gterm.ico`（资源 ID 1，GPUI Windows 平台用于窗口/任务栏图标）与版本资源（`FileDescription=gTerm GPUI Shell`、`FileVersion/ProductVersion=0.0.0-dev.<short-sha>`）；`crates/yshell-gpui/src/main.rs` 加 `#![cfg_attr(windows, windows_subsystem = "windows")]`。旧 22:20 debug 构建只读 PE 检查：Subsystem=2、RT_GROUP_ICON #1（gterm.ico）、RT_VERSION `gTerm GPUI Shell`/`0.0.0-dev.c22c54a`；旧安装的 b6f7efa GPUI 为 Console（Subsystem=3）、无图标/版本资源。**源码已通过 cargo check/clippy（仅编译/静态检查），但尚未重建/验收新二进制。**
- **本轮 UI 大改最终状态（仅编译/静态检查，未运行测试）**：`cargo check --offline --workspace --all-targets` exit 0 无 warning、`cargo fmt --all --check` exit 0、`cargo clippy --offline --workspace --all-targets --all-features --locked -- -D warnings` exit 0 无 warning（按用户“只跑编译，不跑测试”）；Theme Editor 子页实时预览已接；工具窗/菜单/右键/选区/SFTP 等改动见 `docs/product/yshell-current-status.md` §2.8、`docs/design/main-shell.md` §17。**未运行任何测试、未提交、未实机验证/截图、未触发新 CI**。允许后需重建 4 个 exe 并验证 PE 资源、窗口子系统与 MSI 升级/干净安装。


### 3.6 2026-12-30 D78–D79：Host Key 按算法独立 + Slint 移除 / UI 更名 / 图标

- **Host Key**：`KnownHosts` 键从 `host:port` 改为 `(host, port, algorithm)`；同一主机 ED25519/ECDSA/RSA 各自保存/校验；新算法为 Unknown 首次信任而非 Changed；替换/Trust Once 只影响当前算法。旧 `known_hosts.toml` 单记录自动迁移；新格式同一 `host:port` 下按算法保存 SHA256 指纹。Host 管理器按 `host:port` 分组、组内每算法一条；Edit 只替换被编辑算法，Remove 仍按确认文案删除整组。
- **官方 UI 更名与 Slint 清理**：`crates/yshell-gpui` 的 `[[bin]]` 为 `gterm-ui`；`gterm` 只解析同目录 `gterm-ui`（`host::ensure::ShellKind::Ui`）；`xtask dist`/installers/portable/verify/打包模板全部用 `gterm-ui`。Slint `.slint`、旧 raster/brand 图标、`yshell-app` 9 个 Slint-only 文件、`ui_token_discipline.rs`/`status_kind_templates.rs`、`scripts/{e2e,i18n,ui-icons}`、`translations/**`、`xtask contrast` 已删除。保留 `ui/icons/svg`（GPUI 嵌入图标）与 `crates/yshell-ui`（仅 appearance tokens）。
- **图标/资源**：`crates/yshell-gpui/build.rs` 嵌入 `assets/icons/gterm-ui.ico` 为资源 ID 1（Explorer/Task Manager 的 UI 角色图标），`assets/icons/gterm.ico` 为资源 ID 2（运行时窗口/任务栏主图标）；vendored `gpui_platform_windows::platform::load_icon()` 改为按 ID 2 加载；PE `FileDescription=gTerm UI`、`InternalName/OriginalFilename=gterm-ui.exe`。实测 `target\debug\gterm-ui.exe` 有 2 个图标组，版本资源如上。
- **当前验证**：见第 3.1 测试快照；未实机、未截图、未重建发布物。
