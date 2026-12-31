# 后端 / Rust Agent 规则

> 更新：2026-12-30（`dev/win/gpui`；**当前版本 GPUI-only，官方 UI `gterm-ui`；Slint 源码/旧 bin/专属工具已删除；D78 Host Key 按算法独立**）  
> 适用范围：`crates/**`、`xtask/**`、配置 schema、协议与 runtime、测试与打包相关改动。  
> 旧 `docs-old/agents/backend.md` 仅历史参考。

## 0. 先读什么

- 范围/状态：[`../product/yshell-current-status.md`](../product/yshell-current-status.md)
- 架构/数据流/生命周期：[`../architecture/overview.md`](../architecture/overview.md)
- 迁移路线/矩阵：[`../migration/gpui-migration-plan.md`](../migration/gpui-migration-plan.md)
- 构建/测试：[`build-artifacts.md`](./build-artifacts.md)

## 1. 产品与架构边界

- 发布路径面向**应用内 SSH/SFTP**（`yshell-ssh` / `yshell-sftp` / `yshell-terminal`）；系统 `ssh`/`sftp` 或 Fake 后端不得当作完成度。
- **Host 是唯一权威**：会话/终端/布局/Settings/保存会话/密钥/日志等状态在 Host；Host 是唯一落盘者与清理者；Shell 只发 `UiCall` 读投影/快照。
- GPUI `gterm-ui` 是唯一官方 UI；Host 已为 GPUI 做必要集成（`host/ensure.rs`/`service.rs` 的 GPUI-only 启动、Stage A/B 的窗口/Settings/交互 Host 变更），除此之外不改 `yshell-app` 生产逻辑。GPUI 复用 Host、IPC、SSH/SFTP 后端、终端解析/CPU 渲染；**协议不改**。
- **D50/D79**：官方 GPUI UI `gterm-ui` 是当前版本唯一发布/启动 UI；GPUI 三 crate 在根 workspace，`xtask`/`dist`/安装器随包构建（共 **4 个 exe**：`gterm` + `gterm-ui` + worker + mcp）。旧 `gterm-ui-gpui` 与 Slint `gterm-ui` 源码/旧模块/专属测试脚本/翻译已全部删除（保留 `ui/icons/svg` 与仅含 appearance tokens 的 `crates/yshell-ui`）；UI 缺失/启动失败/附着前退出 → 明确失败、无回退。不要恢复 Slint 或旧二进制命名。
- “本版不做”与真缺口分开（status §3/§5）：前者不要偷偷做成半吊子入口；后者是待补，不写成已交付。
- 四角色（D38）：Host / SessionWorker（一连一进程）/ McpDaemon（可选，HTTP/SSE）/ Shell；Host-as-entry 默认 `gterm` 成为唯一 Host，只 spawn 官方 UI `gterm-ui`（D50/D79；无 Slint/旧名 fallback）；`--host` 仅 Host；`--shell` ensure+attach；`--attach` attach-only。细节与边界见架构文档。
- 安全：Host 仅 loopback + bridge token 握手；`--config-dir` 是唯一配置覆盖（不用 `YSHELL_*` 环境变量读配置）；不引入硬编码密钥/临时后门。
- `unsafe`：workspace `unsafe_code = "deny"`；不要为图省事打开。

## 2. Crate 边界（简图）

| Crate | 职责 |
|---|---|
| `yshell-app` | 进程入口/角色、Host 运行时与 IPC、SFTP/SSH 编排、配置落盘、打包入口；Slint Shell 源文件暂留磁盘但不编译（D50） |
| `yshell-ui` | 纯 Rust 的视图模型/命令/事件类型与 appearance（runtime 使用 appearance；GPUI 不依赖） |
| `yshell-ssh` / `yshell-sftp` | 连接/认证/known hosts/代理/PTY/隧道配置；SFTP 文件操作/传输队列状态机 |
| `yshell-terminal` | 终端解析、网格、CPU 字节光栅化/渲染（GPUI 使用） |
| `yshell-config` | 配置 schema、会话、密钥元数据等持久化形状 |
| `yshell-secret` / `yshell-logging` / `yshell-local` / `yshell-mcp` | 密钥、日志、本地 PTY、MCP |
| `yshell-gpui` / `yshell-gpui-host` / `yshell-gpui-wire` | GPUI Shell（Stage C 默认；Stage E D49 原生对话框/文本右键/动效/全单行 text_edit）；Host IPC 阻塞客户端；投影/快照 wire 切片；根 workspace 成员 |
| `yshell-test-support` / `xtask` | 测试辅助与仓库任务（fmt/clippy/test/ci/doctor/dist） |

- 跨 crate 依赖保持单向、职责清晰；UI 模型类型放 `yshell-gpui-wire`（GPUI）/ `yshell-ui`（runtime appearance）；协议细节放 ssh/sftp；不要在 app 里复制平行抽象。
- GPUI 运行时终端快照用 `yshell-gpui-host::wire::WireTerminalSnapshot`；`yshell-gpui-wire::terminal` 主要合同测试（P3 漂移风险，后续统一）。

## 3. Host / IPC 约定

- 协议（NDJSON、bridge 文件、handshake、消息类型、超时）见架构 §4；**本阶段不改协议**。若任务要求改 Host/协议：同步更新 `docs/architecture/overview.md`、wire 模型与合同测试、GPUI 端兼容性；不得只改一端（Slint 已不编译，D50）。
- 新增/修改 Host `ui_call`：必须在 `crates/yshell-app/src/host/runtime_dispatch.rs` 有真实实现；GPUI 侧映射见 `view/state.rs::suggested_host_call` 与 `main.rs::host_call_for_action`；bool 参数（如 `confirm_close_tabs_with`）不能编码成字符串。
- 窗口/Shell 附着：Host 维护窗口注册表、每窗口 tabs/投影/快照与 Shell 附着；GPUI 多窗口按 Host 分配的 window id 注册/聚焦（Stage B File→New Window、tab 迁窗、空副窗自动关闭）；`OpenWindow` 由 GPUI 原生多窗处理；attachment identity 每次 redial 独立派生（避免旧连接 `Detach` 拆新 attach）；长期 Host 侧按连接 id 的修复未做，改动前读架构 §7.3 与 `yshell-gpui-host/tests/reattach_race.rs`。
- Host 重启：worker 依 `AttachedHost(generation, host_pid)` 变化重跑 bootstrap；同 Host 重连只 refresh；3 次连续 tick 失败只 shutdown 退出，不 redial/detach/发 UiCall；Host 是唯一所有者。
- Shutdown：`stop_all_session_logging` → `set_window_count(0)` → `detach` → `shutdown`；GPUI worker 有界（1s grace + 最多 2.6s force）；`shutdown()` 幂等、非阻塞 UI 线程。
- 清理权只在 Host；Shell 不直接杀 worker/子进程；Host 死级联由平台机制（Windows Job Object / Linux PDEATHSIG / macOS watchdog）负责。
- 不做 Fake SSH / 系统 ssh 发布路径；不把临时验证桥/夹具（Stage E：仓库 `tools/tests/ssh-sftp-fixture` + `cargo xtask fixture`；其它 helper/证据仅项目 `tmp/`，不新建 `%TEMP%`）写成产品能力或入库。

## 4. 工程约定

- **MSRV / Edition**：workspace `Cargo.toml`（`rust-version = "1.92"`、edition 2021）。
- **检查入口**：`cargo xtask check` / `lint` / `test` / `ci`；Stage C 起 GPUI 已接入根 workspace，`cargo xtask build/test/lint` 覆盖三个 GPUI crate；局部用 `cargo test --offline -p yshell-gpui ... --target-dir target`（见 `build-artifacts.md`）。
- **离线 / SDK**：本机 `D:\SDK` 工具链（`CARGO_HOME=D:\SDK\cargo-home`、`RUSTUP_HOME=D:\SDK\rustup`、GNU stable + `D:\SDK\win-sdk-fxc\fxc.exe`、MSYS2）；GPUI 用 `--offline --target-dir target`；详见 [`build-artifacts.md`](./build-artifacts.md)。
- **构建目录**：仓库根 `target/`；不设 `CARGO_TARGET_DIR` 到仓库外；不建 `target-*`；不提交产物。
- **Live 测试**：需要真机 SSH 时用 xtask 的 live 选项 / `scripts/test-ssh/run.sh test`；默认 CI 以仓库 workflow 为准（`.github/workflows`）；GPUI 的 E2E 用仓库 `tools/tests/ssh-sftp-fixture` + `cargo xtask fixture`（真实协议 selftest；UI E2E 仍 verifier/manual）；临时证据在项目 `tmp/`。
- **配置**：改 schema 须考虑迁移与默认值；幽灵字段（有 schema 无接线）不要扩大，能删则对齐 status；配置只从 `--config-dir` 读，不用 `YSHELL_*` 环境变量。
- **测试**：主路径与失败路径都要覆盖；Host 侧改动至少跑相关 crate 测试 + `cargo xtask test`（时间允许）；GPUI 侧改动跑 `yshell-gpui` / `yshell-gpui-host` / `yshell-gpui-wire` 测试。GPUI 已设 `unsafe_code=deny` 与文档化的 dead_code/21 个命名 clippy 风格 allow（无 allow(warnings)），`clippy -D warnings` 已通过；不要新增 warning 或放宽 lint 而不记录。
- **日志/错误**：错误分类与用户可见文案保持现有约定；不吞错误、不伪造成功状态。

## 5. 与前端协作

- 仅改后端协议/行为但影响 UI 状态机时：同步更新 `docs/architecture/overview.md`、`docs/design/main-shell.md` 的状态说明，并确保投影层（runtime projection）与 `yshell-gpui-wire` 合同一致。
- 新增用户可见状态/错误：GPUI 要有对应展示；若属新页面/流程，先改 `docs/design/*`，不要用旧原型当设计。
- GPUI 需要的投影字段：优先复用 Host 现有 `AppProjection` 字段；不要在前端造字段/猜值；缺字段时在 Host 侧补投影并补 wire 合同测试。

## 6. 改动检查清单

1. 是否落在 status 允许范围？是缺口还是本版不做？
2. 是否遵守 Host 权威、协议不改、`yshell-app` 生产逻辑不擅改？如任务要求改 Host/协议，是否同步了两端/文档/合同测试？
3. 公共 API / 错误类型是否稳定、可测？是否引入 Fake/系统 ssh 发布路径？
4. 单测或 smoke 是否覆盖主路径与失败路径？GPUI 是否跑三套测试？是否记录了未验证项？
5. 构建是否 `--target-dir target`、未设 `CARGO_TARGET_DIR`、未提交产物/临时夹具？
6. 是否更新了 status / architecture / migration / design 相关文档？是否没有修改 `docs-old/`？


## Stage E 专项补充（2026-12-22；终审 PASS-with-notes / 已签收（verifier-11 task-91，report-stage-e.md））

- **GPUI UI/交互**：D49 原生对话框 full-bleed / native titlebar only / content-fit fixed-size modal（no resize/min/max）/ modeless Find+SessionsManager+QuickCommands / owner main disable for modal；新增 `view/text_edit.rs`、`view/text_context_menu.rs`、`view/motion.rs`（160/140ms、reduce_motion 立即）、`terminal_pointer.rs`/`terminal_scrollbar.rs`/`terminal_links.rs`；vendor `gpui_platform_windows` dead-key patch + D49 events/window guard；所有单行字段共享 text_edit/右键菜单（masked 禁 copy/cut）；Quick Groups、本地终端入口、Sessions inline rename、a11y F6 split/status/dock/Quick + UIA Invoke/ExpandCollapse/ListItem。**边界**：SessionEditor internal sublayers overlay；NVDA unavailable；mixed-DPI/second monitor；multiline PrivateKeys paste；OSC8；hosted CI/installer。

## Stage F 补充（2026-12-24；Stage E 余项，除发布外）

- 详见 [`docs/product/yshell-current-status.md`](../product/yshell-current-status.md) §2.6；证据 `tmp/stage-f/**`、`tmp/stage-f/verifier/REPORT.md`。
- Host/tunnel/SFTP：SOCKS5 RFC1929/CONNECT/BIND/UDP 0x07、auto-start+重连恢复、in-process 独立认证连接、remote-refused status；SFTP connect 可中断/各阶段 gate/`begin_commit` 保护提交段/整树 staged swap+rollback/orphan sweep/元数据/条目进度；每叶 terminal snapshot 协议（`GetPaneTerminalSnapshot`/`PaneTerminalSnapshot`）与 per-pane size sync；Q7 3 叶 live PASS。
- **identity-2 追加**：Q9 SFTP 叶内嵌真实渲染完成（wire per-leaf `sftp` 镜像含 `local_collapsed`、Host `SftpPaneProjection`、`SftpRenderScope`/`sftp_leaf_body`）；A1 后续 Auth/QuickCommands/prompts/SFTP 对话框 Tab 环完成。
- **identity-3 追加**：Settings 7 sections Tab 链（tabs/task-11）；L6 长文案 23→3（i18n round2，Host/Slint/po 同步）；BUG-G-1 Auth changed host-key 窗高 460→560（`tool_window.rs` content_size）。
- **NVDA/读屏用户确认无需求（N/A）**；**剩余边界：T4 UDP 仅 0x07/BIND 单测、GPUI 无 SOCKS5 凭据输入/kbdint 空 secret 二连、SFTP 单阻塞调用/commit 段不可取消、RemoteCopyFile/Tree percent -1、动效计时/真实 open_url/hover 形状未验证** 等。final = identity-3（fmt 后重建；GPUI 943/0/1、Host 607/0、xtask check PASS；verifier PASS-with-notes）。
- **D50 Slint-drop（2026-12-24）**：`host/ensure.rs` 仅 GPUI 候选（缺失 → 空/明确错误）；`host/service.rs` 删除候选索引与 `TryFallback`；`yshell-app/Cargo.toml` 删除 `slint`/`slint-build`/`copypasta`/`rfd`/`raw-window-handle` 与 features，`autobins=false`，移除 `gterm-ui` `[[bin]]`；`build.rs` 不再调用 `slint_build`；`lib.rs` 不再声明 Slint-only 模块与 `run_shell_role`；源文件暂留磁盘。D50 后门禁：`cargo check -p yshell-app --all-targets` PASS、`cargo test -p yshell-app --lib` **576/0**（原 607 含 31 个 Slint-only 模块测试）、`cargo test -p xtask` 30/0、`cargo xtask check` PASS；`cargo build -p yshell-app --bins` 只出 3 bin；`cargo tree -p yshell-app -i slint` 无匹配、Cargo.lock 无 slint/i-slint/rfd/copypasta。**未重建新 final/dist、未 verifier 复验**；旧 Stage E dist zip（5 exe）不能作为当前发布物。
- **Host/Backend**：Tunnels TunnelStart/Stop/Status + real forwarders；SFTP transfer_gate/Parked/Resume/staged part+backup/RemoteMove-Delete-Tree/late terminal guard；Quick groups config/sanitize/persist；-43 `channel.flush()` 移除；Saved-row target→open_saved_session；theme/font validation/persistence；env_config_guard test-only `YSHELL_TEST_*`；fixture harness `xtask/src/fixture.rs`。门禁：Host full 594/0/0、wire 47、gpui-host15、xtask30、xtask test/ci 1978/0/2、fixture selftest PASS；**Stage E dist zip 已重建 + verify PASS**；hosted CI/MSVC/Linux/macOS/`xtask test --live`/installers 边界。
