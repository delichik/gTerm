# 架构概览（当前实际）

> 更新：2026-12-27（`spike/gpui-poc`，未 commit；**当前：2026-12-27 新连接能力工作面 D60–D67 代码已落地（encoding/transport/Host/GPUI/SSH 算法等）；编译与静态门禁已通过（2026-12-27），自动测试通过（2503 passed / 0 failed / 2 ignored），未实机/未验收**；历史 Stage F final identity-3 PASS-with-notes；**D50：当前版本 GPUI-only；Slint 源码暂留磁盘但已移出编译、发布与启动链**；Stage E / Phase 20 终审 PASS-with-notes / 已签收（verifier-11 task-91，report-stage-e.md；BUG-E1 修复后定向复验 PASS）；Stage D/C/B/A 已签收）
> 性质：**当前代码事实**的架构说明，不是旧愿景或目标蓝图。范围结论以 [`../product/yshell-current-status.md`](../product/yshell-current-status.md) 为准；GPUI 设计见 [`../design/`](../design/gpui-design-language.md)。  
> 旧 `docs-old/prototypes/process-architecture.md` 等只作历史参考；与本文冲突时忽略旧文。
> **2026-12-27 新连接能力工作面（D60–D67；代码已落地；编译与静态门禁已通过（2026-12-27），自动测试通过（2503 passed / 0 failed / 2 ignored），未实机/未验收）**：新页面本地默认 shell、per-tab 连接层、Host 目标路由、断开回退/重连、统一编码 `yshell-encoding`、Telnet/串口传输 `yshell-transport`、SSH 算法策略（`yshell-ssh`）、保存会话类型扩展与移除 Connect All、GPUI 连接工具栏/协议表单。见文末增补；细节按当前工作树代码核对；编译与静态门禁已通过，自动测试通过（2503 passed / 0 failed / 2 ignored），未实机/未验收。
> **2026-12-28 本轮交互整改（用户决定；本轮源码改动，已编译未测试未实机）**：终端滚轮即时跟手、Settings 信息架构/数字文本框/枚举下拉、Session Editor 一致性与标准编辑、菜单前导槽与工具条分组、MCP 移除 `session_run` 并改按键式输入 + 仅 SSH 的 SFTP 上传/下载、Windows MSI 卸载默认保留数据。模块级接线见文末增补；本轮已运行 cargo check --offline --workspace --all-targets 与 cargo build --offline --workspace 并通过，未运行测试或 cargo fmt，未实机/未截图/未验收，不写成已交付/已验证。

---

## 1. 一句话

**Host 是唯一权威**：它拥有运行时、会话、终端网格、窗口注册表、配置落盘与清理权。Shell 只负责 UI：读 Host 投影与终端快照、发 `UiCall`，不直接连 SSH/SFTP、不解析终端、不写配置。当前版本（D50）**只发布/启动 GPUI `gterm-ui-gpui`**；Slint `gterm-ui` 的源码暂留磁盘，但已移出编译、发布包和启动链（没有 feature 开关）。所有窗口继续使用 OS 原生标题栏/窗口 chrome（D47）。

---

## 2. 进程/角色模型（D38，Stage C 更新）

```
                  ┌──────────────────────────────┐
                  │ Host（gterm；--host / 默认入口）│
                  │  AppRuntime 权威状态 / 会话     │
                  │  窗口注册表 / 配置唯一落盘      │
                  │  Shell 附着管理 / 清理权        │
                  └───────┬───────────┬──────────┘
             loopback IPC │           │ spawn（每连接）
                          │           ▼
                          │   ┌───────────────────────┐
                          │   │ SessionWorker（1 连接 1 进程）│
                          │   │ SSH/SFTP/PTY/终端解析/渲染 │
                          │   └───────────────────────┘
                          │   ┌───────────────────────┐
                          │   │ McpDaemon（可选，单例）  │
                          │   │ HTTP/SSE MCP 服务      │
                          │   └───────────────────────┘
                          ▼
        ┌────────────────────────────────────────┐
        │ Shell（纯 UI，GPUI-only）                │
        │  GPUI `gterm-ui-gpui`                    │
        │  原生 OS 窗口；多窗口/分屏；读投影+快照   │
        └────────────────────────────────────────┘
```

| 角色 | 入口 | 职责 | 备注 |
|---|---|---|---|
| **Host** | `gterm`（默认即 Host 入口；`--host` 仅 Host；`--shell` ensure+attach；`--attach` attach-only） | 拥有 `AppRuntime`；会话/标签/终端网格/布局/Settings/保存会话/密钥/日志等权威状态；窗口注册表；spawn SessionWorker / McpDaemon / GUI Shell；唯一落盘者；零窗口 → 关机（非常驻；Windows GUI Host 常驻托盘时保留 Host/MCP，见文末 2026-12-26 晚增补） | 一个 config dir 只有一个 Host（单实例锁）；默认入口先起 Host 并由 Host spawn GUI；二次启动请求已有 Host 开新窗后退出 |
| **SessionWorker** | `gterm-session-worker --session-worker <id> ...`（Host spawn） | 一个连接一个进程；跑 SSH/SFTP/终端运行时；与 Host 走 session IPC；退出经投影变 Failed | Stage E 加 TunnelStart/Stop/Status 专属控制 tunnel thread（不改 shell/SFTP 主逻辑） |
| **McpDaemon** | `gterm-mcp-daemon ...`（Host spawn，可选） | MCP HTTP/SSE（Streamable HTTP + Legacy SSE）；默认关闭；全局可见 session；`session_input`/`session_send_key`/blocker 等（2026-12-28 移除 `session_run`、新增仅 SSH 的 `sftp_upload`/`sftp_download`，见文末增补） | Settings → MCP 控制；不代填密码/host key |
| **Shell（GPUI，唯一）** | `gterm-ui-gpui --config-dir <dir> --attach`（Host spawn） | 根 workspace 内的正式 UI；真实多窗口/分屏、每窗独立投影/终端快照；菜单/右键、19 个原生 D47 独立工具窗（Settings/Auth/Editor/SFTP/管理器/提示/prompts 等，Stage E D49 full-bleed/固定模态或 Find/SessionsManager/QuickCommands 无模式；旧 in-shell fallback 仍保留） 页面；读投影+快照、发 `UiCall` | 不自行启动 Host；只 Windows 实机验收 |
| **Slint Shell（legacy，未编译）** | 无发布入口 | 源码（`bootstrap.rs`、`remote_shell.rs`、`dialog_windows.rs` 等与 `src/bin/gterm-ui.rs`）暂留磁盘作参考；已从 `yshell-app` 的 `Cargo.toml`/`lib.rs` 移除，不编译、不打包、不启动 | D50：不再有 fallback；全量删除源码可后续单独做 |

- **发布 4 个二进制**：`gterm`（Host 入口）、`gterm-ui-gpui`（GPUI Shell）、`gterm-session-worker`、`gterm-mcp-daemon`。`gterm-ui`（Slint）不发布；`gterm-ui-gpui` 与 `gterm` 同目录（sibling lookup），安装器/portable 一并安装；没有 `gterm-host.exe`。
- Host 死级联：Windows Job Object（`KILL_ON_JOB_CLOSE`）/ Linux `PR_SET_PDEATHSIG` / macOS parent-pid watchdog；子进程 IPC EOF/父进程存活检测自退；无持久 run-state。
- **默认启动（GPUI-only）**：`gterm` 无参数 = 成为该 config dir 唯一 Host + spawn GUI。`host::ensure::shell_launch_candidates_for` 只返回 Host 同目录真实存在的 `gterm-ui-gpui`；GPUI sibling 缺失时返回空候选，Host 明确报错（`GUI Shell binary 'gterm-ui-gpui' is missing next to the Host entry...`）并退出；GPUI spawn 失败直接报错；GPUI 在附着前退出时 `HostService::poll_children` + `shell_exit_outcome` 标记 `shell_spawn_failed` 并报错。不再有 Slint fallback。`--host` 不 spawn Shell。Shell 已成功附着后退出仍沿原有规则请求 Host shutdown。
- GPUI Shell 以 `--config-dir <dir> --attach` 接收协议参数；其 `main.rs` 读取 `--config-dir`，`--version` 不是其 CLI（因此 dist smoke 跳过它）。

---

## 3. Host 权威与边界

| 边界 | 规则 |
|---|---|
| 状态 | 标签、活动标签、终端网格/选区、保存会话树、Tunnels 行、布局/dock 可见性、App theme/accent、状态文字、关闭确认、分屏/window 注册表等均由 Host 投影给出；GPUI 不本地改 Host 状态 |
| 落盘 | 配置/会话/密钥/日志等只有 Host 写；Shell 无落盘权；Settings 草稿由 Shell 管理，Save/Close 仍走 Host `UiCall`（GPUI Stage B 起 Settings 原生独立工具窗的生命周期亦由 Host open/close 驱动） |
| 终端 | Host 拥有 PTY/SSH 通道、终端解析、网格与 CPU 字节光栅化；GPUI 只把每窗/每叶快照交给 `yshell-terminal::TerminalRenderer` 生成位图并显示；终端颜色/字体来自 Host 快照/渲染器，不被 app theme 改写 |
| 输入 | GPUI 不自行编码 VT：keydown/IME/paste 经 `map_key`/适配层转成 Host `UiCall`（`send_active_terminal_key_fast` / `send_active_terminal_input` / `paste_text_into_terminal*` / selection `*_fast` 等）；Host 负责最终编码/写入 PTY。分屏时仅聚焦叶接收输入 |
| 窗口 | Host 维护窗口注册表 + 每窗口投影/活动标签/tabs；GPUI 以原生 OS 多窗口（File→New Window；tab Move to New Window/Main Window），主窗之外的空副窗自动关闭；窗口级关闭确认由 Host/Shell 决定（Enter/Space 不确认，仅鼠标/Esc 取消） |
| 协议 | 不改：`host-bridge.json` + 现有 NDJSON 消息；`yshell-app` / `yshell-gpui-host` 之间协议形状不变；Stage A/B/C 扩展的字段在既有投影/`UiCall` 形状内 |
| 清理 | Host 是唯一清理者；Shell 只发 `set_window_count(0)`/`detach`/`shutdown` 请求；3 次连续 tick 失败后 GPUI worker 只 `shutdown` 退出，不 redial、不 detach、不再发 UiCall |

---

## 4. Shell IPC（协议不改）

- 发现：Host 在 `{config_dir}/host-bridge.json` 发布 `{ host, port, token, generation }`（仅监听后出现）；客户端 `connect_when_ready` 轮询（GPUI worker 可取消，每 50ms 查命令通道，最长 15s）。
- 传输：loopback TCP + NDJSON（一行一条 JSON）；握手 `token\nshell\n`。
- 消息（`crates/yshell-gpui-host/src/client.rs` 的 `ShellToHost` / `HostToShell`，与 `crates/yshell-app/src/host/shell_ipc.rs` 对齐）：
  - `Attach { pid, window_count }` → `Attached { generation, host_pid }`；
  - `UiCall { id, method, args }` → `UiCallResult`（Host 方法表见 `crates/yshell-app/src/host/runtime_dispatch.rs`）；
  - `HostTick { id }` → `HostTickResult { dirty, window_count, shutdown, ui_dirty?, terminal_dirty? }`（后两个为新增可选字段；缺字段的旧 Host 按两者都等于 `dirty` 兼容）；
  - `GetProjection { id, window_id }` / `GetTerminalSnapshot { id, window_id, ... }`；
  - `RegisterWindow` / `FocusWindow` / `AllocateWindow` / `ForgetWindow` / `MoveTabToNewWindow` / `MoveTabToMainWindow` / `RequestCloseWindow` / `ConfirmCloseWindow` 等窗口生命周期调用（Stage B multiwindow；见 `runtime_dispatch.rs`）；
  - 单向：`SetWindowCount { count }`、`Heartbeat { window_count, ... }`、`Detach { ... }`；
  - 异步通知：`OpenWindow`（可能先于任意回复到达；客户端在 Attach/请求期间跳过并 `take_open_window()` 暴露）。
- 错误：Host 错误回复（`Err{message}`、超时等）**无 request id**，直接映射 `HostClientError::Remote`（不重试，保持连接）；reply id 不匹配为 `Protocol`（保持连接）；读写失败/解码失败/超时 → 重连 + 重新 Attach **一次**（用最后的 `window_count`）。
- 客户端超时（与 Host 侧不同）：`ui_call` 60s（Host 等 120s）、`host_tick` 5s（Host 30s）、查询 15s、attach 10s；可 `connect_with_timeouts` 覆盖。
- 设计：所有 IPC 在专用 I/O worker 线程（`host_worker.rs`），UI 线程不阻塞；`shutdown()` 不等待状态锁并关闭 socket 克隆句柄，让阻塞读写立即醒（`Closed`）。

---

## 5. GPUI 侧代码边界

| 路径 | 职责 | 备注 |
|---|---|---|
| `crates/yshell-gpui/` | GPUI Shell 二进制 `gterm-ui-gpui`；**根 workspace 成员** | `gpui = "=0.3.0"` / `gpui_platform = "=0.3.0"`；根 `Cargo.toml` 的 `[patch.crates-io]` 指向 `crates/yshell-gpui/vendor/gpui` 与 `vendor/gpui-macros`；vendor gpui 将 `icu_segmenter` 放宽至 2.2.0（所用 segment API 不变；Slint 已移出编译） |
| `src/main.rs` | 多窗口 registry/打开/关闭/迁窗、事件泵、window→host 映射、`ShellAction` → Host 调用、键盘/IME/滚轮/鼠标/剪贴板、原生工具窗生命周期（Stage B/C） | `host_call_for_action` 特判 bool/QC/剪贴板/Quit/分屏等；Settings `OpenSettings` 开独立 `gTerm - Settings` 原生窗口，并在打开前发 Host `open_settings_appearance` |
| `src/host_worker.rs` | 唯一 IPC I/O 线程：连接、bootstrap、tick、重连、Host 重启检测、per-window 投影/主副快照、心跳、有界 shutdown、AutoCopySelection、CopySelection | 见 §7–§9 |
| `src/terminal_frame.rs` | `ShellProjection` → `ShellState`；Host 终端快照 → `TerminalPainter`（`yshell-terminal` 渲染）→ `RenderImage`（BGRA）+ cell metrics + background | 运行时快照类型是 `yshell-gpui-host::wire::WireTerminalSnapshot`；Stage B 每窗/分屏副快照 |
| `src/terminal_input.rs` | 纯键映射、AltGr/死键、剪贴板语义、滚轮步进、IME commit 适配、`claims_keydown`、paste UI call | 无 GPUI 依赖，可单测 |
| `src/terminal_pointer.rs` | 纯指针几何与拖选/双击/三击/单击手势状态机（clamp 到网格/窗口） | 无 GPUI 依赖，可单测 |
| `src/view/shell.rs` | `ShellView`：渲染主壳/工具窗/分屏/各管理器，键盘/指针/IME 路由与多层 overlay 优先级 | 主壳 v2 + Phase 4–17 已实现（含 Stage A/B 新页；Stage C 仅接入/清理 lint） |
| `src/view/state.rs` | `ShellState` / `ShellAction` / `ShellFlags` / `DockState` / 分屏/窗口/工具状态 | `MenuId` 为旧遗留，菜单 v2 用 `menu.rs::TopMenu` |
| `src/view/{theme.rs,icons.rs}`、`src/assets.rs` | v2 tokens、SVG 图标（`ui/icons/svg/*.svg`）、`Assets` 注册 | 颜色/间距/字号/圆角以 `view/theme.rs` 为准 |
| `src/view/{menu.rs,split_workspace.rs,panel_drag.rs,tool_window.rs,window_manager.rs,accessibility.rs,language.rs,sync_input.rs,...}` | 菜单/分屏几何/D40 仅按钮拖拽/原生工具窗/关闭确认/AccessKit 模型/语言/同步输入与各管理器视图 | 纯模型尽量独立可单测 |
| `crates/yshell-gpui-host/` | 阻塞式、仅传输层的 Host Shell IPC 客户端；根 workspace 成员 | `HostShellClient`、`AttachedHost`、attachment identity、可中断 shutdown、`local_socket` / `reattach_race` 测试、`examples/host_restart_probe.rs`；不依赖 Slint/GPUI/async |
| `crates/yshell-gpui-wire/` | Host 投影/终端快照的 serde 只读切片（Stage A/B/C 的全部投影组）；根 workspace 成员 | 合同测试 40 + terminal 5 = 45；运行时投影经 `yshell-gpui-host::wire` 的 `ShellProjection`，`yshell-gpui-wire` 主要做合同/切片 |
| `spikes/gpui-poc/` | 更早静态帧 PoC | **仅历史**，非产品代码 |

- Stage C 的 `yshell-gpui` 根 workspace 集成后，测试用 `cargo test --offline --target-dir target -p yshell-gpui`（或 `-p yshell-gpui-wire -p yshell-gpui-host`）。源码设 `unsafe_code="deny"`（两处已文档化的 Win32 FFI 有局部允许）+ 文档化的 `dead_code="allow"` 与 21 个命名 clippy 风格 allow（没有 `allow(warnings)`）；`cargo clippy -p yshell-gpui -p yshell-gpui-wire -p yshell-gpui-host --all-targets --all-features -- -D warnings` 通过。
- Stage A/B 新增的 Host 生产逻辑（SFTP 远端操作、Connect All、Quick Commands、Theme/Language、多窗、Settings Appearance open/close 等）已经在 `yshell-app` resolver; 其他未要求的路径不改；协议形状不变。

---

## 6. GPUI 数据流

### 6.1 启动 bootstrap（当前按 window）

`host_worker::spawn(config_dir)` 的 I/O 线程：`connect_when_ready(15s)` → attach → `prepare_desktop_startup_projection` / `prepare_desktop_startup_workspace` / `request_master_password_unlock` → `register_window(window_id)` → `focus_window(window_id)` → 首次 `get_projection(window_id)` + 主/副终端快照刷新 → tick 循环。首窗口走 window 0；Stage B 的多窗口/分屏按 Host 分配的 window id（每个 GPUI 原生窗一个）及每窗口 tabs/splitters 请求投影与快照；`window_count` 随主窗/副窗注册变化。

### 6.2 渲染

```
Host get_projection(window_id) ──JSON──▶ HostShellClient ──▶ HostEvent::Projection
  └─ terminal_frame::state_from_projection ──▶ ShellState ──▶ ShellView::render
Host get_terminal_snapshot(window_id,false) ──▶ WireTerminalSnapshot
  └─ TerminalPainter（yshell-terminal 解析/渲染）──▶ RenderImage + logical size + cell metrics + background
     └─ TerminalSlot::Image ──▶ workspace 1:1 显示（不拉伸）；分屏时聚焦叶为主快照，其它叶使用 Host 副快照
```

- 投影/快照只在 worker 线程请求，经 channel 交 UI；UI 线程不阻塞。`ShellState` 是投影的只读映射；`ShellView` 用 GPUI 元素构建；主题由 Host app theme + OS 外观解析；快照无数据时 `TerminalSlot::Empty`。
- Stage B 新增：多窗口各自状态/快照，workspace split leaves（每叶 tab strip、focus 蓝边、splitter 拖拽 `set_split_ratio`、Close Current Pane、Move to Pane N），每窗口关闭/退出确认；Settings as independent native window uses `gTerm - Settings` titlebar（D47）。
- D40（用户修正 task-53）：仅 28×28 tool-stripe visibility button 可拖拽，PANE/header/body/edge 不可拖；目标高亮是与按钮同尺寸的 28×28 border-only accent outline（含空槽 placeholder），drop 发 `panel_action(move-<slot>)` 并持久化；旧 Host positional drag/大框/width-resize UI 不再被 GPUI 消费。

### 6.3 输入

- keydown → `terminal_input::map_key` → Host `send_active_terminal_key_fast` / `send_active_terminal_input`；`claims_keydown` 防 WM_CHAR 双打；Ctrl+C/V/Shift+Insert/滚轮/IME commit 等走既有 Host 语义。
- `ShellView: EntityInputHandler`：commit → `send_active_terminal_input`；composition 只记 preedit 不发送；平台 paste → `paste_text_into_terminal`。真实微软拼音/日文 IME 仍未实机验证。
- 鼠标选择/拖选/双击/三击/单击与 auto-copy 在 Stage 之前已迁；分屏聚焦叶才收键盘/终端事件；modal/overlay 优先级见 `main-shell.md`（Auth/Known Hosts/Proxies/Theme/Private Keys/Folder/Session Editor/Find/Logging/Settings 等）。Stage B 新增快捷键/焦点：Alt mnemonic chips、Ctrl+Tab、native tooltip；AccessKit roles/labels。
- 每次 `UiCall` 后强制重新读投影；不乐观改 Host 状态；bool 参数（如 `confirm_close_tabs_with([bool])`、`toggle_private_keys_remember_import_passphrase([bool])`）必须 JSON bool，不能字符串。

### 6.4 鼠标选择 / AutoCopy（既有）

- 左键按下 → `*_selection_at_fast`；移动 → `update`（capture 阶段；拖出终端/窗口 clamp）；释放 → `finish`；双击 → `select_word_in_active_terminal_at_fast`；单击清除；三击普通 begin/end。`Finish` 后按 auto-copy 配置写 OS 剪贴板；关闭则只高亮。
- 坐标：窗口逻辑像素 → 减 workspace origin → 乘 window scale → 除物理 cell size 得 Host 网格位置；多叶按 leaf rect。

---

## 7. 生命周期：tick、重连、Host 重启

### 7.1 tick 循环（约 16ms）

- `host_tick()`；`take_open_window()` → Host 转发的 `OpenWindow` 通知 → 多窗口情况下 open/allocate 原生窗；`tick.shutdown` → 退出循环并关闭。
- `ui_dirty`（projection/UI/工具窗可见状态变化，含 UI 指纹变化）、`force_refresh`（UiCall 后、刷新失败、tick 恢复）或 Host 重启 → 刷新对应窗口的 `get_projection` + 终端快照；**仅 `terminal_dirty`（终端输出/帧变化）→ 只刷新终端快照，不再重拉整份 projection**（worker 缓存最新 projection 驱动 split leaf 去重）。缺字段旧 Host 回退为两者都等于 `dirty`；聚合 `dirty` 仍为两者 OR，旧 `host_tick()` 语义不变。
- 心跳：首个成功 tick 后约每 2s `heartbeat(window_count)`；连续 3 次 tick 失败 → `shutdown()` 并退出（Host 是唯一所有者，不 redial/detach/发 UiCall）。

### 7.2 Host 重启 vs 同 Host 重连

- 每次成功 tick 比较 `client.attached_host()`（`AttachedHost(generation, host_pid)`）与启动值；变化 = Host 重启 → 重跑 bootstrap（`prepare_*`、`request_master_password_unlock`、重新注册/聚焦窗口、刷新、`set_window_count`），同 Host 重连只 refresh；bootstrap 失败下 tick 重试。真实 Host 重启恢复测试在 `host_worker::tests`（ignored，手动跑）。

### 7.3 attachment identity（重连竞态修复）

- Host `ShellRegistry` 以 attach key 维护；旧连接 teardown 可能晚到。GPUI 客户端**每次 redial 使用独立 attachment identity**（首次用 OS pid），`Heartbeat`/`Detach` 携带当前 attachment；协议不改。测试 `reattach_race.rs` + 真实 Host 复现通过。长期更干净的 Host 按连接 id 去 detach 方案未改。

---

## 8. 有界 shutdown

- 正常序列（worker 线程）：`stop_all_session_logging` → `set_window_count(0)` → `detach()` → `shutdown()`（关闭连接，退出 worker）。
- `HostWorker::shutdown`：发 Shutdown 命令，最多等 1s；慢 UiCall 时直接关闭底层 client 让阻塞读写醒来；dial 在途再等最多 2.6s；重复调用/Drop 幂等。
- 触发：关主窗（Stage B 多窗口：其他窗仍保留，最后主窗关闭才退出所有工具窗/worker）、Quit action / Ctrl+Q（立即退出；modal 例外仍是文档化边界）、3 次 tick 失败、HostEvent::Exited。
- 实测：早期正常关窗约 2.1–2.2s；Stage B 多窗口关闭/退出确认（Enter/Space 不确认、Esc 取消、鼠标确认）与最后 connected 窗口的退出提示 + 取消/退出路径由 verifier-11 实测 PASS；无 panic/stderr。

---

## 9. Stage B/C 窗口、分屏与发布边界

- 原生 OS 多窗口（Stage B）：File→New Window、每窗独立 Host window id 与 tabs/投影/快照、Tab→Move to New Window / Move to Main Window（空副窗自动关闭）、window-level close confirmation；**只有 Settings 是独立原生工具窗**（`gTerm - Settings`，单实例）。Logging/Find/Auth/Session Editor/Folder Editor/各 Tools 管理器仍为 in-shell modal（真实剩余缺口）。
- 分屏（Stage B）：一窗内真实两叶布局，Host split APIs/rects/tabs/splitters，主副快照；边界：>2 叶共用副快照；sync banner 不逐叶；SFTP 叶 honest notice；splitter drag 无 Esc/无本地 ghost；无 tab drag-to-split；Move to Pane N 静态标签。
- D40/拖拽：仅 28×28 显隐按钮可拖；不实现旧的 width resize/大蓝框；OS Explorer/应用内其它拖放、tab 拖出成新窗仍未迁。
- i18n：静态 UI 实时 zh-CN/en-US + 48 primary status kinds；transfers/find/logging 动态中文与未知 Host 英文仍残留（未完整动态本地化）。
- A11y：native tooltip (~400ms)、Alt+F/E/S/V/T/H + chips、Ctrl+Tab、AccessKit roles/labels/expanded/keyshortcuts；未做 UIA/NVDA 交互验证、无 aria-disabled、无完整 Tab 遍历、长菜单字母有限。
- 发布（Stage C 历史）：根 workspace 16 members；`cargo xtask build/test/lint` 覆盖 GPUI；`cargo xtask dist --formats portable` 构建发布包，当时 5 个 exe + resources；`gterm` 默认 GPUI primary，Slint fallback（D50 已移除 Slint）；`--host` headless。**verifier-11 终审 PASS-with-notes / 已签收**（`report-stage-c.md`）：zip `515D376B…` 解包默认启动 GPUI release `BE92A533…` PASS、About 文案 BUG-C1 已修并复测关闭。

---

## 10. 安全、测试与验证事实

- Host 只监听 loopback，使用 bridge 文件中的 token 握手；`--config-dir` 是唯一配置覆盖（不用 `YSHELL_*` 环境变量读配置；测试专用 `YSHELL_TEST_*` 才允许，Stage E guard 强制；legacy `YSHELL_TEST_INPROCESS_HOST` 已移除）。
- 真实 SSH 验证：仓库 `tools/tests/ssh-sftp-fixture`（Go vendor，真实 x/crypto/ssh + pkg/sftp v3；仅 127.0.0.1；**不是**产品后端/OS PTY）；`cargo xtask fixture --selftest/--serve` 运行，runtime 只写 `target/fixture/`；test-only keys；其它人工/verifier evidence 放项目 `tmp/`（Stage E 用户临时文件规则；不新建 `%TEMP%`）。历史 `%TEMP%` 临时件清理中；Stage E 新验证 `YSHELL_TEST_TUNNEL_FIXTURE_PORT/ECHO_PORT` only test env guard；临时 RSA 客户端密钥 + ECDSA host key，fingerprint 预置临时 `known_hosts.toml`；真实 Host + GPUI Shell。夹具/脚本/密钥不入库。
- 测试快照（Stage E，2026-12-22 14:35）：`yshell-gpui` **881 passed / 0 failed / 1 ignored**；`yshell-gpui-wire` **47**（42 projection + 5 terminal）；`yshell-gpui-host` **15**；Host full lib **594/0/0**；xtask **30**；`cargo xtask test/ci` **1978 passed / 0 failed / 2 ignored**；`cargo xtask check` PASS、`cargo xtask fixture --selftest` PASS；Host full lib Stage C 历史：`yshell-gpui-host` **15**（5 lib + 8 local_socket + 1 reattach_race + 1 doctest）；`xtask` **25**；Host `host::ensure::tests` 5；Host full lib **553 passed / 10 failed**（10 项为既有 HEAD 独立失败，非本轮引入）；GPUI clippy -D warnings 通过。GPUI 源码有 1 个文档化 `dead_code` allow + 21 个命名 clippy 风格 allow（无 allow(warnings)）。
- 验收历史：Phase 4–15 等既有记录见 `docs/design/main-shell.md` §16、`crates/yshell-gpui/README.md`；Stage A 终审 PASS-with-notes (task-45)、Stage B 终审 PASS-with-notes (task-55, `report-stage-b-final.md`)；Stage C 唯一验收者报告见 `%TEMP%\verifier-11\report-stage-c.md`：**PASS-with-notes / SIGNED OFF**（BUG-C1 About 文案 fixed & closed；无未关闭产品 BUG）。Stage B 修复后的最终验证（`report-stage-b-final.md`）两次冷重启首开 Settings Appearance 显示 Consolas/18 + reduce ON，首次 Save 不覆盖配置，No panic/stderr。
- 未验证/边界见 `docs/product/yshell-current-status.md` §3–§4；本机只 Windows GNU + fxc 实测；Linux/macOS build、混合 DPI、真实 IME、OS 拖放、部分 UIA 未验。

---

## 11. 文件索引（架构相关）

| 关注点 | 文件 |
|---|---|
| 角色/启动/单实例/GPUI-only Shell 启动 | `crates/yshell-app/src/main.rs`、`cli.rs`、`launcher.rs`、`host/roles.rs`、`host/ensure.rs`、`host/service.rs`、`host/spawn.rs`、`host/lock.rs`、`host/liveness.rs`、`host/job.rs` |
| Host 权威运行时/方法表 | `crates/yshell-app/src/host/service.rs`、`runtime_dispatch.rs`、`dialog_dispatch.rs`、`dialog_events.rs`、`session_runtime.rs`、`sftp_jobs.rs` |
| Shell IPC（Host/客户端） | `crates/yshell-app/src/host/shell_ipc.rs`、`shell_jobs.rs`、`bridge.rs`；`crates/yshell-gpui-host/src/client.rs`、`wire.rs`、`error.rs`、`lib.rs` |
| GPUI worker | `crates/yshell-gpui/src/host_worker.rs` |
| 投影/快照模型 | `crates/yshell-gpui-wire/src/{projection.rs,terminal.rs}`、`crates/yshell-gpui/src/terminal_frame.rs` |
| 终端渲染/输入 | `crates/yshell-gpui/src/{terminal_frame.rs,terminal_input.rs,terminal_pointer.rs}`、`crates/yshell-terminal/` |
| UI 主壳/模型/分屏/工具窗/管理器 | `crates/yshell-gpui/src/view/{shell.rs,state.rs,menu.rs,theme.rs,icons.rs,split_workspace.rs,panel_drag.rs,tool_window.rs,window_manager.rs,accessibility.rs,language.rs,sync_input.rs,...}`、`src/assets.rs`、`ui/icons/svg/` |
| 打包/发布/校验 | `xtask/src/{dist.rs,installers.rs,tasks.rs}`、`packaging/**`、`.github/workflows/**`、`Cargo.toml`、`Cargo.lock` |
| 旧历史（只读） | `docs-old/prototypes/process-architecture.md`、`docs-old/product/yshell-current-status.md` |

> 本文只描述当前分支实际；D50 后 Slint Shell 的窗口/对话框/远程投影源码（`bootstrap.rs`、`remote_shell.rs`、`dialog_windows.rs`、`remote_dialog_wire.rs`、`remote_dialogs.rs`、`win_chrome.rs`、`windows.rs`、`role_shell.rs`、`src/bin/gterm-ui.rs`）暂留磁盘作参考，但已不在 `lib.rs` 的模块树 / `[[bin]]` / 依赖中，不参与编译、发布或启动。需要 Slint 历史细节时直接读这些源码；旧 `docs-old/prototypes/process-architecture.md` 仅作历史。


## Stage E / Phase 20 架构增补（终审 PASS-with-notes / 已签收（verifier-11 task-91，report-stage-e.md；BUG-E1 修复后定向复验 PASS））

- **Tunnels**：`crates/yshell-ssh/src/tunnel.rs` non-blocking local/remote/dynamic forwarders over shared `ssh2::Session`；worker `session_ipc.rs` TunnelStart/Stop/Status + dedicated tunnel thread/WorkerTunnelHandle；`connect_jobs` routes status; Host `runtime/tunnels.rs` controller/lifecycle cleanup; wire `ShellProjection` TunnelRow detail_text; GPUI Tunnels Start/Stop button. 边界：in-process debug/SFTP-only 无 worker→unavailable；SOCKS5 no-auth CONNECT only；manual start/stop.
- **SFTP/Transfer**：`yshell-sftp/src/real.rs` 16KiB chunk/whole-file staged `.yshell-part-<id>` + final backup rollback; `yshell-app/src/transfer_gate.rs` non-blocking; `sftp_jobs.rs` Parked/JobResumeState/handle.park/resume releasing worker thread+limiter; tree `TreeResumeState`; RemoteMove/Delete/Copy/Tree gates; Host terminal guard against late Failed/Parked.
- **Host P2**：`yshell-ssh/src/real.rs` both `write_input` no longer call `channel.flush()` (libssh2 flush discards unread echo/underflows receive window→-43); Saved-row canonical target→recent_saved_usage→open_saved_session path; worker relinked.
- **GPUI shared**：`view/text_edit.rs` single-line caret/selection model + `line_with_caret`; `view/text_context_menu.rs` shared Cut/Copy/Paste/Select All (Role::Menu/MenuItem, masked no copy/cut, own-window popup); `view/motion.rs` 160/140ms ease-out enter helpers respecting Reduce motion; `view/terminal_pointer.rs` middle/right policy; `terminal_scrollbar.rs` overlay/track/Host scroll line; `terminal_links.rs` URL detect/Ctrl-click/Open Link; `vendor/gpui_platform_windows` 0.3.0 dead-key patch + D49 `events.rs` WM_SYSCOMMAND guard/is_resizable/is_minimizable/Dialog owner; vendored `gpui/src/elements/div.rs` Action::Click UIA invoker.
- **Native dialogs/D49**：`ToolWindowKind::is_modal` = all except Find/SessionsManager/QuickCommands; `open_tool_window` WindowKind::Dialog + is_resizable=false/is_minimizable=false for modal; vendor events.rs blocks SC_MAXIMIZE/SC_MINIMIZE; Dialog owner main EnableWindow disable + refocus on destroy; `content_size` per prompt (Auth password 580×320 etc); full-bleed embedded mode for cards/headers; nested subdialogs; native titlebar only. BUG-E1 fixed: SessionEditor internal discard/login-step/tunnel are now full-bleed pages in the same native window (no scrim/card/inner title/×; in-shell fallback unchanged; targeted recheck PASS 2026-12-24).
- **Quality**：CI test matrix + fixture job; `tools/tests/ssh-sftp-fixture` repo fixture + `xtask/src/fixture.rs`; `tools/dist/verify-portable.ps1`; legacy in-process Host debug removed; gates §2.0 status. **Stage E dist zip 历史已重建 + verify PASS；D50 后尚未重建，旧 zip 仍是 Stage E（5 exe），发布前必须重建为 4 exe 并 verify**；hosted CI/MSVC/Linux/macOS/`xtask test --live`/installers 未跑；metadata accesskit_macos offline cache boundary；11 Slint @tr not extracted。

## 2026-12-24 晚增补（工作树；已过编译/静态检查，未测试、未实机验证）

- **GPUI Shell 可执行文件**：`crates/yshell-gpui/build.rs` 新增（`winresource`）嵌入 `assets/icons/gterm.ico`（资源 ID 1）与版本资源（`gTerm GPUI Shell` / `0.0.0-dev.<short-sha>`）；`crates/yshell-gpui/src/main.rs` 加 `windows_subsystem="windows"`。Host/worker/mcp 角色与 GPUI-only 启动链不变（`host/ensure.rs` 只找 `gterm-ui-gpui`）。
- **终端选区统计**：Host `runtime/projection.rs` 输出 `terminal_selection_characters/lines`（i32；仅活动终端 tab 且会话 Connected 且有选区时非零），`runtime/keys.rs::active_terminal_fast_state` 也带 `selection_characters/lines`；GPUI `terminal_frame.rs` → `StatusInfo` → `shell.rs` 状态栏右侧只读 chip（`selection_summary_text`）。`Ctrl+A` 仍走终端 `^A`。
- **SFTP 下载目录与拖入**：`yshell-config` `[ui] sftp_show_local_directory`（默认 true）/`sftp_download_directory`（默认 None）；Host `runtime/local_pane.rs::resolve_sftp_download_dir`（本地可见→当前目录；隐藏→配置目录或系统 Downloads），`runtime/sftp_ops.rs` 空 `local_dir` 走该解析；GPUI `view/sftp_panel.rs` 远程 pane/目录行 `.on_drop` → `HostArg::StrList`（`main.rs`）→ Host `drop_on_remote` → `drop_external_paths_on_remote`（拖入已接线，已过编译/静态检查、未测试未实机；拖出不做）。详见 `docs/design/main-shell.md` §17。
- **Theme Editor 实时预览**：Host `runtime/theme.rs::theme_manager_palette` 在编辑时取 editor draft、`theme_manager_preview_frame` 渲染 500×150 帧；GPUI `view/theme_manager_dialog.rs::theme_manager_editor_card` 顶部固定 `Preview`/`预览` + `theme-editor-preview-box`，表单可滚动；manager 右侧预览保留，in-shell/native 均生效。
- 本轮其余 UI 改动（工具窗 full-bleed/固定尺寸、菜单纯透明度动效、行级操作进右键菜单、Sessions dock 只留树、Tunnels 图标按钮/tooltip）及 `yshell-terminal` 底部 dock 收缩修复均在未提交工作树；已通过 `cargo check --offline --workspace --all-targets`、`cargo fmt --all --check`、`cargo clippy --offline --workspace --all-targets --all-features --locked -- -D warnings`（均 exit 0 无 warning；仅编译/静态检查），**未运行任何测试、未截图/实机验收**；见 `docs/product/yshell-current-status.md` §2.8。

## 2026-12-26 增补（工作树；仅编译，未运行测试/未实机）

- **Dock 布局投影链**：`yshell-config::LayoutProfile` 的 `left_split_ratio` / `right_split_ratio`（Top 占比）/ `bottom_split_ratio`（BottomLeft 占比）→ Host `runtime/panels.rs::PanelLayoutView` → `runtime/projection.rs::LayoutProjection` → `yshell-gpui-wire::projection::LayoutProjection` → GPUI `terminal_frame.rs::state_from_projection` → `view/state.rs::ShellState`。GPUI `shell.rs` 按比例渲染同侧配对槽位并挂 3 条内部配对分隔条（2026-12-27 起为 11px 透明命中带 + 2px 圆角示意线；外圈 dock 拖拽条仍 5px 命中带，见文末 2026-12-27 增补）；拖动发 Host `panel_split_preview([side, 0, pointer])`（实时内存预览），松手/Esc 走 `panel_split_preview` + `panel_split_commit`（持久化）。GPUI 当前**不调用** `panel_area_resized`，Host 仍按 `DEFAULT_PANEL_AREA = 1440×794` 算比例；GPUI 指针先按实测 body 几何换算。详见 `docs/design/main-shell.md` §20.1。
- **原生标题栏主题 hook**：vendored `gpui::PlatformWindow::set_titlebar_dark_mode(dark)` 默认 no-op，`gpui::Window::set_titlebar_dark_mode` 转调；Windows backend 新增 `WindowsWindowState.titlebar_appearance: Cell<Option<WindowAppearance>>`（独立于 OS `appearance`），setter 写 override 并调 `configure_dwm_dark_mode`；`ImmersiveColorSet` 时仅在无 override 时按 OS 配标题栏。`ShellView.apply_titlebar_theme` 在 observe_appearance / render / 新工具窗初次 render 按 resolved `theme.dark` 调用并缓存；Theme mode=System 由既有 `sync_theme` 随 OS。仅 Windows backend 实现；未实机。
- **预览渲染**：Host `runtime/theme.rs::preview_terminal_font()` 以 `OnceLock` 缓存 `resolve_font(&TerminalProfile::default())`（默认 bundled DejaVu Sans Mono，无自定义 fallback）+ `resolve_font_size(None)` → `DEFAULT_FONT_SIZE = 16.0`（`yshell-terminal/src/render.rs`）；Settings Appearance / Session Editor Appearance / Theme Manager 三处帧共用，调色板仍按各自 draft/解析来源。Session Editor 预览经 wire `session_editor_preview: Option<ThemePreviewFrame>` + `session_editor_preview_background: [u8;3]` 投影到 GPUI `SessionEditorView.preview/background`，Appearance 顶部 126px 框 RGBA→BGRA、`ObjectFit::Contain`，无帧回退背景+本地化文案（不伪造）。
- **Session / Folder Editor 共享与页级 Inherit**：GPUI 新增共享 `view/settings_style.rs`（Settings 风格 group/divider/switch/toggle/choice/stepper/input 行）；Session Editor Appearance 改用 Host `editor_inherit_terminal_style` 页面级 Inherit（Custom 初值=继承有效值、编辑自动转 Custom、回 Inherit 走 `reset_all_editor_theme`），选择器只发 Host `select_editor_scheme_index` / `select_editor_font_index`。Folder Editor Host 新增 `inherit_appearance` / `inherit_terminal` / `inherit_logging` 与 `set_folder_editor_inherit([section,bool])`（`runtime_dispatch.rs`），`AppProjection` 与 wire `ShellProjection` 增加 3 个 bool；GPUI `FolderEditorView` 读入并渲染每页一个 Inherit 开关行。旧 `FolderProfile` 无 per-section explicit 标记的兼容边界（值相等被推断为 Inherit；Custom Appearance + Inherit Terminal 会把父级 scrollback 值物化进 `folder.terminal`）见 `main-shell.md` §20.10。（**2026-12-27 更新**：页级 Custom 标记 `FolderExplicitSections` 已加入并持久化，新保存不再靠值反推；旧无 marker 配置的兼容语义与物化说明见文末 2026-12-27 增补及 main-shell §22.1。）
- 以上改动仅工作树、仅编译，未运行测试、未实机；SFTP 面板滚动条/折叠栏/菜单锚点已由 sftp3 定稿（文末 2026-12-26 晚增补）。状态见 `docs/product/yshell-current-status.md` §2.11（dock2/appearance2/editor2）与 §2.12（SFTP 定稿/MCP 授权/托盘）；设计与边界见 `docs/design/main-shell.md` §20、§21、`docs/design/gpui-design-language.md` §15、§16。

## 2026-12-26 晚增补（mcp-ui / tray-host / sftp3 定稿；工作树；仅编译，未运行测试/未实机）

- **HostService 与 Windows 托盘常驻（`host/service.rs`、`host/tray.rs`、`host/roles.rs`）**：supervisor 仍每约 16ms tick；`HostService` 新增 `tray_bridge: TrayBridge`、`tray_host: bool`、`shell_quit_deadline: Option<Instant>`。只有 `run_host_headless(spawn_shell=true)` 且 Windows 时 `set_tray_host(true)` 并启动 `TrayHandle::start`；`resident_in_tray() = tray_host && runtime.resident_in_tray()`。`UiProfile.resident_in_tray` 默认 false，与 `mcp_enabled` 独立；`gterm --host` headless 不显示托盘、永不常驻，非 Windows 无托盘也不常驻。`TrayBridge` 持 `ShellInbox` + `HostWakeup` + `Arc<AtomicBool>`：`open_window()` 推 `ShellCommand::OpenWindow` 并经 supervisor `drain_shell_inbox`/已有 Shell 的 OpenWindow 路径唤起主窗（无 Shell 时重新 spawn GPUI Shell，并重新起 30s attach 期限）；`request_quit()` 置原子标志并 wakeup，supervisor `take_tray_quit_request` → `HostCommand::RequestShutdown` → `begin_shutdown`（常驻也退）。
- **托盘线程**：`yshell-host-tray` 线程 + 隐藏顶层消息窗 `YShellHostTrayWindow`；`Shell_NotifyIconW`（NIM_ADD/DELETE），tooltip `gTerm`，图标取 gterm.exe 内嵌 ID1（失败回退 `IDI_APPLICATION`）；左键/双击 450ms 去抖后 `open_window`；右键 `CreatePopupMenu` 的 `打开 gTerm`/`退出 gTerm`（`TrackPopupMenu TPM_RETURNCMD`）；线程/注册/NIM_ADD 失败只 warn；Drop 发 WM_CLOSE→DestroyWindow→NIM_DELETE/PostQuitMessage，join≤800ms，超时 detach。非 Windows `TrayHandle` 空实现。托盘随 GUI Host 生命周期一直显示（不论 `resident_in_tray` 是否开启），常驻只决定窗口全关后 Host 是否继续。
- **常驻/退出生命周期**：`SetWindowCount{0}` 仅 `count==0 && !resident_in_tray()` 时 `begin_shutdown`；常驻下 Shell 子进程自然退出只记日志不请求退出；本次 spawn 附着前失败（`shell_spawn_failed`）、30s attach deadline 超时或 `Exhausted` → 报错并 `begin_shutdown`（常驻也不静默挂起）；自然零窗口退出仅 `!resident && saw_shell && shell_count==0 && window_count==0`；常驻继续 tick，`reconcile_mcp_daemon` 按 `mcp_enabled` 保持已启用 MCP（常驻不改变 MCP 使能）。显式 Quit：GPUI `main.rs` `ShellAction::Quit`（主窗/工具窗/全局 Ctrl+Q）→ `HostWorker::quit_application()` 先 `UiCall{host_request_shutdown}` 再 `shutdown()`；Host `drain_shell_jobs` 拦截该方法，回 `Ok(null)`、记 500ms `shell_quit_deadline`；`supervisor_tick` 在 Shell 子进程退出或 500ms 到期后 `RequestShutdown` → `begin_shutdown`。自然关闭最后窗口、无主窗、`HostWorker::Drop`、`HostEvent::Exited/Disconnected` 不发。`begin_shutdown` 既有顺序不变：先停 MCP daemon，再 `disconnect_all_sessions`、3s 宽限、强杀、关 bridge。`dialog_dispatch request_close_window` 的 `is_last` 仅 `active>0 && confirm_quit && !resident` 返回 `confirm_quit`，`resident = cfg!(windows) && runtime.resident_in_tray()`；Windows+常驻关闭最后窗口直接 `close_now`（跳退出确认，只关窗口/标签，Host 留托盘）；headless `gterm --host` + 手动 `gterm --shell` + resident=true 的调试组合也会跳过该确认（Host 仍不常驻正常退）。
- **托盘设置与投影**：`UiProfile.resident_in_tray`（serde default false）↔ Host `AppRuntime::set_resident_in_tray`（值变化才写 `config_document.ui.resident_in_tray` + `config_store.save`，随后置 `ui_dirty`；不碰 `mcp_enabled`、不启动 MCP；`runtime_dispatch` arm `set_resident_in_tray`）↔ `AppProjection.settings_resident_in_tray` ↔ wire `ShellProjection.settings_resident_in_tray`（serde default）↔ GPUI Settings toggle `settings-resident-in-tray`（`SettingsEdit::ResidentInTray` 立即 UiCall，不走 Save 草稿；focus stop `ResidentInTray`）。
- **MCP 授权/控制链路**：Host `AppProjection.mcp_controlling` / `mcp_consent_visible`（`runtime/mcp.rs`：`McpControlState { phase: McpControlPhase, pending_consent }`，phase=`Idle` / `AwaitingConsent{client_id}` / `Controlling{client_id}`）→ wire `ShellProjection` 同名 bool（serde default false）→ GPUI `terminal_frame::state_from_projection` → `ShellState`。MCP `tools/call` 的 `request_control` 经 `mcp_begin_request_control` 进入 AwaitingConsent 并保存 reply sender；`resolve_mcp_consent` 在 `host/runtime_dispatch.rs` 有显式 arm（旧 `dialog_dispatch.rs` 后备同名 arm 仍可达）：Accept { dont_ask_again }（true 时写 `mcp_auto_approve_control`）完成 pending sender 并把控制锁交给请求客户端；Reject **仅 AwaitingConsent → Idle**（迟到/重复 Reject 不清已授予控制，陈旧 sender 仍回 denied）。GPUI 主窗 `mcp_control::consent_overlay` 发 `[accept, dont_ask_again]`（`dont_ask_again` 仅 accept 时可能 true；Reject 传 false），不乐观关闭；工具窗 render 提前返回、不渲染 consent；主窗键盘优先拦截并消费全部键（Ctrl+Q 被 `ctrl_q_blocked` 拦）、鼠标/滚轮/IME/终端输入被门禁。`tools/list` 的静态工具描述不经 consent（2026-12-28 起 18 个：移除 `session_run`、新增 `sftp_upload`/`sftp_download`，见文末增补）；只读查询 `tools/call` 不需控制，需要控制权的 `tools/call`（会话输入/输出/发送按键/截图/滚动/SFTP 上传下载/connect 等，按 Host `mcp_require_control`）须先获控制；MCP 输入/按键/SFTP 还要求目标连接完成且允许控制。`mcp_view_user_connections` / `mcp_control_user_connections` / `mcp_auto_approve_control` 默认 false。
- **MCP Host config 动态化**：`yshell-mcp` 删除 `MCP_HOST_CONFIG_SNIPPET`，新增 `mcp_host_config_snippet(host, port)` → pretty JSON `{"mcpServers":{"gterm":{"url":"http://{host}:{port}/mcp"}}}`；Host `AppRuntime::mcp_host_config_text()` 取 `ui.mcp_listen.bind_host()`（Local 127.0.0.1 / LAN 0.0.0.0）+ `ui.mcp_port`；`get_mcp_info.host_config` 与 `settings_mcp_host_config_text` 同源；SSE 仍在同 host:port 的 `/sse`。LAN snippet 的 host 为 0.0.0.0，跨机客户端需替换 LAN IP。
- **SFTP 面板（sftp3 定稿）**：`view/sftp_panel.rs` 的 `sftp_scrollbar` canvas 横向（表底 10px 带）与纵向（右侧 10px 带）共用 6px 圆角胶囊轨道/滑块、4px inset、最小 thumb 28px，仅 `max_offset>0` 出现，`text_muted` 0.18/0.75/0.95，不调用 Host。Dock 表面不渲染 `sftp-toolbar`/`remote_ops_row`，底部仅 `listing_error_text` 或 `!available` 的 24px `sftp-footer`（+remote-edit bar）；split leaf 保留 compact 状态+Upload/Download 工具条与 remote ops 行。折叠本地栏 `collapsed_local_column`（非 stacked 36px icon-only rail；stacked 30px 行）；dock 菜单窗口坐标右键点经 `sftp_row_menu_origin`/`context_menu_origin` 夹取（宽 220、8px 边距）。详见 `main-shell.md` §20.13。
- 以上工作树、仅编译，未运行测试（含新增单测）/未实机。状态见 `docs/product/yshell-current-status.md` §2.12；设计规则见 `main-shell.md` §20.13、§21 与 `gpui-design-language.md` §16。

## 2026-12-27 实测修复增补（folder-inherit / manager-return / terminal-preserve / dataflow / 手柄命中 / 本地化；工作树；仅编译，未运行测试/未实机）

- **Folder Editor 页级 Custom 标记（`yshell-config` + Host runtime）**：`FolderExplicitSections { appearance, terminal, logging }` 由 `yshell-config` 公开并 re-export；`FolderProfile.explicit_sections` 与 `.folder.toml` 的 `FolderMetaFile.explicit_sections` 同名字段读写，`#[serde(default, skip_serializing_if = "FolderExplicitSections::is_default")]`；旧文件缺字段读全 false，默认不写表。`AppRuntime::open_folder_editor`：stored marker=true 强制该页全部 draft fields explicit（即使等于父级也显示 Custom）；false 沿用旧值差推断。`save_folder_editor` / `save_new_folder_editor` 校验成功后写 `!inherit_*`；Reset/逐字段回 Inherit 使页开关回 Inherit，保存时 marker 写 false；Appearance Custom 不标 Terminal/Logging；继承解析/生效值逻辑未改。旧无 marker 配置仍按值推断；Custom Appearance + Inherit Terminal 仍物化 `TerminalProfile`（含父级 scrollback），marker 只使重开不靠值区分。5 个 Host 单测未跑。
- **Sessions Manager New Folder 返回（GPUI `main.rs` + `sessions_manager.rs`）**：`SharedUi.pending_folder_manager_return` 仅在 `handle_tool_action` 的 `ToolWindowKind::SessionsManager` + `NewFolder`/`NewFolderIn` 设置（`arm_folder_manager_return`；取 owner `cached_projections` 的 before folder ids；一次一个，新替换旧；owner 主窗 `remove_main_window` / `handle_gpui_window_closed` 清 pending）。纯函数 `advance_pending_folder_manager_return`（`AwaitingEditor` → `EditorOpen` → `LocatingCreated` / `SelectingCreated`；`FOLDER_RETURN_EDITOR_OPEN_TIMEOUT=6s`、`FOLDER_RETURN_FINISH_TIMEOUT=4s`；`open_new_folder_editor:` 错误清 pending 立即重开）由 pump `advance_folder_manager_return` 执行 `FolderReturnEffect::{ClearSessionSearch, ExpandAllFolders, SelectFolder, ReopenManager}`。`locate_created_folder` 按父级/名称/id 不在 before 的唯一新增匹配；`open_seeded` 以 Host selected 为 initial cursor 并入 `SessionsManagerScrollState.pending_reveal`（`reveal_pending` 一次 `handle.scroll_to_item`；普通打开无 selection 不滚）；`sessions_manager_focus_selected_row` 在已手动重开时更新 cursor/reveal；`open_tool_window` 只 activate 已有窗口；`build_tool_window` 初始投影优先 owner 缓存再 latest。未改 wire/Host close 协议；main 9 + sessions_manager 8 个新测试未跑。
- **PANE 整槽拖放命中（GPUI `view/panel_drag.rs`）**：`visibility_drop_target` 优先精确 28×28 按钮/空槽占位，否则接受非源槽的 `slot_preview_rect` 整槽；重叠取更小面积（更具体），等面积取距 canonical 按钮更近；源槽排除；返回 target 仍带 slot 与最近按钮。`panel_drag_overlay` 的 `panel-drag-target-frame` 仅在 `target.contains(rel_x, rel_y)` 时画；整槽预览/chip/纯绘制 overlay 不变。测试改名覆盖整槽/重叠/都隐藏/源槽/外部 miss；未跑。
- **Settings Appearance 内嵌预览（wire + GPUI；Host 已有帧）**：`ShellProjection` 增 `settings_appearance_preview: Option<ThemePreviewFrame>` + `settings_appearance_preview_background: [u8;3]`（源 Host `AppProjection.settings_appearance_preview/preview_background`；`settings_appearance_preview_frame()` 仍只在 Appearance visible 时渲染）；GPUI `SettingsView.preview/preview_background`；Appearance 页 Terminal styles 组下方 divider + Preview 标题 + 126px `settings-appearance-preview`（`theme_preview_image` RGBA→BGRA、Contain、Host 背景、无帧回退 `No preview frame from the host.`）；三处预览均显示。wire contract 新 sample/assert/wrong-type/empty 未跑。
- **SFTP 未就绪 footer（GPUI `sftp_panel.rs`）**：`footer_hint` 的 `!available && shows_local_directory()` 用单句 `SFTP is not ready. Local files are still available, but uploads are unavailable.` / `SFTP 未就绪，本地文件仍可使用，但无法上传。`；`sftp_tr` 加条目；隐藏本地栏仍用 download hint；listing error 优先。单测更新未跑。
- **断线未关闭标签保留终端屏幕（Host `SessionRuntime` / runtime connection/tabs/local_terminal/mode_switch）**：同会话 reconnect 改 `keep_terminal_screen_for_reattach`——只重置 `terminal_parser`、清 `reported_cwd`、bump `frame_id`，保留 grid（内容/光标/回滚/模式）、viewport、selection/selection_anchor/selection_drag_moved；不再 `reset_terminal_view`；`disconnect_shell` 仍只丢 shell+清 cwd。异会话复用旧 Terminal tab：`PreservedTerminalScreen { terminal_grid, viewport_offset, selection, selection_anchor, selection_drag_moved }`；`snapshot_terminal_screen_for_rebind(&self)` 为 clone 只读快照；`restore_terminal_screen` 以新会话 `terminal_limits`/`wrap_wide_lines` 为准配置旧 grid、按新 runtime 已 seed 的 PTY size resize、清 cwd、换新 parser、clamp selection/viewport、bump frame、置 `carried_terminal_screen=true`。`adopt_reused_tab_terminal_screen` 在 `activate_runtime_session_inner` 配限额后、打开新 shell/poll 首屏前调用；`local_terminal::attach_local_runtime` 在 resize/poll 首屏前调用（提前 `reusable_active_tab_id`）；`rebind_runtime_tab` 只释放旧会话并原地换绑，不再 capture/restore。覆盖 saved session/Quick Connect/密码与 host-key retry/local terminal；New Tab 首次接入/新开/关闭 tab 不承接；旧 SFTP tab 隐藏 grid 不承接（旧 Terminal→新 SFTP runtime 仍保留隐藏快照但 SFTP 不显示）；`mode_switch::switch_tab_to_terminal` 只在 `take_carried_terminal_screen()` true 的第一次跳过清屏（cfg(test)/cfg(not(test)) 均 gate），普通 SFTP→Terminal 仍清屏。已知边界：旧 shell 终端模式（alt screen/bracketed paste/cursor keys 等）随 grid 保留；新 limits/wrap 优先；激活失败旧屏不丢；`reset_terminal_view` 仍用于 Clear Terminal/普通模式切换等既有清屏路径。`reconnecting_clears_the_terminal_view` 改名等测试未跑。
- **DPI 实测备注（不改代码）**：lead 实测该机 96 DPI/100%（2560×1440），GPUI 用 `window.scale_factor()`、终端/预览按 scale 渲染；为 100% 基准紧凑而非缩放失效；用户明确暂不动尺寸，本轮无尺寸改动；其他倍率/多屏未验证。
- **状态栏终端数据流动指示器（Host `SessionRuntime` → AppProjection → wire → GPUI `view/dataflow.rs`）**：`SessionRuntime` 在成功写入非空输入字节（`write_terminal_input`；0 字节、失败写、解析器自动 VT 应答不计）与轮询到非空输出字节（`poll_shell_output`）时记录 `Instant`；`terminal_dataflow_at(now)` 在 500ms（`TERMINAL_ACTIVITY_HOLD`）内返回方向旗标。Host `projection()` 只对当前投影窗口活动标签为 Terminal 的会话下发 `terminal_input_activity` / `terminal_output_activity`（非终端活动标签如 Quick Connect/SFTP/无会话恒 false，切 tab 不串；D60/D61 起 New Tab 是本地默认 shell，当前投影在连接层隐藏时按终端计算其数据流（连接层可见时不亮），待测试/实机验证）；`poll_all_terminal_outputs_dirty` 每 tick 调 `sync_terminal_activity_dirty`，只在起亮/到期时置脏一次（持续输出不额外投影）。GPUI `StatusInfo` 映射两 bool → `dataflow::status_bar_indicator`：状态栏右侧选区→SYNC→REC→MCP 之后、尺寸/编码/后端之前，始终显示两个 12px 箭头（`upload` ↑ / `download` ↓；活跃 `accent`、空闲 `text_muted` 45%），`Role::Status` + 动态 aria/tooltip（无数据流动/正在发送输入/正在接收输出/正在发送输入并接收输出），无动画/定时器（`reduce_motion` 同帧静态），只读、不新增 ChromeStop。测试（只写未跑）：Host `terminal_dataflow_tracks_io_bytes_and_decays_without_counting_zero_bytes`、`terminal_dataflow_projection_reports_only_the_active_tab_and_direction`、`terminal_dataflow_tick_marks_start_stays_quiet_and_expires`；wire `terminal_dataflow_activity_fields_decode_and_roundtrip`；GPUI `projection_maps_terminal_dataflow_flags_to_status_with_idle_defaults` + `view/dataflow.rs` 4 tests。
- **分屏/调宽手柄命中带 + 示意线（GPUI `view/dock_resize.rs` / `view/shell.rs` / `view/panel_drag.rs`）**：`SPLIT_HANDLE_THICKNESS=11`（三处内部上下/左右分屏透明命中带）；`RESIZE_HANDLE_LINE_THICKNESS=2.0`（所有调宽/分屏手柄可见线厚）；`DOCK_HANDLE_THICKNESS=5.0`（外圈停靠栏调宽带不变）。`split_resize_handle` / `dock_resize_handle` 为透明 flex 居中容器 + 2px 圆角内线，内线 accent opacity：分屏 hover 0.48 / 拖动 0.8；外圈 hover 0.45 / 拖动 0.8；`HandleFadeState` 120ms opacity / `reduce_motion` 立即保持；split geometry / `ratio_at` / `slot_preview_rect` 与 `panel_drag` 按 11 同步；Host `panel_split_preview` / `panel_split_commit` / Esc 不变；split tooltip 既有 i18n，dock tooltip 新增中文（`shell_tr`）。测试只写未跑；未实机。
- **GPUI 中文本地化补漏（`view/i18n.rs` / `view/language.rs` + views + `view/shell.rs`）**：审计 34 个 GPUI view 文件，字面量缺失 key 修复前 2→0；`i18n::EXTRA` 新增一批词条（含 dataflow 4 条与 lead shell 补漏词条）；核心 helper：`language::localize_theme_field_error`（`appearance.*` / `terminal.*` / `logging.*: <message>`）、`language::localize_status`（扩展 private-key 等 5 kind）、`window_manager::consequence_bullet_display` / `consequence_note_display`、shell `quick_connect_error_display` / `quick_connect_last_used_display` / `tunnel_row_display_name`。代表范围：原生 picker 标题/过滤器、私钥状态 fragment、Host 认证/连接固定原因、主题/字体/文件错误、Host key prompt 正文、Connect All 汇总、SFTP properties 值、Logging Stop 模式、Session/Folder Editor theme/logging 显示、窗口退出确认 consequences、工具窗关闭标题、标签/筛选器、分屏空态、Quick Connect 错误/相对时间、Tunnels 行名前缀。边界：协议/技术/品牌/用户内容与 raw detail 保留（含部分 folder-defaults-out-of-range 参数）；不写 100% 英文清零。测试只写未跑。
- **会话树层级与横向占用（GPUI `view/session_tree.rs` / `view/shell.rs` / `view/sessions_manager.rs`）**（工作树；按要求未编译、未测试、未实机）：Sessions dock 与 Sessions Manager 共用 `4 + 8 × depth` 紧凑缩进；`depth > 0` 的每个祖先级在行内 `left = 9 + 8 × level` 画贯穿行高的 1px 连续引导线（`text_muted` 32%，不新增 token）；dock 树容器左右 6px、Manager 列表 4px；Manager 折叠标记统一 12px `chevron-down`/`chevron-right` SVG。Host 投影/顺序与交互不变；按用户要求未编译、未测试、未实机、未截图。设计/状态见 `main-shell.md` §23、`gpui-design-language.md` §18、`yshell-current-status.md` §2.14、D56。
- 以上工作树、仅编译（lead 正在跑 fmt/check/clippy），未运行测试（含新增单测）/未实机/未 commit。状态见 `docs/product/yshell-current-status.md` §2.13–§2.15（§2.14 会话树、§2.15 dataflow）；设计与边界见 `main-shell.md` §22、§23，`gpui-design-language.md` §17、§18（主壳 §22.9–§22.11 为手柄命中带/本地化/数据流细节）。

## 2026-12-27 新连接能力工作面增补（代码已落地；编译与静态门禁已通过（2026-12-27），自动测试通过（2503 passed / 0 failed / 2 ignored），未实机/未验收）

> 状态：用户已确认设计口径（D60–D67）；本轮代码已落地（`yshell-encoding`/`yshell-transport`/Host/GPUI/SSH 算法等），**编译与静态门禁已通过（2026-12-27）；自动测试通过（2503 passed / 0 failed / 2 ignored），未实机/未验收**。本节记录当前工作树已落地的模块与边界，**不表示测试或实机通过**；细节以当前工作树代码为准，自动测试已通过；实机/截图待验证，不写“已验证通过/已交付/已验收”。设计与验收见 [`main-shell.md`](../design/main-shell.md) §25、[`gpui-design-language.md`](../design/gpui-design-language.md) §20、[`yshell-current-status.md`](../product/yshell-current-status.md) §2.17、[`gpui-migration-plan.md`](../migration/gpui-migration-plan.md) §8。

- **新页面本地默认 shell（D60）**：Host 在新标签/冷启动/新窗口先创建并启动平台默认本地 shell（Windows 用系统默认本地终端/shell；macOS/Linux 用平台默认），标签初始“新标签”；不再随包/启动检查内置 PowerShell，也不再使用内置 PowerShell 专属启动参数（`-NoLogo -NoProfile -NoClear`）。打包不包含 PowerShell 运行时/许可证/第三方声明/完整性清单（以最终打包审查为准）。涉及 `yshell-app/src/runtime/local_terminal.rs` 等（编译与静态门禁已通过；细节以当前工作树代码为准；自动测试通过（2503 passed / 0 failed / 2 ignored）；未实机验证）。当前 File 菜单保留 New Window / New Local Terminal；New Local Terminal 当前代码为始终新开本地终端标签（不复用），自动测试已通过；实机/截图待验证。
- **连接层与 Host 投影（D61）**：快速连接是每个标签覆盖在本地 shell 上的 per-tab overlay；当前 GPUI 为本地 shell 之上的覆盖卡片（约 620px 宽、圆角、遮罩，居中于 workspace；不是整页/全屏无卡片），旧单输入只在 Host `quick_connect_fields` 为空时作为 legacy 兼容回退。Host 保存 `new_page_quick_connect`（默认 true）并投影层显隐/协议/表单/错误；Shell 只渲染、发 UiCall。涉及 `yshell-config`（`UiProfile.new_page_quick_connect`、`QuickConnect*`）与 `yshell-app/src/runtime/quick_connect.rs` 等（编译与静态门禁已通过；字段/投影以当前工作树代码为准；自动测试通过（2503 passed / 0 failed / 2 ignored）；未实机验证）。旧 File 菜单 Quick Connect/`Ctrl+O` 入口删除，统一由工具栏“新建连接”；旧 `File→Quick Connect` 仅历史/作废。
- **统一连接目标路由与回退（D62）**：所有连接入口提交时由 Host 选择目标并保留 target id：聚焦标签未连接/本地默认 shell/已断开时复用，否则在当前窗口新建并聚焦标签后绑定；无聚焦标签先建新页面；新建标签/新窗口先创建并聚焦目标；提交后焦点变化不改投，异步完成只回原定目标。连接成功替换可复用标签的本地 shell；失败/认证取消留在或回到本地 shell；已成功连接的 SSH/Telnet/串口断开/异常回退到新启动本地 shell（同标签/同分屏位），保留上次远端目标供重连、不自动重连。SFTP 自身断线不回退、在线 SFTP 不复用、已断开 SFTP 可复用（成功后视图为新连接终端）；SFTP 工具栏按 lead 最终口径：在线 SFTP 断开可用（保持 SFTP 诚实断开态），重连只要有 retained target 就可用（在线标签按全局规则新开标签重连），SFTP 重连成功后视图为新连接终端，编码仅 SSH/Telnet/串口终端可用。`yshell-app/src/runtime/{tabs.rs,quick_connect.rs,local_terminal.rs}` 等代码已落地，编译与静态门禁已通过；自动测试通过（2503 passed / 0 failed / 2 ignored）；未实机验证。
- **最后标签关闭与连接过程提示（D62 补充）**：关闭该窗口最后一个标签（单标签关闭/确认后）→ Host 设 `requested_window_close = window_id`，投影 `window_close_requested`；GPUI 一次性发送 `HostCommand::RequestCloseWindow`（episode `window_close_notified`、与原生关闭防重），走正常关窗流程（最后窗口按既有 quit/确认/resident 规则，不留空主窗）。**仅** Close All Tabs 清空后重开新本地 shell 页面并保持窗口；MCP `close_tab` 保持重开新页；F6/Close Left/Right/Others/Disconnected 等非 Close All 清空同样关窗；启动空工作区/新页创建失败不误关。远程发起时本地终端追加 `Connecting to <host>:<port>...`（串口读参数标签如 `COM3 115200 8N1`）；实际成功、远程 banner/MOTD 前显示 `Connection established.` 与 `To escape to local shell, press 'Ctrl+Alt+]'.`；每尝试一次，认证/主机密钥/键盘重试不重复，失败/取消无 established；仅本地 grid，不发远端、不写 transcript/RX HEX/输出数据流、不清旧屏，SFTP 跳过。`Ctrl+Alt+]` 仅在主窗口终端工作区且可断开远端连接时等价工具栏断开→回退本地 shell，modal/Quick Connect/文本输入/菜单/popup/Dock/工具窗不触发，不是其它位置全局快捷键。
- **旧输出缓冲语义（D63）**：替换/重连/回退/失败回本地 shell 时不主动清空/重置/重建原终端 grid/scrollback，新输出接续；不引入“冻结历史段/跨段快照/跨段全局行号”模型；滚动/复制/查找沿用既有终端缓冲区（`yshell-terminal`）。窗口 resize、终端清屏、回滚上限裁剪的实际表现以终端既有行为为准，不承诺固定保留内容；编码切换不清屏、不重解释已有输出。
- **统一编码层 `yshell-encoding`（D64）**：SSH/Telnet/串口共用；流式解码跨块保留状态、编码输入/IME/粘贴、不可编码提示与编码目录；`SessionProfile.encoding` 默认 UTF-8；代码已落地，编译与静态门禁已通过；自动测试通过（2503 passed / 0 failed / 2 ignored）；未实机验证。编码切换不重连、不清屏、不重解释已有输出；本地 shell 不做旧代码页转换。具体字符集目录/覆盖范围以运行目录为准，自动测试已通过；实机/截图待验证；MCP/键盘/同步输入与编码协同、不可编码提示待验证。
- **Telnet / 串口传输层 `yshell-transport`（D64/D65）**：Telnet 协议状态机（IAC/选项/子协议/跨块续接、NAWS/TTYPE、NVT、本地回显模式）与串口参数/枚举/高级控制（DTR/RTS/Break/HEX 显示/HEX 发送/发送换行、CR/LF/CRLF；校验支持 None/Odd/Even，Mark/Space 不提供，旧配置中的 mark/space 仍可解析但校验/连接/编辑器保存会拒绝）。端口枚举/刷新当前在快速连接层提供（编辑器手动输入）；GPUI 串口高级区是连接工具栏正下方、workspace 标签条/分屏上方的独立 center strip，仅活动已连接的串口可见；HEX 显示记录 RX/TX 日志，HEX 发送为独立输入（raw write + 发送换行）；`SerialProfile` 持久化 DTR/RTS/HEX display/两处换行/local_echo 等，Break 与 HEX 发送文本为即时操作不持久化。代码已落地，编译与静态门禁已通过；后台连接/端口错误/断开回退与真实硬件自动测试已通过；实机/截图待验证。
- **SSH 算法策略（D67）**：`yshell-ssh/src/algorithms.rs` 承载五类算法目录/默认现代列表/旧算法标记与 `SshAlgorithmPolicy`；界面目录来自编译的 libssh2 实际支持（实际 55 项：KEX 12、HostKey 14、Cipher 15、MAC 11、Compression 3，legacy 24；`ssh-dss` 不在目录，`rijndael-cbc@lysator.liu.se` 别名在目录内）；每类分别设置 libssh2 偏好，CS/SC 用同一允许集合；严格校验空列表、不支持名、交集为空并报错，不回落默认、不自动放宽；已保存会话不支持名称在连接前报具体名；known_hosts 信任独立；公钥认证签名算法不在五类。`SessionProfile.algorithms: Option<SshAlgorithmPolicy>`，`None`=现代默认；SSH 快速连接默认现代算法（已保存会话配置优先）；代码已落地，编译与静态门禁已通过；实际协商/错误/夹具自动测试已通过；实机/截图待验证。
- **保存会话类型扩展与移除 Connect All（D66）**：`SessionType::{Ssh,Telnet,Serial}`、`TelnetProfile`、`SerialProfile`，`SessionProfile` 扩展 `session_type/encoding/telnet/serial`（旧文件缺字段按 SSH）；会话树图标以预设/自定义图标优先，仅空或 generic terminal 才按类型取图标（SSH=terminal / Telnet=globe / 串口=connect）。Session Editor 按协议分组呈现：共用区（Folder/Session type/Name、Icon/Notes）+ 带协议标题的连接参数区（SSH/Telnet/串口各自字段 + 共享编码）+ SSH 专属 Authentication/Login Script/Proxy/Tunnels（仅 SSH 可见）。非 SSH 不显示、不聚焦、不校验、不泄漏 SSH 继承值，新建切换类型清理 SSH 草稿；类型创建后固定。Appearance 页级 Inherit 对三类保留；SSH 专属页 Inherit/父摘要仅 SSH；协议连接参数为会话级。字符集内层列表独立滚动（wheel 在内层不滚外层），选中/聚焦高亮只改颜色/背景/覆盖式 focus ring，不改边框宽度/内边距/文字/布局；主机密钥策略不是编辑器状态（Host 保存时保持旧值/None），SFTP 不是编辑器分节；算法区位于 Authentication 内且仅 SSH。移除 Connect All Host 方法及菜单/会话树/Sessions Manager 入口（自动测试已通过（2503 passed / 0 failed / 2 ignored）；未实机/未验收）；快速连接手动连接支持连接前/后另存并预填编辑器，不落盘、不打断、不改绑。
- **GPUI 工具栏/连接层/状态/编辑器（D61–D67）**：主窗外壳的连接工具栏位于菜单栏正下方、横跨整窗、位于左右 Dock 之上（五项固定：新建连接/断开/重连/保存为会话/字符编码，作用于聚焦叶标签；左右 Dock 从工具栏下方开始）；连接层按协议显示 SSH（字段 Host/Port/Username/Encoding，无认证字段）/Telnet/串口表单；编码下拉显示当前项；SSH/Telnet/串口断开标签显示断开角标 + 本地 shell 标记、不用标题变色/红色断字、不弹状态栏提示；SFTP 页断开/重连最终策略见上；Session Editor 按协议分组（共用区 + 协议连接参数 + 编码；SSH 专属分节仅 SSH；编码列表独立滚动；选中/聚焦高亮不占布局）；会话树显示类型图标（优先级见 D66）；Ctrl+Alt+] 与连接过程提示见 D62 补充；数据流 New Tab 本地 shell 在连接层隐藏时按终端计算（连接层可见时不亮）。代码已落地，编译与静态门禁已通过；自动测试已通过（2026-12-27，2503 passed / 0 failed / 2 ignored），未实机/未截图/未验收；设计与验收见 main-shell §25 与 gpui-design-language §20。
- **既有实现假设（自动测试已通过；实机/截图待验证）**：D57 数据流动指示器在旧投影中按“非终端活动标签（Quick Connect/SFTP/无会话）恒暗”；D60/D61 起 New Tab 是本地默认 shell，当前投影在连接层隐藏时按终端计算其数据流（连接层可见时不亮），自动测试已通过；实机/截图待验证；D54 terminal-preserve 的旧描述按 D63/§25.6 口径收窄。
- **未验证**：本工作面代码已落地，**编译与静态门禁已通过（2026-12-27）；自动测试通过（2503 passed / 0 failed / 2 ignored），未实机/未截图、未验收、未重建发布物**；模块名/字段名/默认值以当前工作树为准，自动测试已通过；实机/截图待验证，不写“已验证通过/已交付/已验收”。Session Editor 控件键盘可达性、MCP 授权/接管键盘可达、MCP/键盘/同步输入与统一编码协同、串口编辑器端口枚举/刷新（当前在快速连接层提供，编辑器手动输入）、i18n 新词条实际覆盖等自动测试已通过；实机/截图待验证；New Tab 本地 shell 数据流已按代码接入，自动测试已通过；实机/截图待验证；不写成已实现。验收清单见 [`gpui-migration-plan.md`](../migration/gpui-migration-plan.md) §8。

## 2026-12-28 本轮交互整改增补（用户决定；本轮源码改动，已编译未测试未实机）

> 状态：本轮已运行 cargo check --offline --workspace --all-targets 与 cargo build --offline --workspace 并通过，未运行测试或 cargo fmt；以下为当前工作树源码核对，**未实机/未截图/未验收、未重建发布物**，不写成已编译通过/已交付/已验证。与上文旧口径冲突处以本节为准（历史保留）。设计与状态见 [`gpui-design-language.md`](../design/gpui-design-language.md) §21、[`main-shell.md`](../design/main-shell.md) §26、[`yshell-current-status.md`](../product/yshell-current-status.md) §2.18、D68–D73。

- **终端滚轮（GPUI `main.rs` / `terminal_input.rs`）**：`WheelDelta::{Lines(f32), Pixels(f32)}`、`WheelScroll { carry: f64 }`、`take_lines(delta, line_height)`；`WHEEL_PIXELS_PER_LINE=20.0` 只在行高无效/非正时回退；`Lines(y)` 直接作为行数（OS 已按 `wheel_scroll_lines` 换算，避免再乘 3）；`Pixels` 除以活动终端逻辑行高（`painter.cell_size().height / painter.scale()`）。非有限/零返回 0；反向清 carry；小数余量结转；整行输出钳到 `i32`。`main.rs` 每窗持有 `wheel_carry`，一次 `TerminalInputAction::Scroll { lines }` → `scroll_active_terminal_fast` UI 调用；移除 16ms timer、平滑/`pending` 队列、`wheel_step_from_delta` 与 `reduce_motion` 滚轮分支；上下界仍由 Host 夹取；任一终端按键/滚动条拖拽/点轨道调用 `WheelScroll::cancel` 清余量。旧 `WHEEL_LINES_PER_NOTCH` 等平滑实现/单测删除，新 `WheelScroll` 单测只写未跑。
- **Settings（GPUI `view/settings_dialog.rs`）**：`SettingsNumberField { FontSize, ScrollbackLines, ScrollbackMaxCells }` + `SettingsNumberDraft { text, caret, dirty }` 承载自由输入；`number_field_edit` 把范围内十进制文本映射到既有 `SettingsEdit::{FontSize, ScrollbackLines, ScrollbackMaxCells}`，`number_field_error` 给简短越界提示，`settings_number_row` 渲染文本框/错误；`SettingsFocus` 数字停靠改为 `FontSize`/`ScrollbackLines`/`ScrollbackMaxCells`（旧 `*Decrease`/`*Increase` 不在新焦点链；Advanced 焦点链不再含编辑项）。`SettingsDialogState.choice_menu_open/highlight/options/scroll/anchors` + `open_choice_menu`/`close_choice_menu`/`step_choice_menu_highlight`/`choice_menu_highlight_value` 与 `choice_selected_index`/`choice_menu_edit` 驱动枚举下拉；`settings_choice_row` 渲染触发框（`Role::ComboBox`、当前值、chevron）/浮层，选择经既有 `SettingsEdit`（`SetLanguage`、`AppearanceMode`、`TerminalMiddleClick`、`TerminalRightClick`、`TerminalMultiLinePaste`、`TerminalWideLineMode`、`SftpConflictAction`、`SftpExternalEditor`、`McpListenLan`）发 Host，不乐观；`settings_tr` 增补简洁用户文案（旧兼容文案保留不渲染）。Terminal 页含 `settings_choice_row`（中键/右键/多行粘贴/超宽行）+ `settings_number_row`（最大回滚行数/单元格数）+ 恢复终端默认值；Advanced 只读显示调试日志状态与日志目录（开关在 General）；General 的 Language 已用 `settings_choice_row`。Host 草稿/持久化调用不变。状态：源码核对（9 处枚举均走 `settings_choice_row`、3 个数字字段走 `settings_number_row`，旧 segmented/stepper 渲染不在生产路径；旧兼容文案/测试以最终工作树为准），未编译未测试。
- **Session Editor（GPUI `view/session_editor.rs`）**：新增 `EditorChoiceDropdownKind`/`EditorChoiceDropdown`/`EditorChoiceDropdownOption`/`EditorChoiceDropdownModel`、`editor_choice_dropdown_model`、`SessionEditorState.choice_dropdown`、`prune_choice_dropdown`、`session_editor_dropdown_row`/`session_editor_choice_dropdown`（触发框 + 窗口坐标浮层，选项 `host_index` 映射既有 Host UI call，选择后等投影）；`EditorKeyIntent::{DropdownOpen, DropdownMove(i32), DropdownConfirm, DropdownClose}` 接线；覆盖会话类型、认证方式、串口数据位/校验/停止位/流控/换行、Telnet 本地回显、私钥、代理、编码、隧道类型、图标、方案 fallback 等。`text_dragging` + 文本单行输入框的 canvas（按下记录锚点、window mouse move 扩选、mouse up 结束；保存中不扩选）已完成鼠标拖选接线；单行字段沿用共享 `text_edit`（`select_all`/`cut`/`copy`/`paste`/`move_caret`/右键菜单）。`SessionEditorSection::description()` 新增六个分区的一行描述并在内容头部渲染（与 Settings 标题层级一致）。其余长提示/实现措辞清理以最终工作树为准。状态：已编译未测试未实机。
- **菜单前导槽与工具条（`menu.rs` / `shell.rs` / `assets.rs` / `icons.rs`）**：`MenuItem` 新增 `icon: Option<&'static str>`（`icon()` 以 `debug_assert` 校验已注册资产）；`menu.rs` Top/Tab/Terminal/Sessions/Panel 菜单 64 处 `.icon(...)`；`shell.rs` popup 行统一 12px 前导槽，`item.icon` 优先，其次 `item.checked`（✓/空占位），否则留空，禁用图标中性色。`assets::ICONS` 增加 `info`/`power`（51 个），`icons.rs`/`assets.rs` 测试计数 49→51（未运行）。`shell.rs::ToolStripeRow { Top, TopBottomDivider, Bottom, Spacer, CornerDivider, Corner }` 与 `tool_stripe_rows(top, bottom, corner)`：Top 组、Bottom 非空才插 `TopBottomDivider`、Bottom 组、`Spacer`、Corner 非空才插 `CornerDivider`、Corner 组；分割线容器 13px 高、20px×1px 发丝线；空槽不建按钮；新增 `tool_stripe_rows_keep_top_and_bottom_together_above_the_corner` 单测（未运行）。其它工具窗自绘菜单未改，不写成全部统一。
- **MCP 协议/HTTP（`yshell-mcp/src/{protocol,lib,http}.rs`）**：`protocol.rs` 删除 `METHOD_SESSION_RUN` 与 `IpcResult::SessionRun`，新增 `METHOD_SFTP_UPLOAD`/`METHOD_SFTP_DOWNLOAD` 与 `IpcResult::SftpTransfer`；`IpcErrorBody` 新增可选 `state`/`blocker`/`tab_id`（serde default/skip none）、`IpcResponse::err_body`；`MCP_BOUNDARIES_TEXT` 改写为按键式输入 + SSH-only SFTP 口径。`http.rs` 移除 `session_run` 工具/分发/结果；`session_input` schema 去掉 `append_newline`；新增 `sftp_upload`/`sftp_download` 描述与 schema；`ToolError { code, message, state, blocker, tab_id }` 把 IPC 结构化错误透传为 MCP 工具错误 JSON（`error`/`message`/`code` + 可选 `state`/`blocker`/`tab_id`）；工具数为 18（新增描述/单测只写未运行）。
- **MCP Host（`runtime/mcp.rs` + `mcp_server.rs`）**：`mcp_server.rs::dispatch_via_inbox` 删除 `session_run` 分派/等待循环（同步 `dispatch_session_run`/`sync_handle` 移除），请求直接入 inbox 等响应；`runtime/mcp.rs` 分派 `METHOD_SESSION_INPUT/SEND_KEY`、`METHOD_SFTP_UPLOAD/DOWNLOAD`。`mcp_require_connected_terminal` 校验 tab 为终端的 runtime、`SessionState::Connected` 且 `mcp_blocker_for_session == "none"`（已连接的本地终端可键入），否则 `not_connected`（含 state/blocker/tab_id，不发送任何字节）；`mcp_session_input_ipc` 拒绝 `append_newline`、调用 `mcp_validate_typed_text`（拒绝空文本/控制字符/私用区 `invalid_text`），经 `mcp_send_terminal_input` 再检查连接态并 `encode_mcp_text_input`（按当前编码逐字符；不可编码整批拒绝且不写入，记 `terminal-input-unmappable` 状态）后一次 `mcp_write_terminal_bytes`。`mcp_session_send_key_ipc` 走 `mcp_send_terminal_key`（命名键/字面键编码后一次写入）；均要求 `mcp_require_control` 与 `mcp_allow_control_tab`。`mcp_ssh_sftp_config_for_tab` 仅允许终端、非本地、`TransportKind::Ssh`、非 `SessionSource::Provider`、`Connected` 且 blocker none（否则 `unsupported_session` / `not_connected`）；`mcp_sftp_upload_ipc`/`mcp_sftp_download_ipc` 校验必需 `tab_id` 与路径（上传本地必须是可读普通文件；远端必须是文件路径非目录；下载本地不能是目录）、`overwrite` 布尔（默认 false），`Skip` vs `Overwrite`，构造 `SftpJobSpec::{UploadFile,DownloadFile}`（`follow_symlinks=false`）交 `mcp_queue_sftp_transfer` → `submit_sftp_spec`（现有 SFTP 队列），生成 `IpcResult::SftpTransfer`（transfer_id/真实队列状态/路径/overwrite/policy/completed），不等待完成、不宣称完成；失败 `sftp_queue_failed`。`MCP_BOUNDARIES_TEXT` 由 `mcp_status_detail` 投影为 `settings_mcp_boundaries_text`。新增协议/HTTP/Host 单测只写未运行。
- **Windows MSI 卸载（`packaging/windows/gterm.wxs` / `xtask/src/installers.rs`）**：新增 `GTERM_KEEP_USER_DATA`（默认 `1`）与 `GTERM_DELETE_USER_DATA`（默认 `0`）、`GTermUninstallDlg`（默认勾选保留）；Remove → GTermUninstallDlg → VerifyReady；`Next` 在 `GTERM_KEEP_USER_DATA <> "1"` 时置 `GTERM_DELETE_USER_DATA=1`，keep=1 时置 0；`SetProperty gtermremovedatadir = [PersonalFolder]gTerm`（execute 序列、AppSearch 后）仅在 `REMOVE="ALL" AND NOT UPGRADINGPRODUCTCODE AND GTERM_DELETE_USER_DATA="1"`；`util:RemoveFolderEx` 在 `On="uninstall"` 清理该私有属性；wxs 增加 `xmlns:util="http://schemas.microsoft.com/wix/UtilExtension"`，`xtask` 的 WiX 调用带 `-ext WixUtilExtension`。升级/静默默认不删。`xtask/src/installers.rs` 新增 `msi_wxs_uninstall_asks_to_keep_data_and_only_deletes_on_explicit_opt_out`（断言对话框/默认勾选/删除条件/`REMOVE=ALL`/`UPGRADINGPRODUCTCODE`，只写未运行）。边界：仅 MSI；deb/rpm、DMG、portable 无交互清理；`/qn` 默认保留，自动化需显式 `GTERM_DELETE_USER_DATA=1`；提升上下文/重定向 Documents 可能找不到实际数据；自定义 `--config-dir`/其它 Windows 账号不删。未构建 MSI、未运行卸载。
- **未验证**：本轮已运行 cargo check --offline --workspace --all-targets 与 cargo build --offline --workspace 并通过，未运行测试或 cargo fmt；以上源码改动（含新增单测）均未执行、未实机/未截图/未验收、未重建发布物；不写“已验证通过/已交付/已验收”。待验证项与状态见 [`yshell-current-status.md`](../product/yshell-current-status.md) §2.18、[`main-shell.md`](../design/main-shell.md) §26.7。

## 2026-12-29 增补（GPUI 内存/性能优化，工作树）

- **Host tick 分项 dirty**：`HostTickResult` 增可选 `ui_dirty`/`terminal_dirty`（旧 Host/旧伪造缺字段回退为两者=`dirty`；聚合 `dirty`=OR）；Host 用轻量 `TickUiFingerprint`（tabs/未读/会话状态/输入同步/SFTP 路径与 listing loading/数据流/窗口聚焦/各会话终端滚动几何 scrollback/offset/viewport/has_scrollback/has_screen_content/selection 摘要）在 poll 前后比对，变化归 `ui_dirty`，仅终端帧变化归 `terminal_dirty`；GPUI worker 仅 `terminal_dirty` 时不发 `get_projection`，直接用缓存 projection 刷新终端快照（split 强制重拉非聚焦叶；聚焦叶由 primary 快照承载不再请求；不再拉 legacy secondary 快照，Host API 与视图 SecondarySnapshot handler 保留兼容）。
- **预览帧编码/缓存**：Host `TerminalFrame.rgba` 与 wire `ThemePreviewFrame.rgba` 改标准 base64 字符串 serde（无换行），反序列化兼容旧 `Vec<u8>` 数组（旧 Shell 读新 Host 的 base64 不兼容，需配套 Shell）；Host `LivePreviewRenderer` 按 palette/font/font_size/scale/area/language 单槽缓存上一帧，输入不变跳过重光栅；`yshell-terminal` `glyph_cache` 加 4096 上限（帧前/帧后超限清空，当前帧像素不变）。
- **Shell 状态共享与去克隆**：`ShellView.state` 封为 `SharedShellState(Rc<ShellState>)`（Deref/DerefMut 用 `Rc::make_mut`，render 取 O(1) Rc 句柄）；`state_from_projection` 去掉整份 `previous.clone()`，只保留真正复用的本地字段；`TerminalPainter.cached_snapshot` 改 `Arc<WireTerminalSnapshot>`（main 建窗路径 `update_shared_snapshot` 共享同一 Arc）；links 随新位图缓存；`cached_snapshots/cached_secondary/cached_leaf` 仅未建窗时写入、建窗 remove 取走；split 聚焦叶不重复光栅（视图用 primary slot），焦点切换清理新聚焦叶旧像素/用 primary 快照 re-seed 旧聚焦叶，re-seed 仅对新投影中仍存活的 terminal 叶生效；聚焦叶仍即时发 `sync_window_pane_terminal_size`（用 primary painter metrics），非聚焦叶跳过。
- **减少无效重绘**：终端 slot 更新仅在终端当前可见时 `cx.notify()`；MCP 控制光晕窗口不活跃时走静态分支（保留 reduce_motion）；Quick Commands fade 计时改事件路径（渲染期不写共享 state）。
- **热路径减分配**：`terminal_links::detect_links` 行级临时 Vec 跨行复用、`is_openable_url` 不做 lowercase String 分配；SFTP/Transfers/Quick Commands/Find/Sessions Manager 去掉每帧整 View clone、逐行重复 String 分配；Sessions Manager 每帧一次 `HashMap` 状态索引替代逐行线性扫描；`find_count_text` 单遍填充。未做视口虚拟化（保留屏外行 UIA/键盘语义）。
- **构建/引擎**：根 Cargo release 为 gpui/gpui_platform/gpui_platform_windows/gpui_renderer_d3d11/gpui_util/gpui_scheduler/taffy/harfrust/swash/usvg/resvg/tiny-skia 加包级 `opt-level=3`（整体仍 `opt-level="s"`+fat LTO，`yshell-terminal` 既有 opt3）；vendored gpui_platform_windows 改 demand-driven `RedrawWindow`（presentability 变化/首帧/刷新路径仍 invalidate），实现 `frame_waker`/`schedule_frame`；gpui window `request_frame` 补 `high_rate_input` 以保留原 1 秒 keepalive 语义（见 vendor PATCHES.md，未实机）。
- **未做/待实机**：终端位图纹理池/同 ImageId 更新（依赖外部 `gpui_renderer_d3d11`）、`.cached()` 子 entity 拆分、大列表 `uniform_list` 视口虚拟化；GPUI Windows 消息循环、焦点切换 re-seed、DPI 缩放、MCP 光晕等需真机冒烟。**本轮验证（2026-12-29 最终状态）**：`cargo xtask check`（fmt + clippy `-D warnings`）PASS；`cargo xtask test` **58 suites / 2646 passed / 0 failed / 2 ignored**；`cargo build --offline --workspace --all-features --locked` PASS；`cargo check --release -p yshell-gpui -p gpui_platform_windows` PASS。未实机、未截图、未验收、未重建 dist。

## 2026-12-28/29 快捷键系统重设计（Xshell 8 默认键位）

- **配置与 Host 权威**：`yshell-config` 的 `UiProfile.keymap` 持久化 `[ui.keymap]` 用户覆盖（绑定 ID → 规范化 chord；`""` 为显式清除；缺省继承默认）；Host `runtime/panels.rs` 的 `set_keymap_binding` / `reset_keymap_binding` / `reset_keymap_bindings` 立即落盘并返回投影；`AppProjection.keymap_overrides` 经 Host 投影进入 `yshell-gpui-wire::ShellProjection.keymap_overrides`，再到 `ShellState.keymap`（`ResolvedKeymap`）。Host 不持有默认键位表，只保存覆盖/清除，Shell 端校验并解析。
- **GPUI 键位核心**：`view/shortcuts.rs` 定义 `ShortcutScope`（App/Window/Terminal/Dock）、`KeyChord` 解析/规范化/显示/终端安全判定、`CommandSpec`/`BindingSpec` 表、继承/自定义/已清除三态、同范围冲突与主标签派生；`view/shortcuts_window.rs` 提供原生无模式 Keyboard Shortcuts 工具窗（搜索/筛选/录制/清除/冲突替换/恢复默认）与 `ToolWindowKind::Shortcuts`（20 个工具窗）。`TerminalInputState.clipboard_shortcuts=false` 由 GPUI 主窗设置，旧 Ctrl+C/V 剪贴板分支只在测试适配保留；终端复制/粘贴/滚动由 Terminal scope 绑定派发。
- **路由**：`ShellView::on_key_down` 在模态/弹层/popup/连接层等现有优先级之后调用单一键位路由 `run_main_window_keymap`。终端聚焦：Terminal 绑定 → terminal-safe App 绑定 → 终端原始编码；Dock 聚焦：Dock → App → Window；chrome：App → Window。`Ctrl+Q` 为 App 绑定 `app.quit`，经路由派发 `ShellAction::Quit`；不再注册 GPUI `KeyBinding("ctrl-q")` 或使用 `App::intercept_keystrokes`；F10/F6/Shift+F6/Alt 访问键/Alt 单击手势由键位表驱动。终端、文本输入、IME/AltGr/dead key 的底层输入适配边界保持不变；普通 `Ctrl+字母` 在终端中优先给终端（复制/粘贴用 Xshell 8 的 Ctrl+Insert / Shift+Insert）。
- **菜单与入口**：`MenuItem.shortcut` 由 `ShellState.keymap.primary_label` 派生（String），顶层/右键/菜单栏 aria/tooltip 同步；`ShellAction::OpenShortcuts` 主窗/工具窗 handler 与 `ToolWindowKind::Shortcuts` 全链路接入；Tools → Keyboard Shortcuts…、Settings → General → Keyboard Shortcuts（Open）打开该工具窗。
- **状态**：`cargo xtask check`（fmt + clippy `-D warnings`）PASS；`cargo xtask test` 全绿（GPUI 1165/0/1，`yshell-app --lib` 712/0/0，wire 51+5/0）；`cargo build` GPUI/Host 成功。未实机/未截图/未验收/未重建 dist。详见 [`design/shortcuts.md`](../design/shortcuts.md) 与 [`product/yshell-current-status.md`](../product/yshell-current-status.md) §2.19/D74。
