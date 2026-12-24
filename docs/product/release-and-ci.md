# 发布与 CI 现状

> 更新：2026-12-24（`spike/gpui-poc`，未 commit；**Stage F final identity-3 PASS-with-notes**；**D50：当前版本 GPUI-only，Slint 源码暂留磁盘但已移出编译/发布/启动链（无 feature 开关）**；D50 后尚未重建新 final/dist、未做 verifier 复验；Stage E / Phase 20 终审 PASS-with-notes / 已签收（verifier-11 task-91，report-stage-e.md；BUG-E1 修复后定向复验 PASS））  
> 性质：当前 `.github/workflows` 与 `xtask` 的事实摘要，不是 GPUI 迁移计划。**发布 4 个 exe：`gterm`（Host 入口）、`gterm-ui-gpui`（GPUI Shell，唯一 GUI）、`gterm-session-worker`、`gterm-mcp-daemon`。**  
> 旧 `docs-old/product/github-actions-release.md` 是历史详细版（2026-11 前后），与当前 workflow 冲突时以 `.github/workflows/*.yml` 与 `xtask/` 源码为准。

## 1. 逻辑在 xtask，workflow 只编排

- 本地与 CI 共用 `cargo xtask`（`xtask/`，纯 Rust）：`check`（fmt + clippy `-D warnings`）、`lint`、`test`、`ci`、`doctor`、`fixture`、`dist`、`checksums` 等。
- 发布物只由 `cargo xtask dist` 写入 `dist/`；不要手工复制 exe 进 `dist/`。
- Stage C 起根 workspace 有 **16 个 members**，包含 `yshell-gpui`、`yshell-gpui-host`、`yshell-gpui-wire` 与 `xtask`。GPUI 行为测试 Stage F identity-3 为 **943/0/1**、wire **47**（42+5）、gpui-host **15**；xtask **30/0**。
- **发布物为 4 个 exe**（`TargetOs::binary_names` / `ROLE_BINARY_NAMES`）：`gterm`（Host 入口）、`gterm-ui-gpui`（GPUI Shell）、`gterm-session-worker`、`gterm-mcp-daemon`。**没有** `gterm-ui`（Slint，已移出发布）与 `gterm-host.exe`。OS 安装器/portable 都装/打包这 4 个 sibling（Windows WXS、Linux RPM/deb、macOS staging、`packaging/PORTABLE.txt`、`crates/yshell-app/Cargo.toml` 的 deb assets、`tools/dist/verify-portable.ps1` 已同步）。
- `cargo xtask dist` 构建 `-p yshell-app -p yshell-gpui`，显式 `--bin gterm --bin gterm-ui-gpui --bin gterm-session-worker --bin gterm-mcp-daemon`（release、`--locked`、默认 features，**不带 `--all-features`**）；`yshell-app` 已无 `slint`/`slint-build` 依赖，`autobins = false`，`gterm-ui` 不在 `[[bin]]` 中。`--version` smoke 跳过 `gterm-ui-gpui`（无 metadata CLI，直接启动会进入 GUI 事件循环），其余 3 个仍 smoke。清单和 smoke-skip 规则有 xtask 单测。
- `cargo build -p yshell-app --bins` 只构建 `gterm`、`gterm-session-worker`、`gterm-mcp-daemon`；`cargo build -p yshell-app --bin gterm-ui` 报 `no bin target named gterm-ui`。GPUI Shell 由 `crates/yshell-gpui` 的 `[[bin]] gterm-ui-gpui` 构建。Slint 源文件（`src/bin/gterm-ui.rs`、`bootstrap.rs`、`remote_shell.rs`、`dialog_windows.rs` 等）仍留在磁盘上但不被 `mod`/`[[bin]]` 引用，不编译。
- GPUI 质量门禁：`yshell-gpui` 设置 `unsafe_code="deny"`（两处已文档化的 Win32 FFI 有局部 allow）和 `dead_code="allow"` + 21 个命名的 clippy 风格 allow（无 `allow(warnings)`）；`clippy -D warnings`（GPUI/wire/host）已通过。

## 2. Workflows（`.github/workflows/`）

| 文件 | 触发 | 内容 |
|---|---|---|
| `ci.yml` | **手动** `workflow_dispatch` | fmt/lint/deny（Ubuntu）；**`test` matrix**：windows-latest blocking `cargo xtask test`；ubuntu-latest/macos-latest `continue-on-error` prepared-unverified；**`fixture` job**（ubuntu-latest，setup-go from go.mod，`cargo xtask fixture --selftest`）；不是每次 push/PR 自动跑，hosted 未运行 |
| `build-artifacts.yml` | 可复用 `workflow_call` | 平台矩阵 6 项：Windows x86_64（`windows-latest`）/ arm64（`windows-11-arm`）、macOS x86_64 / arm64（`macos-latest`）、Linux x86_64（`ubuntu-latest`）/ arm64（`ubuntu-24.04-arm`）；各平台用 `cargo xtask dist --target <triple>` 构建 portable archive 与安装包（Windows msi / macOS dmg / Linux deb+rpm），上传 artifact 与 `SHA256SUMS.txt`；macOS 签名可选（未配则 ad-hoc） |
| `release.yml` | push tag `v*.*.*` | 先校验 tag 的 commit 在 `origin/main` 上；调用 `build-artifacts.yml` 并显式传入**全部 6 个平台**（Windows/Linux/macOS × amd64/arm64）；下载产物并创建 **非 draft** GitHub Release（`softprops/action-gh-release`），附 portable 包/安装包/`SHA256SUMS.txt` |
| `dev-build.yml` | 手动 `workflow_dispatch`（仅 `dev` / `dev/**` 分支） | 可选 OS `platform=auto/all/windows/macos/linux` 与架构 `arch=auto/all/amd64/arm64`；`auto` 从 `dev/<system>/<arch>/...` 分支名推断，否则组合所选 OS×架构（platform id 仍用 `windows-x86_64`、`macos-aarch64` 等发布命名）；构建所选 release artifacts，刷新**分支级 draft release**；不发布、不自动建 tag |

- 发布物/格式的细节与安装器要求见 `packaging/README.md`、`xtask/` 与各 workflow；本文件不复述完整矩阵。
- 本机发布构建用 `cargo xtask dist`（如 `--target x86_64-pc-windows-gnu --platform windows-x86_64 --formats portable`）；`cargo xtask doctor` 报告工具链/打包工具是否可用。
- Windows 打包：`windows-latest` 镜像自带 WiX v3；`windows-11-arm` 镜像没有。`build-artifacts.yml` 的 “Ensure WiX Toolset v3 (Windows)” 步骤在缺失时下载官方 `wixtoolset/wix3` v3.14.1 二进制包（SHA256 校验）并加入 `PATH`；该包是托管/x86 程序，在 ARM64 Windows 上经模拟运行。
- **已验证范围（D50 / Slint-drop，2026-12-24）**：`cargo check --offline -p yshell-app --all-targets` PASS；`cargo test --offline -p yshell-app --lib` **576 passed / 0 failed**（原 607 含 31 个 Slint-only 模块测试，这些模块不再编译）；`cargo test --offline -p xtask` **30/0**；`cargo xtask check` **PASS**（fmt --all --check + clippy workspace all-targets/all-features --locked -D warnings）；`cargo build --offline -p yshell-app --bins` 成功（3 bin）；`cargo build --offline -p yshell-gpui --bin gterm-ui-gpui` 成功；`cargo tree -p yshell-app -i slint` 无匹配、`cargo metadata --no-deps` 的 yshell-app 无 slint 依赖、Cargo.lock 无 slint/i-slint/rfd/copypasta 条目；集成测试 `role_binaries` 4/0、`host_process_smoke` 1/0。**Hosted CI（`dev` @ `b6f7efa`，run `51583899084`）**：手动 `Dev build`（`platform=all, arch=all`）六平台构建全部 success（windows-x86_64/aarch64、macos-x86_64/aarch64、linux-x86_64/aarch64），SHA256SUMS 与 Draft release（tag `dev`，draft，未发布）success；draft 含 14 个包 + `SHA256SUMS.txt`，下载核对 14/14 校验一致，6 个 portable 均 44 entries / 4 binaries（无 `gterm-ui.exe`）。`release.yml` 的六平台列表已配置但未实跑（未建 tag/Release）。**未重跑**：完整 `cargo xtask test`/`ci` 工作区套件（GPUI 代码未改，943/0/1 为 identity-3 结果）、本地 `xtask dist`、verifier。
- **2026-12-24 晚（MSI 同版本升级修复，已 push `dev`）**：`packaging/windows/gterm.wxs` 的 `<MajorUpgrade>` 加 `AllowSameVersionUpgrades="yes"`，dev MSI（数字版本均为 0.0.0、ProductCode 每构建变化）可覆盖旧安装，替换旧 `gterm.exe`（否则旧 Host 仍启动已移除的 Slint `gterm-ui`）；`xtask/src/installers.rs` 加 `msi_wxs_replaces_same_version_dev_builds` 测试。提交 `c22c54a` 已 push `dev`；手动 Dev build run `51601498178`（`platform=windows, arch=amd64`）**success**（已核对：head `c22c54a`，仅 `windows-x86_64` 构建 job，draft release 只有 Windows 包）；**只含该 MSI/xtask 修复，不含后续 UI 修复**。本轮 UI 大改（含 Theme Editor 实时预览）在工作树中已通过本地编译/静态检查（`cargo check`/`cargo fmt --check`/`cargo clippy -D warnings`，仅编译/静态检查，未运行任何测试），未提交、未实机验证，**未触发新 CI**；旧 run `51583899084` 六平台 success 仍为 `b6f7efa`。
- **Stage E portable dist 历史（已过期）**：`dist\gterm-0.0.0-dev.c3cc6a8-windows-x86_64-portable.zip` 35,705,006 B / sha256 `BB0378702A34C8C32FBFFC7FA4BB8573EF2456840CCCFB290D2C20AB5250FD1A`，2026-12-22 16:01:58 重建，45 entries / 5 exes / 4 CLI smokes，当时 `verify-portable.ps1` PASS。**D50 后尚未重建**：该 zip 仍含旧 Host 启动链与 `gterm-ui.exe`，不是当前版本发布物；发布前必须重建（预期 44 entries / 4 exes / 3 smokes）并 verify。日志 `tmp\stage-e-dist`。
- 当前 `verify-portable.ps1` 期望 4 exes：`gterm.exe`、`gterm-ui-gpui.exe`、`gterm-session-worker.exe`、`gterm-mcp-daemon.exe`；`PORTABLE.txt` 必须说明 `gterm-ui-gpui*` 且不得再出现 `gterm-ui*`；smoke 只跑 gterm/worker/mcp 的 `--version`。
- 当前 GitHub 手动 CI 的 `cargo xtask lint` 覆盖 GPUI；远端 runner 是否需额外系统库/arm64 工具链在本机无法验证，首次实际 CI 运行应先观察。不要手工伪造 CI 结果。hosted CI 未在本机运行；MSVC/Linux/macOS builds 未本地验证；`cargo xtask test --live` 未运行（Docker/POSIX）；安装器 MSI/deb/rpm/dmg 未重建。

## 3. 启动/回退策略（D50，GPUI-only）

- `gterm` 默认入口 = 唯一 Host + spawn GPUI Shell；`--host` 仍 headless；`--shell` ensure+attach；`--attach` attach-only。
- 候选只来自 Host 同目录的 `gterm-ui-gpui`（`host::ensure::shell_launch_candidates_for`）；GPUI sibling 缺失 → 空候选 → Host 报 `GUI Shell binary 'gterm-ui-gpui' is missing next to the Host entry; build the workspace binaries ... or reinstall` 并退出；spawn 失败 → 直接返回错误；GPUI 附着前退出 → `poll_children` + `shell_exit_outcome` → `shell_spawn_failed` → Host 报 `GPUI GUI Shell exited before attaching to the Host`；已附着 Shell 退出 → 请求 Host shutdown。
- **没有 Slint fallback**：`gterm-ui` 不在编译/发布/启动链中；`host/service.rs` 的 `TryFallback` 分支与候选索引已删除，`host/ensure.rs` 不再引用 `role_exe_for(ProcessRole::Shell)`（`host/roles.rs` 的 `ProcessRole::Shell → gterm-ui` 仅 legacy 解析保留）。
- Slint 源码与 `ui/**` 暂留磁盘（未删除），但不在 `yshell-app` 的 `Cargo.toml` 依赖、`build.rs`、`lib.rs` 模块树或 `[[bin]]` 中；`yshell-ui`（纯 Rust，runtime 使用其 appearance）保留。全量删除 Slint 源码可后续单独做；不要在没有任务时恢复编译或发布。

## 4. Stage E / Phase 20 历史记录（已被 D50 取代的部分仅作历史）

- **CI**：`.github/workflows/ci.yml` 新增 `test` job（windows-latest blocking `cargo xtask test`；ubuntu/macos `continue-on-error`，未验证）和 `fixture` job（setup-go 来自 go.mod，`cargo xtask fixture --selftest`）；workflow_dispatch；YAML 已用 yaml.v3 校验（test-20 work logs，历史）；WARN：hosted 运行未发生，不能写成已通过 CI。
- **Fixture harness**：`tools/tests/ssh-sftp-fixture/`（main.go/go.mod/go.sum/vendor ~2.5MB、test keys、README；Go≥1.26，`-mod=vendor GOPROXY=off`；真实 x/crypto/ssh + pkg/sftp v3；runtime `target/fixture/`）；`xtask/src/fixture.rs` + `cargo xtask fixture [--selftest|--serve|--no-build|--port]`；`cargo xtask doctor` 报 Go；selftest 实跑 PASS；fixture 不打包进 dist，不替代 live tests，不冒充产品后端（127.0.0.1 test-only）。
- **Debug 清理**：`YSHELL_TEST_INPROCESS_HOST` / in-process Slint debug 从生产路径移除；保留 `YSHELL_TEST_INPROCESS_SSH`/env_flag；guard test `inprocess_slint_debug_escape_hatch_stays_removed`；tunnel real fixture env renamed `YSHELL_TEST_TUNNEL_FIXTURE_PORT/ECHO_PORT`（env_config_guard 2/2 pass）。
- **Stage E 门禁（历史，D50 前）**：fmt --check exit0；`xtask check` PASS；GPUI 881/0/1；Host full 594/0/0；wire 42+5；gpui-host 15；xtask 30；`xtask test` 1978/0/2；`xtask ci` 1978/0/2；`fixture --selftest` PASS。
- **Stage E dist 状态（历史）**：已重建 + verify PASS（2026-12-22 16:01:58，after BUG-E1 fix）：`dist\gterm-0.0.0-dev.c3cc6a8-windows-x86_64-portable.zip` 35,705,006 B / sha256 `BB037870…`；45 entries、5 exes、4 CLI smokes、BUILD/README/PORTABLE 文档 PASS；release exe sha256：`gterm.exe 3BE9DF1B…A6FB`、`gterm-ui-gpui.exe 36FE9043…4267`、`gterm-ui.exe 95358826…9B`、`gterm-session-worker.exe 419A244A…5222`、`gterm-mcp-daemon.exe 9E54BEF7…84EF`；日志 `tmp\stage-e-dist`。该记录已被 D50 取代（旧 zip 未重建，不能作为当前发布物）。
- **边界**：hosted GitHub CI 未运行（Windows blocking；Ubuntu/macOS prepared continue-on-error）；MSVC/Linux/macOS builds 未本地验证；`cargo xtask test --live` 未运行（Docker missing/POSIX）；安装器 MSI/deb/rpm/dmg 未重建；11 个 Stage E 新 Slint `@tr` 未提取进 translations（Slint 已不编译/发布，对当前版本无影响）；`%TEMP%` 历史项目临时件清理进行中；新临时证据仅 `tmp/`（gitignored）并及时清理；无 commit。
