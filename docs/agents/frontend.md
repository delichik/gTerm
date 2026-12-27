# 前端 / GPUI Agent 规则

> 更新：2026-12-24（`spike/gpui-poc`；Stage F final identity-3；**D50：当前版本 GPUI-only，Slint 已移出编译/发布/启动链**）
> 适用范围：`crates/yshell-gpui/**`（GPUI Shell 迁移），以及与之相关的 `ui/icons/svg/**`、GPUI 投影/接线。  
- **D50：GPUI `gterm-ui-gpui` 是当前版本唯一发布/启动 UI**。Slint `gterm-ui` 源码与 `ui/**` 暂留磁盘作参考，但已移出 `yshell-app` 的编译/发布/启动链（无 feature 开关；不再回退）；除任务明确要求外不要改它们，也不要恢复其编译。旧 `docs-old/agents/frontend.md` 已失效。

## 0. 先读什么

1. [`../product/yshell-current-status.md`](../product/yshell-current-status.md) — 范围/状态/已知问题/决策；
2. [`../design/gpui-design-language.md`](../design/gpui-design-language.md) — GPUI v2 视觉/交互**唯一设计依据**；
3. [`../design/main-shell.md`](../design/main-shell.md) — 主壳结构与交互规范 + 验收清单；
4. [`../architecture/overview.md`](../architecture/overview.md) — Host/worker/数据流/重连/shutdown；
5. [`design.md`](./design.md)、[`build-artifacts.md`](./build-artifacts.md)。

**权威顺序**：用户最新决策/需求 > status + `docs/design/*` > 实现与测试 > `docs-old/`（只读历史，冲突时忽略）。

## 1. 方向与红线

- 用**官方 GPUI 0.3.0**（`gpui = "=0.3.0"` / `gpui_platform = "=0.3.0"`）按 GPUI 范式写 UI；**不用 Longbridge `gpui-kit`**。
- 视觉：中性 Zinc/石墨色、原生系统标题栏 + 窗口内菜单栏、紧凑工具栏、细边框、柔和 accent、SVG 图标（`ui/icons/svg`，`view/icons.rs`/`assets.rs`）、popup/context menu、modal、状态 chips。**不采用 WinUI3/Fluent 原型、Mica、自绘标题栏**；`docs-old/prototypes/**` 不作设计依据。
- **不破坏 Host 权威**：UI 不直接开 SSH/SFTP、不解析终端、不写配置、不本地改 Host 状态；不伪造状态/假行/假尺寸/假成功。
- 不改协议；不改 `yshell-app` 生产逻辑，除非任务明确要求。
- 不引入 Fake SSH / 系统 `ssh`/`sftp` 作为发布路径；临时验证桥不得写成完成度。
- 不 commit，除非用户明确要求；不改 git config、不 force push。

## 2. GPUI 工程约定

- 根 workspace 成员：`crates/yshell-gpui`（二进制 `gterm-ui-gpui`）、`crates/yshell-gpui-host`、`crates/yshell-gpui-wire`（Stage C 接入）；不依赖 Slint/`yshell-ui`。
- 构建/测试统一 `--target-dir target`（仓库根 `target/`）；不设 `CARGO_TARGET_DIR`；详见 [`build-artifacts.md`](./build-artifacts.md)。
- 分层：
  - `host_worker.rs`：唯一 IPC I/O 线程（连接、bootstrap、tick、刷新、心跳、重连、Host 重启、有界 shutdown、Copy/AutoCopy）。**UI 线程不阻塞、不直接碰 socket**。
  - `terminal_frame.rs`：`ShellProjection` → `ShellState`；Host 快照 → `yshell-terminal` 渲染 → `RenderImage`。
  - `terminal_input.rs` / `terminal_pointer.rs`：纯逻辑（无 GPUI 依赖），保持可单测。
  - `view/{shell.rs,state.rs,menu.rs,theme.rs,icons.rs}`：视图/状态/菜单模型/tokens/图标；`menu.rs` 保持纯模型可单测。
  - `assets.rs`：`ui/icons/svg/*.svg` 通过 `include_bytes!` 嵌入（49 个，其中 15 个 `session-*.svg`；20×20 viewBox、1.5 stroke、单色 alpha mask；theme tint）。
- Token 优先：颜色/间距/字号/圆角走 `view/theme.rs`；改 token 必须跑 `view::theme::tests`（对比度/层级/派生 accent），并同步 `docs/design/gpui-design-language.md`。
- 新动作：优先 `ShellAction` + `ShellAction::suggested_host_call`（Host 方法必须在 `crates/yshell-app/src/host/runtime_dispatch.rs` 真实存在）；bool/剪贴板/QC 提交等由 `main.rs::host_call_for_action` 特判（`ConfirmCloseTabs` 必须 JSON bool，不能字符串）。
- 每次 `UiCall` 后 Host 投影是权威：不要乐观隐藏/切换 Host 状态（例如关闭确认等 `close_tabs_confirm_visible` 清除；提交 QC 等 Host 投影关闭）。
- `ShellView::dispatch` 在 entity update lease 内：**不要在 action handler 里回读 `ShellView`**（会 panic）；需要的数据（QC 输入、tab id）由 view 在 dispatch 前带进 action。
- 视图本地状态仅限 chrome（popup、About、focus_mode、dock 本地开关、`dont_ask_again` 复选）；其余来自 Host。
- 事件顺序与优先级见 `main-shell.md` §13：close confirm > About > popup > QC > terminal；`stop_propagation` 防 WM_CHAR 双打；modal 期间不泄漏到终端/QC。
- 未迁移动作：保持可见、disabled、`action=None`、具体 hint；Stage B 已有 native ~400ms tooltip（菜单/行/部分 icon-only 控件）与 Alt mnemonic/Ctrl+Tab；不写假 handler，不显示假成功。范围外的“本版不做”入口不要顺手启用。
- 禁用 `unsafe`（workspace `unsafe_code = "deny"`）；不新增依赖除非任务明确且必要（不引 UI kit）。
- 保持 `cargo test --offline -p yshell-gpui --target-dir target` 通过（当前 730 passed/0 failed/1 ignored）；`clippy -D warnings`（含 wire/host）已通过；`yshell-gpui` 只有文档化的 `dead_code` + 21 个命名 clippy 风格 allow（无 `allow(warnings)`），不要新增 warning 或扩大 allow 而不记录。

## 3. 真实 E2E 与验证（不能只写单测）

1. **真实 Host**：默认路径是 `target/debug/gterm.exe --config-dir <临时目录>`（Host 只 spawn GPUI；GPUI 缺失/失败直接报错，无 Slint fallback）；也可手动 `gterm.exe --host ...` + `gterm-ui-gpui.exe --config-dir <同目录>`。真实 SSH 夹具配合；不要用假 Host/假投影；不要在同一 config dir 同时起默认 gterm 和手动 attach。
2. **真实 SSH 夹具**：外部 `%TEMP%` 的 Go SSH 服务（仅 127.0.0.1、确定性交互壳、PTY/window-change、ANSI/中文、临时 RSA 客户端密钥 + ECDSA host key、fingerprint 预置 `known_hosts.toml`）；夹具/helper/密钥不入库。不是产品后端/OS PTY。
3. **真实输入**：用 `PostMessageW` / `SendMessage`（非 ASCII 必须 W 版）或系统输入驱动 keydown / `WM_CHAR` / 鼠标 / 滚轮 / 剪贴板；用 Host `get_projection` / `get_terminal_snapshot` / helper 核对 Host 状态；不要只测纯函数。
4. **独立 verifier**：关键交互（关闭确认、IME、菜单/右键、模态优先级、chips、工具栏）由非实现者复测；记录 build 时间、配置目录、结果、截图；已知边界单列。
5. **回归**：终端拖选/复制/键盘/IME/QC/关闭确认/主题/重连不因 UI 改动回退；E2E 后确认壳/Host 退出、bridge 清理、stderr 无 panic。
6. **诚实**：未验证项（真实微软拼音/日文 IME、DPI≠1、真实 AltGr、组合键全量、非 Windows、独立 OS 工具窗除 Settings 外、UIA 交互等）写明；不把“已接线/可编译/单测通过”写成“已交付”；不把临时验证桥写成完成度。Stage B 多窗/分屏/D40 用户修正已由 verifier-11 终审签收。

## 4. 截图规则

- 用 `PrintWindow` 捕获，再用脚本**裁掉不可见窗口外圈黑边**；不把黑边带入文档/验收；不裁掉原生标题栏/窗口内容。
- `crates/yshell-gpui/docs/shell-v2-*.png` 是当前证据（Stage A/B 新图与 Phase 4–17 图，共 115 张：112×1280×831 + 3 张 native Settings 980×751（Stage C +6）；`shell-terminal.png` 等 v1 基线保留但不得冒充 v2）。后续视觉改动需重拍对应 v2 图并更新 `docs/design/gpui-design-language.md` §8 与 `crates/yshell-gpui/README.md`。
- 截图是证据，不是唯一验收；需与 Host 投影/输入 E2E 对照。

## 5. 文档

- 设计/交互变化先改 `docs/design/*`；范围/决策变化改 `docs/product/yshell-current-status.md`；进度/证据/未验证项改 `docs/migration/gpui-migration-plan.md`。
- 不修改 `docs-old/`；不引用不存在的文件；不把旧原型/旧 status 当权威。
- `crates/yshell-gpui/README.md` 是按 Phase 记录的长日志（最新到 Stage B，Stage C 由本次收尾追加）；当前事实以 `docs/product/yshell-current-status.md` + 当前代码为准，不要让它与新文档冲突。

## 6. 改动检查清单

1. 范围：属于已交付/进行中/真缺口/本版不做？不越界。
2. 设计：先更新 `docs/design/*`？用 theme token？SVG 图标？原生标题栏？不引 WinUI/Fluent/`gpui-kit`？
3. Host 权威：动作走真实 `UiCall`？bool/剪贴板/QC 特判正确？不伪造状态、不乐观隐藏？
4. 交互：Esc/外部点击关闭、modal 优先级、键盘/鼠标不泄漏、Enter 不确认、Ctrl+Q 已知例外有记录？
5. 验证：单测 + 真实 Host/SSH/真实输入 E2E + 独立 verifier（关键路径）+ 无黑边截图；未验证项写明？
6. 构建：`--target-dir target`、`--offline`；不设 `CARGO_TARGET_DIR`；不提交产物/临时夹具。
7. 文档：status / migration / design / agents 同步；不触碰 `docs-old/`。


## Stage E 专项补充（2026-12-22；终审 PASS-with-notes / 已签收（verifier-11 task-91，report-stage-e.md））

- **GPUI UI/交互**：D49 原生对话框 full-bleed / native titlebar only / content-fit fixed-size modal（no resize/min/max）/ modeless Find+SessionsManager+QuickCommands / owner main disable for modal；新增 `view/text_edit.rs`、`view/text_context_menu.rs`、`view/motion.rs`（160/140ms、reduce_motion 立即）、`terminal_pointer.rs`/`terminal_scrollbar.rs`/`terminal_links.rs`；vendor `gpui_platform_windows` dead-key patch + D49 events/window guard；所有单行字段共享 text_edit/右键菜单（masked 禁 copy/cut）；Quick Groups、本地终端入口、Sessions inline rename、a11y F6 split/status/dock/Quick + UIA Invoke/ExpandCollapse/ListItem。**边界**：SessionEditor internal sublayers overlay；NVDA unavailable；mixed-DPI/second monitor；multiline PrivateKeys paste；OSC8；hosted CI/installer。
- **Host/Backend**：Tunnels TunnelStart/Stop/Status + real forwarders；SFTP transfer_gate/Parked/Resume/staged part+backup/RemoteMove-Delete-Tree/late terminal guard；Quick groups config/sanitize/persist；-43 `channel.flush()` 移除；Saved-row target→open_saved_session；theme/font validation/persistence；env_config_guard test-only `YSHELL_TEST_*`；fixture harness `xtask/src/fixture.rs`。门禁：Host full 594/0/0、wire 47、gpui-host15、xtask30、xtask test/ci 1978/0/2、fixture selftest PASS；**Stage E dist zip 已重建 + verify PASS**；hosted CI/MSVC/Linux/macOS/`xtask test --live`/installers 边界。

## Stage F 补充（2026-12-24；Stage E 余项，除发布外）

- 范围/结果/边界以 [`docs/product/yshell-current-status.md`](../product/yshell-current-status.md) §2.6 为准；证据 `tmp/stage-f/**`、独立 verifier `tmp/stage-f/verifier/REPORT.md`。
- GPUI 新增/改动：多行 `text_edit`（Private Keys 粘贴区）；IME inline preedit（`view/ime_preedit.rs` 工具窗 paint scope/终端 overlay/Auth/Logging/QC 等）；OSC 8/悬停/键盘打开、wrapped 三击、每叶滚动条、逐叶 Sync banner、splitter ghost/Esc、动态 Move 标签、每叶独立终端快照（>2 叶 Q7）、SFTP 叶内嵌真实 SFTP 工具（Q9 完成；wire per-leaf `sftp` + `SftpRenderScope` 参数化）；Find/Logging/SessionsManager + Auth/QuickCommands/prompts/SFTP 对话框 + **Settings 7 sections（identity-3）** Tab 焦点环；i18n 1581 Slint/raw/New Tab/长文案 23→3；BUG-G-1 host-key changed 窗高 460→560 修复。**NVDA/读屏用户确认无需求（N/A）**；a11y/Tab 仅少量边界（Settings 无自动 scrollIntoView、分段 ←/→ 等）、i18n 长说明仅剩 3 条、Tunnels UDP 真实中继等仍为边界（status §2.6/§3）。

## D50 补充（2026-12-24）

- 当前版本 GPUI-only：Slint 源码暂留磁盘但已移出编译/发布/启动链（无 feature 开关）；`yshell-app` 不再依赖 `slint`/`slint-build`，`build.rs` 不再编译 `ui/main_window.slint`，`lib.rs` 不再声明 Slint-only 模块；`gterm` 只 spawn `gterm-ui-gpui`，缺失/失败/附着前退出直接报错。
- D50 后尚未重建 GPUI/Host 新二进制或新 final（当前 final 仍为 identity-3），也未重建 dist/复验；GPUI 源码未改。改 UI 后仍按 `cargo test --offline -p yshell-gpui --target-dir target` + 真实 E2E 验证。
