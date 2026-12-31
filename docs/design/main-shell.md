# GPUI 主壳 v2 结构与交互规范

> 更新：2026-12-24 09:45（`spike/gpui-poc`；**Stage E / Phase 20 终审 PASS-with-notes / 已签收（verifier-11 task-91，report-stage-e.md；首轮 FAIL 仅 BUG-E1 → 修复后定向复验 PASS，无剩余产品 BUG）**：Tunnels 真 -L/-R/-D、SFTP 16KiB/park/覆盖/RemoteMove-Delete、i18n 424 模板、a11y F6/UIA/Invoke/ListItem、19 原生 D47 工具窗与 D49 UX 返工（Auth full-bleed 580×320、原生 titlebar only、固定无 min/max/resize、模态禁主窗 vs Find/SessionsManager/QuickCommands 无模式、文本右键菜单、160/140ms 动效受 Reduce motion、文案简洁）、Quick Commands 分组/本地终端、Host 快速 -43/Saved auth、theme/font、IME/AltGr/dead key/text_edit 全单行字段、终端三击整行/滚动条/URL、SessionEditor nested discard/login-step/tunnel full-bleed（BUG-E1 修复）；GPUI **15:24:24 / 640,622,024 / `714FD3A5…`**、Host+worker+mcp+fallback **14:13:05**；GPUI 881/0/1、Host full 594/0/0、xtask test/ci 1978/0/2、xtask check/fixture PASS；Stage E dist `BB037870…` 35,705,006 B verify PASS；docs 152 图 = 132 既有 + 20 Stage E；Stage D/C/B/A 已签收）
> 地位：主壳布局/交互/文案/启用规则的结构规范；视觉 token 与组件样式以 [`gpui-design-language.md`](gpui-design-language.md) 为唯一设计依据。  
> 事实来源：`crates/yshell-gpui/src/view/{shell.rs,state.rs,menu.rs,theme.rs,icons.rs}`、`main.rs`、`host_worker.rs`、`terminal_frame.rs`；Host 方法表 `crates/yshell-app/src/host/runtime_dispatch.rs`。  
> 注意：本文描述当前规范与已落地行为；§16 按 Phase 保留当时的增量记录，旧“未做/待补”若已被后续 Phase 实现，以最新 §16.23–§16.24 与 `docs/product/yshell-current-status.md` 为准。**2026-12-26 增补见 §20（dock2 / appearance2 / editor2 / SFTP 定稿补记）与 §21（mcp-ui / tray-host）；2026-12-27 实测修复见 §22（folder-inherit / manager-return / PANE 整槽命中 / Settings 内嵌预览 / SFTP 未就绪文案 / terminal-preserve / DPI 实测备注）；均为工作树，仅编译，未运行测试/未实机。会话树层级与横向占用见 §23、内置会话图标见 §24（按要求已编译、未测试、未实机）；新连接能力工作面见 §25（代码已落地；编译与静态门禁已通过（2026-12-27），自动测试通过（2503 passed / 0 failed / 2 ignored），未实机/未验收）；最新 2026-12-28 本轮交互整改见 §26（用户决定；本轮源码改动，已编译未测试未实机），§20.8 的 segmented pill/stepper 与 §21.1 的 17 工具/`session_run` 等旧口径以 §26 为准，历史保留。**2026-12-29 MCP 会话级授权与 AI 控制视觉见 §27（工作树；已通过编译检查与相关定向测试，未实机/未截图/未验收），§21.1/§21.2 的旧 MCP 授权/接管 UI 与 §26.5 的 18 工具口径以 §27 为准，历史保留**。
> **D50（2026-12-24）**：当前版本 GPUI-only；Slint 源码暂留磁盘但已移出编译/发布/启动链（无 feature 开关），无 Slint fallback。D50 后尚未重建新 final/dist、未 verifier 复验；Stage F final 仍为 identity-3。
> **2026-12-24 晚（已过编译/静态检查；未测试/未实机）**：工具窗 full-bleed/固定尺寸、菜单纯透明度动效、行级操作进右键菜单、Sessions dock 只留树、选区统计 chip、SFTP 本地目录开关/默认下载目录/拖入接线等改动在工作树中；**已通过 `cargo check`/`cargo fmt --check`/`cargo clippy -D warnings`（仅编译/静态检查，未运行任何测试）；未提交、未实机验证、未截图验收**，详见 §17。
> **2026-12-25 工作树（仅编译，未运行测试/未实机/未截图）**：状态栏移除左下 Host 操作说明、dock 左右/底边拖拽调尺寸、工具窗内容适配尺寸与 DPI/最大化防御、Saved Sessions 会话拖到文件夹、SFTP 跟随终端 cwd、SFTP 底栏常驻提示移除、SFTP 文件表列宽拖动/横向滚动/字号图标、`session-moved` 本地化、菜单栏移除左侧品牌图标；详见 §18 与 status §2.9。**editor-ux**：Session Editor 的 Username 移入 Authentication、新建文件夹改用 Folder Editor 新建模式，详见 §19 与 status §2.10。
> **2026-12-26 工作树（仅编译，未运行测试/未实机/未截图）**：Dock 配对槽位比例分屏与三条内部分隔条、六个 resize 手柄统一 120ms opacity 淡入淡出、PANE 拖拽整槽落点预览、Pane 头部关闭 × 重做、Top 菜单标题锚点统一、Saved Sessions 会话行只显示图标+名字、原生标题栏明暗跟随应用主题、Settings 字体下拉与统一 segmented pill、三处预览固定默认字体/16px、预览字体与 Session/Folder Editor 配置风格/页级 Inherit/下拉选择器/Appearance 预览；详见 §20 与 status §2.11；SFTP 面板滚动条/折叠栏/菜单锚点等定稿补记见 §20.13。**2026-12-26 晚**：MCP 控制授权/接管 UI、Host Windows 托盘与常驻开关见 §21 与 status §2.12。**2026-12-27 实测修复**：Folder Editor 页级 Custom 标记（`explicit_sections`）、Sessions Manager 新建文件夹返回并定位、PANE 整槽拖放命中、Settings Appearance 内嵌 126px 预览、SFTP 未就绪 footer 单句、断线未关闭标签保留终端屏幕、DPI 96/100% 实测备注（暂不动尺寸）见 §22 与 status §2.13。**2026-12-27 追加（仅编译，未运行测试/未实机）**：分屏/调宽手柄命中带加宽与示意线弱化、GPUI 中文本地化补漏、状态栏终端数据流动 ↑/↓ 指示器（dataflow）见 §22.9–§22.11、§9 与 status §2.13/§2.14。
> **2026-12-27 新连接能力工作面（D60–D67；代码已落地；编译与静态门禁已通过（2026-12-27），自动测试通过（2503 passed / 0 failed / 2 ignored），未实机/未验收）**：不内置 PowerShell/平台默认本地 shell、快速连接层与连接工具栏（菜单栏正下方、横跨整窗、位于左右 Dock 之上）、Host 目标复用原则、断开回退/重连、旧输出缓冲只承诺不主动清空（不冻历史段）、统一编码/Telnet/串口、保存会话类型扩展、SSH 算法允许列表、移除旧 Quick Connect 入口与 Connect All。**§25 为最新设计口径**；§1–§24 中与 §25 冲突的旧单输入 Quick Connect 卡片（历史 560px 形态）、`Ctrl+O`、Connect All、“已开始使用也替换/只读历史段/冻结画面/跨段”等旧句以 §25 为准，历史 Phase 记录保留；未验证项见 [`gpui-migration-plan.md`](../migration/gpui-migration-plan.md) §8。
> **2026-12-28 本轮交互整改（用户决定；本轮源码改动，已编译未测试未实机）**：终端滚轮即时跟手、Settings 信息架构/可输入数字框/枚举下拉、Session Editor 一致性与标准单行编辑、菜单前导槽与工具条分组、MCP 移除 `session_run` 并改按键式输入 + 仅 SSH 的 SFTP 上传/下载、Windows MSI 卸载默认保留数据；规则见 §26、[`gpui-design-language.md`](gpui-design-language.md) §21、[`yshell-current-status.md`](../product/yshell-current-status.md) §2.18、[`overview.md`](../architecture/overview.md) 增补。本轮已运行 cargo check --offline --workspace --all-targets 与 cargo build --offline --workspace 并通过，未运行测试或 cargo fmt，未实机/未截图/未验收，不写成已交付/已验证。
> **2026-12-28 快捷键系统重设计**：命令/键位模型、上下文优先级、Xshell 8 默认键位、清除与改键、快捷键工具窗以 [`shortcuts.md`](shortcuts.md) 为准；本文 §3、§14–§16、§25 中旧的快捷键默认值与“`Ctrl+Q` 由 GPUI binding 处理”等描述由该文档覆盖，历史记录保留。
> **2026-12-29 MCP 会话级授权与无窗口创建（用户决定；工作树源码改动；已通过编译检查与相关定向测试，未实机/未截图/未验收）**：MCP 授权由全局锁改为“同一时刻单活动控制（带 `tab_id`）+ 单会话 pending 审批”，grant 按 `(conversation_id, tab_id)` 保存；`request_control` 必带 `tab_id`（可选 `conversation_id`/`agent_name`/`agent_icon`）、允许后写 grant + 活动控制，同对话同 tab 在有效期（默认 60 分钟，`mcp_control_grant_minutes` 1–1440）内再次调用（仍须调用）免手动弹窗；`release_control` 仅清活动控制、保留 grant，用户 Exit（`exit_mcp_control`）结束活动控制并撤销当前 grant；`mcp_consent_timeout_secs`（默认 60，1–3600）由 Host tick 超时自动回复，`mcp_consent_timeout_allow` 默认拒绝、可配允许，超时不持久化全局自动批准，`mcp_auto_approve_control` 保留、弹窗无 “Don’t ask again”；`connect_saved`/`duplicate_session` 改会话级授权（允许后自动活动控制 + grant，拒绝/超时拒绝不建 tab），新增 `reconnect_session`（工具 18→19）；无窗口时 Host tick 请求开窗（已有窗口不额外开），MCP 异步统一 `handle_mcp_request_with_reply`；Settings→MCP 新增会话授权有效期/审批超时（文本框）/超时处理（拒绝/允许下拉）；UI 改静态顶部 2px accent 细线 + 右上头像/名称胶囊、中性底状态栏 chip、500px 授权弹窗、头像 data URI 本地解码缓存。**以 §27 为准**；§21.1/§21.2 的旧 MCP 授权/接管 UI 与 §26.5 的 18 工具等口径为历史时点（历史保留）。本文仅按当前工作树只读核对，**未实机/未截图/未验收；编译、门禁与测试状态已通过编译检查与相关定向测试，未实机/未截图/未验收**；不写成已交付/已验证。详见 §27、[`gpui-design-language.md`](gpui-design-language.md) §22、[`yshell-current-status.md`](../product/yshell-current-status.md) §2.20、D75–D77、[`overview.md`](../architecture/overview.md) 2026-12-29 增补。

---

## 1. 窗口骨架与层级

```
原生 OS 标题栏（gTerm；系统窗口按钮）
├─ 菜单栏（30）：File Edit Session View Tools Help + … + gTerm <version>（无品牌图标）
├─ body
│  ├─ 左 Dock 列（Sessions 等；可隐藏）
│  ├─ 中间 workspace 列
│  │   ├─ 连接工具栏（D61；仅中间列；固定五项：新建连接/断开/重连/保存为会话/字符编码）
│  │   ├─ 标签条（34）：标签（活动态/连接图标/AI 徽标/关闭）+ `+`；**只横跨中间列**
│  │   ├─ workspace（终端位图 / 新页面本地默认 shell 与连接层 / 空态）
│  │        └─ 底部 Dock 行（如 SFTP/Transfers；可隐藏）
│  └─ 右 Dock 列（Tunnels 等；可隐藏）
└─ 状态栏（24）：● 连接态 目标 … 选区 · SYNC/REC · 尺寸 · 编码 · 后端
```

叠加层（从低到高）：连接层（覆盖在本地默认 shell 上，在 workspace 内；D61 起替代旧 Quick Connect 卡片，§25.2）→ 弹出菜单/右键菜单（整窗 scrim）。About/Settings/Auth/关闭确认等为独立原生工具窗（§17.1），不占主窗叠加层；in-shell 卡片仅作 fallback 保留。

键盘归属：**弹出菜单 > 连接层 > 终端**（§13/§25.11）；原生工具窗各自持键/模态，不落到主窗。

- 原生标题栏：不自绘 caption、无拖拽条、无 Mica（D43）。窗口标题 `gTerm`；窗口内不重复窗口标题，仅在菜单栏右侧显示 `gTerm <version>`。
- **标签条归属 workspace 列（2026-12-19 用户纠正）**：标签条位于连接工具栏下方，但**只占中间 workspace 列**，不侵占左右 Dock/PANE 区域。左右 Dock 从连接工具栏下方通高到状态栏；底部 Dock 仍夹在 workspace 下方。标签条由当前 pane leaf 渲染（分屏后每个 leaf 各自拥有标签条）。旧实现把标签条放在 `body` 之前整窗横贯，已修正。
- **连接工具栏（D61/§25.3）**：位于主窗口**菜单栏正下方、横跨整窗、位于左右 Dock 之上**；每个主窗口一条，作用于当前聚焦叶标签；固定五项、占位不隐藏。
- 布局数据来自 Host 投影的 `layout`（左右/底 dock 面板列表与可见性）与本地 `ShellState`（`left_dock_width` / `right_dock_width` / `bottom_dock_height` 等）；视图不自己造 dock 行或面板。左 dock 右缘、右 dock 左缘、底部 dock 上缘可拖动调宽/高：拖动中走 Host `panel_width_preview`，松开 `panel_width_commit` 持久化，Esc 还原起始尺寸（§18.2）。**2026-12-26**：同侧配对槽位同时可见时按 Host 投影的 `left_split_ratio` / `right_split_ratio` / `bottom_split_ratio` 上下/左右分，另有 11px 透明命中带的内部可拖分隔条（2px 示意线；§20.1）。
- **D40 工具条**在 body 最左/最右（36px）：左 Sessions/SFTP，右 Tunnels/Quick Commands/Transfers；点击 `TogglePanel` → Host `toggle_panel_visible`；active 由 resolved layout 决定；Focus 模式隐藏工具条与 dock。旧的 `Sessions / Docks / Focus` 标签条开关已移除（Focus 仍在 View 菜单）；`ToggleRightDock` 旧本地行为仅保留兼容。
- `Docks` 面板：Sessions、Tunnels、**SFTP、Transfers** 均有真实投影内容（Phase 11 SFTP/Transfers：双栏本地/远程/上传下载/冲突/属性/Chmod、真实传输行/逐行与批量动作）；Quick Commands 为真实投影内容（见 §16.21）。打开 SFTP 会触发 Host 真实 SFTP 连接；夹具无 SFTP 子系统时 Host 会把整个 runtime session 置 disconnected（`sftp.rs:1556-1574`），面板显示真实断开态与本地栏，关闭后双击重连恢复。
- **原生工具窗（D49 + 2026-12-24 晚；2026-12-25 尺寸/定位/DPI 更新见 §18.2）**：所有工具窗（含无模式 Find/SessionsManager/QuickCommands）以 native titlebar 为唯一标题栏，内容 full-bleed（无 scrim/居中圆角卡片/重复内层标题/×）；仅内嵌 in-shell 卡片保留旧样式；工具窗 root 顶部统一 8px 留白。无模式 Find/SessionsManager/QuickCommands 仍为 `WindowKind::Normal`（不抢 owner 主窗），但固定尺寸、不可拉伸/最小化/最大化；尺寸按内容适配（`tool_window.rs` 为准，见 §18.2）。子页/子对话框在 native 窗内 full-bleed 并保留紧凑子页标题（不是第二层标题栏）。详见 §17.1。

---

## 2. 状态来源与“真实数据”规则

- `ShellState` 由 `terminal_frame::state_from_projection` 从 Host `get_projection(0)` 映射；每次 `UiCall`（成功或失败）后强制重新投影；视图不直接改 Host 状态。
- 投影没有的：不编造。`ShellState::default()` 不产生 Host 数据；无会话树 → Sessions 空态；无 tunnels → Tunnels 按 `tunnels_summary_kind_text` 空态；无终端快照 → `Waiting for terminal`；无 tab → `No tabs open`。
- 本地状态只有视图 chrome：弹出菜单、About 可见、`focus_mode`、dock 开关（由 Host 面板存在性决定是否改走 Host）、`dont_ask_again` 复选（随 Confirm 发送）。其余都来自 Host。
- 菜单/右键的启用条件来自 `ShellFlags`（Host 投影字段的镜像）与本地状态（当前 tab、标签位置、dock 是否打开）；`menu.rs` 是纯函数模型，可单测。

---

## 3. 菜单栏（File / Edit / Session / View / Tools / Help）

- 位置：原生标题栏下方、标签条上方；高 30（`MENU_BAR_H`）。**菜单栏无品牌图标**（2026-12-25 起）：左侧直接从六个标题 `File / Edit / Session / View / Tools / Help` 开始（标题自身的 `px_2` 提供 hover 内边距）；右侧版本文字（Host `app_version_text`，空则隐藏）。
- 交互：左键点标题开/关；Top 菜单已打开时鼠标移到另一个标题立即切换（无动画）；打开态标题用 `selection_bg` + `text_primary`，hover 用 `menu_hover_bg`；点击外部（透明 scrim，从菜单栏下沿开始）或**菜单栏空白处**关闭；Esc 关闭；点击可用项 → 先关菜单 → dispatch；disabled 项无 hover、无 pointer、无 action。菜单/右键已支持 ↑/↓/Enter/Esc 导航、hover 更新选择、底部 hint footer（选中/悬停项 hint 显示）。`shortcut` 字段已接线的项显示真实快捷键（`Ctrl+S/,/B`、F5、F11、Ctrl+F、Ctrl+Shift+S；`Ctrl+O` Quick Connect 自 D61 起移除）；未接线项不显示 shortcut。Alt 助记符与原生 tooltip（约 400ms）已接（Stage B/D）。
- **v2 第一批状态（历史记录；D61 起 File→Quick Connect 已删除/作废，不作现行证据）**：已实现并经真实 Host + SSH 夹具实测（10:29:03 build）：File→Quick Connect 打开真实 QC；View→Sessions 隐藏/恢复（终端 100×37 ↔ 74×37）；标签右键/终端右键/About/菜单切换/Esc 关闭正常；gpui stderr 空、无 panic。逐项证据与待补验证见 §14。
- 菜单模型：`view/menu.rs::build_top_menu(TopMenu, &ShellState)`；每个 `MenuItem { label, shortcut, enabled, checked, action, hint, separator }`。
- 动作映射：`ShellAction::suggested_host_call()` → `main.rs::host_call_for_action` → worker `HostCommand::UiCall`；Host 方法均已在 `runtime_dispatch.rs` 中确认存在。`Copy`/`Paste`/`Paste as Bracketed`/`Quit` 在 `main.rs` 特判（剪贴板、shutdown、app.quit）。

### 3.1 File

| 菜单项 | 启用条件 | 行为 / Host 调用 | 说明 |
|---|---|---|---|
| New Session... | 启用 | `start_new_saved_session_editor()` | Host 投影 `editor_modal_visible` → 六分区 Session Editor |
| Sessions... | 启用 | 本地 `OpenSessionsManager` → 原生无模式 `gTerm - Sessions Manager`（960×680，固定尺寸，见 §17.1） | 同 Session 菜单的 Sessions Manager 入口 |
| Quick Connect（D61 已移除） | — | — | 旧 File 菜单入口与 `Ctrl+O` 已删除；统一入口为连接工具栏“新建连接”（§25.3）。 |
| Save Active Session | `flags.has_active_session` | `save_active_session()` | 无活动会话时禁用，hint `"Open a session before saving it."` |
| Settings... | 启用 | **本地** `OpenSettings` → 原生 `gTerm - Settings` 工具窗（980×720，full-bleed；七分区） | `Ctrl+,`；MCP Port/API key 可编辑、Advanced 调试目录显示 |
| Quit | 启用 | **本地**：`worker.shutdown()` + `app.quit()` | 不是 Host `ui_call`；Ctrl+Q 全局绑定同效 |

### 3.2 Edit

| 菜单项 | 启用条件 | 行为 / Host 调用 | 说明 |
|---|---|---|---|
| Copy | `flags.terminal_has_selection` | `HostCommand::CopySelection` | Host `copy_active_terminal_selection` + 读回文本；无选区禁用 |
| Paste | `flags.has_active_session` | 读 OS 剪贴板 → `paste_text_into_terminal` | 无文本不发；无活动会话禁用 |
| Paste as Bracketed | `flags.has_active_session && flags.active_session_connected` | 读 OS 剪贴板 → `paste_text_into_terminal_bracketed` | 包装 `CSI 200~/201~`；未连接禁用 |
| Select All | `flags.has_active_session` | `select_all_active_terminal()` | — |
| Clear Terminal | `flags.has_active_session` | `clear_active_terminal()` | 清可见屏 |
| Clear Scrollback | `flags.terminal_has_scrollback` | `clear_active_terminal_scrollback()` | 无 scrollback 禁用 |
| Find... | 启用 | **本地** `OpenFind` → 独立原生 `gTerm - Find` 窗口（固定大小：常规 560×280，Search all tabs 时 560×500；full-bleed，Stage D；task-64 native Find PASS） | `Ctrl+F`；Host `terminal_search_*` 投影 |

### 3.3 Session

| 菜单项 | 启用条件 | 行为 / Host 调用 | 说明 |
|---|---|---|---|
| Connect | `flags.has_saved_selection` | `open_selected_saved_session()` | 连接 Sessions 中选中的保存会话 |
| Disconnect | `flags.active_session_connected` | `disconnect_active_session()` | — |
| Reconnect | `flags.has_active_session && !flags.active_session_connected` | `reconnect_active_session()` | 已连接时禁用 |
| Duplicate Tab | 有 active tab 且 `has_active_session` | `duplicate_tab(tab_id)` | 用当前 active tab id |
| Edit Session... | `flags.has_saved_selection` | `load_selected_saved_session_into_editor()` | 需先在 Sessions 选中保存会话；打开六分区编辑器 |
| Tunnels（check） | 启用；勾选 = 右 dock 含 Tunnels | `toggle_panel_visible(["tunnels"])` | 与 View > Tunnels 同一动作 |

> **D62 起**：Session 菜单的 Connect / Reconnect 等所有连接入口都按 §25.4 由 Host 选择目标；正常连接中的标签不被悄悄替换。

### 3.4 View

| 菜单项 | 启用条件 | 行为 / Host 调用 | 说明 |
|---|---|---|---|
| Sessions（check） | 启用；勾选 = 左 dock 含 Sessions | `toggle_panel_visible(["sessions"])` | 与标签条 `Sessions` 同效 |
| Tunnels（check） | 启用；勾选 = 右 dock 含 Tunnels | `toggle_panel_visible(["tunnels"])` | — |
| File Transfer (SFTP) | 启用；勾选 = `panel_active(Sftp)` | `TogglePanel(Sftp)` → Host `toggle_panel_visible(["sftp"])` | `Ctrl+Shift+S`；D40 BottomLeft dock |
| Transfers | 启用；勾选 = `panel_active(Transfers)` | `TogglePanel(Transfers)` → Host `toggle_panel_visible(["transfers"])` | D40 BottomRight dock |
| Split Right / Split Down | Host `tab_menu_split_enabled`（有活动标签、未到叶上限） | `split_workspace(["right"|"down"])`（Host 拥有布局） | Stage B 已迁；不再恒禁用 |
| Full Screen | 启用 | **本地** `window.toggle_fullscreen()` | 不经过 Host |
| Focus Mode（check） | 启用；勾选 = `state.focus_mode` | **本地** `focus_mode` 切换 | 隐藏 tool docks，保留 workspace + 状态栏 |

### 3.5 Tools（全部已启用：Known Hosts / Proxies / Terminal Styles / Private Keys / Logging）

| 菜单项 | 禁用原因（hint） |
|---|---|
| Known Hosts... | 启用 → `open_known_hosts_manager`（原生工具窗 980×740，full-bleed，见 §16.18/§17） |
| Private Keys... | 启用 → `open_private_keys_manager`（原生工具窗 1040×760，full-bleed，见 §16.20/§17） |
| Proxies... | 启用 → `open_proxies_manager`（原生工具窗 1040×760，full-bleed，见 §16.19/§17） |
| Terminal Styles... | 启用 → `open_theme_manager`（原生工具窗 1040×760，full-bleed，见 §16.19/§17） |
| Logging... | 启用 → `OpenLogging`（原生工具窗 760×680，full-bleed） |

### 3.6 Help

| 菜单项 | 启用条件 | 行为 |
|---|---|---|
| About gTerm | 启用 | **本地** `ShellAction::About` → 原生 About 工具窗（440×300，full-bleed）；不调 Host |

---

## 4. 弹出菜单 / 右键菜单通用交互

- 打开方式：菜单栏标题左键；标签右键；终端右键（仅真实终端位图显示时）；Sessions 空白/文件夹/会话右键等。同一时间只有一个 popup（`ShellView.popup: Option<PopupMenu>`：`Top` / `Tab` / `Terminal` / `Panel` / `SessionsRoot` / `SessionsFolder` / `SessionsSession`）。**Top 菜单已打开时，hover 另一个标题立即切换（无动画）**；hover 已打开标题或无 Top 菜单时不触发。
- 关闭：Esc；点击透明 scrim（顶层菜单的 scrim 从 `MENU_BAR_H` 下方开始，故点另一个标题可直接切换）；**点击菜单栏空白处（间隙/版本文字）也收起 Top 菜单**；点击可用项后先关再 dispatch；dispatch 任意非 `PrepareTabContextMenu` 动作都会清 popup；模态/About 出现时优先覆盖。
- 定位：顶层菜单锚定在标题下方 `MENU_BAR_H + 2`；右键菜单锚定指针 `(x, y)`；按 viewport 估算高度 clamp，左右/上下留 8px，不出屏。**动画不改锚点**：popup 位置保持原锚点，只有透明度变化。
- 动效（2026-12-24 晚）：菜单/右键菜单**纯透明度淡入**（`POPUP_MS=140ms`）/ **淡出**（`CLOSE_MS=110ms`），无位移/缩放；`EnterKind::Popup` 位移 0；Dialog 8px、Panel 6px 既有位移不动；`reduce_motion=true` 立即静态。关闭逻辑立即生效，淡出仅绘制不可交互快照。Top 菜单 hover 切换无动画。**覆盖（最终）**：Shell 主 popup/文本右键菜单与全部行菜单（Known Hosts/Proxies/Private Keys/Theme Manager/Sessions Manager/Quick Commands/Session Editor/SFTP）均有淡入 + 淡出；ghost 非交互，`cx.spawn + timer(close_duration())` + serial 守卫，切层/Host 对话框接管/目标消失时不绘制或立即消失。
- 键盘：popup 打开时 ↑/↓ 循环选择（跳过禁用/分隔）、Enter 激活、Esc 关闭，其余键吞掉（`stop_propagation`）不落到终端/QC；鼠标 hover 更新选择；底部 hint footer 显示当前选中/悬停项 hint；Alt/F10 助记符与菜单标题 tooltip 已接（Stage B/D）。
- 禁用项：`enabled=false` 或 `action=None` 即不响应；显示 `text_disabled`；不显示 hover；`hint` 字段说明缺失能力，原生 tooltip（约 400ms）可悬停显示禁用原因。
- **v2 第一批状态**：已实现并实测。实测：标签右键/终端右键打开正常、禁用态正确；菜单间切换与 Esc 关闭正常；标签右键同时调用 `prepare_tab_context_menu`。待补验证：点击外部关闭的 v2 实测记录、菜单打开时键盘不进入终端的 v2 记录、标签右键 Close 系 scope 逐项点击（见 §14）。

---

## 5. 标签条与标签右键

### 5.1 标签条

- 标签：高 26、最大宽 200、圆角 6；活动 `tab_active_bg` + `text_primary` + 1px border；空闲 `text_secondary`，hover `hover_bg`；前导 SVG 图标（`terminal` / `plus`），连接中的终端图标 `success` 着色、否则 `text_muted`（v2 用图标着色表达连接态，不再单独画圆点）；AI 来源显示 10px semibold `AI` 徽标（`accent_soft`）；关闭用 SVG `close` 按钮（20 热区，`stop_propagation` 不触发选标签）。
- 左键点标签：`activate_tab(tab_id)`；中键：`request_close_tab(tab_id)`；关闭按钮：`request_close_tab(tab_id)`；`+`（SVG `plus`）：创建新页面（平台默认本地 shell；是否显示连接层由 Host 设置决定，D61/§25.2）。
- **新页面 / 断开态标签（D60/D62）**：新标签初始标题“新标签”，连接成功后改为目标连接标题，用户改名后以改名为准；断开回退本地 shell 时保留原标题/用户改名，**不靠标题变色**表达断开，改用断开角标 + 本地 shell 标记（§25.5）。
- 面板控制：D40 左右工具条 + View 菜单（Sessions/Tunnels/Full Screen/Focus Mode）；旧的 `Sessions / Docks / Focus` 标签条按钮已移除。
- 标签右键：先设本地 popup，再立即发 `prepare_tab_context_menu([tab_id])` 让 Host 的 sticky `tab_menu_tab_id` 指向该标签（此动作不清 popup，`dispatch` 特判）；后续关闭/重连/复制动作携带同一 tab id。

### 5.2 标签右键菜单（`build_tab_context_menu(tab_id, state)`）

| 菜单项 | 启用条件 | Host 调用 / 动作 |
|---|---|---|
| Close | 始终 | `request_close_tab(tab_id)` |
| Close Others | `tabs.len() > 1` | `request_close_tabs(["others:<id>"])` |
| Close Tabs to the Left | 该标签不是第一个 | `request_close_tabs(["left:<id>"])` |
| Close Tabs to the Right | 该标签不是最后一个 | `request_close_tabs(["right:<id>"])` |
| Close All | 有标签 | `request_close_tabs(["all"])` |
| Close Disconnected Tabs | 存在 `mode=terminal && !connected` 的标签 | `request_close_tabs(["disconnected"])` |
| Reconnect | `tab.mode != New && !tab.connected` | `reconnect_tab_session(tab_id)` |
| Disconnect | `tab.mode != New && tab.connected` | `disconnect_tab_session(tab_id)` |
| Duplicate Tab | 始终（对任意 tab） | `duplicate_tab(tab_id)` |
| Rename... | 始终启用（对任意 tab） | 本地文本提示框（初值=当前标题）→ `rename_tab([tab_id, title])` |
| Split Right / Split Down | Host `tab_menu_split_enabled` | `split_workspace(["right"|"down"])` |
| Move to New Window / Move to Main Window | Host `tab_menu_move_to_new_window_enabled` / `tab_menu_move_to_main_window_enabled` | `MoveTabToNewWindow` / `MoveTabToMainWindow` |

- `New` 标签不显示 Reconnect/Disconnect（`tab.mode != New` 条件）。
- 关闭带活动连接的标签由 Host 决定是否弹关闭确认（`close_tabs_confirm_*`），GPUI 只按投影渲染 modal。
- **最后标签关闭**：Close（单标签、含确认后）或非 Close All 清空该窗口最后标签 → 正常关窗（不留空主窗），投影 `window_close_requested` 触发 GPUI 一次请求；仅 Close All 清空后重开新本地 shell 页并保持窗口。详见 §25.12。
- 未知 tab id → 空菜单（不 panic）。

---

## 6. 终端 workspace 与终端右键

### 6.1 workspace 内容

> **D61 口径更新**：`NewTab` 现在始终是已运行的平台默认本地 shell；快速连接改为覆盖其上的连接层（`new_page_quick_connect` 默认开时显示）。下表 `NoTabs` / `NewTab（Quick Connect is closed）` / `QuickConnect overlay` 的旧文案与状态、以及 §6.2/§6.3 的旧 QC/New 说明不再作为现行设计依据，以 §25.2–§25.3 为准；`WorkspaceContent` 枚举/投影字段以代码落地后回填。

| `WorkspaceContent` | 显示 |
|---|---|
| `NoTabs` | 居中空态 `No tabs open` + `Open a new tab to start Quick Connect.` + `New tab` 按钮 |
| `NewTab`（QC 已关） | `Quick Connect is closed` + `Open Quick Connect to enter a target or pick a recent connection.` + `Open Quick Connect` 按钮 |
| `QuickConnect` | QC overlay（盖住 workspace） |
| `Terminal` | Host 快照 → 位图；尚未有快照时 `Waiting for terminal` / `The Host has not sent a terminal snapshot for this tab yet.` |

- 位图 1:1 逻辑尺寸、左上锚定；余量用 Host 渲染器返回的 surface 背景（`background`）或 `theme.terminal_bg`；不拉伸。
- workspace 尺寸探测 canvas 记录逻辑宽高/scale/origin 并注册 `window.handle_input`（IME）与 capture 阶段鼠标监听（拖出窗口 clamp）；同时上报 `note_ui_scale_factor` / `note_terminal_viewport_size` / `sync_window_terminal_size`。

### 6.2 鼠标

- 仅当真实终端位图显示时启用：左键拖选（`begin/update/finish`，拖出终端/窗口 clamp）、双击选词（不自动复制）、单击清除、三击普通 begin/end；释放后 `auto_copy_terminal_selection` 受 Host 配置控制；无选区时 Ctrl+C 发 `^C`，有选区用 Host 复制接口；滚轮 ±3 行（由 Host 滚动）。QC/New/空态不启动选区、不滚动终端。
- 右键（真实终端位图）→ 打开终端右键菜单（指针位置）；QC/New/空态不打开。

### 6.3 终端右键菜单（`build_terminal_context_menu(state)`）

| 菜单项 | 启用条件 | 动作 / Host 调用 |
|---|---|---|
| Copy | `terminal_has_selection` | `HostCommand::CopySelection` |
| Paste | `has_active_session` | 读 OS 剪贴板 → `paste_text_into_terminal` |
| Paste as Bracketed | `has_active_session && active_session_connected` | 读 OS 剪贴板 → `paste_text_into_terminal_bracketed` |
| Select All | `has_active_session` | `select_all_active_terminal()` |
| Clear Terminal | `has_active_session` | `clear_active_terminal()` |
| Clear Scrollback | `terminal_has_scrollback` | `clear_active_terminal_scrollback()` |
| Find... | 启用 | **本地** `OpenFind`（Ctrl+F） |
| Transfer Files | `active_tab_can_switch_to_sftp || panel_active(Sftp)`；勾选 = SFTP active | `TogglePanel(Sftp)`（Host 规则，Ctrl+Shift+S）；SFTP 为 D40 dock 面板 |

- 键盘输入：keydown → `map_key` → `send_active_terminal_key_fast` / `send_active_terminal_input`；`claims_keydown` 命中时 `stop_propagation` 防 WM_CHAR 双打；Ctrl+Shift+C / Ctrl+C（有选区）/ Ctrl+V / Shift+Insert；Ctrl+Q 留给全局 Quit。
- IME：commit-only；`replace_text_in_range` → `send_active_terminal_input`；composition 不发送不绘制；平台 paste → `paste_text_into_terminal`；`accepts_text_input` 仅在终端拥有输入时为真（Terminal 内容、非 QC、非 modal、key handler 已设、shell focus 在本窗）。真实微软拼音/日文 IME 未实机验证；`bounds_for_range` 为占位 caret。

---

## 7. Sessions 面板

- 形态（2026-12-24 晚；**2026-12-26 更新会话行；2026-12-27 §23 更新层级**）：只显示树；顶部 `SAVED SESSIONS` 工具栏与底部 `New Folder` 按钮已移除。根行即 Saved Sessions 文件夹（chevron + `folder` SVG 图标，标题本地化），会话行用 SVG 图标；按 `depth` 缩进（`4 + 8 × depth`）并为每一级祖先画 1px 连续引导线（§23）；`selected` 行 `accent_soft`，hover `hover_bg`；会话行保持单行，**只保留图标 + 会话名**（不再显示 `user@host` connection detail，§20.5；文件夹行仍保留计数徽标）。**D66 起**：会话行图标以预设/自定义图标优先；仅空或 generic `terminal` 才按保存会话类型取图标（SSH=`terminal` / Telnet=`globe` / 串口=`connect`；§25.9）。
- 树数据：`session_tree_rows` 扁平列表按显示顺序，Host 投影是唯一来源。
- 交互：单击文件夹 → `toggle_saved_folder(id)`；单击会话 → `select_saved_session_by_id(id)`；双击会话 → `activate_saved_session_tree_node(id)`；未知行类型只读展示。
- **拖拽（2026-12-25，§18.3）**：会话行可拖到任意文件夹行（含根 Saved Sessions 与折叠文件夹）；拖起显示跟随光标的 pill 预览，目标文件夹行 `accent_soft` 高亮；drop 发 Host `move_saved_session_to_folder([session_id, folder_id])`，不乐观改树。Sessions Manager 同样支持；只支持 session → folder，不支持文件夹拖拽/排序。
- 右键菜单（三套，均为本地 popup + 真实 Host 动作）：
  - 空白（`SessionsRoot`）：New Folder… / New Session… / Refresh / Expand All / Collapse All；Refresh/Expand All/Collapse All 均发真实 Host `UiCall`，不本地改树；
  - 文件夹：New Session Here… / New Folder Here… / Rename… / Delete… / Edit Folder Defaults…（`open_folder_editor`）/ Expand All / Collapse All；**Connect All 已于 D66 移除，不再保留入口（§25.9）**；
  - 会话：Connect / Open in New Tab / Rename… / Duplicate / Update from Active Session / Delete… / Edit…。
- **新建文件夹（2026-12-25，§19.2）**：空白/根 `New Folder…`、文件夹 `New Folder Here…`（dock 与 Sessions Manager 的 New Folder 入口相同）不再弹只输名字的 TextPrompt，改发 Host `open_new_folder_editor([] / [parent_id])`，打开 Folder Editor 新建模式（名称 + Appearance/Terminal/Logging 三组默认项）；保存校验通过后 Host 创建 `.folder.toml` 并展开父目录；取消不创建。旧 `TextPromptKind::NewFolder` 代码保留但不再由这些入口使用。**2026-12-27（manager-return）**：从 Sessions Manager 的 New Folder / New Folder Here 新建时，保存成功后返回同一个 Sessions Manager，清搜索/展开/选中并滚动定位新文件夹；取消/Esc/X/校验失败只重开管理器；主菜单 New Folder 不触发（§22.2、status §2.13）。
- 空态：只有单行 `暂无会话数据`（en-US `No session data`），无第二行说明；不放假行。
- 仍缺：Sessions 树搜索（Sessions Manager 已有搜索）。**D66 起 Connect All 从菜单、会话树、Sessions Manager 与 Host 方法全部移除，不做任何一键批量连接。**

---

## 8. Tunnels 面板

- 数据：Host `tunnel_rows`（`id`、`name_text`、`kind_id`、`kind_text`、`summary_text`、`status_id`、`status_text`、`can_start`、`can_stop`）与 `tunnels_summary_kind_text`。
- 行：名称 + endpoint 摘要 + 状态（Idle/Active/Error 色）；仅当 Host `can_start` / `can_stop` 为真才显示 Start/Stop **图标按钮**（`play`/`pause` + tooltip/aria label），分别发 `start_tunnel(id)` / `stop_tunnel(id)`。不伪造 Active。
- 截断：行名称/摘要/错误详情截断处均挂原生 tooltip，悬停显示完整文本（detail 为 Host 真实绑定地址/错误原文）；状态栏自 2026-12-25 起不再显示操作说明文字（§18.1）。
- 空态：`shows_no_configured_tunnels()`（kind `none`）→ `No configured tunnels` / `No configured tunnels for the active session.`；`shows_no_active_session()`（其他/`no-active`）→ `No active session` / `Open a session with tunnel forwards to manage them here.`；`rows` 非空时显示行。
- `Add tunnel` 为 `plus` 图标按钮（tooltip/aria label）→ `add_tunnel_from_dock_panel()`（真实 Host 调用；若 Host 无法完成，不以 UI 伪造结果）。

---

## 9. 状态栏与 chips

左侧（Host 投影）：

- 6px 状态点：`Connected` → `success`；`Connecting`/`Pending` → `caution`；`Failed` → `critical`；`Disconnected` → `text_muted`；
- 连接标签：Host `connection_text`，空则用枚举标签（`Connected` / `Disconnected` / …）；
- `connection_target`（非空才显示，`text_muted`）。

2026-12-25 起左侧**不再显示每次操作的 Host 说明文字**（`display_status_text()` 不再渲染）：左下只保留状态点 + 连接标签 + 连接目标；"已打开…" / "已连接…" 等操作说明句不出现在状态栏（`status_text` 仍供对话框/错误提示使用）。右侧选区 / SYNC / REC / 尺寸 / 编码 / 后端不变。

右侧 chips（全部来自 Host flag / 字段，缺失不显示）：

| Chip | 显示条件 | 形式 |
|---|---|---|
| 选区统计 | `terminal_selection_lines > 0` | 右侧独立只读 chip，纯文本：`已选择 N 个字符 · M 行`（en-US：`Selected N characters · M lines`）；Host 投影 `terminal_selection_characters` / `terminal_selection_lines`（i32）；N 为选区文本 Unicode 字符数，M 为选区覆盖的显示行数（含空行与软换行行）；无选区、非终端标签或会话断开时隐藏，不覆盖左侧连接状态；拖选/双击/三击/Select All/Select Screen 后随投影更新；Host 终端 fast state 也带 `selection_characters/selection_lines`（GPUI 目前读投影字段） |
| `SYNC` | `flags.input_sync_active` | `accent_soft` 底、`accent` 文字；`input_sync_target_count > 0` 时附数字 |
| `● REC` | `flags.logging_active` | `accent_soft` 底、`critical` 文字 |
| `AI 控制中 — 退出` | `mcp_controlling` | **2026-12-26**：真实按钮 chip（Role Button，accent 边 + `accent_soft` 底，右侧 accent close 图标），点击发 Host `exit_mcp_control`；也是 ChromeStop `StatusMcpExit`（F6 可到）。见 §21.2；未实机 |
| 数据流动 `↑` `↓` | `terminal_input_activity` / `terminal_output_activity` | **2026-12-27**：始终显示的紧凑只读指示器（`view/dataflow.rs`）：两个 12px 图标并排，`upload` ↑ = 发送输入，`download` ↓ = 接收输出；对应方向在 Host 500ms 保持窗口内有真实非空字节流动时点 `accent`，空闲为 `text_muted` 45% 透明，可同时点亮。只取当前投影窗口活动终端的两个 Host 布尔（500ms 后 Host tick 置脏一次自动变暗；非终端活动标签 Quick Connect/SFTP/无会话恒暗，切 tab 不串；D61 起“新页面=本地默认 shell + 连接层”，当前投影在连接层隐藏时按终端计算 New Tab 本地 shell 的数据流（连接层可见时不亮），自动测试已通过；实机/截图待验证，见 §25.14）。GPUI 无定时器、无动画，`reduce_motion` 下为同一静态开关；`Role::Status` + 动态 aria_label / hover tooltip（`无数据流动` / `正在发送输入` / `正在接收输出` / `正在发送输入并接收输出`；en-US 为原 msgid）。只读，不新增 ChromeStop / 设置 / 命令 |
| 尺寸 `C×R` | `cols > 0 && rows > 0` | 文本，不伪造 80×24 |
| encoding | 非空 | Host 文本 |
| backend | 非空 | Host 文本（如 `native SSH`） |

- 只有状态 chip 的读取，**没有**触发同步输入/日志的 UI（未迁）；不要从 chip 推断“可操作”。（例外：2026-12-26 起的 MCP 接管 chip 是真实按钮，发 `exit_mcp_control`，见 §21.2。）
- **Ctrl+A 仍是终端 `^A` 语义**（不改为全选）；全选走 Edit/终端右键 Select All（`select_all_active_terminal`）。
- 状态栏文字 12px 左右（`text_xs`），高 24；不换行；过长左区截断。
- **v2 第一批状态**：SYNC/REC chips 已实现（`shell.rs::status_bar` 按 Host flag 渲染）；当前 docs 的 v2 截图未置位 SYNC/REC，**置位/清除的 E2E 截图与记录待补**（见 §14）。

---

## 10. About gTerm（本地弹窗）

- 触发：Help > About gTerm（`ShellAction::About`）；本地状态，**不调 Host**。
- 形态：原生 About 工具窗（440×300，D49 full-bleed / native titlebar only；无内层标题/×/scrim/卡片）；正文 `Native terminal and SFTP client.`；版本 `Version <app_version_text>`（Host 未报 → `Version not reported by the Host.`）；底部主按钮 `Close`。D50 起不再显示 Slint fallback 说明（当前版本 GPUI-only）。
- 关闭：`Close` 按钮、Esc 或 OS 原生关闭按钮 → `CloseAbout`（本地）；不写 Host 状态。
- 键盘：可见时只处理 Esc，其余吞掉；独立原生窗不占主窗叠层（in-shell fallback 才绘制在 body/status 之上、弹出菜单之下）。
- **v2 第一批状态**：已实现并经真实 Host 实测（Help→About 打开/关闭正常；截图 `shell-v2-about.png`，版本 `0.0.0-dev.c3cc6a8` 来自 Host）。

---

## 11. 关闭确认模态（Host 驱动）

- 形态：原生 `gTerm - Close Tabs` 工具窗（500×360，full-bleed，native titlebar only；in-shell fallback 仍为整窗 scrim + 居中卡片）。
- 显隐：`state.close_tabs_confirm.visible`（Host `close_tabs_confirm_visible`）；不乐观隐藏——按钮发出后等 Host 投影清除。
- 数据：`single`、`name_text`、`count`、`active_count`、`details: Vec<String>`、`note_text`；`dont_ask_again` 是 view-local（新弹窗重置，随 Confirm 发送）。
- 文案（对齐 Slint `TextFormats`）：
  - 标题：`single` → `Close Session`，否则 `Close Tabs`；
  - 正文：单标签 ``Close `{name}`? Its active connection will be disconnected.``；批量 `Close {n} tab(s)  {n} of them has/have active connections and will be disconnected.`（两句之间两个空格；单复数按 count/active_count）；红色 `critical` 强调；
  - `details` 逐条 `•`（critical 圆点 + `text_secondary` 文本）；`note_text` 非空显示；
  - 复选 `Don't ask again`；footer：`Cancel`（次按钮）+ `Close`（`critical` 破坏性按钮）。
- 交互（已由本机 + 独立 verifier 复测）：
  - `Cancel` / Esc / OS 原生关闭（in-shell fallback：标题 × / 点击遮罩）→ `cancel_close_tabs()`；
  - `Close` → `confirm_close_tabs_with([dont_ask: bool])`（JSON bool，不是字符串）；
  - 复选仅本地切换，不改 Host；未勾选时 Close 不持久化 `confirm_close_session`；
  - **Enter 不确认**；其余按键（含可打印字符）全部吞掉，不进入终端/QC（`stop_propagation` 防 WM_CHAR）；
  - 鼠标：原生窗内按钮正常响应；in-shell fallback 卡片 `.occlude()` + `stop_propagation`、遮罩拦截点击；
  - 模态期间滚轮/终端鼠标/QC 输入失效；
  - 单标签、批量（2 tabs：connected + QC New Tab）、QC + confirm 同屏均已验证；最后标签关闭（单标签关闭或确认后）走正常关窗流程（见 §25.12）；仅 Close All 清空后重开本地 shell 新页面并保持窗口打开；`settings_confirm_close_session` 在勾选 + Close 后持久化为 `false`（实测后已恢复 true）。
- 最后标签关闭/窗口关：Host 投影 `window_close_requested`；GPUI one-shot 触发 `HostCommand::RequestCloseWindow`（见 §25.12）。Close/Close Others/Left/Right/Disconnected 清空亦同；仅 Close All 与 MCP `close_tab` 重开新页；启动空工作区不误关。
- 已知边界：全局 `Ctrl+Q` 仍触发 Quit；`dont_ask_again` 不持久化到投影；底层 hover 未完全屏蔽；`Close` 按钮的 Enter 激活被吞（设计如此）。

---

## 12. Quick Connect

> **D61 起本节旧形态作废（仅历史记录，不作设计依据）**：快速连接不再是旧的 560px 单输入 Quick Connect 卡片、独立 `Ctrl+O` 或 File 菜单入口，而是覆盖在本地默认 shell 上的 per-tab 连接层；当前 GPUI 为本地 shell 之上的覆盖卡片（约 620px、圆角、遮罩，居中于 workspace），顶部直接选择 SSH/Telnet/串口并显示对应字段；旧单输入卡片只在 Host `quick_connect_fields` 为空时作为 legacy 兼容回退，不作新设计；入口统一为工具栏“新建连接”。完整口径见 §25.2–§25.3。

- 数据：Host 投影 `quick_connect.visible/input/error/history_enabled/rows`；`rows` 为 Recent/Saved 行（title/target/last_used/kind）；`pending_input` 是本地竞态缓冲（防 Host 回显延迟丢字符；提交/关闭/切换标签清空）。
- 形态（历史，D61 起被 §25.2 覆盖卡片取代，不作现行依据）：覆盖 workspace 的旧居中卡片（宽 560；标题 `Quick Connect` + ×；输入区 36 高、accent 边框、占位 `user@host or saved session`；错误红字；`Connect` 主按钮 + 有输入时 `Clear` + 提示 `Enter to connect · Esc to close`；行列表 max-h 240 可滚动；空态区分 `History is off` 与 `No recent connections`）。
- 键盘（QC 拥有键盘；`stop_propagation`）：
  - 可打印字符/空格 → 追加输入（`QuickConnectInput` → `update_quick_connect_input`）；Backspace 删除；Enter → 提交（`QuickConnectSubmit` 在 view 内改写为 `QuickConnectSubmitTarget { target: 当前 input }` → `handle_quick_connect`）；Esc → `dismiss_quick_connect`；
  - Ctrl+V → 读剪贴板、换行折成空格后追加；其他 Ctrl/Alt/Meta 组合吞掉；**Ctrl+Q 透传**全局 Quit；
  - 死键/组合起始键（`prefer_character_input` 且非 AltGr）只消费不追加；AltGr 保留；
  - 行点击 → `QuickConnectSubmitTarget { target: row.target }`（点击目标优先于输入框文字）；
  - **无独立 IME commit 管线**：QC 仅 keydown 路径（composition 结果在后续 keydown 的 `key_char` 到达）；无内联 preedit。
- 遮罩：点击只拦截、不关闭（`stop_propagation`，不 dismiss）；× 或 Esc 才关。
- 提交后：Host 处理 `handle_quick_connect` → 新标签/连接；Host 投影决定 QC 关闭与 active tab；GPUI 不乐观切 tab。
- 已知缺口：Saved 行点击若 Host 要求认证 → 无认证弹窗 → tab failed（status §4）。

---

## 13. 焦点、键盘归属与模态优先级

| 优先级（高→低） | 层 | 键盘行为 | 鼠标/关闭 |
|---|---|---|---|
| 1 | 关闭确认 modal（Host） | 仅 Esc → `cancel_close_tabs`；Enter 与其余全部吞掉；`stop_propagation` | 遮罩/Cancel/× → cancel；Close → confirm；卡片 occlude |
| 2 | About（本地） | Esc → 关闭；其余吞掉 | 遮罩/×/Close → 关闭 |
| 3 | 弹出菜单 / 右键菜单 | Esc → 关闭；其余吞掉（不落到终端/QC） | 外部 scrim → 关闭；项点击 → dispatch 后关闭 |
| 4 | 连接层（D61 起替代旧单输入 Quick Connect 卡片；当前为本地 shell 之上的约 620px 覆盖卡片 + 遮罩；旧键位仅历史） | 键盘归连接层（协议选择/字段/按钮），其余键不落到下方终端；Ctrl+Q 透传；细则为设计/修复要求，待验证（§25.11） | 关闭层只隐藏，不清屏/不重启/不关标签（§25.2） |
| 5 | 终端 | key handler（`map_key` + `claims_keydown`）；否则 IME commit-only；Ctrl+Q 全局 | 终端鼠标选择/右键菜单/滚轮 |

- 根 `on_key_down` 先按上表依次判断并 `return`；只有到第 5 层才调用终端 key handler。
- `claims_keydown` 为真时 `stop_propagation`，避免 Windows `TranslateMessage → WM_CHAR` 二次提交；`accepts_text_input` 门禁确保 QC/modal/非终端不接 IME/平台 paste。
- 模态期间（close confirm）不触发终端滚轮/选择/输入；连接层可见时不触发下层终端滚轮/选择/输入（D61/§25.11，旧 QC 行为仅历史）。
- **已知例外**：Ctrl+Q 是 App 级 key binding（`main.rs` 的 `Quit` action），关闭确认 modal 期间仍可触发 Quit；不是终端泄漏，但属于待修边界（status §4）。
- 焦点：根视图 `track_focus`；GPUI 当前没有完整的 Tab 焦点链/菜单键盘导航；AccessKit 未迁。

---

## 14. 验收清单（主壳 v2 第一批）

> **历史验收清单（2026-12-19 第一批）**：其中旧单输入 Quick Connect 卡片（历史 560px 形态）、`Ctrl+O`、Connect All 等已被 D60–D67/§25 覆盖，不作为本轮验收依据；本轮工作面验收见 [`gpui-migration-plan.md`](../migration/gpui-migration-plan.md) §8。

> 证据要求：真实 Host（`target/debug/gterm.exe --host`）+ 真实 SSH 夹具 + 当前构建的 `target/debug/gterm-ui-gpui.exe`；输入用真实窗口消息（`PostMessage`/`SendMessage` 或系统输入）；关键路径独立 verifier 复测；截图 `PrintWindow` 后裁掉不可见外圈黑边；记录 build 时间 / 配置目录 / 结果。仅单测不算 E2E 验收。

### 14.0 本轮已取得证据（2026-12-19，v2 第一批）

- **Build**：`target\debug\gterm-ui-gpui.exe` **10:29:03**（lead E2E）；verifier-3 第一轮 **10:41:51 / sha `31161287B20E4B33`**；修复 BUG-1/2 后最终构建 **11:09:02 / sha `C5D166116B9C706A`**（11:09 重跑 GPUI 测试仍 154 passed / 0 failed / 1 ignored）。真实 Host `target\debug\gterm.exe --host` + 真实 SSH 夹具（74×37）；隔离临时配置。
- **已实测通过（历史记录；D61 起 File→Quick Connect 已删除/作废，不作现行证据）**：File→Quick Connect 打开真实 QC；View→Sessions 隐藏/恢复，终端 100×37 ↔ 74×37；终端右键 Select All→Copy 写入剪贴板 **223 字符**（原剪贴板已恢复）；标签右键菜单打开/禁用态正确；Help→About 正常；菜单间切换与 Esc 关闭正常；**gpui stderr 空、无 panic**。
- **截图**：`crates/yshell-gpui/docs/shell-v2-{main,file-menu,tab-menu,terminal-menu,view-menu,about}.png`（1280×831，已裁不可见外框黑边，10:29–10:33）；同批原始证据在 `%TEMP%\yshell-gpui-e2e\out\v2-*.png`。v1 四张基线保留并标明。
- **测试**：`yshell-gpui` 154 passed / 0 failed / 1 ignored；`yshell-gpui-host` 15 passed；`yshell-gpui-wire` 19 passed。GPUI 仍有 8 条编译 warning，未做 clippy `-D warnings` 门禁。
- **verifier-3 独立复测（第一轮 10:41:51 build；第二轮 11:09:02 build）**：菜单 6 组打开/禁用/切换/外部点击/Esc、File→QC、View→Sessions/Tunnels/Focus、About（Esc/Close/×/遮罩、菜单栏与右键优先级、普通 keydown 不泄漏）、Session Duplicate/Disconnect/Reconnect、标签右键（prepare 后 Host 字段正确、非活动 tab 的 Duplicate/Disconnect/Close、确认框 Enter 不确认/Esc 取消/红色 Close 关的是右键的非活动 tab）、终端右键（无选区 Copy 禁用、Select All 223 字符、Copy 写剪贴板、Paste、Clear Terminal）、Edit Select All→Copy、Sessions 三按钮（Refresh/Expand all/Collapse all 逐项 Host 投影）、Save Active Session、普通键入+Enter 恰好一次 command、10 张截图 1280×831 无黑边、docs 链接/权威检查均通过。第一轮发现 BUG-1（popup/About 打开时 WM_CHAR/IME commit/平台 paste 写进终端）与 BUG-2（QC 打开时点菜单栏只高亮不弹 popup）；修复后第二轮通过（File/About 下 WM_CHAR x/y 不进终端、frame 不变；QC 上 File popup 500ms/1600ms 保持、popup 吞 w、Esc 只关 popup、再 Esc 关 QC、QC 输入 abc 正常；菜单/右键/Copy 回归通过；stderr 0、无残留、剪贴板恢复）。报告 `%TEMP%\verifier-3\report.md`、`report-r2.md`。  
  **仍未覆盖**：Quit/Ctrl+Q、Full Screen、Close Others/Left/Right/All/Disconnected 逐项、Connect、Paste as Bracketed、Clear Scrollback（未造 scrollback）、SYNC/REC 置位/清除截图、浅色+非默认 accent 的 v2 截图、真实微软拼音/日文 IME 与平台 WM_PASTE、DPI、真实系统键鼠、中键/拖选回归。下方 14.1–14.7 中仍为 `[ ]` 的条目如在上段列为本轮已通过，以本段为准；其余 `[ ]` 为仍待补。

### 14.1 菜单与 popup

- [x] 六个顶层菜单按 `File Edit Session View Tools Help` 顺序显示；点标题打开/切换；Esc 关闭；同一时间只开一个 — 实测（10:29:03 build）。
- [x]（历史，D61 起作废）File→Quick Connect 打开真实 QC；View→Sessions 隐藏/恢复（100×37 ↔ 74×37）— 实测。
- [x] Tools 全部禁用；New Session/Sessions/Settings/Edit Session/Find/Split/SFTP/Transfers 禁用 — 模型 + 截图（file/view/tab/terminal 菜单）。
- [x] 菜单内不出现未接线的快捷键提示；`shortcut` 字段当前为空 — 截图 + 代码。
- [ ] 点击外部空白 → 菜单关闭且不触发底层动作 — 已实现（scrim），v2 实测记录待补。
- [ ] 菜单打开时键入字符不会进入终端 — 已实现（popup 吞键），v2 实测记录待补。
- [ ] 每个可用项逐一点击 → 真实 Host `UiCall`/投影 — 已实测 File→QC、View→Sessions、终端 Select All→Copy；其余项同一映射，待逐项补测。
- [x] 禁用项呈禁用态（`text_disabled`、无 hover/pointer 样式）— 截图；hint 已在模型写明缺失能力（tooltip 未接，不要求悬停可见）。点击无效由 `enabled=false`/`action=None` 保证，v2 逐项点击待补。
- [ ] Quit → worker shutdown + 应用退出；Ctrl+Q 同效 — 代码路径存在，v2 点击/按键记录待补（v1 关窗已实测）。

### 14.2 标签与右键菜单

- [ ] 左键切标签/中键/关闭按钮/`+` 的 v2 逐项 E2E — v1 已验部分；v2 截图显示 SVG 图标与关闭按钮，待补点击记录。
- [x] 标签右键打开、菜单项与禁用态正确、Host 收到 `prepare_tab_context_menu([tab_id])` — 实测（10:29:03 build）。
- [ ] Close Others/Left/Right/All/Disconnected scope 逐项点击 — 模型单测覆盖启用条件/scope；v2 点击待补。
- [x] New 标签不显示 Reconnect/Disconnect、已连接 tab 的 Reconnect 禁用等启用规则 — 单测 + 截图。
- [x] Duplicate Tab → `duplicate_tab(tab_id)`；Rename/Split/Move 禁用 — verifier-3 实测 Duplicate/Disconnect/Close（非活动 tab）与禁用态通过。
- [x] 点击外部关闭右键菜单；打开另一标签右键切换目标并再次 prepare — 已实测；注意 scrim 规则下需**两次右键**：第一次只关当前 popup，第二次才开新目标菜单并再次 prepare（verifier-3 观察，非 bug）。

### 14.3 终端与终端右键

- [x] 真实终端快照 1:1 显示/背景正确；QC/New 不显示旧位图 — v1/v2 截图与 E2E。
- [x] 终端右键打开、菜单出现在指针附近、禁用态正确 — 实测（10:29:03 build）。
- [x] Select All→Copy 写入剪贴板 223 字符（原剪贴板已恢复）— 实测；Copy 无选区禁用、Clear Scrollback 禁用、Find/Transfer Files 禁用见截图。
- [ ] Paste / Paste as Bracketed / Clear Terminal / Clear Scrollback 的 v2 点击 → Host 投影 — 映射存在；v2 待补。
- [ ] 菜单期间键盘不进入终端；Esc/点击外部关闭后输入恢复 — 已实现；v2 实测记录待补。
- [x] 拖选/双击/三击/单击/auto-copy/clamp 回归 — v1 E2E（01:21 build）；v2 菜单改动未改指针路径。
- [ ] IME commit/防双打/QC/modal 不泄漏的 v2 回归 — v1 已实测（01:21 build）；v2 待补回归。

### 14.4 Sessions 工具栏与树

- [ ] Refresh / Expand all / Collapse all 逐项点击 → Host 投影更新 — 已实现并接线（真实 Host 调用）；本轮证据清单未逐项记录，待补。
- [ ] 文件夹单击/会话单击/双击激活/selected/缩进/未知行只读 — v1 行为；v2 待补回归。
- [x] 空态真实、无假行、工具栏不遮挡/溢出 — 代码 + v2 截图（`SAVED SESSIONS` 工具栏与 SVG 图标可见）。

### 14.5 状态栏 chips

- [ ] SYNC/REC 置位显示、清除隐藏、目标计数、无 flag 不显示 — 已实现；当前 v2 截图未置位，置位/清除 E2E 截图待补。
- [x] 尺寸仅在 `cols/rows>0` 时显示且与 Host 一致（v2 主图 74×37）；encoding/backend 空则隐藏 — v1/v2 截图 + 投影映射。
- [x] 连接点颜色/连接态/target/status_text 来自 Host — v1/v2 截图与 E2E。

### 14.6 About / 关闭确认 / Quick Connect

- [x] About：Help→About 打开、版本来自 Host、Esc/遮罩/Close 关闭、不调 Host、键盘不泄漏 — 实测 + 截图（`shell-v2-about.png`）。
- [ ] 关闭确认单标签/批量/QC 同屏的 v2 回归 — v1 独立 verifier 复测通过（00:46 build）；v2 待回归。
- [ ] 关闭确认 v2 回归（菜单/标签右键 Close 系 → Host 确认模态；Enter 不确认等）— 待补。
- [x] QC（历史，D61 起 File→Quick Connect 已作废）：v2 File→Quick Connect 实测打开真实 QC；v1 已实测输入/Enter/Connect/40ms 连打/行点击/空态（00:46 / 01:21 build），v2 输入回归待补。
- [ ] 模态优先级 close confirm > About > popup > QC > terminal 的 v2 组合回归 — 逻辑保持；v2 待补。

### 14.7 视觉与文档

- [ ] 浅色 + 非默认 Host accent 下检查 v2 菜单/右键/About/chips/禁用态 — 主题切换 v1 已验（`shell-theme-accent.png`）；v2 截图均为深色，待补浅色/accent。
- [x] 截图裁掉不可见窗口外圈黑边；v2 六张 + v1 四张基线已标明；v1 不冒充 v2。
- [ ] 未验证项（真实微软拼音/日文 IME、DPI≠1、真实 AltGr、Ctrl/Shift/Alt 组合、多窗等）如实记录，不写成通过。

---

## 15. 明确未做 / 下一步（截至 Phase 12）

- Alt 助记符、延迟 tooltip（含禁用项 hint 的悬停展示）、隐藏未实现占位项；完整快捷键表/菜单项全部接线（当前 6 个菜单快捷键 + Ctrl+F + Ctrl+Shift+S）。
- Split Right/Down、多窗口/标签迁窗/窗口级关闭确认（标签重命名已由 Phase 10 文本提示框实现，非内联编辑）。
- Sessions Manager / Connect All；Sessions 拖拽与搜索。（Folder Editor 已由 Phase 12 迁入 GPUI，文件夹右键 Folder Defaults… 可用。）
- Tools 管理器均已迁移；Stage A（Phase 16）已实现 Sync Input/Quick Commands/SFTP 远端操作/Sessions Manager+Connect All/Auth 实机/Icon Browse/真实 in-flight 传输（整包验收 PASS-with-notes，已签收；首轮 BUG-A1/A3/D1/A2 修复后定向复验 PASS）；仍余：独立 OS 工具窗、D40 真实拖拽、Split/多窗/标签迁窗/窗口级关闭确认、Host 动态本地化/en-US、AccessKit、发布接入等 Stage B/C；Logging 的独立工具窗与少数边界。
- Settings Security 管理器操作入口（Known Hosts / Private Keys / Proxies 计数仍只读；主密码 Set/Change/Remove/Reset 已由 Phase 13 实现）；Auth password-only/key-only/keyboard-interactive 实机；Remember 交互。
- Session Editor / Folder Editor 的图标 Browse（无 rfd poller，中文 hint；自定义走文本路径）、单行末尾追加文本模型（无光标/选区/Home/End/IME preedit overlay）；Folder Editor 焦点行自动滚动跟随、Root/Session 菜单入口、独立工具窗。
- SFTP：真实 Go SSH+SFTP 夹具已验远端列表/导航/下载/上传/冲突跳过/重命名/覆盖/属性/Chmod SETSTAT/Transfers 行/清除/逐行 remove/pause-resume-cancel 状态机；失败行 Retry/BUG-12 修复已定向复验 PASS；仍待驱动：远端 mkdir/delete/rename/edit、真正 in-flight 传输 pause/resume/cancel 与批量 on active、8 MiB 大传输、冲突取消；应用内/OS 拖放；fixture 在 `%TEMP%` 未入库。
- 独立固定 OS 工具窗（Settings/Auth/Session Editor/Find/Logging 仍为 in-shell modal/scrim；近期过渡设计）。
- AccessKit、完整焦点链、Host 动态 status/错误本地化、en-US 切换、Reduce motion、字体管理（Terminal Styles 管理器已由 Phase 14 迁移）、非 Windows 平台。
- 浅色/DPI≠1/真实系统键鼠/真实微软拼音 IME；旧 Phase 4–10 截图（旧标签条布局）逐步重拍；真实拖拽与 verifier 全量复测。

---

## 16. Phase 4 增量（2026-12-19 11:30–12:25）

> 本节按 Phase 保留历史增量记录（含已过时入口与交互）；与 D60–D67/§25 冲突者以 §25 为准（例如 `Ctrl+O` Quick Connect 已移除、Connect All 已移除、旧 QC 卡片让位于连接层、断线输出语义以 §25.6 为准）。历史 Phase 验收不能替代本轮验证。

> 设计史：`docs/design/design-history.md`。git 历史最后视觉是 WinUI/Fluent；用户本轮 D41/D43 覆盖视觉；D40 工具条/五面板/独立工具窗/中文/七分区 Settings/Auth 四场景等历史 IA 继续作为目标。

### 16.1 D40 工具条与底部 dock

- body 最左/最右各 36px **Tool Stripe**：左 `Sessions`（LeftTop）/ `SFTP`（BottomLeft）；右 `Tunnels`（RightTop）/ `Quick Commands`（RightBottom）/ `Transfers`（BottomRight）。按钮 28×28、SVG 16px；active 来自 resolved layout（`theme.accent_soft` + accent 图标）；点击 `TogglePanel(panel)` → Host `toggle_panel_visible`；Focus 模式隐藏整组工具条与 dock。
- Bottom dock 已可渲染（SFTP/Transfers）；SFTP 打开会触发 Host 真实 SFTP 连接，测试 SSH 夹具不支持时状态显示 SFTP disconnected，面板显示占位空态（not available yet，不是 GPUI 崩溃/假数据）；注意 Host 会因 SFTP 失败把**整个 runtime session** 置 disconnected（`sftp.rs:1556-1574`），关闭 SFTP 后双击重连恢复。Quick Commands 仍空态。
- **已移除 tab-bar 的 `Sessions / Docks / Focus` 重复开关**（Focus 仍在 View 菜单）；旧截图（tab/terminal/view/about）拍摄于 10:29 build，无工具条；`shell-v2-main.png`（12:44 单行版）、`file-menu`/`settings`/`tool-stripe-sftp` 为 12:04–12:44 build。
- 未做：LeftBottom 槽按钮、拖拽换槽/Move to 菜单、比例拖拽/持久化、SFTP/Transfers/Quick Commands 真实内容。

### 16.2 菜单快捷键 / 键盘导航 / hint footer

- 已接线快捷键（菜单列只显示这些）：`Ctrl+O` Quick Connect、`Ctrl+S` Save Active Session（需 has_active_session）、`Ctrl+,` Settings、`Ctrl+B` Sessions toggle、`F5` Reconnect（需 has_active_session && !connected）、`F11` Full Screen。Ctrl+Q 仍由 App 全局 Quit binding 处理。
- popup 打开时：↑/↓ 循环选择（跳过禁用/分隔）、Enter 激活、Esc 关闭、其它键吞掉；鼠标 hover 行更新选择；底部显示当前选中/悬停项的 `hint`（禁用原因可见）。模态（Auth > close-confirm > Settings > About > popup > QC > terminal）优先于快捷键。
- 未做：Alt 助记符、Ctrl+N/F/L 等依赖未迁页面的快捷键、菜单隐藏未实现占位项（当前仍 disabled+hint）。

### 16.3 Settings v1

> **2026-12-26 注记**：本节为 Settings v1 历史时点（字体只读/旧表单）；当前 Settings 字体下拉、segmented pill 规范、预览固定默认字体与 Terminal styles 入口见 §20.7–§20.9。

- File→Settings 或 `Ctrl+,`；整窗 scrim + 760×600 卡片；左导航 General / Appearance / Terminal / SFTP / Security；底部 Close / Save。
- General：Confirm before closing tabs / Confirm before quitting / Debug logging（Host setter 立即落盘）；Language 只读。
- Appearance：Theme mode System/Light/Dark（0/1/2，预览）；Accent 7 色块（index 0 follow system）；Font size −/+（6..=72，仅合法值）；Font family/Backup font 只读；Save 才持久化。
- Terminal：Auto-copy on select；Middle click（Paste 0 / Do nothing 1）；Right click（Context menu 0 / Paste 1 / Do nothing 2）；Multi-line paste（Ask 0 / Paste 1 / Block 2）；Wide lines（Truncate 0 / Wrap 1）；Reset defaults（草稿，需 Save）；Scrollback 只读。
- SFTP：Show hidden files；Conflict action（Ask 0 / Replace 1 / Skip 2 / Stop 3）；External editor（投影 options 逐项单选）；custom path 只读；状态文字。
- Security：主密码状态 + 操作按钮（未设置→`设置主密码…`；已设置/已锁定→`更改主密码…`/`移除主密码…`/`重置主密码…`，经 Host 投影的 set/change/remove/reset 覆盖层对话框）；known hosts/private keys/proxies 计数仍只读。
- Save：`save_settings_all` → Host 校验/落盘/关闭 appearance → `sync` 关闭本地；Close/Esc/遮罩：`close_settings_appearance` 丢弃草稿/回滚主题/关闭。失败时保持打开并跳对应 tab/显示 Host 状态；6s 超时兜底。
- 未做：MCP / Advanced 分区（历史七分区）、字体族/滚动缓冲/自定义编辑器路径/语言编辑、Security 经理行操作入口（计数仍只读；主密码 Set/Change/Remove/Reset 已交付）；独立 1100×820/700 工具窗形态。

### 16.4 Auth 弹窗

- Password prompt：`password_prompt_visible` + host_text；本地遮蔽输入；Connect 空输入禁用；Enter/Connect → `submit_password([input])`；Esc/遮罩/×/Cancel → `cancel_password_prompt`。
- Host Key：first-trust（Trust Once / Trust and Save / Cancel Connection / Copy Details）；changed（隐藏 Trust Once；critical MITM 警告；Expected/Presented；Replace and Trust / Copy Details / Cancel Connection；Enter 不信任）；Esc/遮罩/×/Cancel → `cancel_host_key_prompt`。
- Master Password Unlock：错误 id 映射（wrong-current/not-set 等）；输入每次变化 → `update_master_password_unlock_password([text])`；Enter/Unlock 先 update 再 `submit_master_password_unlock`；Quit → `ShellAction::Quit`；Esc/遮罩/× → `dismiss_master_password_unlock`；Forgot password 暂隐藏（reset 子对话框 `settings_master_password_dialog_*` 未投影/渲染）。
- 三模态整窗 scrim + 居中卡片（occlude/stop_propagation）、键盘全部消费；`terminal_content_accepts_keyboard` 已纳入 auth/settings/popup/about；WM_CHAR/IME/paste 不落终端。
- 未做：`auth_prompt_*` 多方法 / Key-only / Challenge-only 四场景、ssh-agent、非末轮 Continue、reset 子对话框；独立固定 OS 工具窗形态。

### 16.5 设计史核对结论

- git 全历史（所有 refs/tag/stash/reflog）无 GPUI/Zed/原生标题栏/D41–D44 提交；最后视觉线为 WinUI3/Fluent 2（`9e896da`、`9622042`、`a8e4b42`），D40 六槽位工具条见 `d109769`/`panels.rs`；新 docs D40 原写反，已更正。
- 用户本轮明确“放弃旧 UI（包括 WinUI3 设计）、直接用 GPUI 官方效果、不使用 Longbridge kit”（D41/D43），因此视觉保持中性 GPUI v2/原生标题栏；**历史 IA 仍继承**（D40 工具条/五面板、独立工具窗、中文主语言、七分区 Settings、Auth 四场景、隐藏占位、完整快捷键）。
- 待补：i18n（当前英文硬编码）；独立工具窗（当前 in-shell modal）；Settings MCP/Advanced；Auth 四场景；D40 拖拽/持久化；菜单隐藏占位/完整快捷键；QC 回 new tab 页；按历史已交付补 Session Editor、Sessions Manager、SFTP/Transfers/Quick Commands、Find/Logging、Split/多窗等。

### 16.6 Saved Sessions 行密度与 New Folder（2026-12-19 12:40–12:50）

- **会话行单行**：Saved Sessions 树中 session 行从“标题 + 下一行 host”改为**一行**：标题左对齐 + `user@host:port` 以 muted 小字内联在右侧（`max_w 110` 截断）；行距约 32px（选中带约 29px；旧两行 pitch 56px）；文件夹行保持单行；提高信息密度。（**2026-12-26 更正**：会话行已不再显示 connection detail，只保留图标 + 名字；见 §7 与 §20.5。以上为 2026-12-19 时点描述。）
- **New Folder（根下创建）**：Sessions 面板 `SAVED SESSIONS` 工具栏下方新增 `New Folder` 按钮；点击打开本地模态（整窗 scrim + 380px 卡片）：输入框（过滤控制字符、最长 120 字符、Enter/Create 提交、Esc/Cancel/×/遮罩取消、空输入 Create 禁用；Ctrl+V 粘贴）。提交 `create_root_saved_folder([name])` → **在 Saved Sessions 根下创建文件夹**（不嵌套在已选文件夹/会话下）；Host 成功状态 `Created folder ... in the session tree root and persisted it under sessions/.`，投影刷新后出现根级文件夹（count 0）；不乐观伪造行。键盘门禁含 `folder_prompt_open`，WM_CHAR/IME/paste 不落终端。
- E2E（12:44:17 build）：单行会话（`gpui-smoke  gpui-test@127.0...`）；New Folder 提示框；键入 `testf folder` + Enter → 根级 `testf folder`（count 0）；截图 `shell-v2-new-folder.png`、`shell-v2-sessions-oneline.png`、`shell-v2-main.png`。
- 未做：右键 Saved Sessions 空白区菜单、文件夹内 New Folder Here、重命名/删除文件夹、拖拽；New Folder 错误态（Host 拒绝时目前仅状态栏提示，提示框关闭后需重开）。
- **历史注记（2026-12-25）**：上面的 `New Folder` 本地文本提示入口已改为 Folder Editor 新建模式（§19.2）；旧 `TextPromptKind::NewFolder` 代码保留但不再由 New Folder / New Folder Here 使用。

### 16.7 Saved Sessions 右键操作 + Settings 七分区（2026-12-19 12:55–13:15）

- **Saved Sessions 右键**：根/空白区（New Folder / Refresh / Expand All / Collapse All；New Session 禁用）；文件夹（New Folder Here → `create_saved_folder_in_parent`；Rename → `rename_saved_folder`；Delete 确认 → `delete_saved_folder`；Expand/Collapse；New Session Here 禁用）；会话（Connect；Open in New Tab；Rename → `rename_saved_session`；Duplicate；Update from Active；Delete 确认；Edit 禁用）。先 `select_saved_session_by_id` 再调用依赖 selection 的 Host 方法（duplicate/open-in-new-tab/update-from-active/delete-selected）。
- **本地提示框**：380px 文本提示（New Folder/New Folder Here/Rename Folder/Rename Session；明文输入、过滤控制字符、≤120、Enter/Create/Rename、Esc/Cancel/×/遮罩、空输入禁用、Ctrl+V）；440px 破坏性确认（Esc/Cancel/×/遮罩取消、Enter 不确认、红色 Delete 才提交）。`prompt_open` 纳入文本 gate；不乐观伪造行。**2026-12-25 起 New Folder / New Folder Here 不再使用本地文本提示，改走 Folder Editor 新建模式（§19.2）；Rename Folder / Rename Session 仍用文本提示。**
- **E2E（13:07–13:11 build）**：文件夹右键、New Folder Here（`child` 在 `GPUI E2E` 下）、Rename Folder、Delete Folder、Rename Session、Duplicate Session 通过；Delete Session/Update from Active/Open in New Tab 已由 verifier-4 r3 独立验证（selection 链作用到右键 session；Enter 不确认 Delete；Update 只重写目标文件）。
- **Settings 七分区（Phase 5 历史状态；Phase 11 已补 MCP Port/API key 输入与 Debug dir，见 §16.16）**：General / Appearance / Terminal / Security / MCP / Advanced / SFTP。MCP：Enable/Listen/View/Control/Auto-approve 立即落盘；Port 只读；API key 掩码只读 + Generate/Copy key；status kind→文案 + boundaries + host config 只读。Advanced：scrollback lines/cells −/+ 步进（100..=1,000,000 / 100,000..=100,000,000；草稿随 Save）；Reset defaults；Debug logging/Language 只读；Debug log dir 因 wire 缺字段仅脚注。未做：MCP Port/API key 文本输入、Debug log dir 绝对路径、独立 1100×820 工具窗。
- **测试**：gpui **196 passed/0 failed/1 ignored**；wire 20；host 15；最终构建 **13:11:14**（sha `44490F22C9035BA0...`）。截图新增 `shell-v2-settings-mcp.png`、`shell-v2-settings-advanced.png`、`shell-v2-folder-menu.png`、`shell-v2-session-menu.png`、`shell-v2-delete-confirm.png`；`shell-v2-settings.png` 更新为七分区版；`shell-v2-new-folder.png` 更新为 Create 可见版。
- **verifier-4 r3 独立复测（13:11:14 build）通过**：根/文件夹右键菜单与 hint；Open in New Tab/Update from Active/Delete Session（selection 链正确、Enter 不确认、Host 关闭被删 profile 的 tab 属预期）；MCP Enable/Listen/View/Control/Auto-approve 立即落盘、View↔Control 联动、Generate key（掩码/不泄明文）、Copy key（剪贴板 20 字符）、Enable off；Advanced 步进（10000→11000、2000000→2100000）、Save 落盘、Close 丢弃草稿、Reset defaults；19 张截图无黑边、docs 同步。**未验证/注意**：verifier-4 r3 时 `gterm-mcp-daemon.exe` 为 2026-11-27 旧构建，Enable 报 `Failed: MCP daemon exited unexpectedly`（失败态 UI 正常）；lead 已重建 daemon（13:29:21），Enable 能拉起进程，但快速检查 >10s 状态仍 `MCP enabled. Starting local endpoint…`（ready/端口占用未确认）；右键菜单 ↑/↓/Enter 本轮未点测；QC 打开时 Ctrl+, 被 QC 吞（既有设计，Esc 后可用 / File→Settings 不受影响）。

---

### 16.9 Phase 6：Auth 多方法提示四场景 + Session Editor v1（2026-12-19 14:45–15:15）

- **Auth prompt**（`auth_prompt_*` 24 字段）：四场景 password-only / multi-method / key-only+ssh-agent / keyboard-interactive 多问题多轮；方法 chooser 仅 >1 可见方法显示；Password 本地遮蔽 buffer，逐键/提交前发完整值，本地非空决定 enabled；Public key key 列表/selected label/agent 开关（agent 时禁用 key/passphrase）/passphrase 遮蔽；Keyboard prompt（echo false 遮蔽/true 明文）、焦点 Tab/↑↓、Round N/M、Final round；**Continue/Connect 都走 `submit_auth_prompt_keyboard_round`**；Remember 只读（Host 无 toggle ui_call）、无 Browse；`has_usable_method=false` 显示 problem 且无提交；优先级 master > host-key > password prompt > auth prompt；Esc/遮罩/× → `cancel_auth_prompt`。auth-5 真实 E2E：multi-method password 错误→重试 hunter2→connected、Esc cancel；password-only/key-only/keyboard 纯单测未实机。
- **Session Editor v1**：`view/session_editor.rs` 720×640 模态；New/Edit Session、Folder 只读、Name/Host/Port/Username（2026-12-25 起 Username 移入 Authentication，见 §19.1）、Auth method 4 段（Password/Private key/SSH agent/Keyboard-interactive）、Password 遮蔽 + stored 提示、托管 key 列表 + legacy key + passphrase、SSH agent 说明；本地校验（name/host、port、password/key、selected_key_missing）→ 全量 update + `save_editor_to_saved_session`；pending 防重复；只在 `editor_modal_visible=false` 关闭；失败/6s 超时保持打开可重试；Esc/×/遮罩/Cancel → `request_close_session_editor_modal`；dirty discard（`editor_discard_dialog_visible`）：Enter 不确认、红色 Discard、Esc/遮罩 → Cancel；键盘全消费、密码不渲染明文/aria masked/State Debug 脱敏。
- **入口**：File→New Session（`NewSession`）；文件夹右键 New Session Here（`NewSessionHere`）；会话右键 Edit…（`EditSavedSession`：先 select 再 `load_selected_saved_session_into_editor`）；Session 菜单 Edit Session（`EditSelectedSavedSession`，has_saved_selection）。
- **E2E**：editor-5 真实 Host+SSH：New Session 空字段 Save 禁用；键入 edtest/localhost/tester → 投影/dirty；Esc→Discard Changes?、Enter 不确认、Esc 回编辑；主编辑器 Enter→保存 `saved-session-86430916`、树/磁盘生成；Edit legacy-key 预填 + Private key 空态/legacy path/passphrase；Password 分段输入 hunter2 → 7 圆点 → Save（toml 仅 secret_key）；stored password 留空 Save 保留；Cancel/红色 Discard。lead 验证 File→New Session 与会话右键 Edit… 预填。
- **未做/未验证**：托管 key 列表真实 E2E（夹具无 managed key）、Host 拒绝保存真实路径、Keyboard-interactive 保存、Agent 真实连接、多 key/小窗口滚动、Save & Connect/Auth Test、proxy/tunnels/login script/terminal style/icon/notes/folder 选择器；字段无光标移动/Home/End/Delete；key 列表无键盘导航。
- **测试**：gpui **258 passed/0 failed/1 ignored**（+auth 25、+session_editor 37）；wire **22**（+2）；host 15；最终构建 **15:07:01 / sha `34C459757250BBDB...`**；截图 26 张（新增 auth-prompt*、editor-*）。
---

### 16.10 Phase 7：Find in Terminal v1 + Session Logging v1（2026-12-19 15:30–15:50）

- **Find**（`view/find_dialog.rs`，31 tests）：Ctrl+F / Edit→Find… / 终端右键 Find… 打开本地 in-shell modal（560px；across 500px 高可滚动）；本地 query buffer、Enter/Search→`find_in_active_terminal`、F3/Shift+F3→`select_next/previous_terminal_match`、Next/Previous 按钮、Case sensitive/Whole word/Regular expression/Search all tabs 四个 setter、match count/current、error、across 行列表点击 `activate_terminal_find_across_match([i])`；Esc/遮罩/×/Close 本地关闭；pending 防旧 echo 回退；键盘全消费。E2E（15:41:14 build）：Ctrl+F、gpui→3 matches·1/3、F3→2/3、Esc；未 E2E：across 列表/regex error/大小写/整词/Ctrl+V/遮罩/不泄漏。v1 未做：独立 modeless Xshell 工具窗、输入即搜、光标移动、across 自动滚动、搜索历史、regex 帮助、IME preedit。
- **Logging**（`view/logging_dialog.rs`，32 tests）：Tools→Logging…（OpenLogging→`open_logging_dialog`）、终端右键 Start/Stop Logging（`terminal_logging_start/stop`，按 ShellFlags）；600px modal：Directory/File name 本地 buffer、错误、file_exists 提示+Overwrite、Sanitized/Raw、Timestamp、Record input+确认、Start（directory→file_name→options→start）/Stop、Cancel/Close/Esc/遮罩→`close_logging_dialog`；`set_logging_dialog_options` 5 bool 顺序；Start/Stop pending 禁关闭/8s 超时/错误内联；Open File/Folder 未接（无 Host ui_call）。E2E（15:41:14 build）：`call open_logging_dialog`→卡片；Enter Start→logging=true/日志文件生成；`terminal_logging_stop`→logging=false；logging-6 另测 Tab 切字段/追加/Backspace/非法文件名错误。未 E2E：菜单/右键点击、覆盖确认、Raw、Record input、Stop 视图、Cancel/Esc/遮罩按钮、path error。
- **测试**：gpui **321 passed/0 failed/1 ignored**（258→321：find +31、logging +32）；wire **24**（22→24）；host 15；fmt 通过。最终构建 **15:46:34 / sha `97C7A8417F89D839...`**；截图 **29** 张（新增 find、find-result、logging）。
---

### 16.11 Phase 7 独立验证补充 + Phase 8 i18n v1（2026-12-19 17:15–17:50）

- **Phase 7 验证**：verifier-4 r5 与 verifier-5 接续独立验证，均因 QUOTA 中断（无最终报告）；证据 `%TEMP%\verifier-4\r5-*.json`/`shots-r5\`、`%TEMP%\verifier-5\p-*.json`/`shots\`。Find：Ctrl+F、gpui 3 matches、F3/Shift+F3、Next/Prev、Case/Whole/regex error、across 开关与行点击、Esc/×/Close/遮罩、输入不泄漏。Logging：Tools/上下文 Start/Stop、Start/Stop 主链路、日志落盘、Stop 视图、Raw/Timestamp/Record+确认/Start 门禁、Esc/×/Cancel/遮罩、非法文件名。仍未 E2E：Find Ctrl+V/IME/跨 tab across 自动退出；Logging file_exists 真实覆盖、path error、Stop 失败/超时、Open File/Folder（未接）、浅色/小窗滚动。verifier 的残留进程已停，剪贴板/日志已恢复；Phase 7 后续终端菜单与 i18n 为 lead 自测。
- **i18n 基础设施**：`view/i18n.rs`；zh-CN `.po` 1229 条静态表（ordinal 排序 + binary search）+ `EXTRA` ~130 条 GPUI-only（菜单/按钮/空态/提示）；`t(en: &'static str) -> &'static str` 未知回退英文；3 tests。`settings_language_text` 未接切换，当前固定 zh-CN。
- **已接中文**：菜单栏；顶部菜单/右键菜单 label+hint+禁用原因（`popup_layer` `t()`，菜单模型与测试不变）；`primary_button/critical_button/secondary_button/dynamic_secondary_button` 的 label/aria；dock 面板标题、Saved Sessions 工具栏、dock 空态、Quick Connect/About 标题。E2E（17:45:21 build，历史记录；D61 起 File→Quick Connect 已删除，不作现行证据）：File 菜单（新建会话…/会话管理器…/快速连接/保存活动会话/设置…/退出 + 中文 hint）；View 菜单（会话/隧道/文件传输（SFTP）/传输/向右分屏/向下分屏/全屏/专注模式 + 中文 hint）；面板 会话/隧道、已保存会话、新建文件夹、添加隧道（`shell-v2-i18n-file.png`、`i18n-view.png`）。
- **未完成**：Settings/Auth/Editor/Find/Logging 卡片正文英文；状态栏 connected/Idle、Host 动态 status_text、部分 aria/tooltip 英文；无 en-US 切换；无独立 OS 工具窗。
- **测试/构建**：gpui **324 passed/0 failed/1 ignored**（+3 i18n）；wire 24；host 15；最终构建 **17:45:21 / sha `E30277A443CB113E...`**；截图 **31** 张。
- **团队清理**：所有 teammate 已 inactive（running=0）；verifier-4/5 QUOTA 中断；runtime 无删除已完成 agent 的 API，故不占用并发/不再运行；残留测试进程已停。后续由 lead 直接实现与自测。
---

### 16.12 Phase 9：i18n 静态 UI 完成 + 终端右键 Copy Current Line / Copy Screen / Select Screen（2026-12-19 18:00–18:35）

- 并行 workmate：i18n-settings-6（Settings 99 条本地 tr + 57 catalog）、i18n-auth-editor-6（Auth 17 + Editor 28 本地 tr）、i18n-shell-6（Shell 28 本地 tr + 状态栏/关闭确认/QC/About/提示框模板）；lead 负责 i18n 基础设施、Find/Logging 本地化、菜单复制项、集成与统一验收。所有成员均已 inactive。
- **i18n 静态 UI 完成**：菜单/按钮/面板标题/状态栏（已连接/连接中/等待中/失败/已断开、同步、● 录制）/QC/About/提示框/关闭确认/Settings 七分区/Auth 四场景/Session Editor/Find/Logging 全部中文；`view/i18n.rs` catalog 1229 + EXTRA，Find/Logging 汇总与行计数用中文模板，Settings/Auth/Editor 本地 tr + `{0}` 模板；Host 动态数据/错误 detail/Host 行 label/路径/品牌/技术标识保留英文；固定 zh-CN、无 en-US 切换。
- **终端右键新增**：Copy Current Line（`copy_active_terminal_current_line`）、Copy Screen（`copy_active_terminal_visible_text`）、Select Screen（`select_screen_active_terminal`）；enabled 按 has_active_session；菜单 label/hint 中文；menu 单测映射通过；真实右键点击/剪贴板/选择已由 verifier-7/8 验收（见 §16.13）。
- **统一验收（lead）**：gpui **328 passed/0 failed/1 ignored**；wire 24；host 15；fmt 通过；构建 **18:25:24 / sha `56A34E614DB10126...`**；E2E：中文 Settings 通用页七 tabs（通用/外观/终端/安全/MCP/高级/SFTP，关闭/保存）、中文 New Session（新建会话/名称/主机/端口/用户名/认证方式：密码/私钥/SSH 代理/键盘交互/取消/保存）、中文 Session Logging（会话日志/目标位置/目录/文件名/选项/格式 净化文本/原始/时间戳/记录输入/取消/开始记录）、中文 File/View 菜单、面板 会话/隧道/已保存会话/新建文件夹/添加隧道、状态栏 已连接；截图为 `shell-v2-i18n-settings.png`、`editor.png`、`logging.png`；截图 34 张。Find 中文截图后续已取得并覆盖旧英文图（`shell-v2-find.png`/`find-result.png`：`3 个匹配 · 1/3`；34 张总数不变）。
- **已由 verifier-7（18:25:24 build）与 verifier-8（19:25:40 build）统一验收**：中文覆盖/残留、终端右键三项真实点击/剪贴板/选择、回归菜单/终端键入/Settings 保存关闭/Auth/Editor/Find/Logging 入口与门禁、截图/文档。
### 16.13 Phase 9 验收修复：BUG-7-1 + i18n 残留 + 最终构建（2026-12-19 19:00–19:30）

- verifier-7 统一独立验收（18:25:24 build）通过 i18n（高覆盖，无乱码/截断/溢出）、Select Screen、回归；发现 **BUG-7-1 P1**：Copy Current Line / Copy Screen 只更新 Host mirror、不写 OS 剪贴板。lead 修复：`host_worker.rs` `HostCommand::CopyCurrentLine/CopyVisibleText` + `copy_selection_with` 回读 `terminal_clipboard_text` → `HostEvent::Clipboard`；`main.rs` 拦截对应 `HostUiCall` 走新命令。19:18:42 实测 OS 剪贴板 17 字符/259 字符（Host 223 + CRLF）。Settings 外观/SFTP footer 与 Security `Not set/Set` 中文收口（`settings_status_display`，未知 Host 错误原文保留）。实际中文右键 label：复制屏幕内容/选择屏幕；补截图 `shell-v2-terminal-menu.png`。
- 最终构建 **19:25:40 / sha `5F3EAB0E4E343474...`**；gpui **328 passed/0 failed/1 ignored**；wire 24；host 15；fmt 通过；截图 **34** 张；verifier-8 复验通过（report `%TEMP%\verifier-8\report.md`）。保留英文：Host 动态 status/错误 detail/Host 行 label/路径/品牌/技术标识；无 en-US 切换；无独立 OS 工具窗。
---

### 16.14 Phase 10：Tab rename + D40 六槽位真实渲染/面板菜单移动/持久化（2026-12-19 20:40–21:14，workmate tab-panel-7 + lead 文档 + verifier-9）

- **Tab rename**（`rename_tab([tab_id,title])`）：tab 右键「重命名…」启用（hint "Rename this tab."）→ 共享 380px `TextPrompt`（`TextPromptKind::RenameTab{id}`；标题 重命名标签页/副标题 重命名此标签页。/placeholder 标签页标题/初值=当前标题；Enter→重命名、Esc/Cancel/×/遮罩、≤120/控制字符/Ctrl+V）→ `HostUiCall rename_tab([id,trimmed])`；不乐观改标题。E2E：smoke2→renamed（`Renamed tab to renamed.`、Host `tab-...:renamed`）；最终 build smoke2→final。**verifier-9 独立复核通过**：补测 Esc/Cancel/×/遮罩、清空与空白 Enter 不提交、控制字符、Ctrl+V（含 CJK/✅）、≤120 截断、CJK 标题提交、Enter 前不乐观；仅真实 IME 标题未测。
- **D40 六槽位**：`terminal_frame` 映射 Host `layout.stripe_buttons[]`（panel_id/slot/active）→ `ShellState.panel_slots`；`DockLayout::for_state` 有 Host slots 时按六槽位（left_top/left_bottom/bottom_left/right_top/right_bottom/bottom_right）生成左/右/底 dock、共享槽位仅 active 渲染；tool stripe 图标按槽位归属左右条 + active 取 Host；无 stripe_buttons 回退旧固定槽位（旧单测全绿）；侧栏/右 dock/TogglePanel/View/Session checkmark 用有效槽位/active。
- **面板菜单**：`PopupMenu::Panel` + `build_panel_context_menu`；stripe 右键 + dock 面板标题栏右键；Move to Left/Right/Bottom、Move to Left Top/Left Bottom/Bottom Left/Right Top/Right Bottom/Bottom Right、Collapse/Expand（`collapse-toggle`，label 随 Host active）、Hide（inactive 时禁用）；每项 `HostUiCall panel_action([host_id, action])`；不乐观；左键 TogglePanel 保持。
- **E2E（20:32:35 build；`%TEMP%\tab-panel-7\report.md`，31 截图）**：Tunnels 移到左侧（左 dock、Sessions 隐藏、terminal 94×37、config active_slots.left_top=tunnels）→右侧→底部（bottom dock、左底角 Tunnels active、SFTP 上方、terminal 120×23）→右上；Sessions 折叠/展开/移右；**重启 Host+GPUI 后 Sessions 仍在右侧**；再移回左上；Tunnels 隐藏/展开、Sessions 折叠/展开；标题栏右键/Esc；左键 TogglePanel；SFTP 在 bottom dock 空态；最后 config.toml 与备份逐字节一致。未 E2E：移左底/右下/右底与其他面板菜单移动（单测 action/args）；Panel popup ↑↓/Enter/外部点击（复用 popup）；**真实拖拽未实现**。
- **测试/构建**：gpui **340 passed/0 failed/1 ignored**（+12：menu 4、state 5、shell 2、terminal_frame 1）；wire 24；host 15；fmt 通过；最终 **20:32:35 / sha `AF037C5C40CA8517...`**；截图 **41** 张（+tab-rename-menu/prompt/renamed、panel-menu/moved-left/moved-bottom/persisted）。
- **verifier-9 独立验收（20:32:35 build，报告 `%TEMP%\verifier-9\report.md`，PASS）**：Tab rename 真实右键/提示框/取消/Ctrl+V/CJK/≤120/控制字符/Enter 前不乐观；D40 面板菜单（stripe 与标题栏两种入口）、Tunnels 左/右/底/右上/左顶、Sessions 右→重启仍右→左、展开/折叠/隐藏、左键 TogglePanel、重启持久化、config 逐字节恢复、SFTP bottom dock 空态；回归终端键入恰好一次/Copy Current Line/Copy Screen/Settings 保存关闭/Saved Sessions/New Folder/Find/Editor/Logging/close-confirm 入口；stderr 0、无残留、剪贴板精确恢复。未测：真实拖拽、1 个低风险 slot 路径（单测覆盖）、真实 IME、SFTP 子系统。

### 16.15 用户纠正：标签条归属 workspace 列（2026-12-19 22:40）

- 原实现把 `tab_strip` 作为 root 子节点放在 `body` 之前：标签条横跨整个窗口，压在左右 Dock 之上，用户指出“tab 栏做错位置了，入侵到 PANE 的地方了”。
- 修正：菜单栏仍全宽；`tab_strip` 移入中间 `workspace-column`，位于 `workspace` 之前；左右 Dock 从连接工具栏下方通高到状态栏，底部 Dock 仍夹在 workspace 下方。与历史 IA（Workspace = TabBar + active content；每叶自有 TabBar）一致；`docs-old` 仅作历史参考。
- 单测 `yshell-gpui` 439 passed；新构建 23:44:10 lead 真实 Host+SSH 截图/命中已验证；**verifier-10 独立验收 PASS**：像素几何（标签条只占中间列）、旧行真实点击/Dock ×/右键菜单/stripe/`+`/tab 选择+右键重命名、终端 66×37 与键入恰好一次均通过（`%TEMP%\verifier-10\report.md`）。

### 16.16 Phase 11：标签条归位 + Settings MCP 文本输入 + Session Editor 高级六分区 + SFTP/Transfers 真实面板（2026-12-19 22:35–23:45，lead + wire-9 + editor-9 + sftp-9 + settings-9；verifier-10/11 独立验收 + verifier-11 定向复验）

- **构建/测试**：`gterm-ui-gpui.exe` **2026-12-19 23:44:10 / 582,774,381 B / sha `1665EE424442C5E611E85B7B62EAF148F2DCA81531DBEC9F9E292253D6C2E732`**（BUG 修复未改 GPUI）；Host `gterm.exe` **2026-12-20 03:02:36 / 1,200,808,995 B / sha `41A2B5047207BDECF72F77BDD19B71F7525F0A989840BC44C0711D079448727E`**（含 BUG-11-1/2 修复）；`gterm-mcp-daemon.exe` 03:02:37 / sha `E50E0D0B…`；gpui **439 passed / 0 failed / 1 ignored**、wire **28**、gpui-host 15、fmt 干净；Host `cargo check -p yshell-app` 通过、`runtime::ssh_config::tests` 2 passed、`runtime::editor` 10 passed / 1 与本轮无关既有失败（`login_keys_expand_control_and_alt_modifiers`，Shift+Tab 期望 tab vs 实际 backtab）。截图 **49** 张（+8、替换 main/file-menu/settings-mcp/settings-advanced）。
- **标签条位置**：`render` 不再 root child `tab_strip`；`workspace-column` 先 `tab_strip` 后 `workspace`；左/右 Dock 从连接工具栏下方通高。lead 真实 Host+SSH E2E：首屏 QC 与连接后 66×37 终端均正确（`shell-v2-main.png`、`shell-v2-file-menu.png`）；**verifier-10 PASS**：像素几何 y=61..93 标签条只 x=296..963、底边框 y=94 只 x=295..964，左右 Dock 同 y 仍为 Dock 背景/标题栏；真实点击左/右标题 × 隐藏恢复、旧行空白无副作用、标题与 stripe 右键 D40 菜单、`+`(455,76)、tab 选择、右键重命名 `renamed`、终端 66×37/键入恰好一次；无泄漏。
- **Settings**：MCP Port 本地校验（数字≤5、1..=65535）→ Enter/应用 `update_mcp_port`；API key 显式 masked 编辑/清除 → `update_mcp_api_key`（不渲染已存 key，Debug/aria 脱敏）；Advanced 显示 `settings_debug_log_dir_text` 真实只读目录；`settings-mcp.png`、`settings-mcp-key.png`、`settings-advanced.png` 已更新。lead E2E：端口 57402 Enter 落盘；API key 6 圆点→`abc123` 落盘→“已配置（隐藏）”；Advanced 真实 `...\config\logs`。**verifier-10 PASS**：字母/控制字符过滤、空/0/70000 红字且无 Host 调用、57422 Enter / 57423 Apply 落盘（前不乐观）、Ctrl+V `57a422`→`57422`、API key masked 16 圆点/空校验/取消/保存/清除、启用后 Generate/Copy、Save 不提交草稿、Close/Esc 丢弃、重开回原值、无明文日志/无泄漏。未构造：Settings 6s 超时与 Host error 注入（单测覆盖）。
- **Session Editor**：六分区（通用/认证/登录脚本/代理/隧道/外观；2026-12-25 起 Username 从通用移到认证，见 §19.1）；继承/父摘要；代理选项；隧道与登录脚本列表 + Host 投影子对话框 + 增删改复制排序/校验；三态外观字段（`editor_theme_field_action`/`update_editor_theme_field`）、配色方案、字体、图标预设/自定义文本/reset、Notes、Reset all；Test Connection；Save and Connect；dirty-discard + 键盘优先级 + 子对话框 Esc；图标 Browse 禁用以中文 hint（无 rfd poller）。Host `dialog_dispatch.rs` 增 5 个 UI-call 转发（调用既有 runtime 方法）。lead E2E：六分区/添隧道子对话框/放弃更改确认渲染；`shell-v2-editor-*.png` 5 张。**verifier-10 UI PASS**：两条入口、六分区、继承、隧道 local/remote/dynamic + 填值/编辑/复制/删除/清空、登录脚本 keys/wait 添加/编辑/复制/上下移/删除、三态/配色/字族/字号/回滚行/图标预设+自定义+reset/Notes、Auth Test 红失败横幅无伪造（smoke2 测试连接失败但 Save & Connect 同会话成功 → 见下边界）、Save & Connect 实连 fixture 66×37 body 223、dirty-discard Enter 不确认/Cancel/Esc/Discard 不写盘。**verifier-11 持久化 PASS**：新会话 `p11-verify` 密码 masked + secret_key only、3 隧道、Keys+Wait 登录脚本、代理 `Verify SOCKS` 托管重载、Tokyo Night/Consolas 17/backup font、icon server、notes 全落盘；重开预填；Auth Test success 真 `auth_ok(password)`；Save & Connect 真连接（74×35、主题/字体实际生效、登录脚本发 `hello`）、tunnels 面板 3 行；dirty-discard TOML 字节不变。**BUG-11-1**（Auth Test 启动摘要显示原始 ANSI）与 **BUG-11-2**（未显式 tri-state 保存重开变 explicit）已修 Host 并定向复验 PASS（见下）。
- **SFTP/Transfers**：新 `view/sftp_panel.rs`、`view/transfers_panel.rs`；`ShellState::{sftp,transfers}` 从 wire 145 字段/8 新结构映射；SFTP 双栏本地/远程、导航/选择/排序/隐藏/刷新/上传下载（ask）/冲突/属性/Chmod；Transfers 真实行/进度/逐行/批量；`dock_focus` 键盘归属与滚轮边界；View/终端右键条目启用，Ctrl+Shift+S；真实空态“暂无传输任务”。lead E2E：SFTP 打开显示真实本地 Downloads 4 项、远程断开真实状态与中文禁用原因；Transfers 分栏空态；`shell-v2-sftp-panel.png`、`shell-v2-transfers-panel.png`。**verifier-11 PASS**：真实本地栏内容与磁盘一致（4 项）、父级 34 项/Users crumb、Home、隐藏切换 34↔54、排序升/降、滚轮、点击+Down 选择、折叠/展开；远端真实 `session-sftp-transport-closed`/`sync-disconnected`/`sftp_rows=[]`/`sftp_available=false`；禁用按钮点击无效果、无伪行/伪成功；关闭恢复 66×37/config；双击 saved 重连同 tab；无泄漏。Transfers 真实空态/计数 0/全部禁用不伪造/关闭。**边界**：夹具无 SFTP 子系统，真实远端列表/上传下载/冲突/属性/Chmod/传输进度仅单测+映射；非默认代理仅持久化/重载实测（未跑 SOCKS 服务）。`transfer_drawer_expanded` 为 Host show-only，关闭 Transfers 后保持 true 但 GPUI 不渲染。
- **wire**：`projection.rs` 新 145 字段/8 结构（Session Editor 高级、SFTP/local、Transfers、conflict/properties/chmod、clipboard、`settings_debug_log_dir_text`），`lib.rs` re-export；wire tests 28（+4）。
- **验收**：Phase 10 verifier-9 通过；**Phase 11 verifier-10（task-5）与 verifier-11（task-6）独立验收均 PASS-with-notes**（`%TEMP%\verifier-10\report.md`、`%TEMP%\verifier-11\report.md`）；两处低风险发现已完成：
  - **BUG-11-1**：Host `runtime/ssh_config.rs` 对 Auth Test startup snippet 剥离 ANSI/控制序列（含 2 单测）；定向复验：projection `editor_auth_test_startup_text` 91 字符洁净夹具横幅、startup/status 无 ESC/`[1;36m`/`[0m`/控制字符、截图绿色成功横幅；`report-fixes.md` PASS。
  - **BUG-11-2**：Host `ThemeDraft::from_resolved` 将 own 值等于 resolved 父值的字段视为 inherit；`SessionThemeDraft::new` 的 scrollback explicit 仅当 own != parent；定向复验：保存前 `scrollback_lines` explicit 20000 / `scrollback_max_cells` inherit 2000000 / `font_family`/`backup_font` inherit，保存重开后保持同样状态，scheme/size 仍 explicit；Save & Connect 回归 PASS（66×35、login script `hello` 执行、无 stderr/panic）；`report-fixes.md` PASS。
  - 两处修复后 Host 重建为 2026-12-20 08:51:00 / EF20520B…，GPUI 二进制未变；AUTH Test 在 smoke2 与 p11-verify 结果差异按 Host auth-test/夹具边界记录（p11-verify 新密码会话 Auth Test success；smoke2 旧密钥会话测试失败但 Save & Connect 成功，GPUI 仅如实渲染投影）。

### 16.17 Phase 12（历史）：Auth Forgot→Reset + Folder Editor + 真实 SFTP 夹具 E2E（2026-12-20 01:20–03:20，lead + wire-10 + auth-reset-10 + folder-editor-10 + sftp-fixture-10；verifier-10/11 独立验收 PASS-with-notes + 定向复验 PASS）

- **Phase 12 验收构建（历史，已被 Phase 13 取代）**：GPUI `gterm-ui-gpui.exe` **2026-12-20 03:00:54 / 585,133,460 B / sha `69D9AB15474057FD76D6D3D90A20E5D5A06F41ADB691807BE5AD1BC662C2C2C6`**（警告文案修正后重建；当前构建见 §16.18）；Host `gterm.exe` **2026-12-20 03:02:36 / 1,200,808,995 B / sha `41A2B5047207BDECF72F77BDD19B71F7525F0A989840BC44C0711D079448727E`**（含 BUG-12-1/2/3 修复，与 Phase 13 同一 Host）；`gterm-mcp-daemon.exe` 03:02:37 / sha `E50E0D0BE85BA7D75F651BE763320594D074F5F0F41293D94FF37EEFA641B11B`。测试（Phase 12 当时）：gpui **471 passed / 0 failed / 1 ignored**；wire **31 passed**（26 projection + 5 terminal）；gpui-host **15**；Host `runtime::transfer` 9 / `runtime::sftp_ops` 3；截图 **56** 张（Phase 12 新增 auth-master-reset、folder-editor、folder-editor-saved、sftp-downloaded、sftp-conflict、sftp-properties、sftp-chmod；替换 sftp-panel/transfers-panel；auth-master-reset 已重拍新文案）。
- **Auth Forgot→Reset（auth-reset-10；仅 `auth_dialogs.rs`）**：master unlock 卡片新增「忘记密码？」（id `auth-master-unlock-forgot`，aria `重置主密码`）→ `HostUiCall forgot_master_password`；投影 `settings_master_password_dialog_*` 5 字段映射；`kind_text=="reset"` 激活，其余 set/change/remove/空/未知只读忽略（不消费键/不提交）。Reset 确认卡为最高优先级 auth 卡：`重置主密码？` + 红色警告 **「重置将清除所有已保存的机密（如密码和口令），并移除主密码；会话、密钥条目和设置仍保留。此操作无法撤销。」** + 红色 `重置`（aria 清除所有已保存机密）/`取消`；无输入、无 secret 渲染。确认 → `submit_master_password_dialog([])`；取消/×/Esc/遮罩/`取消` → `close_master_password_dialog([])`，只取消 reset、保留 unlock 之下；**Enter/Space/字符/Ctrl+V/Tab/方向键全部消费且绝不确认**（`enter_actions` 为空）；pending 防重复 + 6s 超时 + Host error id（wrong-current/not-set/too-short/mismatch/current-required）中文化/未知透传/worker 错误 `submit_master_password_dialog: …`。lead 真实 E2E：启动显示 unlock+忘记密码；点击→reset 确认卡；Enter 后卡逐像素不变（sha 相同）；Esc 回 unlock；重新 Forgot→红按钮→`master-password.json` 被移除、unlock/reset 关闭、QC 恢复、状态 `Saved the master password setting.`；无 stderr/panic；新警告文案截图为 `shell-v2-auth-master-reset.png`（重拍）。**verifier-10 独立验收 PASS-with-notes**：Enter 后截图逐像素不变；字母/WM_CHAR/Ctrl+V/方向键无泄漏；Esc、取消、×、遮罩只关 reset（unlock 仍在、master sha 不变）；红重置→`master-password.json` 删除、reset/unlock 关、`set=false/locked=false`、status `Saved the master password setting.` kind master-password-reset、config/known_hosts/2 session 文件哈希不变、重启不再解锁；错误密码红框 `主密码不正确，请重试。`、正确密码按钮/Enter 解锁通过。**发现原警告称「清除会话和密钥」与 Host 实际不符**→改为当前准确文案；verifier-10 定向复验 PASS（report-fixes-phase12.md）。auth 模块 59 tests。
- **Folder Editor（folder-editor-10；新 `view/folder_editor.rs` + state/terminal_frame/menu/shell）**：文件夹右键新增启用 `编辑文件夹默认值…`（`EditFolderDefaults { folder_id }` → Host `open_folder_editor([folder_id])`；Root/Session 不显示，Host 拒绝非 folder）。760×640 in-shell modal（Role::Dialog）：header 编辑文件夹 + folder name/path + ×；body 可滚动三组 外观/终端/日志（Heading + Host hint + 三态行：label、继承/显式/重置 segmented、来源行、色板、hint、choice chevrons；显式 text/number 输入；logging enabled/format/directory）；footer 全部重置/关闭/保存 + 内联状态/错误。Host 调用：`apply_folder_editor_field_action([key,"inherit"|"explicit"|"reset"])`（choice 行 Inherit→Explicit 走 `folder_editor_field_selected([key, selected])` 而不是通用显式，避免显示名误作 scheme id；chevron/箭头按投影 index）、`update_folder_editor_field([key, full_value])`、`folder_editor_field_toggled([key])`、`reset_all_folder_editor`、`save_folder_editor`、`close_folder_editor`。Save pending/错误/6s 超时、只在投影 `folder_editor_visible=false` 关闭；本地文本草稿防回显回滚；Esc/×/关闭/遮罩取消（pending 时 inert）。（历史注记：以上为 2026-12-20 的 in-shell 卡片/编辑模式描述；2026-12-25 起新建文件夹也走此 Folder Editor 的新建模式，见 §19.2。）键盘：Tab/Shift+Tab 行→Reset All→Close→Save；←→/↑↓ cycle；Space 切换/输入/按钮；Enter 从行 Save、Close 按钮关闭、Reset All 焦点忽略；Ctrl+V 仅显式文本；所有键消费含 Ctrl+Q；terminal IME/paste/scroll/popup 门禁；overlay 在 Auth 下、Session Editor/Find/Logging/SFTP 子对话框上；键优先级 Auth > Folder Editor > Session Editor > Find > Logging > SFTP subdialogs > close-tabs > Settings > prompts > About > popup > QC > docks > terminal。lead 真实 E2E：右键 GPUI E2E 文件夹→编辑文件夹默认值→模态显示 3 组/继承来源/色板；字号 显式→清空输入 `18`→Save→`.folder.toml` `font_size=18`（其他值 materialized）、关闭、状态 `Saved folder defaults for `GPUI E2E`.`；重开显示字号显式 18、配色/字体族继承；`shell-v2-folder-editor.png`、`folder-editor-saved.png`。**verifier-10 独立验收 PASS-with-notes**：字号 18、配色 afterglow（显式→右 chevron，sel=0）、logging enabled/raw/directory `C:/logs/p12` 落盘、重开全预填；全部重置→保存回仅 id；关闭/Esc/×/遮罩不保存（TOML 哈希不变）；Root/Session 无 Folder Defaults；终端 z+Enter 恰好一次；**组语义（非 bug）**：终端任一字段显式保存后同组 `scrollback_lines/max_cells` materialize 为 explicit 10000/2000000，而 appearance 配色/字族/备用字体仍 inherit；文档不得写成“所有其他字段 inherit”。限制：焦点行不自动滚动跟随；append/Backspace 文本；无 IME preedit；choice 用 chevrons 非下拉；未测 pending/6s 超时/Host 错误注入/OS keychain 条目/键盘全表。
- **真实 SFTP 夹具（sftp-fixture-10，task-9；仅 `%TEMP%\sftp-fixture-10` 未入库）**：Go 1.26 + `golang.org/x/crypto/ssh` + `github.com/pkg/sftp` v1.13.13 RequestServer；监听 127.0.0.1:57501，用户 gpui-test / hunter2（也接受测试 pubkey）；持久化 shell/PTY fixture + subsystem `sftp`，root=`root\`、localdir=`localdir\`，server.log JSONL；host key fingerprint `SHA256:HwKtzq78MLi+9cFo8PGPuqlZlxIMOrUmIS+4GVzRqVA`。**verifier-11 在新构建（02:11:09）上独立复测 PASS**：`smoke2` pubkey 连接 66×37；SFTP 打开 ready 不断连，`/` 6 行与磁盘/`sftp_listdir /` 一致；`/data` 4 行、`/upload` 空、root crumb；下载 notes/readme SHA 一致；上传 local notes v2 52B → `/upload/notes.txt` SHA 一致；冲突 **跳过**无写入但旧 Bug 生成 completed 0B（BUG-12-1）；**重命名** → `notes (1).txt` 52B，服务器日志 `sftp_open /upload/notes (1).txt`，原文件保留（旧 Bug 传输行目标仍显示 `/upload/notes.txt`，BUG-12-3）；local v3 60B **覆盖** → notes.txt 60B SHA 一致、renamed sibling 保留、transfer completed 100%；属性 60B/666/修改时间、Esc；Chmod 666→660 → `sftp_setstat perm=0660`（Windows os.Chmod 仅映射只读位，列表仍 666）；关闭/重开 SFTP 保持 connected 并重载 `/upload` 2 行；关闭 Transfers→66×23，关闭 SFTP→66×37；无终端键盘泄漏。**Transfers**：真实 9 行（6 completed 含 skip-zero、3 failed conflict 带错误），逐行 remove completed→total 9→8，清除已完成→`Cleared 5 completed transfer(s).` total→3，remove cancelled→2 failed；在 retry-stuck 行上 pause→paused、resume→running、cancel→cancelled 状态机响应正确；**失败行 Retry 旧实现只翻队列为 running 0 B、不提交 worker**（BUG-12-2，中）；均已被 lead 在 Host 修复（见下）。
- **验收**：Phase 11 verifier-10/11 PASS-with-notes + 定向复验 PASS（`%TEMP%\verifier-10\report.md`、`verifier-11\report.md`、`report-fixes.md`）。**Phase 12 verifier-10（task-12）PASS-with-notes**（`%TEMP%\verifier-10\report-phase12.md`）：Auth Reset Enter 不确认/取消路径/重置实际文件效果/重启/错误&正确密码回归、Folder Editor 落盘/重开/重置/取消/菜单/无泄漏、回归通过；发现警告文案夸大→lead 修正，定向复验 PASS。**verifier-11（task-13）PASS-with-notes + BUG-12-1/2/3**（`%TEMP%\verifier-11\report-phase12.md`）：真实 SFTP/Transfers 核心通过。**BUG-12 修复（Host；lead）**：`runtime/transfer.rs` `retry_sftp_transfer` 使用 worker handle 保留的 `SftpJobSpec` 重新提交同一 id 并精确标 Running（无 spec → `transfer-retry-unavailable` 保持 failed）；`sftp_ops.rs` Failed 保留 spec、非 failed forget；`queue_task_state_for_report` 将 completed=0/failed 空/skipped>0 判 Cancelled（跳过不生成 completed 0B）；`TreeTransferReport.actual_destination` 单文件 Rename 写实际目标，`apply_sftp_tree_report` 回写 `task.destination_path`、Completed 摘要/状态用实际路径。`runtime::transfer` 9 tests（+retry_without retained spec/skip/actual destination）。定向复验由 verifier-11 在 08:51:00 Host 上进行中。wire 新增 5 master dialog + 10 folder_editor 字段（wire-10；wire tests 28→31）；无 commit。

### 16.18 Phase 13（历史）：Known Hosts 管理器 + Settings Security 主密码 Set/Change/Remove/Reset（2026-12-20 03:20–04:10，lead + wire-11 + security-11 + known-hosts-11；verifier-10/11 独立验收 PASS（report-phase13.md））

- **Phase 13 验收构建（历史，已被 Phase 14 新构建取代，见 §16.19）**：GPUI `gterm-ui-gpui.exe` **2026-12-20 03:58:51 / 588,065,092 B / sha `D8772D58CE805AADFB86FF018D57030F73FDE208C236AA6F64786E7368DB27DF`**；Host `gterm.exe` **2026-12-20 03:02:36 / 1,200,808,995 B / sha `41A2B5047207BDECF72F77BDD19B71F7525F0A989840BC44C0711D079448727E`**（Phase 13 未改 Host；沿用 Phase 12 修复后 Host）；`gterm-mcp-daemon.exe` 03:02:37 / sha `E50E0D0BE85BA7D75F651BE763320594D074F5F0F41293D94FF37EEFA641B11B`。测试（Phase 13 当时）：gpui **510 passed / 0 failed / 1 ignored**（+39：auth_dialogs 59→**72**，settings_dialog 34→**36**，新 host_keys_dialog **23**，terminal_frame +1）；wire **32 passed**（27 projection + 5 terminal；+1 Known Hosts contract）；gpui-host **15**；Host 定向 `runtime::transfer` 9 / `runtime::sftp_ops` 3。截图 **63** 张 `shell-v2-*.png`（全部 1280×831 无黑边；Phase 13 +7）。
- **Known Hosts manager（known-hosts-11；新 `view/host_keys_dialog.rs` + mod/state/terminal_frame/menu/shell）**：wire-11 先新增 27 个 Host 投影字段 + `HostKeyGroupData{host,port,entries[{algorithm,fingerprint,key_line}]}`（`yshell_gpui_wire::projection`，serde default，port u16）。Tools→`已知主机...` 启用 → `open_host_keys_manager`；880×640 模态：header 已知主机 + path + ×；左侧按 `host:port` 分组 + 条目（算法/指纹及 Host selected 高亮），点击 → `select_host_key([g,e])`；右侧详情（主机/端口/算法/指纹/密钥文件/已保存密钥 + `details_text` fallback）；footer 本地化 status；工具栏 添加…/编辑…/移除…/清除全部…/导入…/导出…，`N 个主机 · M 个密钥`，关闭；列表/空态/selection 容错。Add/Edit Host 投影子对话框（`hosts_add_visible/text/error/edit_mode`；每次编辑同步 full text、保存/取消精确方法）；Import（`host_keys_import_visible` + `hosts_import_path_text/error_text` + `host_keys_import_text` 镜像）与 Export（`hosts_export_visible/path/error`）子对话框同模式；只读投影/不乐观关闭。**Remove/Clear 本地 AlertDialog**：整组删除警告；Enter/Space/Tab 不确认；Esc/×/取消/遮罩零 Host 调用；仅红色 `移除`/`清除全部` 鼠标点击发 `remove_selected_host_key`/`clear_all_host_keys`；pending 防重入/6s 超时/Host error/worker 错误解析。键盘 Tab/Shift+Tab/↑↓ 跨组/Enter/Space/Esc；所有键消费含 Ctrl+V；IME/paste/scroll 门禁；优先级 **Auth > Known Hosts > Folder Editor > Session Editor > Find > Logging > SFTP 子对话框 > close-tabs > Settings > prompts > About > popup > QC > docks > terminal**；overlay 紧邻 Auth 之下。lead 真实 Host E2E：Tools→已知主机（`%TEMP%\phase13-lead`，2 组/2 密钥）→模态与 known_hosts 一致；点击 `example.test:2222` 详情/状态更新；粘贴真实 OpenSSH 公钥行 `add.example:2222 ssh-rsa AAAA… gpui-e2e-access` → Enter 提交→known_hosts.toml 新增 `[entries."add.example:2222"]`、3 组/3 密钥、新组选中、状态已添加；Remove 确认窗 Enter 前后截图 sha 相同（未确认），红按钮后磁盘无 add.example、列表更新；无 stderr。测试 23 + terminal_frame 1。**限制**：无右键菜单（工具条操作）；Import/Export 手输/粘贴路径（无 rfd Browse）；文本末尾编辑无光标/选区/Delete；无 IME preedit；legacy `host_keys_import_text` 仅镜像不展示；同一错误文案重试可能等 6s 超时；未知状态/错误 detail 保留英文。
- **Settings Security 主密码管理（security-11；仅 auth_dialogs.rs + settings_dialog.rs）**：将 Phase 12 reset-only 确认卡泛化为 `MasterDialogKind{Set,Change,Remove,Reset}` + `MasterDialogField{Current,New,Confirm}`，Host 投影 `settings_master_password_dialog_visible/kind_text/current_visible/new_visible/error_text` 驱动；**Auth 最高优先级覆盖层**保持，unlock Forgot→Reset 保留。`set`：标题设置主密码、New+Confirm 掩码、≥8 字符/一致本地校验、提示与不可恢复警告、accent `设置`；`change`：Current+New+Confirm、辅助说明、accent `更改`；`remove`：Current + 红色警告（保留会话文件但不再受主密码保护、备用密钥、无法撤销）、红色 `移除`；`reset`：原准确警告、红色 `重置`。本地缓冲只掩码存储、绝不从投影回填明文、隐藏/换 kind/成功清零、Debug/aria/render 脱敏；所有可见字段每次编辑同步 `update_master_password_field([current|new|confirm,value])`，提交前按 Host 顺序重同步后单次 `submit_master_password_dialog`；本地校验（空 Current→current-required、New<8→too-short、不一致→mismatch，计数不 trim）错误不发 Host；Host 错误 id 中文映射（wrong-current→密码不正确。等）、未知透传、Host 优先于 timeout/worker；pending 冻结编辑/Enter/Esc/Cancel/×/遮罩，6s 超时按 kind 文案；**Set/Change Enter 提交；Remove/Reset Enter/Space 永不确认**（空动作列表）；取消/×/Esc/遮罩→`close_master_password_dialog` 仅关子对话框（底层 Settings/unlock 保留）。Settings `settings_dialog.rs` Security 页：`未设置` + `设置主密码…`；`已设置/已设置·已锁定` + `更改主密码…`/`移除主密码…`/`重置主密码…` + Host status/说明（移除保留文件 fallback key；重置删除受保护数据）；按钮经 `SettingsEdit::OpenMasterPasswordDialog` → `open_master_password_dialog([kind])`，不伪造状态不缓存主密码；经理计数仍只读（提示“管理器操作在此版本仅显示计数。”）；锁定会话按钮仍启用以匹配 Host SecurityState（Current 校验在对话框内）。lead 真实 Host E2E（`%TEMP%\phase13-security` 无 master-password 副本）：Security 未设置→点击设置→Set 对话框置顶、输入 12 字符掩码×2、Tab/Enter→`master-password.json` 创建、Settings 留开显示已设置+三按钮、状态 Saved；Change→Current+New+Confirm→fingerprint 从 3385de65116ef891 轮换到 c38e7cf6aa34ba1a、对话框关闭/Settings 保留；无明文/无 stderr。测试：auth **72**（59→72，更新 2 个旧 “non-reset 忽略” 测试为新契约）、settings **36**（34→36）。**限制**：无 pending/6s/Host error 注入实测；verifier-10 独立复测 PASS（report-phase13.md）；old helper reset ids 兼容保留，通用取消/× id 改为 `auth-master-dialog-cancel/close`。
- **验收**：Phase 11/12 verifier-10/11 PASS-with-notes + 定向复验 PASS。**Phase 13 verifier-10（task-19：Security 四类主密码 + 生命周期 + 回归/文档）PASS**（`%TEMP%\verifier-10\report-phase13.md`：四类对话框、弱/不一致/错误 current、错误/正确口令重启解锁、Remove/Reset 确认 Enter 不确认、取消四路径、fallback 文件、无明文/无泄漏；文档旧句已由 lead 修正后复核）；**verifier-11（task-20：Known Hosts 管理器 + 回归/文档）PASS**（`%TEMP%\verifier-11\report-phase13.md`：Add/Edit/Remove/Clear/Import/Export、真实指纹/TOML 落盘、Enter/Space 不确认、无泄漏；文档旧句已修）。**未测边界**：pending/6s/Host error 注入、OS keychain 条目值、Known Hosts 的 Tab/Shift+Tab 逐项焦点与右键菜单、Import/Export rfd Browse；其余 Tools 管理器（Private Keys/Proxies/Terminal Styles）未迁。wire-11 仅改 wire 三文件；无 commit。

### 16.19 Phase 14（历史）：Proxies 管理器 + Terminal Styles（主题）管理器（2026-12-20 04:35–06:35，lead + wire-12 + proxies-12 + theme-12；verifier-10/11 独立验收 + 修复定向复验 PASS；验收构建为历史，当前 Phase 15 见 §16.20）

- **Phase 14 验收构建（历史，见 §16.20）**：GPUI `gterm-ui-gpui.exe` **2026-12-20 06:23:13 / 593,522,920 B / sha `4121F0745207495898690BC0B19FEF481897FEDFAEE2518C2FB871C9630119D9`**；Host `gterm.exe` **2026-12-20 06:18:23 / 1,200,808,297 B / sha `73EEB890187931A76E1F97CF212262F611D28A0E71808812239FA84CC146793A`**（含 Phase 14 修复：proxies 清引用落盘、空主题名校验）；`gterm-mcp-daemon.exe` 06:18:23 / 1,200,603,314 B / sha `2F8C1AD6AFF9DC54DF9FB30061F6F5A7F8FA634AA1DB0BD5D52F835BF0847177`。gpui **574 passed / 0 failed / 1 ignored**（proxies_dialog **34**、theme_manager_dialog **28**、auth 72、settings 36、host_keys 23 等；terminal_frame +2）；wire **35 passed**（30 projection + 5 terminal）；gpui-host **15**；Host 定向 `runtime::tests::proxies` **5** / `runtime::tests::theme` **33** passed、`runtime::transfer` 9 / `runtime::sftp_ops` 3；fmt 3 crates clean；GPUI 20 条非阻断 dead-code/unused warning。截图 **72** 张 `shell-v2-*.png`（全部 1280×831；Phase 14 +9：proxies、proxies-editor、proxies-remove、proxies-test、proxies-error、terminal-styles、terminal-styles-editor（重拍为仅取消/保存）、terminal-styles-saved、terminal-styles-delete）。
- **Wire（wire-12）**：`proxies_*` 27 字段 + `ProxyRowData{id,name,protocol,address,username,password_stored,dns_by_proxy,used_by,selected}`；`theme_manager_*` 12 + `theme_editor_*` 9 字段 + `ThemeManagerRowData{id,name,swatches,builtin,selected,current}` + `ThemePreviewFrame{width,height,cell_width,cell_height,rgba}`（忽略 Host `TerminalFrame.surface_background`）；serde default；`proxies_editor_password_text` Host 始终空；`proxies_editor_session_seq` i32 草稿重置；-1 空选中约定；+3 tests +82 wrong-type payloads（236 total）；无 lib 根 re-export。
- **Proxies manager（proxies-12；新 `view/proxies_dialog.rs` ~5.5k 行 + mod/state/terminal_frame/menu/shell）**：960×640 管理器 `代理` header/summary/×；真实行表（名称、协议、address、用户名、已保存密码徽标、DNS 经代理、used-by/未引用、Host selected 高亮）+ 空态 + 本地化 Host status/test result footer；工具栏 新建…/编辑…/复制/测试（`proxies_test_in_flight`→“测试中…”禁用）/移除…/关闭（Host rows/selection/test flag + 本地 pending）；行点击→`select_proxy([i32])`。编辑器 640×440（显式高度）：新建/编辑标题、名称、协议 chips SOCKS4/SOCKS4a/SOCKS5/HTTP CONNECT（点击/←→→`select_proxy_editor_protocol([i32])`）、主机（占位符 127.0.0.1 不是值）、端口 digits-only、用户名、密码仅圆点只写（`update_proxy_editor_password([full])`、无 aria 明文/Debug 脱敏、session seq 变化清零、`password_stored` 提示）、DNS 经代理 toggle、Host 错误 `proxies_editor_error_text`、`editor_save_enabled`、Save→`save_proxy_editor`、取消/×/Esc/遮罩→`cancel_proxy_editor`；full-text echo 守卫；pending 冻结/6s 超时/worker 状态；不乐观。**复制/移除**用 Host 真实两调用 `prepare_proxy_context_menu([selected_index])`→`duplicate_proxy_from_menu()`/`remove_proxy_from_menu()`，同一 pending（`Duplicate`/`RemoveRequest`）防重入/超时/错误解析；选择索引先对真实 rows 断言。**移除确认** Host 投影：`proxies_remove_confirm_visible` 红警告“移除代理配置`name`？此操作无法撤销。”+取消/red 移除；**Enter/Space/Tab/字符永不确认**，仅红按钮 click→`confirm_proxy_remove`；取消/×/Esc/遮罩→`cancel_proxy_remove`。被引用：`proxies_remove_blocked` 阻止卡（`proxies_referencing_text` + `将引用会话改为不使用代理`→`set_referencing_sessions_to_no_proxy`；取消/×/Esc/遮罩→`dismiss_proxy_remove_warning`，无红确认按钮；Host 清 blocked 后需再次点移除）。键盘 Tab/↑↓/Enter/Space/Esc、typing/Backspace/Ctrl+V、协议 ←→/chips；所有键消费；优先级 **Auth > Known Hosts > Proxies（blocked/confirm > editor > manager）> … > terminal**；IME/paste/scroll 门禁；overlay 位于 Known Hosts 下。
  - **BUG-14-1（lead 发现，中，已修）**：初版 Duplicate 先 `begin_duplicate` 设 pending 再 `emit_pair` 判 pending → 两调用永不派发（6s“复制未完成”）；Remove 未设 pending。已改为 `proxies_button_actions` planner + 无 pending 否决的 `proxies_emit_sequence`，新增 `RemoveRequest`；+6 tests（33→34 含下述）。lead 复测：复制→2 行/`p14a copy.toml`/selected copy/`proxies-duplicated`；移除 Enter 截图不变→红移除→copy 文件/行删除/`proxies-deleted`。
  - **BUG-14-2（lead 发现，中，已修）**：自动高度编辑器卡 footer Save/Cancel 经 PostMessage 点击不命中（键盘 Enter 可保存；系统点击可保存）→显式 `.h(px(440.0))` 后鼠标点击命中；lead 复测鼠标保存/复制/移除成功。
  - **BUG-14-B（verifier-10 发现，低-中，已修）**：h440 后 Host 保存错误行在滚动 form 底部被 footer 裁切（port 0/70000 只露上半行）→改为滚动区外独立 `proxies_editor_feedback`（`flex_none`，body 后、divider/footer 前），错误/测试 hint/测试结果总完整显示；`port must be greater than zero`→`端口必须大于 0`（本地化前缀 + Host detail，未知 detail 原文）；+1 test（34）。lead 复测 `%TEMP%\phase14-fix` port 0：投影错误 + 截图完整红行“⚠ 无法保存代理配置：端口必须大于 0”；DNS helper 底部可能被 body 滚动隐藏，但错误不被裁。
  - **BUG-14-A（verifier-10 发现，Host 持久化，中，已修）**：`set_referencing_sessions_to_no_proxy` 只调用 `save_proxy_config()`，`clear_proxy_from_sessions` 仅改内存 → 清引用后 `sessions/…/smoke2.toml` 仍含 `proxy_profile_id`、移除后悬空引用、重启 summary 1 referenced 而 used_by 空。修复 `runtime/proxies.rs`：先收集引用 session profile 快照→清内存→逐 session `session_tree().update_session` 写盘→保存 proxies；失败投影 `proxies-clear-from-sessions-failed` 不显示成功。Host 测试加 reload/磁盘断言。**lead 复测新 Host（08:51:00）**：`%TEMP%\phase14-fix` session 根加 `proxy_profile_id="proxy-p14fix"` → manager `used_by=smoke2`/summary 1 referenced → 移除→blocked card→`将引用会话改为不使用代理`→session 文件无 `proxy_profile_id`、`used_by=""`/summary 0 referenced/status `proxies-cleared-from-sessions`→重启 Host 后 summary `1 profile(s) · 0 referenced`、used_by 空。**verifier-10 定向复验 PASS（report-fixes-phase14.md）**（含再移除确认全链路）。
  - **lead E2E（修复前等价 05:40:40 构建，功能同除 BOM）**：Tools→代理空态→新建 `p14a`/实际键入 127.0.0.1/1080→鼠标保存→`proxies/p14a.toml`；复制/移除/真实测试失败 TcpConnect 10061 如上；无 stderr。截图：[proxies](../../crates/yshell-gpui/docs/shell-v2-proxies.png)、[proxies-editor](../../crates/yshell-gpui/docs/shell-v2-proxies-editor.png)、[proxies-remove](../../crates/yshell-gpui/docs/shell-v2-proxies-remove.png)、[proxies-test](../../crates/yshell-gpui/docs/shell-v2-proxies-test.png)、[proxies-error](../../crates/yshell-gpui/docs/shell-v2-proxies-error.png)。
  - **verifier-10 结果（report-phase14.md）**：Proxies 其余全部 PASS（打开/空态/新建/编辑改名协议端口 DNS/取消/重复/测试/移除确认 Enter-Space 不确认/取消四路径/blocked 取消/掩码/无泄漏/回归）＋上述 BUG-14-A/B；两项已修，verifier-10 定向复验 PASS。未测：pending/6s/worker 注入、完整键盘全表、IME、复制带密码 profile 的 secret、SOCKS4 stale secret、OS keychain。
- **Terminal Styles / theme manager（theme-12；新 `view/theme_manager_dialog.rs` ~5.4k 行 + mod/state/terminal_frame/menu/shell）**：Tools→`终端样式...` 启用→`open_theme_manager`；960×680：左 372px 可滚动列表（名称、内置/自定义、当前默认徽标、前 4 角色+≤8 强调色色块、选中高亮）；右侧真实 RGBA 终端预览（RGBA→BGRA RenderImage 适配 500×150，背景 Host `theme_manager_preview_background`，缺/坏帧只显示说明不伪造文本）；默认名/内置/自定义计数/角色色+强调色 chips；按钮 应用为默认/编辑…/复制为自定义/删除…/关闭（按 selected_is_default/builtin/selection/pending 启用）；行点击→`select_theme_manager_row([i32])`。**编辑器 760×680**（2026-12-25 追加：顶部固定 `预览` 条显示 Host 500×150 实时预览帧，表单可滚动，见 §17.8）：名称 + 4 角色色 hex（foreground/background/cursor/selection→`update_theme_editor_role_color([role,hex])`）+ 16 ANSI hex（`update_theme_editor_ansi_color([index,hex])`）+ 草稿色块；footer **仅 `取消` + accent `保存`**（保存→`save_theme_editor`；Enter 在字段/保存按钮）；取消/×/Esc/遮罩→`close_theme_editor`；builtin 只读；Host 校验/worker/6s 超时 inline；不乐观。**“保存并应用”按钮已移除**（verifier-11 BUG-14-A：Host `save_theme_editor_with_appearance` 只保存主题+appearance defaults，并不切换全局默认主题；默认切换仅由管理器 `应用为默认`→`apply_theme_manager_selection`）。**空主题名（verifier-11 BUG-14-B）**：Host `save_theme_editor` 增加 `theme name must not be empty`（trim 后空拒绝、editor 留开、原主题不被覆盖）；`runtime::tests::theme` +1（33）。**删除确认** Host `theme_manager_remove_confirm_visible`：红色警告（名称/引用数/删除后引用改默认样式）+（历史：当时还有 Enter/Space 不确认的教学句，2026-12-24 晚已删）；仅红 `删除` 鼠标→`confirm_delete_color_theme`；取消/×/Esc/遮罩→`cancel_delete_color_theme`；内置不可删。优先级 **Auth > Known Hosts > Proxies > Theme Manager（delete confirm > editor > manager）> … > terminal**；overlay 在 Proxies/Known Hosts 上、Auth 下。
  - **verifier-11 结果（report-phase14.md，PASS-with-notes + 2 非阻断 BUG，均已修）**：manager/preview（740×114 RGBA 与背景一致）/选 Afterglow→应用→`color_scheme="afterglow"`/恢复 gTerm Default 回原字节/内置 Edit·Delete no-op/克隆→user 主题→取消不写盘→改名称+前景+背景+ANSI1 保存写盘/重开预填/无效 hex `#zzzzzz` 留开红字“保存样式失败：theme has invalid color values”/应用自定义后真实终端像素=编辑背景/泄漏测试无/删除确认 Enter-Space 不改、Esc·取消·遮罩取消、红删除删文件并回退 `yshell-default`/回归通过。**新观察/限制**：列表不自动滚到当前选中/默认行（初始打开默认 gTerm Default index 27 也在折叠下；克隆保存/应用用户行同样；右预览/默认名正确）；仅 Tools 入口（Settings→Appearance 管理入口 Phase 15 已接，见 §16.20）；仅名称/hex 文本编辑（无 color picker/rfd Browse）；编辑器打开时替代管理器卡；未知状态/错误 detail fallback 英文；同一 plain 失败文案重试可能等 6s。**lead 复测修复后编辑器**：footer 仅 `取消`/`保存`（截图 `shell-v2-terminal-styles-editor.png` 已重拍）；空名由 Host 校验（单元测试）。**verifier-11 定向复验 PASS（report-fixes-phase14.md）**。
  - **lead E2E（修复前构建）**：Tools→终端样式→28 内置/0 自定义/真实预览→复制→`themes/user-…toml`+编辑器→保存→user=1/rows=29→应用为默认→`color_scheme=user-…`→删除确认 Enter 截图不变→红删除→rows=28/user=0/default gTerm Default/`color_scheme="yshell-default"`。截图：[terminal-styles](../../crates/yshell-gpui/docs/shell-v2-terminal-styles.png)、[terminal-styles-editor](../../crates/yshell-gpui/docs/shell-v2-terminal-styles-editor.png)（修复后）、[terminal-styles-saved](../../crates/yshell-gpui/docs/shell-v2-terminal-styles-saved.png)、[terminal-styles-delete](../../crates/yshell-gpui/docs/shell-v2-terminal-styles-delete.png)。
- **验收**：Phase 11–13 verifier-10/11 PASS + 定向复验 PASS。**Phase 14 verifier-10（task-25：Proxies）报告 2 BUG（BUG-14-A Host 清引用不落盘、BUG-14-B 错误行裁切）→ 均由 lead/agent 修复；verifier-11（task-26：Terminal Styles）PASS-with-notes + 2 非阻断 BUG（保存并应用不应用默认→按钮移除；空主题名可保存→Host 校验）→修复**。`%TEMP%\verifier-10\report-phase14.md`、`%TEMP%\verifier-11\report-phase14.md`。**定向复验（task-27/28）PASS**：verifier-10 复测 Host 清引用落盘/重启/再移除 + 编辑器错误行可见；verifier-11 复测编辑器仅取消/保存 + Host 空名拒绝/不写盘 + 回归。无 commit。
### 16.20 Phase 15：Private Keys 管理器 + Settings→Appearance 管理终端样式入口（2026-12-20 06:45–09:00，lead + wire-13 + private-keys-15 + theme-12；verifier-10 核心 PASS-with-notes；verifier-11 最终复验 FAIL/未签收，BUG-15-C/D/E 源码已修随 Stage A 整包重建验收）

- **最终构建/测试**：GPUI `gterm-ui-gpui.exe` **2026-12-20 08:53:08 / 597,978,433 B / sha `A59AC2A5EEF1EDDC4249878F9A3D77CA191A0FF899ACFC1D0A05F194F279D15F`**；Host `gterm.exe` **2026-12-20 08:51:00 / 1,201,338,421 B / sha `EF20520B77C8B25C7CE08E8C003F5194BC7F3C5186BF257FC8F09FDF708B9D5C`**（新增 `toggle_private_keys_remember_import_passphrase` dispatch）；`gterm-mcp-daemon.exe` 08:51:00 / 1,201,132,926 B / sha `FDC612508DBAD50A3C54DACE13C338E0F56942973D79061834E112A1949E0ABF`。gpui **612 passed / 0 failed / 1 ignored**（private_keys_dialog **34**、settings_dialog **38**、proxies_dialog 34、theme_manager_dialog 28、auth_dialogs 72、host_keys_dialog 23 等；terminal_frame +2、shell +1）；wire **39 passed**（34 projection + 5 terminal；Phase 15 +3 tests/48 字段 + PrivateKeyRowData；Phase 16 Sync +1 test/6 字段）；gpui-host **15**；Host 定向 `runtime::tests::proxies` 5 / `runtime::tests::theme` 33 / `runtime::transfer` 9 / `runtime::sftp_ops` 3；fmt 3 crates clean；GPUI 31 条非阻断 dead-code/unused warning。截图 **78** 张 `shell-v2-*.png`（全部 1280×831；Phase 15 +6：private-keys、private-keys-generate、private-keys-result、private-keys-remove、settings-appearance-manage、settings-theme-manager）。
- **Wire（wire-13）**：48 个 Host 字段 1:1（`private_keys_*` 24、`keys_generate_*` 12、`keys_import_*` 4、`keys_export_*` 4、`keys_deploy_*` 4）+ `PrivateKeyRowData{id,label,algorithm,fingerprint,passphrase_stored,material_present,used_by,selected}`；`#[serde(default)]`；Host/wire 字段 diff 为 0；+3 tests（33 projection+5 terminal=38）；+62 wrong-type payload（总计 603）；`keys_import_tab` 0 file/1 paste；算法 options `["ED25519","RSA"]`；密钥/口令秘密字段 Host 投影恒空；无 lib 根 re-export；README 新节。
- **Private Keys manager（private-keys-15；新 `view/private_keys_dialog.rs` ~9.4k 行含 34 tests + mod/state/terminal_frame/menu/shell）**：Tools→`私钥...` 启用（**全部 Tools 管理器无禁用项**）→ `open_private_keys_manager`。960×680 管理器：`私钥` header+summary+×；真实行列表（label、algorithm、fingerprint、口令已存/未保存徽标、材料存在、used_by/未被引用、Host selected 高亮）；详情区（Host `details_text` fallback + `public_key_text` 等宽显示 + 复制公钥/已复制反馈、`test_result_text`、status kind/params 本地化、inline error）；口令管理行（只写掩码 input→`update_private_keys_passphrase_input([full])`、`passphrase_stored` 徽标、保存口令→`save_selected_private_key_passphrase`/忘记口令→`forget_selected_private_key_passphrase`，按 manage_enabled 启用；仅圆点、无 aria 明文、Debug 脱敏、选择变更/关闭清空）。工具栏：生成…/导入…/重命名…/测试/导出…/部署…/移除…/关闭；**Test/Export/Deploy/Remove** 使用真实 Host 两调用 `prepare_private_key_context_menu([selected_index])`→`*_from_menu`（同一 pending，先断言 selected index，重复 Test 处理中间 selected 投影）；**Rename** 为本地 prompt（预填当前 label；trim 空/同名禁用；仅提交时 `rename_selected_private_key([label])`，不乐观）。键盘 Tab/Shift+Tab/↑↓ 选择、Enter/Space 激活、Esc 关闭；所有键在 modal 内消费；IME/paste/scroll 门禁；优先级 **Auth > Known Hosts > Proxies > Theme Manager > Private Keys（Remove > Deploy > Export > Import > GenerateResult > Generate > local Rename > Manager）> Folder Editor > Session Editor > Find > Logging > SFTP 子对话框 > close-tabs > Settings > prompts > About > popup > QC > docks > terminal**；overlay 在 Theme Manager 之上、Auth 之下。
  - **生成表单 580×460**：算法 chips ED25519/RSA（`select_private_keys_generate_algorithm([i])`）；标签/注释/口令/确认（全量更新、口令/确认掩码只写）；错误 inline；生成→`generate_private_key_from_form`；pending 时“生成中…”禁用；**结果页 580×340**：标签/指纹/公钥等宽+复制、`finish_private_keys_generate_dialog`（完成）/close（丢弃? Host 语义：关闭对话框但密钥已生成）；生成约 3-4s，期间 pending 由结果投影/错误/6s 超时解决；不伪造成功。
  - **导入 620×580**：文件/粘贴 tabs（`select_private_keys_import_tab([i])`）；文件页 label/path/passphrase（全量更新、passphrase 掩码只写）、**记住口令**为真实可交互 chip（`toggle_private_keys_remember_import_passphrase([bool])`；Host dispatch 由 lead 补）；`private_keys_import_enabled` 控提交；粘贴页 masked 多行只写区（无 aria 明文、Enter 换行、Ctrl+V 规范化 CRLF/过滤控制字符、本地非空 gating）；错误 `keys_import_error_text` inline；导入→`import_private_key_from_dialog` / 取消→`close_private_keys_import_dialog`；成功清缓冲并关闭。
  - **导出 540×360**：公钥只读+复制；路径→`update_private_keys_export_path([text])`；`keys_export_error_text` inline；导出→`export_private_key_to_path`；取消→`close_private_keys_export_dialog`；pending/超时/错误；不乐观。
  - **部署确认 600×500**：key label、`private_keys_deploy_summary_text`、目标 chips（`select_private_key_deploy_target([i])`）、命令预览 `private_keys_deploy_command_text`、`keys_deploy_error_text`、`confirm_private_key_deploy`/`close_private_keys_deploy_dialog`；显示 Host status；无假 deployed 状态（Host 真连接/追加）。
  - **移除确认 520×250**：`private_keys_remove_warning_text` 红警告 + 红 `移除`；**Enter/Space/Tab/字符/Ctrl+V 永不确认**（只有 Esc 取消；仅红按钮鼠标 click→`confirm_private_key_remove`；pending 防重入、失败留卡+inline 错误）；取消/×/遮罩→`cancel_private_key_remove`；不乐观移除。
  - **Lead 发现并修的 BUG（最终构建含）**：初版 Private Keys 所有子对话框自动高度（`private_keys_dialog_shell` 仅 `.w(px)`，无 `.h`）→footer 按钮鼠标点击不命中（Enter 可生成，鼠标点生成/完成无效）。修复：全部显式高度（manager 960×680、rename 520×260、generate 580×460、result 580×340、import 620×580、export 540×360、deploy 600×500、remove 520×250），shell 加 `height` 参数 `.h(px(height))`，body `flex_1/min_h_0/overflow_y_scroll` 包裹、header/divider/footer `flex_none`、footer 最后子元素；remove 卡显式 520×250、body 可滚；structural test 验证所有高度常量与 footer last-child；module tests 33→34。
  - **Host dispatch 补齐（lead）**：`crates/yshell-app/src/host/dialog_dispatch.rs` 新增 `toggle_private_keys_remember_import_passphrase`（`arg_bool(args,0)`→runtime 方法）；重建 Host/mcp（见上）。原 `request_private_key_remove/deploy`、`open_private_keys_export_dialog` 等无直接 dispatch 的方法继续由 `prepare_private_key_context_menu`+`*_from_menu` 真实两调用覆盖。
  - **lead 真实 Host E2E（新构建）**：Tools→私钥→空管理器（0 keys/0 passphrase/0 referenced，按钮禁用）；生成…→填标签 `p15mouse`（127.0.0.1占位等不涉及）→鼠标点生成（881,633）→“生成中…”→结果页（公钥 `ssh-ed25519 AAAA…`、指纹 `SHA256:9XvoMgoLZz5MfvppT3vi+WybYDTpQo0jmy/RX3rWrxk`、标签 p15mouse；`config/keys/p15mouse.toml` 259B）；manager 行 p15mouse（未保存口令/材料存在/指纹/未被引用）；移除…→Host 红确认（`Removing \`p15mouse\` deletes its private key material and passphrase…`）→Enter 前后截图 sha 相同→红移除（851,531）→约 3-5s 后 rows=0/文件删除/status `private-key-removed`。结果页“完成”鼠标点击需 verifier 复核时序（lead 一次点击未在 1.5s 内观察到关闭，后由 Host probe 完成；可能生成/完成异步延迟）。无 stderr。截图：[`shell-v2-private-keys.png`](../../crates/yshell-gpui/docs/shell-v2-private-keys.png)、[`shell-v2-private-keys-generate.png`](../../crates/yshell-gpui/docs/shell-v2-private-keys-generate.png)、[`shell-v2-private-keys-result.png`](../../crates/yshell-gpui/docs/shell-v2-private-keys-result.png)、[`shell-v2-private-keys-remove.png`](../../crates/yshell-gpui/docs/shell-v2-private-keys-remove.png)。
  - **限制/未测**：无行右键菜单（工具栏/键盘同一 Host 两调用）；同一字节级失败投影重试可能等 6s；导入粘贴 masked 多行只写；复制公钥为本地 clipboard（来自投影文本）；部署确认可能耗时；Host 旧式 `save/keychain` 边界；导入记住口令真实生效、重命名/口令保存忘记/测试/完成鼠标/导出/部署等由 verifier-10/11 复测；无独立 OS 窗口。
- **Settings→Appearance `管理终端样式…`（theme-12；仅 settings_dialog.rs）**：Appearance tab 新增 `终端样式` 组（位于强调色与排版组之间，仅 Appearance 显示；正文说明“打开宿主的‘终端样式’管理器，预览、编辑并选择默认终端配色。此处的更改由宿主保存。”；按钮 id `settings-appearance-terminal-styles`）。点击/键盘（Tab 聚焦 focus-ring、Enter/Return/Space）→ `SettingsEdit::ManageTerminalStyles` → `HostUiCall { method:"open_theme_manager", args:[] }`（经既有 settings dispatch；不写 Settings 值、不缓存主题状态）；`save_pending` 时按钮禁用/不可聚焦；离开 Appearance/关闭/保存完成清焦点；其他 tabs 不显示。设置/Security/MCP 等既有行为不变；settings 测试 36→**38**（`appearance_terminal_styles_entry_is_only_on_appearance_and_opens_host_theme_manager` 覆盖 tab-only、payload、Tab/Enter/Space/Shift+Tab/Esc/pending）。**Shell 只读核对**：Theme Manager 键处理器在 Settings 之前、overlay 在 settings 之后绘制，故 Esc 只关主题管理器；lead 实测鼠标及 Tab+Enter 两条路径均：打开后主题管理器盖住 Settings 外观页、单次 Esc 回 Settings 外观（保留焦点环）、再 Esc/关闭才关 Settings。截图：[`shell-v2-settings-appearance-manage.png`](../../crates/yshell-gpui/docs/shell-v2-settings-appearance-manage.png)、[`shell-v2-settings-theme-manager.png`](../../crates/yshell-gpui/docs/shell-v2-settings-theme-manager.png)。

  - **verifier-10（task-32）结果：PASS-with-notes（核心通过；无阻断 BUG）**：入口/空态/行/详情/公钥；Rename 鼠标+Enter 成功（row/file id 保持）、空输入 no-op/Esc 取消；Test 真实结果 ~7.5s（`ssh-ed25519 · SHA256 · not encrypted · passphrase not-required`）；鼠标 Generate（ED25519 无口令）key 文件/结果投影/fp 正确；**Remove 完整复验**：520×250 确认卡、Enter/Space/Tab/字符/Ctrl+V 不确认、Esc 取消回管理器、重开确认卡与首次像素相同、鼠标红移除删文件/行；复制公钥剪贴板精确等于 80 字符公钥；Esc 关管理器→smoke2 Copy 真连接/终端 z+Enter 恰好一次/标签条中列；Settings Ctrl+, 开/关回归。**契约澄清**：Generate 空标签由 Host `private_key_label` 自动回退为 `key-<id>` 并成功（不是错误；文档据此记录）；未验口令管理/加密/Import/Export/Deploy/结果页完成/全表键盘。
  - **verifier-11 首轮（task-33）FAIL/INCOMPLETE；最终复验 FAIL/未签收（`report-phase15-final.md`，bug 如下，C/D/E 修复待 Stage A 整包重建验收）**：
    - **BUG-15-A（高，阻断）** 带口令 Generate 后 Host 无响应 >6min、CPU 持续攀升（结果页已出现/`keys/p15-gen-key.toml` 342B 已写，但所有 projection 超时；无 panic/stderr）。**根因**：`secret_value_exists` 用 `resolve_secret_value` 解密 AES-GCM 信封来判存在，而每个 projection 的 `private_key_entry_info` 对 material+passphrase 多次调用它；信封 KDF=PBKDF2-HMAC-SHA256 100k 次，debug 未优化下每次极慢，加密口令键多一次解密/每投影×多次 → Host 主线程忙到假死。**修复**：(1) 根 `Cargo.toml` dev/test profile 给 `pbkdf2`、`sha2`、`hmac`、`aes-gcm`、`ghash`（及早先 `bcrypt-pbkdf`/`blowfish`/`aes`/`ctr`/`rsa`）`opt-level=3`；(2) `runtime/auth.rs secret_value_exists` 改为仅查 keychain 原始非空记录、不解密（projection 无需解密）。Host 重建 **08:51:00 / 1,201,338,421 B / sha `EF20520B…B9D5C`**。lead 实测新 Host（`%TEMP%\p15crypto-test2` 新 config，经 probe）：加密 ED25519 Generate（p15enc/pass1234×2）**~1.1s**（旧 >6min），result=true、fp `SHA256:bG8W41…`、`keys/p15enc.toml` 299B、立即 dump 数百 ms 响应；无口令 Generate 仍正常。**RSA 加密 / 结果页完成鼠标 / 响应性由 verifier-11 最终复验**。
    - **BUG-15-B（可能，键盘竞态）** 键盘 Tab+Enter/Tab+Space 打开主题管理器后，在 ShellState 尚未见到 `theme_manager_visible` 的往返窗口按 Esc 会命中 Settings 的 Esc 关闭（表现为第一 Esc 看似无效、第二 Esc 关主题管理器；之后再 Tab+Space 无法重开）。**修复（theme-12，仅 settings_dialog.rs）**：ManageTerminalStyles 在 dispatch 前清 `appearance_styles_focus` 并 arm **600ms opening guard**；guard 期间 Settings 消费全部键（含 Esc）；Theme Manager 可见时清 focus/opening 且消费全部键；overlay 渲染时清 stale focus；关闭后 Tab 可重新聚焦按钮、Enter/Space 重开；600ms 超时后正常 Esc 可关 Settings；`settings_key_layer_guard` + focus/opening状态机测试；settings 37→**38**。lead 旧构建键盘复测单 Esc 曾成功一次；**最终构建由 verifier-11 按“等 overlay 可见→单 Esc→Settings 仍在→Tab+Space 重开”重放**；若 >600ms 仍竞态需 shell 侧在途确认。
    - **Export 语义纠正**：Host/UI 只导出**公钥**（`keys_export_public_key_text`，默认路径 `…<label>.pub`，UI 明示“仅导出所选托管私钥的公钥；私钥材料不会离开宿主”）；不导出私钥文件；之前任务/文档表述误作私钥导出，已更正。verifier 将按 public-key export 验证有效导出/无效路径/取消。
    - **Import 有效样本**：verifier 的 `ssh-keygen` 被系统策略拦截；lead 用临时 Rust `ssh-key` helper 生成 `%TEMP%\verifier-11\p15\work\{open_ed25519_enc_pass1234,open_ed25519_unencrypted}`（OpenSSH 格式）供有效文件/粘贴导入 + remember on/off → `passphrase_stored` 验证；记住口令 chip 交互切换本身已 PASS；remember 在关闭/重开后保留（Host sticky 偏好；lead 已改成功/关闭复位）；首轮未验证有效导入，最终复验结果见下条。
    - **其余未完成**：Export 有效/无效、Deploy（fixture 无 exec → 预期明确错误、无假成功）、终端 z+Enter/泄漏/其他 Tools/Settings 回归首轮待复验；最终复验结果见下条。
  - **verifier-11 最终复验（单验收者，`%TEMP%\verifier-11\report-phase15-final.md`，09:08；build GPUI 08:53:08/A59AC2A5…、Host 08:51:00/EF20520B…、mcp FDC61250…；单栈 f15 无 bridge loss，清理完成）**：**FAIL / NOT SIGNED OFF**。
    - **BUG-15-A**：ED25519 加密 Generate **PASS** — 填 `p15f-ed-enc`/pass1234 点击生成 → **1.11s** 出结果、fp `SHA256:/N7dYZ…`、`passphrase_stored=true`、keys 文件 304B 含 `passphrase_secret_ref`、鼠标 完成(886,574) 回管理器且 Host 全程响应。**RSA（BUG-15-C，高，阻断）失败**：选 RSA chip → `keys_generate_algorithm_index=1`；生成 poll 65s 返回错误 `Key generation failed: key generation failed: unknown algorithm`（不挂起），无 RSA 文件/row、错误对话框停留、Esc 仅关对话框；根因 `Algorithm::Rsa { hash: None }` 被 `PrivateKey::random` 拒绝。**lead 源码修复**：`runtime/auth.rs generate_private_key_material` → `Algorithm::Rsa { hash: Some(HashAlg::Sha256) }`；临时 helper 验证该算法可生成 RSA4096（release 1.3-2.4s，`ssh-rsa` 3357 chars）；待 Stage A 重建验证。
    - **BUG-15-D（高，阻断）**：Import remember **ON**（加密 `open_ed25519_enc_pass1234` → `p15f-import-rem`）PASS：导入关闭、row `passphrase_stored=true`、文件 362B 含 `passphrase_secret_ref`、summary 2/2；remember **OFF**（chip 点击后 Host flag=false 确认；`p15f-import-norem`）仍 `passphrase_stored=true`、summary 2→3 saved、文件 364B 含 `passphrase_secret_ref`。根因：`import_private_key_from_dialog` 新路径硬编码 `import_private_key(..., true)`；成功也未复位 remember。**lead 源码修复**：传 `self.private_keys_remember_import_passphrase`；成功与 `close_private_keys_import_dialog` 复位 false；待 Stage A 重建验证。**其余 Import PASS**：unencrypted 文件空白 label→Host fallback `p15-import-unencrypted`、无口令 ref、`passphrase_stored=false`；paste 无效 OpenSSH→inline 错误留窗/无 row；paste 有效 unencrypted（剪贴板，无明文打印）→导入 `p15-import-unencrypted 2` 且无口令 ref、关闭；粘贴页 masked/write-only 投影 `''`。Minor：paste tab 有效文本后 `private_keys_import_enabled` 仍 false 但点击 导入 可提交（本地 gating 观察，待 Stage A 复核）；remember 在 ON/关闭后 sticky 旧行为已由 lead 改复位。（旧 BUG-15-D 对应端口注释见报告）
    - **BUG-15-B PASS**：最终构建键盘 Tab→focus ring、Enter→theme_manager_visible 1.30s；等 overlay 可见（shots/23）→单 Esc→0.76s false；等 1.8s 后 shots/24 Settings Appearance 仍在且 focus ring 清空；Tab+Space 重开→单 Esc 关→shots/26 与 24 sha 相同；关闭(924,703)→Settings 关且终端仍连（out/49）。鼠标路径 click 管理终端样式…→overlay→单 Esc→Settings 保持→关闭 也 PASS（out/53-55）。未探 <600ms guard 窗口内 Esc（等待 overlay 再按，符合要求）。
    - **Export（仅公钥）PASS**：打开 ~1.13s、默认路径 `…\p15-import-unencrypted 2.pub`、公钥文本匹配 row；有效导出关闭、status `private-key-exported`/`Exported the public key to …`；104B 文件一行 `ssh-ed25519 …`、**不含 PRIVATE KEY**、匹配投影（`exported-public-key.pub`）；无效路径（追加 `\no_such_dir\x.pub`）→ inline `Export failed: 系统找不到指定的路径。 (os error 3)`、留窗、无文件、Esc 只关导出。未测复制按钮/×/遮罩/覆盖。
    - **Deploy**：确认 ~1.2s 打开、summary/command 预览正确（只公钥、umask/mkdir/grep/append 幂等）；**BUG-15-E（低显示）** target options 为 3 个完全相同 `gpui-test@127.0.0.1:57431:57431`（port 重复 + live 别名重复）。**lead 源码修复**：deploy target 标签改 `user@host_label`（host_label 已含 port），按标签去重保留首项；待 Stage A 重建验证。chip 切换 index=2 + status；点部署→1.15s 关确认，状态 `private-key-deploy-target-failed`，exact 错误 `Deploy failed on gpui-test@127.0.0.1:57431:57431: Authentication: native 'agent' authentication failed: … (server-auth-methods: password,publickey,agent)`；无假成功、rows 不变、错误在 status（`keys_deploy_error_text=''`，main status_kind 保持旧 export 值）；重开+Esc 仅取消确认。**Deploy 成功未验证**（鉴权先失败未到 exec；fixture 无 exec）。
    - **回归 PASS**：终端 smoke2 66×37 body 223 全程不被生成/导入（含粘贴私钥到 masked textarea）/导出/部署影响；QC 输入始终空、无泄漏；关管理器/浮层后 `z`+Enter 一次 → body 223→296、`unknown command: z` 恰一次、fixture 恰一条 command z（cols=66 rows=37）；Tools 快速开/关 theme_manager/proxies/host_keys/logging 均 true→false 且终端仍连；无 panic、logs 干净。单栈无 bridge loss（上一轮 bridge 丢失源自多发 E2E/清理冲突；现在单验收者+隔离副本）。
- **验收**：Phase 11–14 verifier-10/11 PASS + 定向复验 PASS。**Phase 15 verifier-10（task-32）PASS-with-notes**（%TEMP%\verifier-10\report-phase15.md）；**verifier-11（task-33）FAIL/INCOMPLETE**（%TEMP%\verifier-11\report-phase15.md：BUG-15-A/B 等，均已修）→ **单验收者 verifier-11 正在最终复验**（
eport-phase15-final.md，同一阶段验收不并行）。无 commit。

### 16.21 Phase 16 / Stage A：剩余交互功能整包（2026-12-20 09:15–10:40，lead + sftp-9 + sync-16 + sessions-16 + quick-16 + auth-browse-16 + edge-16；verifier-11 初轮 FAIL → 修复 → 终审 PASS-with-notes / 已签收（task-45））

- **构建/测试（冻结，验收快照 `%TEMP%\verifier-11\stage-a\bin\`）**：GPUI **12:11:17 / 604,321,418 B / sha `F7483CE6654678729B7D8D94C4A8692027A0D0499F12B9673461F7E90A46F308`**；Host **12:14:33 / 1,212,772,650 B / sha `3B1A4E950CA3E1F195EEA2E87194C40F030828FAD5D94BC8A058559FB9499804`**；mcp **12:14:33 / 1,212,558,963 B / sha `DD91B7BBCDBE42CEE1F8939BB0CCC6F60173B638BBD696A7AD00B6A2DD9F9BE2`**。GPUI **661 passed / 0 failed / 1 ignored**；wire **41**（36 projection + 5 terminal）；gpui-host 15；yshell-sftp 19 lib + 13 tree；yshell-config 78；Host 定向全绿（sftp_jobs 11、transfer 10、quick_commands 5+inline1、sessions_manager 10、sessions 13、auth RSA/remember 2、OS keychain 1）；Host 全量 lib **541 passed / 10 failed**（既有 HEAD 测试失配，见 status 2.1，不属于 Stage A 回归）。GPUI 36 条非阻断 warning；GPUI/wire fmt clean；主要 Host 文件 fmt clean（`cargo fmt -p ... --check` 仍余少量既有/历史格式，不阻断验收）。新选 13 张 Stage A 截图入 docs（`shell-v2-stage-a-*.png`，共 **91 张**，1280×831）。
- **Stage A 是整包验收单元**（`task-43`，报告 `report-stage-a.md`）：不再分切片验收。实现分工：sftp-9（SFTP 远端操作）、sync-16（Sync Input UI，wire-14 字段）、sessions-16（Sessions Manager/Connect All Host+wire+UI）、quick-16（Quick Commands Host/config/wire/UI）、auth-browse-16（Auth Remember 实机 + Icon Browse）、edge-16（真实 in-flight gate/8MiB/OS keychain/pending 检查），lead 负责 Host auth 修复、集成、构建冻结与文档。
- **SFTP 远端操作**：`sftp_panel.rs` 次级工具栏 新建文件夹/重命名/删除/编辑远端文件（宽/紧凑/窄图标布局；禁用带中文 aria reason）；Host 四字段 `set_sftp_operation_inputs([local_path, remote_target, secondary_target, permissions])` → `create_sftp_directory` / `rename_sftp_path` / `delete_sftp_selected`（单文件）或 `delete_sftp_selection`（目录/多选递归批） / `start_sftp_remote_edit`；远端编辑条 loading/active（Host 路径/loading_text）→ `save_sftp_remote_edit` / `cancel_sftp_remote_edit`（pending/8s）；新建/重命名本地 prompt（输入/校验/Enter/Esc/Ctrl+V、空/空白拒绝、长度 255、重命名空初始+显示目标）；**红色删除确认**警告+路径列表（多选可滚）、Enter/Space/Tab/Esc/可打印键全部不确认，仅鼠标按钮；`delete_selection_still_matches` 防选择变化；冲突对话框 ×/Esc/遮罩→`cancel_sftp_conflict`（overwrite/rename/skip 仍），pending 防重复；`sftp_subdialog_visible`/键盘/IME/scroll 门禁；sftp_panel 27 tests（+10）。
- **Sync Input 完整 UI**：wire-14 +6 字段（`input_sync_source_name_text`/`notice_kind`/`notice_param`、`terminal_sync_all/visible/stop_enabled`；Host vs wire 9=9；+1 projection test，wrong-type 612）。sync-16：新 `sync_input.rs`（view 映射 9 字段+leaves sync_member/eligible；chip/banner/tab badge/notice/actions/gates，8 tests）；`shell.rs` 40px banner（tab strip 与 workspace 之间；workspace probe 下移）、可点击 SYNC status chip（停止/清除残留 notice、暂停样式）、tab 18px sync badge（`sync_role_text`）、1 integration test；`menu.rs` Session 顶菜单 + 终端右键：Sync Input for This Session(checked/enabled by terminal_sync_*)/Pause/Resume/Stop（`start_input_sync_mode([toggle|pause|resume])`、`stop_input_sync_command([])`），tab 右键 Sync Input for This Tab（`toggle_tab_receives_key_input([tab_id])`）gated by tab_menu_receive_key_input_* + reason hint；2 tests；`i18n.rs` ~26 zh 键；`state.rs`/`terminal_frame.rs` 映射 + test；非模态、无新增文本/IME 路径/快捷键，popup 键盘跳过禁用 sync 行；全 GPUI tests 含 sync 52 相关通过。边界：split leaves 已映射/测试但未逐叶渲染 sync banner；tab 右键若在 prepare 回复前打开可能用旧 flags（既有 GPUI 模式）。
- **Sessions Manager + Connect All + 搜索**：sessions-16。Host 新 `runtime/sessions_manager.rs`：`connect_all_saved_sessions()`（当前 saved-session 搜索范围；空搜索=全部）、`connect_saved_folder_sessions([folder_id])`、`SavedSessionStatusRow`、`saved_session_status_rows`、`connect_all_summary_text`、`connect_all_sequence`；批量逐个 `open_saved_session_in_new_tab`（正常连接作业/worker/host-key/password pipeline），已绑定 tab 跳过（含 failed/disconnected）、不重复开；逐会话真实失败统计（交互密码/host-key→失败并清半建 prompt、立即 Failed、worker unavailable 等），不中止整批、不假成功；summary 例如 `Connect All (all saved sessions): 1 started, 0 already open, 2 failed of 3 saved session(s). Failed: …`；dispatch `connect_all_saved_sessions`/`connect_saved_folder_sessions`。wire 新 `saved_session_count`/`saved_session_status_rows`/`connect_all_summary_text`/`connect_all_sequence`+`SavedSessionStatusRow`（serde default；contract test；36 projection）。GPUI 新 `view/sessions_manager.rs`（960×680 modal：header+saved count、搜索框 caret/clear/Refresh/Expand all/Collapse all/New Session/New Folder、树行真实状态点+标签（空闲/连接中/已连接/失败/需要认证/已断开）+错误行、空态/无匹配、Host summary、Close/Connect/Connect All；键盘 Tab/↑↓/Enter/Esc/×/scrim、搜索输入 echo guard、全部键消费、门禁/根键/滚轮纳入；Connect All pending 由 sequence/summary/status 解除、6s 超时诚实提示；16 tests）；菜单 File→Sessions…、Session→Sessions Manager…、Session→Connect All（enabled 仅当有可见 session rows，否则 disabled+hint）、folder 右键 Connect All；i18n EXTRA；Host 定向 6 + runtime::sessions 13。边界：不重复 Slint 窗口的 Edit/Duplicate/Delete/SFTP 按钮；Host summary/失败原因英文；真实夹具批量 E2E 待验收；`connect_all` `started` 为提交时计数，最终状态看 live rows/status。
- **Quick Commands 真实内容**：quick-16。config `QuickCommandProfile{id,label,command}` `[[quick_commands]]`（空省略；load sanitize 去空/多行/超长、修 id；label≤80、command≤4096 单行）；Host 新 `runtime/quick_commands.rs`（editor/delete 状态；`open_quick_command_editor`/`edit_quick_command`/`update_quick_command_editor_field([field,value])`/`quick_command_editor_cancel`/`save_quick_command([id,label,command])`/`quick_command_request_delete`/`quick_command_cancel_delete`/`quick_command_confirm_delete`/`move_quick_command([id,delta])`/`run_quick_command([id])`；保存失败回滚+error；`run` 仅 connected focused terminal 经既有 `send_active_terminal_input` 发送 `command+"\n"`，否则 status no-active/not-connected；成功 `quick-command-sent`；绝不伪造）；dispatch 10 方法；Host/wire 11 字段+`QuickCommandRow`；GPUI 新 `view/quick_commands.rs`（右侧下 Quick Commands panel 真实行/计数/空态/不可运行 footer；Add/Edit inline 表单 click/Tab/输入/backspace/Ctrl+V/Enter save/Esc cancel/内联错误；红删除确认 Enter/Space 永不确认仅鼠标、Esc cancel；Run/Edit/Delete/↑↓ 真实 HostUiCall；echo-guarded drafts；全部键消费并纳入 keyboard/IME/scroll 门禁；8 tests）；Host 6+inline test + config 78；限制：无菜单新入口（用面板按钮/既有 tool stripe 切换可见性）、单行字段（长文本视觉截断）、无分组/复制/拖拽/剪贴板；旧文档中的 compose/broadcast/Send Key Input To 未做；持久化失败回滚未故障注入；E2E 待验收。
- **Auth 实机 + Remember + Icon Browse**：auth-browse-16。新 dispatch `toggle_auth_prompt_remember_password([checked])`；`auth_dialogs.rs` Remember 行改为真实可交互（click/Space/Enter→exact bool→Host 投影 flag；focus/Tab、密码字段点击清焦点；hint“连接时保存。”；测试修/加，无 optimistic）。**实机证据（旧 08:51 Host + 09:38 GPUI，真实 Go fixture ports 61831-34）**：password-only 错密码→AuthPrompt（仅 Password/problem 文案）→Remember true→提交→连接→断开重开无 prompt；mixed 3 方法 chooser 切换+Remember→重开无 prompt；key-only 保存 RSA `gpui_e2e_access`→无 prompt 连接（fixture `auth_ok ssh-rsa`）；keyboard-interactive-only 2 真实 rounds×2 prompts：`submit_password hunter2` → `SingleSecretPrompter` 回复→`auth_ok keyboard-interactive rounds=2` 连接；**边界**：live per-round interactive keyboard-interactive prompts **未接**（`begin_keyboard_round` 仅测试、`challenge_prompts=[]`、`keyboard_submit_enabled=false`，需要 prompter 桥 connect worker↔Host/SessionWorker IPC，本轮判断过大不做，不伪造）；`set_auth_prompt_key_path` dispatch 仍缺。Remember 会写真实 OS keychain（`local://yshell/...`），测试用 fresh secret key 或仅删除自己的 test entries。**Icon Browse**：`session_editor.rs` 新 `icon_picker` 模块用 Win32 `GetOpenFileNameW`（GPUI `Cargo.toml` windows-sys 0.61 target features `Win32_Foundation`+`Win32_UI_Controls_Dialogs`，offline 已缓存）；Browse 仅 custom icon index 3 且 !pending/!in_flight 启用；点击 `cx.spawn_in`→`background_executor().spawn(icon_picker::pick)`→foreground `update_in`→填本地 `icon_custom`/focus IconCustom→既有 Host `update_editor_icon_custom(path)`（Save 持久化）；取消/关闭不改路径。初版同步调对话框导致 GPUI panic（RefCell borrowed in window.rs）→异步修复；实机：picked `…\fx\icons\picked.png`→对话框关闭→Host `editor_icon_custom_text` 路径→Save `saved sessions/icon-browse-e2e.toml` `icon = '…picked.png'`；取消不改路径；dialog 顶层无 owner，后台线程阻塞不影响 GPUI；启动器/测试无 panic。
- **真实 in-flight 传输 / 稳健性**：edge-16。新 `yshell-sftp/src/transfer_gate.rs`（Condvar gate pause/resume/cancel、`checkpoint()`、thread-local active gate、byte sink）；`real.rs` 64KiB chunk 前后 checkpoint + progress，`tree.rs` per-file TransferCancelled 标记 cancelled+清理 partial、不记账 failure；`sftp_jobs.rs` job 携带 gate，`SftpJobHandle` pause/resume/cancel+wake+forget；worker 在/不在 limiter slot 都查 gate（paused queued 不取号直到 resume）；单文件 Progress（上传已知 total→%，下载 total=-1→bytes text 增长）；单文件+RemoteCopyFile cancel 清理目标并返回 Cancelled；`runtime/transfer.rs` pause/resume/pause_all/resume_all/cancel 到 worker gates，remove active row 先 cancel 再 forget（修复 orphan）。**真实 Host E2E 21/21（throttled fixture 2MiB/s，8MiB）**：上传 pause at 25%→paused 28%，remote 2,359,296B 与 % 4×350ms 冻结→resume→100% SHA 一致；下载 pause（local 630,000B 冻结）→resume→8,388,608B SHA 一致；cancel 中飞（5%→7% 后不再增，partial remote 删除）；两并发 active bulk pause/resume 冻结/完成 SHA 一致；真实 Ask conflict cancel（close、row failed、原 remote SHA 不变、`sftp-conflict-canceled`）；server log 同一 `sftp_open write=true` 跨 pause/resume。OS keychain 真条目测试（unique service，`gterm-enc:v1` envelope 不存明文、fresh OsKeychain 可读、resolve 解密、duplicate 第二 ref/entry、cleanup→NotFound）；`pending` GPUI 73 passed；边界：pause/cancel 在 64KiB chunk/tree-item 边界，不中断 connect/handshake/scan/mkdir/stat/rename/delete；paused job 保持线程；tree 进度 item 边界；RemoteMove/Delete 无 pause；cancel 后迟到 Failed 的稀有竞态；16 worker 池 >16 同时 paused 可能占满；已完成 tree items 不回滚、overwrite 截断不可恢复；既有 `secret-*.yshell` 条目保留。
- **Phase 15 BUG-15-C/D/E 修复（lead；纳入本构建）**：(C) RSA 生成 `unknown algorithm` 根因双因：`Algorithm::Rsa{hash:None}` 被拒 + workspace `ssh-key` 缺 `"rsa"` feature；修为 `Rsa{hash:Some(HashAlg::Sha256)}` + root `Cargo.toml` ssh-key features 加 `rsa`；Host 单元 `generate_rsa_with_passphrase_produces_a_usable_managed_key` 通过（TLS? no—RSA4096+口令，优化后 10.53s；旧 52s 因 num-bigint-dig 未优化，root dev profile 追加 num-bigint-dig/num-integer/num-iter/num-traits/rand/rand_chacha/rand_core opt-level=3）。(D) `import_private_key_from_dialog` 使用 `self.private_keys_remember_import_passphrase`；成功及关闭对话框复位 false；单元 `import_dialog_honours_remember_flag_and_resets_it` 通过（off→无 ref/false；on→true/复位）。(E) 部署目标标签 `user@host_label`（host_label 已含 port），按标签 dedupe；删掉重复端口/重复 live 别名项。经 Stage A 终审 PASS：RSA enc 7.45s / plain 5.39s real OS keychain（分块）；remember OFF/ON 正确；deploy chips+summary 一致。
- **验收**：Stage A 由唯一验收者 verifier-11 首轮（`task-43`，报告 `report-stage-a.md`）FAIL → 修复 → 终审 `task-45` / `report-stage-a-final.md` **PASS-with-notes / 已签收**。**Stage B 已实现；task-54 首轮 FAIL（仅 BUG-B4-1），修复快照已由 task-55 定向复验 PASS（§16.23）**。无 commit。

### 16.22 Stage A 终审（verifier-11 task-45；`report-stage-a-final.md`；PASS-with-notes / 已签收）

- **结论**：首轮 4 findings 均在新冻结快照（GPUI 12:11:17/604,321,418/`F7483CE6…`；Host 12:14:33/1,212,772,650/`3B1A4E95…`；mcp 12:14:33/1,212,558,963/`DD91B7BB…`）实测修复，回归通过；**PASS-with-notes，已签收**（单 stack fa1→fa2；25 shots/80 out；清理完成；无新 FAIL/BUG；notes：A1/A3/D1/A2 关闭；N1 auth prompt vs summary 0 needs-authentication 类别观察；历史 Phase15 行 wire39）。
- **A1**：RSA 4096 带口令 7.45s、无口令 5.39s 真 OS keychain 生成/结果页/完成/重载/测试/删除全部 PASS；cmdkey 的 base manifest+chunks 真实存在；ED 加密 1.12s；3 keys fresh reload 与逐个删除清空通过。
- **A3**：连续两次保存 141B/161B 均 ~1.15s、status `sftp-remote-edit-saved` 且 `(sftp-transfer-3)`→`(sftp-transfer-4)`、footer 取消可用；无需 hide/reopen；直接取消编辑清 temp、远端保留。
- **D1**：全量 Connect All settled `4 connected, 2 failed of 6` + failed names/reasons；folder `2 connected,1 failed of 3`；无 already open/0 failed；rows/summary 一致；N1 非阻断。
- **A2**：chips `57431/57501/57599`；每次 chip 选择 summary/status 同步且无重复端口；command 仅公钥；Esc 仅取消确认。
- **回归**：ED 加密、Settings keyboard/mouse Esc layering、z+Enter 一次、无泄漏/panic、清理。
- **截图**：docs `crates/yshell-gpui/docs/` 新增 13 张 `shell-v2-stage-a-*.png`（总数 **91**，全部 1280×831，README 引用 91/91）；完整 verifier 证据仍在 `%TEMP%\verifier-11\stage-a-final` / `stage-a`。**Stage A 完成（PASS-with-notes/签收）；Stage B 已实现、终审 PASS-with-notes / 已签收（task-55；BUG-B4-1 修复后两次冷重启实测 PASS）（§16.23，task-54）；Stage C 终审 PASS-with-notes / 已签收（verifier-11，report-stage-c.md）（§16.24）。**

### 16.23 Phase 17 / Stage B：窗口/布局/平台整包（2026-12-20 21:00–22:50，lead + split-17 + desktop-17 + drag-17 + font-17 + i18n-17 + a11y-17；verifier-11 终审 PASS-with-notes / 已签收（task-55；首轮仅 BUG-B4-1，修复后两次冷重启实测 PASS））

- **构建/测试（冻结，快照 `%TEMP%\verifier-11\stage-b-final\bin\`）**：GPUI **22:39:38 / 621,445,639 B / sha `B1B85717D9553361C5990ABFDB3A441165D32AE50B7A4C20257F2DDE009F19C6`**；Host **23:45:59 / 1,212,854,287 B / sha `50580BB53BEBC95D326925A5407BEFA5106911281041CEF86D3F38BFE2286DB4`**；mcp **23:45:59 / 1,212,640,600 B / sha `A6D3B327926AA97E387AA5A5AE2B39B5133C606B8A3357A5BDF24C835FC2A3E1`**。GPUI **730 passed/0 failed/1 ignored**；wire **45**（40 projection+5 terminal）；gpui-host **15**；Host full lib **548 passed/10 failed**（同既有 HEAD 基线）；Host 相关定向全绿（theme 34/settings 9/language 10 等）；yshell-secret 17/yshell-sftp 19+13 未变；fmt GPUI/wire/Host clean；GPUI **50** 条非阻断 warning。截图 **109 张**（106×1280×831 + 3×980×751 原生 Settings；Stage B 选入 18 张）。**Stage B 终审 PASS-with-notes / 已签收（task-55；首轮仅 BUG-B4-1，修复后两次冷重启实测 PASS）。**
- **B1 分屏**：见 status §2.2；wire + tabs/splitters；`split_workspace.rs` + shell 真实两叶渲染、每叶 tab strip/主副终端帧/焦点/比例拖拽/Close Pane/Move to Pane/菜单；desktop-17 提供 secondary snapshot/pump/secondary painter/viewport sync；`SetSplitRatio` 映射。边界：>2 叶共用副快照；sync banner 不逐叶；SFTP 叶 honest notice；splitter drag 无 Esc/无本地 ghost；无 tab drag-to-split。
- **B2 桌面窗口**：见 status §2.2；多窗口 registry + `host_worker` per-window projection/snapshot/secondary + 原生 close hook + WindowOpened/allocate/move/forget/close decision；`window_manager.rs` 关闭/退出确认；`tool_window.rs` 原生 titlebar Settings 独立单实例窗；File New Window + tab Move to New Window/Main Window；真实 E2E 由 desktop-17 完成（22:11 最终/21:57 同功能：多窗口、per-window tabs、迁移回主/自动关空窗、真实连接仅所属窗、非末窗/末窗关闭确认、Settings 独立窗/native X/单实例、无 panic）。边界：仅 Settings 独立 OS 工具窗；Logging/Find/managers in-shell；无 dont-ask-again；Ctrl+Q 立即退出；Settings Save-to-close 未 E2E；second launch OpenWindow 仅单测；混合 DPI 未测。
- **B3 D40（用户修正 task-53）**：**仅 28×28 显隐按钮可拖；PANE 标题/边缘不可拖；目标 28×28 同尺寸蓝色描边框（含空槽占位）；无 Host 大蓝框/位置比例规则**；drop→`panel_action move-<slot>`；覆盖全部槽目标/空 LeftBottom 占位、Esc、点击 toggle、重启持久化（drag-17 t53 真实 E2E）；测试 730/0/1。边界：仅按钮拖动；无 width resize UI；wire layout 字段保留不消费；仅实测 LeftBottom 空槽/拖 Sessions。
- **B4 字体/缩放/Reduce motion**：font-17；font chips Consolas/DejaVu、字号 16→18、保存后 recapture 已开终端、持久化、Reduce motion Host/wire 新字段 + toggle + Settings 140ms 淡入受控；Host theme/settings 窄改必要；边界 zoom=终端字号、无自定义字体 browse、Backup 只读、无 owner E2E。
- **B5 i18n**：i18n-17；language.rs、i18n live zh/en、Settings General language segmented、48 status kinds 本地化、Host tests+wire；边界：动态中文残留 transfers/find/logging、未知 Host 英文、system 实机仅 zh-CN、非 Windows fallback zh-CN。
- **B6 a11y**：a11y-17；native tooltip 400ms、Alt+F/E/S/V/T/H + 字母 chips、Ctrl+Tab/Ctrl+Shift+Tab、AccessKit 已内置并强化 roles/labels；边界：UIA 未交互验证、无 aria-disabled、长菜单字母有限、无 Tab 遍历、Alt 按放后不 arm、F10 未绑。
- **验收**：task-54 首轮 FAIL（仅 BUG-B4-1）→ Host 修复 → task-55 终审 **PASS-with-notes / 已签收**（`report-stage-b-final.md`）；BUG-B4-1 两次冷重启实测关闭（首开即 Consolas/18+reduce ON，立即 Save 不覆盖，终端 cols94/rows32）；证据 `%TEMP%\verifier-11\stage-b-final`（主窗 1280×831 + 原生 Settings 980×751）与 `stage-b`（65 shots）；docs 总 109 张（106×1280×831 + 3×980×751），Stage B 18 张已选入。Stage C 终审 PASS-with-notes / 已签收（verifier-11，report-stage-c.md）（§16.24）。

### 16.24 Phase 18 / Stage C：发布接入与最终总验收（2026-12-21，lead + release-stagec；verifier-11 终审 **PASS-with-notes / 已签收**，`report-stage-c.md`）

- **实现（冻结）**：根 `Cargo.toml` 的 16 members/default-members 加入 `yshell-gpui`、`yshell-gpui-host`、`yshell-gpui-wire`；三个嵌套 `[workspace]` 移除；根 `[patch.crates-io]` 指向 `crates/yshell-gpui/vendor/{gpui,gpui-macros}`；根 `Cargo.lock` 统一离线生成（含 gpui 0.3.0 path packages）；vendor `gpui/Cargo.toml` 将 `icu_segmenter` 要求放宽为 2.2.0 与 Slint ICU 2.2 共存（LineSegmenter API 不变）。`crates/yshell-app/src/host/{ensure.rs,service.rs,roles.rs}`：候选 GPUI primary（仅 sibling 存在）→ Slint fallback（旧 role_exe 规则）；两者 `--config-dir <dir> --attach`；GPUI 缺失/spawn 失败/附着前退出→Slint；所有候选失败才 startup failure；已附着退出仍关 Host；`--host` headless；`YSHELL_TEST_INPROCESS_HOST` 调试保留 Slint。5 个 host::ensure 新单测通过。
- **发布**：`xtask/src/dist.rs` ROLE_BINARY_NAMES 4 + gterm = **5 exe**（gterm-ui-gpui primary + gterm-ui fallback + worker + mcp）；dist 构建 `-p yshell-app -p yshell-gpui`；`--version` smoke 跳过无 metadata CLI 的 gterm-ui-gpui，其余 4 个仍 smoke；Windows WXS 新增 GTermUiGpuiExecutable；Linux spec/deb assets、macOS staging、PORTABLE.txt 均含两个 Shell；xtask 25 tests 通过。`cargo xtask dist --formats portable` 本地发布结果在收尾更新（见 status §2.3）。
- **lint/质量**：`yshell-gpui` `unsafe_code=deny`（两处已文档化 Win32 FFI 局部 allow）+ `dead_code=allow` + 21 个命名 clippy 风格 allow（无 allow(warnings)）；wire/host 少量 clippy 风格修复；GPUI/wire/host `clippy --all-targets --all-features -- -D warnings` 通过。无新行为测试改动；GPUI 730/0/1、wire 45、gpui-host 15。
- **当前冻结 debug 快照（`%TEMP%\verifier-11\stage-c\bin\`，官方文件名）**：GPUI **2026-12-21 01:37:47 / 614,157,221 B / `6F7098D08A83299D8535F860966ADC4BB484311C286AA0319523744C9D493488`**；Host **00:50:33 / 1,212,858,952 B / `8BC91C6C5C1178E4E21DB96E651C4EF7C36C6681FD05EFA746DFCC722F941736`**；mcp **00:50:33 / 1,212,646,801 / `718D0D24…`**；Slint 回退未改 21:38:42 / `76BE4A0A…`；worker 未改 `F0050C75…`。测试：GPUI 730/0/1、wire 45（40+5）、gpui-host 15（5+8+1 doctest）、xtask 25、host::ensure 5、Host full 553/10（10 项既有 HEAD 失败：editor login_keys/login_script、local_pane selection、mcp last-tab、sftp lifecycle、tabs×5+quick_connect）；`cargo metadata --offline --no-deps --locked` 16 members。
- **验收（verifier-11，`report-stage-c.md`，PASS-with-notes / SIGNED OFF；54 shots/106 out/45 logs）**：默认 `gterm` 无 `--host` 真实 spawn `gterm-ui-gpui.exe` primary（Host 子进程/attach、真实 SSH connected cols94/rows32、z+Enter 恰一次）；缺失 GPUI sibling → `gterm-ui.exe` 回退可用；delayed-exit fake GPUI → 附着前退出回退 Slint；`--host` headless；Settings 首开 Consolas/18+reduce ON、立即 Save 不覆盖 config、单实例/重开/reduce/Esc；D40 蓝框 28×28 无大框、split 比例/Close Pane、第二窗口/退出确认回归通过（完整矩阵在初冻结 019ADAF6；最终 6F/BE92 复测变更相关 About/launch/connect/input/quit）。portable zip 01:40:24 / 35,291,644 B / `515D376B…` 解包默认启动 embedded release GPUI `BE92A533…` + About 正确 + 退出无 orphan；docs audit 19 files / 0 corrupt / 269 links / 115 shots / 0 missing/unreferenced。**BUG-C1（LOW）About 文案 stale → 修 `view/shell.rs` 并同步本文件 §5，最终 debug/release About 复测关闭；无其他未关闭产品 BUG。**
- **截图**：Stage C 选入 6 张 1280×831 `shell-v2-stage-c-*`（primary-default / input-once / d40-mid-28 / split-down / second-window / quit-confirm）；docs 当前 **115 张**（112×1280×831 + 3×980×751 native Settings）。Stage C 证据 `%TEMP%\verifier-11\stage-c\` 含 fallback Slint 1440×892（未入 table 计数）。
- **D48**：用户“继续完成 GPUI 迁移”授权 Stage C 默认切换：GPUI `gterm-ui-gpui` 为默认发布 Shell，Slint `gterm-ui` 保留自动回退并随包；`--host` 仍 headless。若未来恢复 Slint 默认需改候选顺序、重新构建验收并记录。



### 16.24 Phase 19 / Stage D：发布后剩余缺口整包（2026-12-21 11:00–12:42；lead + desktop-18 + auth-19 + i18n-19 + a11y-19 + theme-19 + parity-19 + tests-19；verifier-11 **产品终审 PASS-with-notes**（task-64，`report-stage-d.md`，无产品 BUG；docs 修复后 docs-only 终审 PASS-with-notes / 已签收（task-66））

- **构建/测试（实现冻结，快照 `%TEMP%\verifier-11\stage-d\bin\`）；产品终审 PASS-with-notes（docs 修复后 docs-only 终审 PASS-with-notes / 已签收（task-66））**：GPUI **12:40:57 / 619,617,963 B / sha `C8A22A4EB89DC44E8A53571F12F71EE6FBAD51FA91A2ED248495C4D8093D0519`**；Host **12:42:04 / 1,214,732,732 B / sha `63B111427BBE5B502590585FC1D6E68EC98DD8E716D72FBD535CAA8E7D03E090`**；mcp **12:42:04 / 1,214,514,949 B / sha `D8646F698CAB560B0146F19661AC5E58CD822FD3D8F200A47971C854CF1A86C4`**；Slint fallback **12:09:53 / 1,214,504,267 / `FFF2A66C…`**。GPUI **774 passed/0 failed/1 ignored**；wire **45**（40+5）；gpui-host 15；Host full lib **574 passed / 0 failed / 0 ignored（GREEN；原 553/10 为 stale test-only 修复）**；yshell-secret 17；yshell-sftp 19+13；`cargo xtask check`（fmt --all --check + clippy workspace all-targets/all-features --locked -D warnings）**PASSED**；fmt clean。`cargo xtask test`（workspace --all-features --locked offline）**PASS**（Host lib 574/0、status_kind_templates 3/0、ui_token_discipline 3/0、doc-tests；lead 补 Slint 14 个缺失 status 分支 + 15 个 AI-glow Theme token）。截图 **132 张（**121×1280×831** + **3 张 980×751 native Settings** + **8 张 varied native Stage D**：Known Hosts 980×771、Logging 760×711、Find 720×651、Sessions Manager/Terminal Styles/Session Delete Confirm 3×1040×791、Session Editor 800×751、Auth 760×671；Stage D 新选 17 张=9 主窗+8 原生）**；Stage D 新选 17 张见 §16.24/crates README §19.4。
- **S1 原生工具窗/窗口平台（desktop-18）**：ToolWindowKind **11**（Settings/Logging/Find/Sessions Manager/Known Hosts/Proxies/Terminal Styles/Private Keys/Session Editor/Folder Editor/Auth）；全部原生 D47 titlebar、单实例；Host-projected 8 自动开/关（关窗等 projection 权威隐藏；Session Editor dirty-discard 保留；Auth 动态 close 顺序）；Find/Sessions loca路由 binary handler；Settings 保留 open_settings_appearance；主窗 hosted 时无重复 overlay/key、仍可用。真实 E2E：Known Hosts/Proxies/Terminal Styles/Private Keys/Sessions Manager/Find/Settings/Session Editor dirty Esc→discard/Auth password+multi-method/Logging；窗口关闭 `不再询问` checkbox→关闭→`config.confirm_close_session=false`、其它窗保留；Ctrl+Q 每窗口 `App::intercept_keystrokes` 仅拦 modal/prompt（tool windows 计；Settings 内不退出、main 正常退出、QC/dock 不阻）；second-launch worker OpenWindow 16/16 tests（独立进程未复跑）。边界：仍 in-shell=Quick Connect/About/简单 prompts/close-tabs 确认/window close+quit 确认/Quick Commands add-edit-delete/SFTP 局部 prompts/docks；Folder Editor 与 ThemeManager-from-Settings 未实机；mixed-DPI/第二屏；tool windows 无平台 IME handler。
- **S2 Auth（auth-19）**：live 多轮 keyboard-interactive bridge（yshell-ssh prompter、connect_jobs relay/prompter、session_ipc KeyboardChallenge/Answer+Connect{interactive_keyboard}、runtime PendingAuthPrompt/live round/submit/cancel/watchdog）；Host-only live 2 轮（wrong W5→AuthPrompt→round1→round2→connected；fixture kbd_round 1/2+auth_ok rounds=2+pty_req/shell_ready）与 cancel PASS；GPUI typed rounds 被 fixture 接受（round1/2+auth_ok）但旧 30s libssh2 timeout 于 51s gap 断连→OtherMethodRequired；**source 修复** set_timeout(0) during interactive auth + clear last_problem 已入 Stage D build；**task-64 实测 GPUI fast typed rounds connected + slow 43.6s gap 仍 connected（旧 OtherMethodRequired 未出现），PASS**；key-path Browse 真 Win32 picker→full path/submit enabled→Cancel keeps path→key-only connected，PASS（此前失败为 harness 错窗/坐标）。in-process prompter 单测；out-of-process live Host-only PASS。
- **S3 本地化（i18n-19）**：en-US 残余动态中文清除 transfers/find/logging/SFTP/Host Keys/Private Keys/Proxies；status templates 48→107 kinds+param；tests GPUI 774；边界：unknown/raw Host detail 英文；settings MCP validation/commit/appearance-SFTP + theme delete-confirm/fallback/role-color aria 硬编码中文未修（记录）。
- **S4 a11y（a11y-19）**：F6/Shift+F6 roving 环 menu titles→tabs/NewTab→stripes→dock→terminal；Tab/arrows/Home/End/Enter/Space/Esc 真激活；F10 toggle、Alt tap-release arm、plain access letter 菜单、Alt+letter chord 不 arm；tooltip 尾部；AccessKit ids；**vendor GPUI aria_disabled**→popup rows 真 UIA IsEnabled=false；UIA live `%TEMP%\a11y-19\REPORT-a11y-19.md`（roles、disabled Edit/View rows、F10/Alt tap、F6 ring、Enter stripe opens SFTP、UIA TogglePattern、Settings）；边界：plain Tab/IME terminal 不变（F6 入环）；环不含 status chips/面板行/split per-leaf strips/dialogs/popups；UIA ExpandCollapse 不开 popup；aria_disabled 仅 popup rows；live en-US only。
- **S5 主题/字体（theme-19）**：Theme Manager auto-scroll selected/default（open/selection/clone save/apply/delete/reopen）；role+ANSI chips→Win32 ChooseColorW 后台 executor→现有 Host draft actions/cancel no-op；主+Backup 字体原生 `.ttf/.otf` Browse/Clear→现有 Host draft；长 custom chip 只显文件名截断；Backup 可编辑。Host theme 37/0（含 custom+backup 持久/已开终端 PrimaryFont::File+fallback）；GPUI 9 tests；E2E `%TEMP%\theme19-s5-e2e` autoscroll/ChooseColorW `#12abff` 持久+ANSI cancel不变；custom font Browse 选取/option 追加（Save/reopen 未完成 live 仅 Host test）；Backup Browse 脚本未弹窗/旧遮挡已修未重 E2E。边界：非 Windows 不可用、ttf/otf only、Fonts 目录保护、ownerless 不存 palette；旧硬编码中文未全清。
- **S6 parity（parity-19）**：Sessions Manager Edit/Duplicate/Delete(红确认 Enter/Space 不确认/Esc cancel/stale cancel/pending timeout)/Open SFTP；Quick Commands `duplicate_quick_command`（persist/rollback/unique Copy/Copy 2/≤80）+ Copy command clipboard + View checkable Quick Commands toggle；Tunnels 真实转发未 provision（无 Start/Stop、bound port 仍可 bind、honest statuses、tests 无 fake）边界；groups 扁平模型边界。Host quick_commands 8/0、tunnels 2/0、sessions_manager 10/0；GPUI filtered 54/0；full 774/0/1；owner 未实跑 E2E（recipe 已给）。
- **S7 测试基线/门禁（tests-19）**：Host full lib 553/10 → **574/0/0**，全部 stale test/fixture 更新（editor CSI Z、local_pane Ctrl anchor、login-script reconnect、mcp fixture、sftp sync-disconnected、tabs×5 Close All New Tab/QC/background poll-error/QC in-place、quick_commands clippy init）；`YSHELL_TEST_GPUI_REAL_HOST_EXE` 改名+host README 更新；`cargo xtask check` PASS；`cargo xtask test`（offline workspace --all-features --locked）PASS；CI workflow 无 test job 为边界未改。
- **验收**：task-64 整包交唯一验收者 verifier-11（`report-stage-d.md`）；**产品终审 PASS-with-notes（no product BUG）；首轮整包 FAIL 仅文档字符损坏（已修复）；docs-only 终审 PASS-with-notes / 已签收（task-66，report-stage-d-final.md）**；Stage D 17 张新图已入 docs（现 132：121×1280×831 + 3×980×751 + 8 varied native）。Stage C 保持最近已签收；Stage D 已签收（产品 task-64 + docs-only task-66）。Stage C 的 dist zip 未随 Stage D 重建（发布前需重打包）。无 commit。


### 16.25 Phase 20 / Stage E：所有剩余缺口全量整包 + 用户原生对话框 UX 返工（2026-12-21 17:00–2026-12-24 09:35；lead + tunnel-20/sftp-20/i18n-20/a11y-20/desktop-20/parity-20/tests-20/hostfix-20/theme-20/input-20/term-20/fields-21/motion-21；**verifier-11 task-91 终审 PASS-with-notes / 已签收，report-stage-e.md；首轮仅 BUG-E1 → 修复后定向复验 PASS，无剩余产品 BUG**）

- **Stage E portable dist**：**Stage E portable dist 已重建并 verify PASS（2026-12-22 16:01:58，after BUG-E1 fix）**：`dist\gterm-0.0.0-dev.c3cc6a8-windows-x86_64-portable.zip` **35,705,006 B / sha256 `BB0378702A34C8C32FBFFC7FA4BB8573EF2456840CCCFB290D2C20AB5250FD1A`**；`SHA256SUMS.txt` 已生成；`tools\dist\verify-portable.ps1` PASS（45 entries、5 exes byte-match release、4 个 CLI --version smoke、BUILD/README/PORTABLE 文档；GPUI smoke 故意跳过）；release exe sha256：`gterm.exe 3BE9DF1B…A6FB`、`gterm-ui-gpui.exe 36FE9043…4267`、`gterm-ui.exe 95358826…9B`、`gterm-session-worker.exe 419A244A…5222`、`gterm-mcp-daemon.exe 9E54BEF7…84EF`；日志 `tmp\stage-e-dist\dist-build-fix1.log`、`verify-portable.log`、`checksums.log`。旧 Stage C zip `515D376B…` 已被同名新 zip 替换（历史证据保留）。
- **身份/门禁**：GPUI **2026-12-22 15:24:24 / 640,622,024 B / `714FD3A572DB2196548434D98B33371F421B7D55F56BD378476B0DF0272E3486`**；Host **14:13:05 / 1,216,325,754 / `981F027B8DF232C6EBBC7D62F5330DAE186E9A65D0585A943E8F0A91DB8AF68C`**；Slint fallback **14:13:05 / 1,216,097,747 / `0B590335…A259`**；worker **14:13:05 / 1,216,096,853 / `1CE5236F…B416`**；mcp **14:13:05 / 1,216,101,933 / `58ADC258…674D`**；快照 `D:\NewSpace\yshell\tmp\verifier-11\stage-e\bin\`。GPUI **881/0/1**、Host full **594/0/0**、wire 42+5、gpui-host15、xtask30、**xtask test/ci 1978/0/2**、`xtask check` PASS、`fixture --selftest` PASS、fmt clean、0 non-resource warnings。**Stage E dist zip 已重建 + verify PASS**。截图 152（132 既有 + 20 Stage E 新选；§20.4）。临时/证据在 `tmp\stage-e-evidence`、`tmp\ux-dialog`、`tmp\input-20\evidence`、`tmp\stage-e-gates` 等。
- **用户 UX 返工（task-86，最高优先级）**：
  - **原生对话框构成**：native OS titlebar 是唯一标题栏。Auth/About/TextPrompt/ConfirmPrompt/CloseTabsConfirm/WindowClose/Settings（full page）/Logging/KnownHosts/Proxies/ThemeManager/PrivateKeys/SessionEditor/FolderEditor/SFTP Host+local/QuickCommands/Find/SessionsManager 及嵌套子对话框均 full-bleed（正常 padding，无 scrim/黑底/小卡片边框阴影/内层 title/重复×）。Auth 按 prompt 内容定尺寸：password 580×320（outer ~586×349）、unlock 580×340、master 540×420、hostkey 620×460、multi 620×540（滚动）；helper 精简为 “Used for this connection only.”。
  - **窗口能力**：modal kinds `WindowKind::Dialog` + `is_resizable=false` + `is_minimizable=false`；vendored `gpui_platform_windows/src/events.rs` 忽略 `!is_resizable` 的 `SC_MAXIMIZE` / `!is_minimizable` 的 `SC_MINIMIZE`（style CAPTION|SYSMENU|POPUP，无 THICKFRAME/MAXIMIZEBOX/MINIMIZEBOX，EX_DLGMODALFRAME）；SC_MAXIMIZE/SC_MINIMIZE/titlebar double-click/真实 main Help click 后 Auth rect 保持 (987,534,1573,883)=586×349 且非 iconic；`window.rs` Dialog outer 扩展保证 client==content（Settings outer 986×749/client 980×720）。
  - **模态/无模式（按 legacy dialog_windows）**：无模式 = **Find、SessionsManager、QuickCommands**（owner main enabled，真实 Help click 可开菜单）；其余 aux 全模态（Auth/Settings/Logging/managers/editors/About/prompts/confirm/SFTP）：owner main `IsWindowEnabled=False`，真实 main click/menu/typing no-op；Esc 关 Auth → main enabled，真实 Help 开菜单；nested modal depth/退出恢复。
  - **文本右键菜单**：`view/text_context_menu.rs` + `text_edit.rs`；Cut/Copy/Paste/Select All（短标签 zh/en，Role::Menu/MenuItem，aria_disabled/shortcuts，pointer clamped，Esc/click-outside/Up/Down/Enter）；wire Settings MCP、Find、Logging、Sessions search/rename、Theme name+hex、Quick Commands/group、Folder Editor、SFTP chmod/prompts、Auth all fields、KnownHosts 3、Proxies 5、PrivateKeys 10、SessionEditor all single-line；masked fields Cut/Copy disabled，无 secret copy/cut；Auth 右键菜单截图通过；Context menu 140ms popup motion。
  - **动效**：`view/motion.rs` `enter/fade_in`：OPEN 160ms/POPUP 140ms/CLOSE 110ms(reserved)、ease_out_quint、opacity 0→1 + 位移（dialog 8/QC 8/popup 4/panel 6px）；popups/context menus/Quick Connect/dock panels/Settings/所有 native tool overlay wrapper；`reduce_motion` true 直接原样返回（立即、无帧）；关闭按 state unmount 无动画；hover/press 无 CSS transition（GPUI 0.3 Div 限制）→保留即时 hover；原生窗 chrome OS-owned 不动画。单元/GPUI 测试 + motion21 截图/recipe；verifier 未独立逐帧计时（见 report-stage-e.md notes）。
  - **文案**：用户要求简洁人话；新增/改动的 Auth helper、About footnote、菜单/右键 labels/hints 已精简；不写过多技术解释。
- **其余工作流 E1–E11**：详见 status §2.5、crates README §20、迁移 Phase 20 行。摘要：Tunnels real -L/-R/-D E2E；SFTP/transfer 16KiB/park/overwrite/RemoteMove-Delete/tree E2E；i18n 424+13；a11y F6/status/split/Quick/UIA Invoke/Expand/A11y、ListItem/aria_disabled/tooltip；19 native D47 windows + real second-process launch + DPI tests + tool IME；Quick Commands groups/full persistence + local terminal Ctrl+Shift+T + Sessions inline rename; Host -43 flush root cause + Saved-row auth; theme/font restart E2E/all-20; input vendor dead-key patch + real Pinyin/AltGr/paste + text_edit all single-line fields; terminal triple-click/middle/right policy/scrollbar/smooth wheel/URL links; CI test/fixture jobs + repo fixture + debug path removed.
- **BUG-E1 修复（定向复验 PASS（BUG-E1 CLOSED））**：SessionEditor nested discard/login-step/tunnel 在 native SessionEditor 作为 full-bleed page（替换 editor 内容，no scrim/card/inner title/×；in-shell fallback unchanged）；live `tmp\verifier-11\stage-e\fix1-shots`；**剩余边界**：Tunnels in-process/SOCKS no-auth/manual start；SFTP connect/scan/stat/finalize non-interruptible & tree parked-cancel/tree pause not live；unknown/raw English / inline validation raw / 11 Slint @tr；NVDA/UIA voice、部分 longs；mixed-DPI/第二屏；theme color OK final build live；multiline PrivateHostKeys paste / Japanese IME；OSC8/single-pane scrollbar；hosted CI/MSVC/Linux/macOS/`xtask test --live`/installers；Stage E dist zip rebuilt + verify PASS；Stage A–D full matrices not all rerun。
- **验收**：task-91 整包 verifier-11（`tmp\verifier-11\report-stage-e.md`）；**终审 PASS-with-notes / 已签收（2026-12-24 09:35；首轮 FAIL 仅 BUG-E1 → 修复后定向复验 PASS；无剩余产品 BUG）**；Stage E 新选入 docs **20** 张（总 **152**；crates README §20.4）。

---

## 17. 2026-12-24 晚 UI 对齐（工作树改动；已过编译/静态检查，未测试、未提交、未实机验证）

> 状态：本节规则对应源码已改，并已通过编译与静态检查（`cargo check --offline --workspace --all-targets`、`cargo fmt --all --check`、`cargo clippy --offline --workspace --all-targets --all-features --locked -- -D warnings` 均 exit 0、无 warning）；**仅编译/静态检查，未运行任何测试，未截图验收、未触发新 CI**；不要写成已交付/已通过。范围见 `docs/product/yshell-current-status.md` §2.8。
> 最终状态：theme-editor-preview 已接（§17.8）；kh-ui 已统一 rustfmt 全部 41 个改动/新增 `.rs`；static-review-2 静态审查（除 `sftp_panel` 最后一轮复审）未发现已知阻塞项（过程中修复 3 个 P0，含 `sessions_manager` parse/arity、`sftp_panel` Eq derive）；最终编译/静态检查通过（见上），仍未运行测试/实机验证/截图。

### 17.1 原生工具窗与子页

- 所有工具窗（含无模式 Find/SessionsManager/QuickCommands）：**native titlebar 是唯一标题栏**；native 内容 full-bleed：无 scrim、无居中圆角卡片/边框阴影、无重复内层标题/×；仅内嵌 in-shell 卡片保留旧样式；工具窗 root 顶部统一 8px 留白（`shell.rs` `root.pt(px(8.0))`；`find_dialog.rs`/`sessions_manager.rs`/`tool_window.rs` 的 embedded 路径不画内层 header）。
- 无模式 Find/SessionsManager/QuickCommands 仍为 `WindowKind::Normal`（不抢 owner 主窗，主窗可继续操作），但**固定尺寸、不可拉伸/最小化/最大化**（`is_resizable=false` + `is_minimizable=false`，仅 OS 原生关闭）：Find 560×280（across-tabs 展开时 560×500）、SessionsManager 960×680、QuickCommands 480×560（`tool_window.rs::window_size/content_size/is_fixed_size`、`main.rs::open_tool_window`）。
- 子页/子对话框在 native 窗内 full-bleed，并保留紧凑子页标题（子页标题行/`返回`，不是第二层标题栏/重复 ×）；已改：Find、Sessions Manager 删除确认、Known Hosts 子对话框、Proxies、Theme Manager（编辑器/删除确认）、Private Keys、Session Editor、SFTP 子对话框。in-shell fallback 保持旧卡片样式。
- Quick Commands 原生窗只显示面板 body（无内层标题/×）。
- **2026-12-25 更新**：本节工具窗尺寸数字是 2026-12-24 时点；现已改为内容适配尺寸、动态子对话框按可见内容取高、owner 主窗实时锚点与 DPI/最大化防御，见 §18.2（数值以 `tool_window.rs` 为准，不在此重复）。

### 17.2 菜单/上下文菜单动效与切换

- 纯透明度淡入（`POPUP_MS=140ms`）/淡出（`CLOSE_MS=110ms`），无位移/缩放；`EnterKind::Popup` 位移为 0；Dialog 8px、Panel 6px 等既有位移不变；`reduce_motion=true` 立即静态。
- 关闭逻辑立即生效，淡出只绘制不可交互快照；popup 位置保持原锚点。
- Top 菜单已打开时 hover 另一个标题即时切换（无动画）；点击外部（scrim）或菜单栏空白处收起。
- 覆盖（最终）：Shell 主 popup/文本右键菜单与**全部行菜单**（Known Hosts/Proxies/Private Keys/Theme Manager/Sessions Manager/Quick Commands/Session Editor/SFTP）均有淡入 + 淡出；淡出 ghost 非交互，由 `cx.spawn + timer(close_duration())` + serial 守卫在 `CLOSE_MS` 后丢弃，`reduce_motion=true` 不绘制 ghost。边界：切层、Host 对话框/子页接管或目标消失时 ghost 可能不绘制或立即消失（无淡出）。

### 17.3 行级操作进右键菜单（仅全局/创建动作留图标按钮 + tooltip）

| 界面 | 工具栏/顶部 | 行/组右键菜单 | footer |
|---|---|---|---|
| Known Hosts | Add / Import / Export / Clear All 图标按钮（tooltip + aria）；计数 | 行（主机组/密钥条目）：Edit / Remove | 右下 Close；短空态 `No host keys saved yet`；详情只列 Host/Port/Algorithm/Fingerprint（未选中时一句短提示） |
| Proxies | `+` New 图标按钮；计数 | 行：Edit / Duplicate / Test / Remove | 右下 Close |
| Private Keys | `+` Generate、Import 图标按钮；计数 | 行：Rename / Test / Export / Deploy / Remove | 右下 Close；口令管理仍在详情区 |
| Theme Manager | `+` New 图标按钮；计数 | 行：Edit / Duplicate / Delete（内置行 Edit/Delete 禁用） | 右下 Close（另保留 Apply as default） |
| Sessions Manager | 搜索 + New Session / New Folder 图标按钮（New Folder 打开 Folder Editor 新建模式，§19.2） | 三套：会话（Connect / Open in New Tab / Edit Session / Rename / Duplicate / Open SFTP / Delete...）；文件夹（New Session Here / New Folder... / Rename... / Delete... / Edit Folder Defaults…）；空白（New Session / New Folder... / Expand All / Collapse All / Refresh） | 左 Connect / Connect All，最右 Close |
| Quick Commands | 顶部 Add / New group 图标按钮 | 行：Edit / Duplicate / Copy command / Move to group / Move up / Move down / Delete；组头：Rename group / Move group up / Move group down / Delete group（组头另有折叠与 Add 图标） | 行内只留 Run；inline editor / 红色删除确认保留 |
| Session Editor | Login Script 只留 Add Keys / Add Wait 图标；Tunnels 只留 Add Tunnel / Clear Tunnels 图标 | Login 行：Edit / Duplicate / Move Up / Move Down / Move to Top / Move to Bottom / Delete；Tunnels 行：Edit / Duplicate / Delete | 子页 footer 保持取消/保存等原动作 |

以上均复用既有 Host `UiCall` 或本地 prompt/确认层；删除/移除仍仅红色按钮或菜单项点击确认（Enter/Space 不确认）。**已过编译/静态检查；未测试、未实机验证。**

### 17.4 Sessions dock、选区统计、Tunnels 与文案

- Sessions dock：只显示树（根行 = Saved Sessions 文件夹，folder/terminal SVG 图标）；顶部工具栏与底部 New Folder 按钮移除；Refresh / Expand All / Collapse All / New Folder / New Session 在空白右键菜单；空态只有 `暂无会话数据`（无第二行）。详见 §7。
- 选区统计：Host 投影 `terminal_selection_characters` / `terminal_selection_lines`（i32），fast state 也带 `selection_characters/selection_lines`；拖选/双击/三击/Select All/Select Screen 后更新；无选区/非终端/断开隐藏。状态栏右侧独立只读 chip 见 §9；GPUI 当前读投影字段。**Ctrl+A 仍是终端 `^A` 语义**。
- Tunnels：Start/Stop/Add 为图标按钮 + tooltip；行名称/摘要/错误详情截断处 tooltip 显示完整文本（状态栏不再显示操作说明，见 §18.1）。详见 §8。
- Theme Manager 删除确认删除 Enter/Space 教学长句，只保留警告与取消/红色删除；Enter/Space 永不确认的行为不变。其它对话框（如 Private Keys 移除确认）仍保留各自提示文案，本轮未统一删。

### 17.5 SFTP：本地目录开关与默认下载目录

- 设置：`[ui] sftp_show_local_directory`（默认 `true`）与 `[ui] sftp_download_directory`（默认 `None`/空）（`crates/yshell-config/src/schema.rs`）。Settings → SFTP 提供 `Show local directory` 开关、`Default download directory` 当前值（空显示 `System Downloads folder`）、`Browse…` 原生选目录与 `Clear`；草稿随 Save 由 Host 校验/落盘，非法或指向文件被拒绝（`runtime/settings.rs`、`view/settings_dialog.rs`）。
- 隐藏本地目录时 SFTP 只显示远程 pane；上传禁用并提示 `本地目录已隐藏。请在设置中显示本地目录后再上传本地文件。`；下载传空 `local_dir`，由 Host 解析目标。
- 解析规则（`crates/yshell-app/src/runtime/local_pane.rs::resolve_sftp_download_dir`）：
  - 本地目录可见 → 本地 pane 当前目录（既有行为；此时配置的默认下载目录不生效）；
  - 本地目录隐藏 → `sftp_download_directory`（trim 后非空；`~` 展开、相对路径按系统 Downloads 解析；尚不存在的目录保留并在下载前创建；已有非目录或非法路径回退）；
  - 未配置/空 → `local_fs::default_local_dir()`：`%USERPROFILE%\Downloads`（Downloads → home → cwd 回退）。
- Host `download_sftp_entries`/远程→本地剪贴板粘贴/本地 pane drop 走同一 `sftp_download_directory()`；隐藏时 GUI 的 Download Selected 发 `local_dir=""`（`view/sftp_panel.rs`、`runtime/sftp_ops.rs`）。

### 17.6 拖拽（dnd-research 结论 + 本轮 SFTP 接线；已过编译/静态检查，未测试未实机）

- **拖入（Explorer → SFTP 远程 pane）已接线（已过编译/静态检查，未测试未实机验证）**：vendored `gpui_platform_windows` 已用 OLE `IDropTarget` 接收（`vendor/gpui_platform_windows/src/window.rs` `WindowsDragDropHandler_Impl` / `RegisterDragDrop`），GPUI 提供 `.on_drop(ExternalPaths)`；Host 已有 `drop_on_remote` / `drop_external_paths_on_remote`（`host/runtime_dispatch.rs`、`runtime/sftp_ops.rs`）。Shell 新增 `HostArg::StrList` 与 `.on_drop`：远程 pane 空白区域传 index -1，真实目录行传该行 index，发 `drop_on_remote(["external", index, [paths], false, false])`（`view/state.rs`、`main.rs`、`view/sftp_panel.rs`）。拖到终端不自动上传（P0 no-op）。
- **拖出（SFTP 远程 → Explorer）本轮不做，仅设计**：Windows 上游 GPUI 0.3.0 平台 trait 默认 `can_start_external_drag()/start_external_drag()` 返回 `false`（`vendor/gpui/src/platform.rs`），vendored Windows 后端未实现；需 vendor 自写 OLE `IDataObject`/`IDropSource`/`DoDragDrop`，且远程文件必须先落盘/暂存。高风险，未实现。
- 平台边界（调研结论，未在本仓库验证）：macOS 与 Linux Wayland 上游平台层支持真实文件拖出，但远程文件仍需先落盘；Linux 拖入需启用 `gpui_platform` 的 wayland/x11 feature（当前未启用）；X11 拖出不可用；虚拟文件（未落盘）均不支持。

### 17.7 SFTP dock 右键菜单与工具条（sftp-context；已过编译/静态检查，未测试未实机）

> **2026-12-26 定稿注记**：SFTP Dock 已不再渲染常驻 `sftp-toolbar`（状态行与 Upload/Download/New Folder 按钮已删）与 `remote_ops_row`；只有 Split leaf 仍保留 compact 状态 + icon 工具条与 `remote_ops_row`；Dock 的全部动作在右键菜单/拖放。滚动条、折叠本地栏与菜单窗口坐标锚点见 §20.13。下文“dock 的 `sftp-toolbar`…”为 2026-12-24 时点。

- 工具条：dock 的 `sftp-toolbar` 统一 **icon-only + tooltip/aria**，只保留全局动作 Upload Selected、Download Selected、New Folder；删除 dock 常驻的 `sftp-remote-ops` 行（Properties/Chmod 等全部进右键菜单）。
- **split leaf 例外**：保留纯 icon-only 的 `remote-ops` 行（New Folder / Rename / Delete / Remote Edit / Properties / Change Permissions，均 tooltip），因为 leaf 键盘归终端、菜单 Esc 不可用；**leaf 右键仅选中该行、不开菜单**（如实记录为边界）。
- 菜单（仅真实动作，dock）：deferred + anchored 的窗口级 scrim，位置夹在 viewport 内；`fade_popup_in` / `fade_popup_out` 纯 opacity（无位移/缩放）；关闭保留非交互 ghost + `CLOSE_MS=110ms` detached timer + serial 守卫；Esc 只关菜单；右键先选中该行；远端菜单项需 Host selection 与右键目标一致才启用（投影毫秒级延迟时短暂 disabled，避免误操作）；SFTP 子对话框/本地 prompt 打开或目标消失时自动关闭；隐藏本地目录时 upload 仍按 gate 禁用、`download_dir=""` 走默认目录。
- 菜单项（按右键目标）：
  - remote 文件：Open、Edit Remote File、Download、Rename...、Delete...、Change Permissions、Copy、Copy Remote Path、Properties；
  - remote 目录：Open、Download、New Folder、Rename...、Delete...、Change Permissions、Copy、Copy Remote Path、Properties；
  - remote 多选：Download Selected、Delete Selected、Change Permissions for Selection、Copy、Copy Remote Paths；
  - remote 空白：New Folder、Refresh、Show hidden files、Copy Current Path、Paste、Parent directory、Root directory (/)；
  - local 文件：Upload to Remote、Move to Remote、Copy、Copy Path、Refresh、Show hidden files（目录另加 Open）；
  - local 空白：Refresh、Show hidden files、Copy Current Path、Home directory、Paste。
- 明确跳过且未伪造：Download To... / Copy To...（GPUI 无原生 SFTP 目标选择器）、Upload Here... / Upload Files...（GPUI SFTP 未接原生文件选择器）、local Delete Selected（Host 立即删除、GPUI 无本地删除确认层）、local Rename/Properties/New Folder（Host 不支持）。
- 拖入上传已接线：`HostArg::StrList` + `remote_pane`/目录行 `.on_drop` → Host `drop_on_remote`（目录行目标已做，见 §17.6）；拖出仍未做/仅设计，边界不变。

### 17.8 Theme Editor 实时预览（theme-editor-preview；已过编译/静态检查，未测试未实机）

- 管理器右侧预览保留；主题编辑器子页（`view/theme_manager_dialog.rs::theme_manager_editor_card`）新增**固定实时预览条**：`Preview` / `预览` 标题 + `theme-editor-preview-box`（500×150），数据为 Host `theme_manager_preview` 帧（示例终端文本；RGBA→BGRA 渲染，`theme_manager_preview_background` 背景；无帧/坏帧回退 Host 提供的说明文案，不伪造终端文本）。
- 编辑草稿颜色时 Host palette 取自 editor draft（`runtime/theme.rs::theme_manager_palette` / `theme_manager_preview_frame`），hex 或原生取色器改动实时反映到预览；保存前不改全局默认主题。
- 布局：编辑页预览固定在表单上方（`flex_none`），名称/角色色/ANSI 表单区域 `theme-editor-body` 可滚动；**in-shell 与 native 工具窗均生效**。
- 历史 Phase 14 只描述了编辑器的角色/ANSI 色块；实时预览条为 2026-12-25 追加（管理器右侧预览一直存在）。

---

## 18. 2026-12-25 工作树改动（会话拖拽 / SFTP 跟随 cwd / 状态栏与 dock 调整）

> 状态：以下对应源码均在工作树中（HEAD `fb50bfe`，未提交/未 push）；**只跑编译，未运行任何测试、未实机/截图验证**；`cargo check --offline --workspace --all-targets --target-dir target` exit 0（见 status §2.9）。不要写成已交付/已验收。§18.7 为 `sftp-table` 定稿的 SFTP 文件表列宽拖动、横向滚动与字号图标；§18.8 为菜单栏移除左侧品牌图标。

### 18.1 状态栏：移除左下 Host 操作说明

- `shell.rs::status_bar` 左侧只保留状态点 + 连接标签 + `connection_target`；不再渲染 `display_status_text()`，所以 "已打开…" / "已连接…" 等每次操作的 Host 说明句不再出现在左下角。
- 右侧不变：选区统计、SYNC chip、● REC、尺寸、encoding、backend（§9 表）。`status_text` 仍用于对话框/错误提示，不在状态栏显示。

### 18.2 Dock 拖拽调宽/高与工具窗尺寸/DPI 防御（dialogs-tune）

> **2026-12-26 更新**：三条 dock 宽高拖拽条现在与三条 dock 内部分隔条共用 `HandleFadeState`：hover 以 120ms 纯 opacity（ease-out-quint）淡入、离开/松手淡出，按下保持全亮；静止透明但保留 hitbox，`reduce_motion` 直接开关；并新增配对槽位比例分屏与分隔条拖动（§20.1）。下文“hover/拖动中 accent 高亮”与“Host/wire 方法本轮未改”为 2026-12-25 时点描述。

- 拖拽条：左 dock 右缘、右 dock 左缘、底部 dock 上缘各有一条窄拖拽带（`view/dock_resize.rs` + `shell.rs::dock_resize_handle`）；hover/拖动中 accent 高亮，列/行 resize 光标，tooltip `Drag to resize the dock` / `Drag to resize the bottom dock`。
- 拖动中只发 Host `panel_width_preview([side, width])`（`left`/`right`/`bottom`，逻辑像素、整数去重、仅内存预览）；松开发 `panel_width_commit()` 持久化；Esc 把起始尺寸 preview 回去再 commit；拖动中其它键被吞掉。手势状态为纯本地 `dock_resize`，与 splitter 拖拽（`split_drag`）互斥分流；Host 仍是尺寸权威并按既有范围 clamp。Host/wire 方法本轮未改。
- 工具窗尺寸改为内容适配（`tool_window.rs::window_size` / `content_size`；不再沿用旧浮动卡片的大尺寸表）；Auth 按 prompt 类型、SFTP 子对话框按 conflict/chmod/properties、WindowClose 按关窗确认/退出确认取不同尺寸。具体数值以代码为准，本文不重复。
- 定位：`main.rs::tool_window_bounds` 以 owner 主窗当前实时**可见外框**（含原生标题栏/边框，`Window::outer_bounds`）中心为锚点（owner 已知时优先 owner，否则 active / last-focused / first main）；弹窗可见外框中心与父窗口外框中心严格对齐，位置不再因靠边裁剪而偏移；尺寸仍限制在主窗所在显示器 work area 内。主窗移动/最大化/副屏后新弹窗跟随。
- DPI/最大化防御：`tool_window_size_needs_correction` + `TOOL_WINDOW_SIZE_TOLERANCE`；打开时与每次 projection 稳态检查实际 client size，被最大化或大于 desired+容差 → resize 回 desired；小于 desired 是工作区 clamp，不纠正。vendored Windows 平台层首次显示后按最终 DPI 重新落位（`vendor/gpui_platform_windows/src/window.rs`）。**未实机验证 mixed-DPI/第二屏；不保证 split pane splitter 无回归（静态看未触碰该链路）。**

### 18.3 Saved Sessions 拖拽到文件夹（session-drag）

- 仅会话行可拖（`SessionDragPayload { session_id, label }`），拖起显示跟随光标的 pill 预览（`SessionDragPreview`：accent 边框 + terminal 图标 + 会话名）；仅文件夹行可接收（`drag_over::<SessionDragPayload>` 高亮 `accent_soft`）。dock 树（`shell.rs`）与 Sessions Manager（`sessions_manager.rs`）均支持；目标是任意文件夹行，含根 Saved Sessions 与折叠文件夹。
- drop 发 Host `move_saved_session_to_folder([session_id, folder_id])`；Shell 不乐观改树，等 Host 投影回来。Host（`runtime/sessions.rs::move_saved_session_to_folder` + `yshell-config::SessionTreeStore::move_session`）负责落盘：同目录为 no-op；目标文件夹有同名会话/子文件夹时自动取 unique 名（如 `One` → `One 2`），不改其它字段；写盘失败回滚文件，内存树只在写盘成功后更新，失败如实返回错误。
- 只支持 session → folder；不支持文件夹拖拽、树内排序、拖到终端/其他区域。

### 18.4 SFTP 跟随终端 cwd（sftp-cwd）

- 终端解析 OSC 7 `file://<host>/<path>`（percent-decode；Windows `/C:/...` → `C:/...`，`file://C:/...` 亦可）与 OSC 9;9（Windows Terminal / PowerShell）；仅接受绝对路径，非法/相对/其它 OSC 9 子命令忽略；`TerminalGrid.reported_cwd` 保存最后一次报告，RIS 清空，alternate screen 保持；`SessionRuntime::reported_cwd()` 透出，新 shell 附着/断开时清空（`yshell-terminal/src/{cwd.rs,parser.rs,grid.rs}`、`session_runtime.rs`）。
- Host（`runtime/sftp.rs::sync_sftp_cwd_follow`）在 active 远端 SSH tab、SFTP 视图已链接到该 tab、会话 Connected 且非本地时采用；`sftp_follow_target` 只接受 POSIX 绝对路径与 Windows 盘符路径，UNC/相对/未知不用。
- 跟随条件：该 tab 仍在 follow 模式，且当前 SFTP 在默认 `/`、等于上次跟随的 cwd、或尚未跟随过；采用后把 `sftp_cwd_follow_last` 设为该路径并刷新目录。用户手动导航（`open_sftp_path` / `open_sftp_parent` / 面包屑 / 双击进入目录）会 `stop_sftp_cwd_follow`；之后 shell 再报 cwd 也不会把视图拉回。若 SFTP 已不在上次跟随路径，下一次报告会停止 follow。
- 默认目录是既有 `/`（没有真实 remote home realpath 探测）；shell 不发 OSC 时保持 `/`；不主动安装 shell 钩子/注入 prompt。
- 跟随目录列举失败时回退默认 `/` 重新列举，不标 Failed（`begin_sftp_cwd_follow_fallback` / 同步路径）；`cwd_follow_enabled` / `cwd_follow_last` 随 `SftpTabState` per-tab 停放/恢复（切 tab 不串）。
- 只有编译验证；新增的 parser/host 单测未运行。

### 18.5 SFTP 底栏

- 常驻的选择摘要/提示句已移除（`sftp_panel.rs`）：remote-edit 条仍显示；其余情况下只有真实 listing error 或 SFTP 不可用（`!available`）才显示底栏提示。
- `footer_hint` 纯函数保留（仍被问题提示与测试使用）。

### 18.6 i18n：`session-moved`

- `language.rs::STATUS_TEMPLATES` 加 `session-moved`（普通句式 ``Moved saved session `{0}` to `{1}`.``）；Host 在目标同名自动改名时给 `as` 句式，中文从 fallback 识别原会话名并用 GPUI-only 模板 ``Moved saved session `{0}` to `{1}` as `{2}`.``（`i18n.rs::EXTRA`）渲染；`i18n.rs::TABLE` 加普通中文，两个 `.po` 加普通 msgid；`ui/text_formats.slint` 加 legacy 分支只为源码守卫（Slint 不参与编译）。
- 本轮未新增其它 literal status kind（`sftp-cwd` 没有新 status kind）。

### 18.7 SFTP 文件表：列宽拖动、横向滚动、字号图标（sftp-table 定稿）

> **2026-12-26 定稿补记**：本节 `sftp-table` 的列宽/横向滚动/字号图标定稿保持；`sftp3` 已定稿纵向自绘滚动条、Dock 状态行/工具条移除、折叠本地栏与右键菜单窗口坐标锚定（§20.13）。表内滚动条厚度/轨道数值以 §20.13 与当前 `sftp_panel.rs` 为准：**6px 圆角胶囊**（旧“4px”已被替代）。本轮未运行测试/未实机。

- **列宽（纯本地视图状态）**：`SftpColumnWidths` per side（Local / Remote 各一份，`[SftpColumnWidths; 2]`；dock 与 split leaf 共用同一 side 的宽度）；默认 `Name 120 / Size 64 / Modified 112 / Permissions 88`；每列可拖范围 `Name 96..640 / Size 60..200 / Modified 108..260 / Permissions 76..180`；不落盘、不经 Host 投影，窗口生命周期内跨 Host 重新投影保留（重新打开窗口恢复默认）。布局模式只渲染可见列：Wide 显示 Modified，Windows 本地 pane 不显示 Permissions；内容总宽 = 可见列宽 + 列间距 + 左右 inset。
- **列宽拖动**：列头每个可排序列的右缘有 8px 命中手柄（hover/拖动 accent tint，`cursor_col_resize`，aria `Resize column`）；按下记录 side/column/按下时宽度/窗口坐标，capture 探针在窗口内跟随指针（离开表头或面板仍生效），宽度从按下时快照按窗口坐标计算并 clamp；松手按释放位置最终定宽；拖动中左键丢失取消并还原；SFTP dock 持有键盘焦点时 Esc 取消并还原、其它键吞掉；拖动不触发行选择/排序，不调用 Host。**不持久化**（重新打开窗口恢复默认）。
- **横向滚动**：`scrolling_table` 外层 `overflow_x_scroll` + `restrict_scroll_to_axis` + `track_scroll`，列头与行列表同处一个固定 `total_width` 的内容列（`max(table_width, viewport)`；窄表仍铺满行宽并整行高亮，宽表产生真实横向范围），列头与行同步横移；普通滚轮纵向滚行；Shift+滚轮 / 倾斜滚轮 / 触控板横向手势横向滚动。每张表有独立 `ScrollHandle`（key = 渲染 scope 前缀 + side；dock 与 split leaf、local 与 remote 偏移互不影响）。
- **横向滚动条**：表底 10px 自绘 overlay（**2026-12-26 定稿：6px 圆角胶囊轨道/滑块**，两端 4px inset，最小滑块 28px），仅内容溢出（`max_offset.x>0`）时出现；可拖滑块，点轨道先跳到指针处再可继续拖；capture 监听，条外点击透传；只改本地 `ScrollHandle`，不调用 Host；dock 焦点下 Esc 结束拖动（列宽还原；滚动条不还原偏移）。同一自绘机制也用于列表右侧的纵向滚动条（§20.13）。
- **字号/图标**：行高 26；行 Name 12.5px、Size/Modified/Permissions 12px；列头 12px（列头行高 24）；行内文件/文件夹图标 14.5px（16px 盒）；pane 头部图标按钮 24px、SFTP 操作图标按钮 26px；行/列头共用 `SFTP_TABLE_INSET_X` 与 `SFTP_COLUMN_GAP` 对齐。
- 上述均有源码与单测断言（`sftp_panel.rs` 内列宽 clamp、拖动快照、滚动条 thumb 几何等），**本轮未运行测试**；仅编译检查，未实机验证。

### 18.8 菜单栏：移除左侧品牌图标（用户 2026-12-25 要求）

- `shell.rs::menu_bar` 不再渲染左侧 accent `terminal` SVG 及其外层容器（原 `.pr_2()` logo 容器整体删除）；菜单栏无品牌图标、无 logo 点击目标。
- 菜单栏的 `.px_2()` 左 padding 保留，`titles` 作为首个 child 直接从左侧开始排（每个标题自身 `.px_2()` 提供 hover 内边距），六个标题正常左对齐，无空洞/塌陷；右侧 `gTerm <version>` 与 `.gap_2()` 不变。
- 菜单标题、顺序、Alt/F10 助记符、hover 切换、空白处点击收起 Top 菜单、键盘/无障碍行为不变。`SessionDragPreview` pill 里的 terminal 小图标不属于菜单栏，保留。
- 仅编译检查；未运行测试、未实机验证。

---

## 19. 2026-12-25 editor-ux：Session Editor 字段分区与新建文件夹（工作树；仅编译）

> 状态：以下对应源码在工作树中（HEAD `fb50bfe`，未提交/未 push）；**只做源码/编译确认，未运行测试、未实机/截图**。只记录 editor-ux 已确认的两项行为。
> **2026-12-26 注记**：General 之后又加入会话图标与备注；Appearance 改为页面级 Inherit、Authentication 改用 Settings 风格、Appearance 顶部有 Host 预览（§20.10–§20.11）；§19.1 的“General 只含 Folder/Name/Host/Port”与“逐字段继承”为当时描述。
> **2026-12-27 注记**：从 Sessions Manager 发起的 New Folder / New Folder Here 保存或取消后会返回原 Sessions Manager 并（若创建成功）清搜索/展开/选中/滚动定位新文件夹；主菜单入口与 dock 入口不触发该返回（§22.2）。

### 19.1 Session Editor：Username 移入 Authentication

- 字段绑定、编辑与保存调用不变（`update_editor_username` 等）；只调整分区归属/顺序。
- **General**：Folder（只读，Host 有 folder 时显示）、Name、Host、Port；不再含 Username。
- **Authentication**：继承条 → **Username** → Auth method 分段（Password / Private key / SSH agent / Keyboard-interactive）→ 当前方法的字段（Password / 托管私钥 + Passphrase / SSH agent 说明 / Keyboard-interactive saved response 等）。Username 仍是所有认证方式共用字段，也是 Authentication 的首个输入字段。
- 键盘/焦点顺序随分区调整：General 为 Name → Host → Port；Authentication 从 Username 开始，再到方法相关字段。

### 19.2 新建文件夹：改用 Folder Editor 新建模式

- **入口**：Saved Sessions dock 的空白/根右键 `New Folder…`、文件夹右键 `New Folder Here…`，以及 Sessions Manager 的 New Folder / New Folder Here，均改发 Host `open_new_folder_editor([] / [parent_id])`（`ShellAction::NewFolder` / `NewFolderIn`），不再弹只输名字的 TextPrompt。旧 `TextPromptKind::NewFolder` 代码保留，但这两个入口不再使用。
- **投影**：`folder_editor_visible` + 新增 `folder_editor_is_new`；新建模式下 `folder_editor_name_text` 是可编辑名称草稿、`folder_editor_path_text` 是父路径。改名发 `update_new_folder_editor_name([full_name])`；保存发 `save_new_folder_editor`；取消/关闭仍 `close_folder_editor`。
- **界面**：同一 Folder Editor 表面（原生 `ToolWindowKind::FolderEditor`；稳定英文标题 `gTerm - Folder Editor`，zh-CN 现有 i18n 为 `gTerm - 文件夹编辑器`；不因新建模式改成 New Folder），内容区标题 `新建文件夹`（有父路径时 `新建文件夹 — 父路径`）；顶部为名称输入（label `文件夹名称`，第一焦点/Tab 首站），下方是 Appearance / Terminal / Logging 三组默认项（**2026-12-26 更新**：每页一个继承开关行 + Settings 风格配置行，不再逐字段三态继承/显式/重置分段，§20.10）；默认全部继承；无 IP/端口/认证等会话专有配置。
- **按钮/保存**：footer 为 `取消` / `创建`，新建模式隐藏 `Reset All`（新文件夹从全继承开始）；`创建` / Enter 提交，pending 时显示 `Saving…` 并禁用。Host 校验名称（空 / 非法字符 / 保留名 / 重名 / 控制字符）与字段；失败 → 内联错误、保持编辑器打开、不创建；成功 → 创建目录与 `.folder.toml`（仅写入显式覆盖，继承项不写）→ 展开父目录（若有）→ 关闭编辑器。取消 / Esc / × / 遮罩 → `close_folder_editor`，不创建；不乐观关闭，等 Host 投影 `folder_editor_visible=false`。
- **状态文案**：新 kind `folder-defaults-new-name-required`、`folder-defaults-new-name-invalid`（reason `reserved` / `forbidden` / `control` / `collision`）、`folder-defaults-created` 由 GPUI `folder_editor.rs` 的 `folder_tr` / `folder_fmt` 本地中文化；**未改 `language.rs` / `i18n.rs` / `.po`**（这些 kind 不在共享 status 表/翻译目录里）；Host 仍保留英文 `status_text` fallback。
- 源码内有新增 UI 单测，**未运行**；仅编译确认。

---

## 20. 2026-12-26 工作树：dock2 + appearance2 + editor2（仅编译，未运行测试/未实机）

> 状态：工作树未提交（HEAD `8f8bb9b` + 未提交改动）；**本轮改动仍仅编译、未运行测试、未实机/截图**（按用户只编译不跑测试）。以下为对工作树源码的核对记录，不代表已交付/已验收。`sftp3` 的 SFTP 面板滚动条/折叠栏/菜单锚点已定稿，补记见 §20.13（仅编译，未运行测试/未实机）；§18.7 的 `sftp-table` 定稿保持。MCP 授权/接管 UI 与 Windows 托盘/常驻见 §21。
> 本节取代 §16.3（Settings v1 字体只读/旧表单）、§16.6（会话行显示 `user@host`）、§18.2 中“仅 accent 高亮”的手柄描述、§19.1（General 仅 Folder/Name/Host/Port）与 §19.2（三组三态默认项）等旧时点描述；§16–§19 历史记录保留原样。

### 20.1 Dock 配对槽位按比例分屏 + 三条内部分隔条 + 六手柄统一淡入淡出

- 数据链：`yshell-config` 的 `LayoutProfile.left_split_ratio`（LeftTop 占比）/ `right_split_ratio`（RightTop 占比）/ `bottom_split_ratio`（BottomLeft 占比）→ Host `runtime/panels.rs::PanelLayoutView` → `runtime/projection.rs::LayoutProjection` → `yshell-gpui-wire::projection::LayoutProjection` → GPUI `terminal_frame.rs::state_from_projection` → `view/state.rs::ShellState`。比例字段在配置/布局模型中原有；本轮补进 `PanelLayoutView` 与投影/wire，并在 GPUI 渲染与拖动中使用。
- 渲染：左 dock 列的 LeftTop/LeftBottom 同时可见时按 `left_split_ratio` 上下分（LeftTop 占该比例）；右 dock 列 RightTop/RightBottom 同时可见时按 `right_split_ratio` 上下分；底部行 BottomLeft/BottomRight 同时可见时按 `bottom_split_ratio` 左右分（BottomLeft 占比）。同侧只开一个槽位时该 pane 占满整列/整行。默认比例 0.5 / 0.5 / 0.62；Host 与 wire 默认值一致；GPUI 读入时把非有限或 0 回退默认并 clamp 到 0.20..0.80。
- 三条内部分隔条（仅同侧双槽同时可见时挂载）：左/右侧上下之间是水平 11px 透明命中带、底部左右之间是垂直 11px 透明命中带（`SPLIT_HANDLE_THICKNESS=11`；`SplitResizeSide::Left/Right` → `CursorStyle::ResizeRow`，`Bottom` → `ResizeColumn`）；命中带内居中画 2px 圆角 accent 线（`RESIZE_HANDLE_LINE_THICKNESS=2.0`），内线在 hover 时 opacity 0.48、拖动 0.8，静止经 `HandleFadeState` 120ms 纯 opacity 淡出（命中带透明但始终可 hover/拖动）；带 `Role::Button`、aria label 与 tooltip（左/右侧“拖动以调整上下窗格高度”，底部“拖动以调整左右窗格宽度”，i18n 词条）。外圈 dock 宽/高拖拽条命中带仍 5px（`DOCK_HANDLE_THICKNESS=5`），示意线同为 2px，hover opacity 0.45 / 拖动 0.8。详见 §22.9。
- 拖动：mouse down 记录起始比例与 GPUI 实测 body 几何；每次移动把窗口指针换算成 body 相对坐标 → 目标比例（clamp 0.20..0.80，扣除 GPUI 11px 分隔条命中带）→ 换算成 Host `panel_split_preview([side, 0, pointer])` 的整数 pointer（仅变化时发；Host 只改内存预览，投影回写比例并实时重渲染）；松手发 `panel_split_commit`；Esc 或左键丢失则把起始比例以 `panel_split_preview` 写回并 `panel_split_commit`。手势与 dock 宽高拖拽、panel drag、workspace splitter 等互斥分流。Host `preview_panel_split_pixels` 对 Left/Right 用 `pointer / (panel_area_height - 4)`，Bottom 用 `(pointer - center_x) / center_w`；`commit_panel_layout` 持久化。
- 指针换算的边界：GPUI 按自己实测的 body 尺寸计算比例，再按 Host 默认 `DEFAULT_PANEL_AREA = 1440×794`（`STRIPE_WIDTH=36`、Host 4px 手柄，bottom 另用 Host 投影的 left/right effective width）换算成 Host pointer。**GPUI 当前未调用 Host `panel_area_resized`**（Host 方法存在，但 GPUI 无调用点），Host 端仍按默认 1440×794 计算；窗口/panel area 与默认值不一致时的比例往返**未实机验证**，是已知边界。
- 手柄淡入淡出（6 个：3 条 dock 宽高拖拽条 + 3 条内部分隔条）：统一 `view/dock_resize.rs::HandleFadeState`（`ResizeHandleKey` 6 项）。hover 淡入为 **120ms 纯 opacity**（实现用 GPUI `ease_out_quint` 的一次性动画）；按下直接置全亮（`press()` → `Visible`，不播放淡入）；离开/松手（未 hover）时淡出。静止 opacity 0 但元素始终挂载、hitbox 保留；拖动中指针离开条也保持可见。`reduce_motion=true` 时不走动画，直接按 hover/pressed 显隐（opacity 1/0 静态）。未挂载的手柄按每次 render 的 mounted 标志清理 hover/fade（`prune_unmounted`）。**2026-12-27 更新**：可见示意线改为 2px 圆角居中内线（分屏 hover opacity 0.48 / 拖动 0.8；外圈调宽/高条 hover 0.45 / 拖动 0.8），透明命中带仍可 hover/拖动。
- 既有宽高拖拽仍走 `panel_width_preview([side,width])` / `panel_width_commit`（§18.2）；本轮只统一了手柄外观与 fade，Host 仍是尺寸权威（既有 clamp：left 200..420 / right 240..480 / bottom 140..520）。

### 20.2 拖动 PANE 的落点预览改为目标槽完整矩形

- 唯一拖源不变：仍是工具条 28×28 显隐按钮（`view/panel_drag.rs`）。**2026-12-27 更新**：`visibility_drop_target` 先优先精确 28×28 按钮/空槽占位（与旧一致），否则接受指针落在任意非源槽的 `slot_preview_rect` 整槽预览区域（整槽既是提示也是落点）；多个 preview 重叠时取面积更小/更具体的槽（如可见 Top 预览整列、隐藏 Bottom 预览下半时，下半命中隐藏 Bottom、上半命中 Top），面积相等（两侧都隐藏）取 canonical 工具条按钮最近的槽；源槽永不命中；返回 target 仍带 slot 与最近 canonical 按钮。详见 §22.3。
- 悬停有效目标时，除原有 28×28 accent 描边（`panel-drag-target-frame`）与跟随指针的浮动 chip（`panel-drag-chip`）外，新增 `panel-drag-slot-preview`：按 `slot_preview_rect(state, body_width, body_height, target.slot)` 画目标 `DockSlot` 的**完整矩形**，`theme.accent.opacity(0.14)` 填充 + 2px accent 边框，`rounded_md`。**2026-12-27**：`panel-drag-target-frame` 只在指针确实落在返回 target 的 28×28 按钮内（`target.contains(rel_x, rel_y)`）时绘制，整槽其他位置只画整槽预览；overlay 纯绘制、无 hitbox。
- 目标槽矩形与实际渲染同源：stripe 36；左列宽 `max(状态宽度,160)`、右列 `max(…,180)`、bottom `max(…,120)`；已显示一侧的 5px dock 手柄计入；同侧已存在可见 sibling 时显示该 sibling 布局下目标槽应得的一半（左/右 Top 按 split ratio、BottomLeft 按 ratio，均扣除 11px 分隔条命中带），否则显示整列/整行。隐藏/未开启的 dock 仍按持久布局宽度与当前可见侧列计算“开启后会占”的矩形（不是不画）。焦点模式下无目标（不预览）。
- Esc 取消 / 无效释放仍是原有逻辑（无 Host 改槽、原反馈保留）；释放到有效目标仍发 `panel_action([source_panel_id, "move-<slot>"])`，不乐观改槽。

### 20.3 Pane 头部关闭 × 改为 `pane_close_button`

- `view/shell.rs::pane_close_button` 替换 dock panel 头部 × 的旧实现：`on_mouse_down` 左键只记录 `pane_close_pressed`（不 dispatch），`on_mouse_up` 且仍在按钮上时才 `TogglePanel(panel)`；`on_mouse_up_out` / `on_mouse_down_out` 清理 pressed，松开在外部不触发。
- 去掉 `focus_ring_wrap` 蓝色圆角外框；保留 `Role::Button` / `aria_label`（`Hide <panel>`）/ tooltip / hover 背景 / pressed 背景。键盘路径仍由 `PanelStop::Hide` 触发隐藏（未改）。
- 本轮只改 dock panel 头部关闭；tab × 与其它按钮未改。

### 20.4 菜单栏：Top 菜单标题锚点统一

- Top 菜单在鼠标点击标题时也使用 `accessibility::keyboard_menu_anchor_x(menu)` 作为 `anchor_x`（不再用鼠标 click x）；键盘打开与已打开时 hover 切换同样使用该函数；hover 即时切换无动画保持；空白处点击收起保持。该函数是按标题文本估算的固定近似锚点（与键盘路径同一函数），不是实际 prepaint bounds；菜单仍由 `popup_layer` clamp 到 viewport。

### 20.5 Saved Sessions 会话行只显示图标 + 名字

- 左右 dock 的 Saved Sessions 树（`shell.rs`）与 Sessions Manager 列表（`sessions_manager.rs`）的 session 行不再显示 connection detail（`user@host:port` 等 `row.detail`）；只保留图标 + 会话名（单行截断）。文件夹行仍显示计数徽标（`row.detail`），选中 `accent_soft`、hover、右键菜单、拖拽（`SessionDragPayload` pill 预览/drop）、inline rename 保持；Sessions Manager 的会话行原有状态错误文字（若有）仍保留。Sessions Manager 的 folder 行与计数未改。
- 历史 §16.6 的“标题 + user@host:port 内联”已过时，以本条为准。

### 20.6 原生标题栏明暗跟随应用解析后的主题

- vendor `PlatformWindow::set_titlebar_dark_mode(&self, dark: bool)` 默认 no-op（不支持的平台忽略）；gpui `Window::set_titlebar_dark_mode(dark)` 暴露并转调。
- Windows vendor backend：`WindowsWindowState.titlebar_appearance: Cell<Option<WindowAppearance>>`（与 `appearance` 分开；`appearance` 仍只报 OS 值）；setter 记下 override（Dark/Light）并调 `configure_dwm_dark_mode`。系统 `ImmersiveColorSet` 变化时：只在 `titlebar_appearance` 为 `None` 时按 OS `new_appearance` 配 DWM；有 app override 时不覆盖标题栏（OS `appearance` 与回调仍更新）。
- GPUI `ShellView` 新增 `titlebar_dark: Option<bool>` 缓存 + `apply_titlebar_theme(window)`：取 resolved `self.theme.dark`，值变化才调 `window.set_titlebar_dark_mode(dark)`。调用点：`observe_appearance`（初始 + OS appearance 变化回调）、主窗 `render`、工具窗 render（新工具窗缓存从 `None` 开始，首次同步即按 App 主题）。Theme mode=System 仍随 OS（系统外观变化 → `sync_theme` 重算 `theme.dark` → 下一次同步）；强制 Light/Dark 时 app 主题与 OS 相反，标题栏也跟随 app 主题，不再显示成 OS 的深色标题栏。主题切换预览在下一次 render 更新。边界：仅 Windows backend 实现了 setter，其它平台默认 no-op；**未实机验证**。

### 20.7 Settings 字体选择器（Appearance）

- Appearance 的 Font family 不再是 chips / 旧步进确认：宽 320px 的下拉触发框（当前字体或短显示名 + `chevron-down`；`Role::ComboBox`，aria label/value/expanded；高 30px），点击 / Enter / Space 打开本地下拉（保存 pending 时不打开）。旧 `FontStep` / `FontConfirm` 已删除。
- 浮层为 `deferred(anchored)` 窗口坐标层（`with_priority` 高于对话框），另有全窗透明 scrim 接住外部点击（只关下拉、不关 Settings）；触发框在 `on_children_prepainted` 记录窗口坐标 bounds；默认在触发框下方 4px，放不下且上方可放则翻到上方，再经 `context_menu_anchor::context_menu_origin` 夹入 viewport。宽 320px，搜索行 36px，选项行 32px，最多可见 8 行、更多时列表滚动（`track_scroll`）；空结果显示 `No matching fonts`。
- 输入：搜索忽略大小写，匹配 Host 原始 label（自定义字体为完整路径）或其短显示名（`font_chip_display_label`）；可打印字符 / Space 输入，Backspace 删除，↑/↓ 移动高亮，Enter 选高亮项，Esc 只关下拉，Tab 关闭下拉并把焦点移出。打开/过滤/高亮为本地状态。
- 当前项（Host `font_index`）用 `accent_soft` + `SEMIBOLD` + 右侧 accent `check`；键盘高亮（非当前）用 `menu_hover_bg` + focus ring；hover 提亮文字。选择只发 Host `update_settings_appearance_font_family([label])`（沿用既有 edit），不乐观改 Host 值；下一次投影更新当前项。`Browse…`（自定义 `.ttf/.otf` 原生 picker）、Save/取消/pending 行为保留；Backup font 行不变。
- Settings 内**没有独立的颜色方案列表**；Appearance 的 `Terminal styles` 行/按钮是打开 Host Theme Manager 的入口（`open_theme_manager`，仍走 600ms 防误触 guard）。

### 20.8 Settings 选择控件统一为右侧 segmented pill

> **2026-12-28 更新**：用户决定枚举项改为下拉选择器、数字项改为可输入文本框（见 §26.2）；本节 segmented pill / stepper / 外观模式 segmented 等记录为历史时点，冲突处以 §26 为准。

- 统一规范：配置行 left = 13px label + 12px muted description；right = segmented pill track。track：`control_bg`、`rounded_md`、2px padding、2px gap（`gap_0p5`）；选项 24px 高、`px 2.5`、4px 圆角、`text_xs`；选中 = `accent_soft` 底 + `text_primary` + `SEMIBOLD`，未选中 = `text_secondary`，hover 只提亮文字（键盘高亮/语言待提交用 `control_hover_bg` 中性底，不伪装成 selected）。键盘焦点为整行 1px `focus_ring` 边框。**不用 radio dots**。长选项列表（SFTP external editor）的 track 允许在 360px 内换行。
- 覆盖的行：Theme mode、Language、Terminal 的 middle click / right click、multi-line paste、wide lines、SFTP 的 conflict action / external editor、MCP Listen。toggle 开关与 stepper 保留为不同类型的控件，但同样使用“左 label/description + 右控件”同行布局与行级 `focus_ring` token；Accent 色板仍保留颜色 swatch 选择器（不是 pill）。
- Settings 没有 terminal bell / new-tab mode 行；本次代码核对在 Session Editor 视图/投影里也未找到这两项编辑（`new_tab_mode` 目前只在 `yshell-config` 的 `[ui]` schema 中，GPUI 当前无对应编辑行）。

### 20.9 预览字体统一固定为默认字体与 16px

- Host `crates/yshell-app/src/runtime/theme.rs::preview_terminal_font()`：用 `OnceLock<FontSelection>` 缓存 `resolve_font(&TerminalProfile::default()).0`，字号用 `resolve_font_size(None)`；默认字体为 bundled DejaVu Sans Mono、不解析用户/草稿自定义字体或 fallback 路径；默认字号为 `yshell-terminal/src/render.rs::DEFAULT_FONT_SIZE = 16.0`（不是 13）。因此预览的字体/字号不随 Settings 的字体/字号草稿、Session Editor 草稿或用户配置变化。
- 三处预览帧都调用它：Settings Appearance（`settings_appearance_preview_frame`）、Session Editor Appearance（`session_editor_preview_frame`）、Theme Manager（`theme_manager_preview_frame`）。调色板仍按各自来源实时（Settings/Theme Manager 各自 draft，Session Editor 编辑草稿解析后的配色）；真实终端的字体/字号与渲染不变。三处预览渲染器/DPR/区域尺寸的既有行为保持（Session Editor 预览区见 §20.11）。**2026-12-27 更新**：Settings Appearance 页现在实际内嵌显示 126px 的 `settings-appearance-preview` 预览框（§22.4），三处预览（Settings / Session Editor / Theme Manager）都已显示。

### 20.10 Session / Folder Editor：共享 Settings 风格 + 页级 Inherit + 选择器

- 新共享 `crates/yshell-gpui/src/view/settings_style.rs`：`group` / `divider` / `switch_control` / `label_column` / `toggle_row` / `choice_track` / `choice_row` / `choice_column_row` / `step_button` / `stepper_row` / `input_row`，镜像 Settings 的配置行/分段 pill/toggle/input/stepper 视觉；Session Editor 与 Folder Editor 都使用。旧的逐字段 radio dots / Inherit-Explicit-Reset 分段不再渲染。
- Session Editor（D81）：General 字段为 Folder（只读，有则显示）/ Session type / Name / 会话图标（**2026-12-27 起：16 个内置图标网格 + 独立 Custom image 入口，见 §24**）/ Notes 备注；连接参数移到按类型的 Connection 页（页级 Inherit，见 §20.6 与 §25.9），焦点顺序随类型变化。Authentication 用 Settings 风格重排：继承条 → Username → Auth method segmented → 当前方法字段（Password / Private key 竖向 segmented pill 列表 + Passphrase / SSH agent 说明 / Keyboard-interactive 等）；登录脚本的 tokens、Tunnel 的 enabled 用开关（`settings_style::switch_control` 内联开关；页面继承开关行用 `toggle_row`）；只读/密码掩码/校验/保存调用不变。Appearance / Terminal 的值为左 label+描述、右控件；ThemeText 只在 Appearance 且非 Inherit 进入焦点；Proxy 列表用右侧竖向 segmented pill（No Proxy + Host 托管代理）。
- Session Editor Appearance 改为**页面级 Inherit**：投影 `editor_inherit_terminal_style`（GPUI `SessionEditorView.inherit_terminal_style`）。整页 Inherit ↔ Custom：Inherit 时整页值行置灰只读、Appearance 字段不进焦点；切 Custom 时 Host 把整页所有字段设为显式，初值取当前有效继承值（`set_all_explicit`）；编辑任意字段/选项自动把整页转为 Custom；切回 Inherit 调 `reset_all_editor_theme`（全部回父级）。旧逐字段 `editor_theme_field_action` / `update_editor_theme_field` API 保留兼容（Host 在显式标志清空时把页面 Inherit 打开）。GPUI 删除逐字段 Inherit/Explicit pill。保存仍按显式标志写 `session.terminal`。
- Folder Editor：Host `FolderEditorState` 新增 `inherit_appearance` / `inherit_terminal` / `inherit_logging`，Host 方法 `set_folder_editor_inherit([section, inherit])`（`section` = `appearance` / `terminal` / `logging`）；`AppProjection` / wire `ShellProjection` 新增 3 个 bool，GPUI `FolderEditorView` 读入。每页一个继承开关行（Settings `toggle_row`），行内没有 Inherit/Explicit/Reset 分段；Inherit 时值行只读（展示 Host 有效值与来源；**行仍可被 Tab 聚焦显示 focus ring，但编辑/选择被忽略**——与 Session Editor Appearance 的“字段不入焦点”不同）；Custom 时可编辑，编辑/选择任意字段自动把该页所有字段显式；保存仍按显式标志推导 `folder.terminal` / `folder.logging` override。新建模式 / 保存 / 取消 / 错误 / 旧逐字段 API 兼容保留。**D81 补充**：编辑已有文件夹时，Appearance 之前增加“会话默认值”分组（SSH / Telnet / 串口三个入口 + 本地会话使用共享默认值提示）；点击入口隐藏文件夹编辑器（保留其草稿）、以 Session Editor 的文件夹默认值模式编辑该类型默认值页，保存/取消后返回文件夹编辑器。
- 页级 Custom 标记（**2026-12-27，folder-inherit**）：`FolderExplicitSections { appearance, terminal, logging }`（`yshell-config` 公开并 re-export）与 `FolderProfile.explicit_sections`；`.folder.toml` 的 `FolderMetaFile` 同名字段读写；`#[serde(default, skip_serializing_if = "FolderExplicitSections::is_default")]`。`open_folder_editor`：stored marker=true 时强制该页所有 draft fields explicit（值等于父级也保持 Custom）；false 沿用旧值差推断。`save_folder_editor` / `save_new_folder_editor` 校验成功后写 `!inherit_*`；Reset/逐字段回 inherit 使页开关回 Inherit，保存时 marker 写 false 保持旧行为；Appearance 页 Custom 不会把 Terminal/Logging marker 标 true；继承解析/生效值逻辑未改。旧文件缺字段读全 false，默认不写 `[explicit_sections]`，有 Custom 才写表。详见 §22.1。
- 兼容语义：旧配置（无 marker）仍按值差推断（“Custom 但值等于父级”仍读成 Inherit）；`folder_editor_draft_overrides` 在 Custom Appearance + Inherit Terminal 时仍会把父级 scrollback 值物化进 `folder.terminal`，但新保存的 marker 让重开按页保留 Inherit/Custom，不再只靠值区分；严格保持旧数据需重新保存为带 marker 的配置。
- 选择器：Session Editor Appearance 的 Color scheme / Font family 改宽下拉（当前值 + chevron；`Role::Button`；点击 / Enter / Space 打开），浮层 `anchored + deferred` 窗口坐标、`context_menu_origin` 夹取；宽 320px、行高 30px、最多可见 8 行并滚动、hover 高亮、当前项 `accent_soft` + `SEMIBOLD` + 勾选；字体 picker 顶部带搜索框（忽略大小写过滤 Host 选项，空结果提示）；↑/↓ 移动、Enter 选择高亮、Esc 关闭、外部点击关闭（独立 scrim）。选择只发 Host `select_editor_scheme_index([i])` / `select_editor_font_index([i])`，不乐观改选中值，等 Host 投影。离开 Appearance、切回 Inherit、保存 pending、打开 login-step / tunnel 子对话框、discard 层或关闭编辑器时自动收起。纯函数/状态 `EditorThemePicker`、`picker_searchable`、`picker_filtered_options`、`picker_initial_highlight` 在 `session_editor.rs`。Folder Editor 的 scheme/font 用同规则的 `FolderThemePicker`（`folder_editor.rs`，宽 320 / 行 30 / 最多 8 行滚动 / 字体搜索 / `context_menu_origin` / 仅 Host 选择调用）；Log format 等短选项用 Settings 风格 segmented pill（`choice_track`），无 radio dots。

### 20.11 Session Editor Appearance 预览

- wire `ShellProjection` 新增 `session_editor_preview: Option<ThemePreviewFrame>` 与 `session_editor_preview_background: [u8; 3]`（整个结构体 `#[serde(default)]`，旧 payload 缺字段时分别默认 None / 默认数组）；Host `AppProjection` 对应字段为 `Option<yshell_terminal::TerminalFrame>` 与 `[u8;3]`；GPUI `SessionEditorView.preview` / `preview_background` 从投影读入。
- 渲染：Appearance 顶部 `Preview` / `预览` 标签 + 高 126px 的预览框（`session-editor-preview`，宽自适应/铺满，1px border、圆角、overflow hidden）；有 Host frame 时经既有 `theme_preview_image` RGBA→BGRA 转 `img`，`ObjectFit::Contain` 等比适配；无 frame 回退 `preview_background` 背景 + 本地化 `主机尚未提供预览。`（`editor_tr`；“No preview frame from the host.” 的中文；不本地绘制示例终端文本）。Host 只在编辑器可见且当前分区为 Appearance 时产生 frame；调色板取编辑草稿解析后的主题，字体/字号用 §20.9 的固定默认值。

### 20.12 仍未验证 / 边界

- 本轮所有改动仅编译，未运行任何测试（含新增单测）、未实机/截图、未 commit。源码内提到的单测断言（`dock_resize.rs`、`panel_drag.rs`、`settings_dialog.rs`、`session_editor.rs`、`folder_editor.rs`、`editor.rs`、Host theme tests 等）**均未运行**。
- 未实机验证：分隔条拖拽/比例往返/光标/Esc、六手柄 fade/reduce_motion、整槽 preview、`pane_close_button`、标题栏 Dark/Light/System 切换与工具窗初始标题栏、Settings 字体下拉搜索/滚动/翻转、Editor pickers/预览框、Folder Editor 兼容边界重开推断等。
- **SFTP 面板（sftp3）已定稿**：纵向自绘滚动条、Dock 状态/工具条移除、折叠本地栏、右键菜单窗口坐标锚点均已落地，见 §20.13；仅编译、未运行测试/未实机。
- **MCP 授权/接管 UI 与 Windows 托盘/常驻**：见 §21（mcp-ui / tray-host）；仅编译、未运行测试/未实机。

### 20.13 SFTP 面板定稿补记（sftp3 完成；仅编译，未运行测试/未实机）

> `sftp3` 已完成；以下为 2026-12-26 对 `crates/yshell-gpui/src/view/sftp_panel.rs` 的源码核对。此前 docs 里的“进行中/未定稿”作废；仍仅编译、未运行测试、未实机。

- **纵向自绘滚动条（新）**：每条列表右侧新增 10px 带（从列头下方到表底 10px 横向带上方）的纵向滚动条；与横向共用 `sftp_scrollbar` / `sftp_scrollbar_thumb` / `SftpScrollbarDrag`：轨道与滑块都是 6px 圆角胶囊（半径 3），两端 4px inset，最小滑块 28px。仅在 `ScrollHandle.max_offset().y > 0` 时出现；可拖 thumb，点轨道先把 thumb 中心跳到指针处再继续拖；鼠标 hover 或拖动时滑块变亮：轨道 `theme.text_muted` 0.18、滑块 0.75、hover/drag 0.95。capture 阶段监听、canvas 无 hitbox，条外点击透传；只改本地 `ScrollHandle`，不调用 Host；dock 焦点下 Esc 仍结束拖动（滚动条不还原偏移）。
- **横向滚动条**：同一自绘机制/数值（表底 10px 带、6px 圆角胶囊）；仅在 `max_offset().x > 0`（内容真正溢出）时出现——窄 pane、Wide 布局或拖宽列时；默认 Compact 的列宽/内容总宽（`SftpColumnWidths::total_width` = 202）通常放得下，所以默认不显示。普通滚轮仍纵向；Shift+滚轮/倾斜/触控板横向；`ScrollHandle` per-scope/side 独立。
- **Dock 表面（`SftpSurface::Dock`）**：不再渲染顶部 30px 状态行/工具条（`sftp-toolbar` 的 “SFTP session is ready…” 文案与 Upload Selected / Download Selected / New Folder 按钮已删），也不渲染 `remote_ops_row`；dock 的底部优先显示 remote-edit bar，无 remote-edit 时仅 `listing_error_text` 非空或 `!available` 才显示 24px `sftp-footer` 问题提示。Upload/Download/New Folder 与全部行级/空白动作走右键菜单（拖入上传保留）。**Split leaf** 仍保留 compact 状态 + Upload/Download 的 icon-only 工具条与 `remote_ops_row`（SftpOp 列 + Properties/Change Permissions），因为 leaf 键盘归终端、不能依赖 Esc 菜单。
- **折叠本地栏**：Host 投影 `local_collapsed=true` 时，非 stacked 布局在左侧显示 `SFTP_COLLAPSED_RAIL_WIDTH=36px` 的整高 icon-only 轨：只有 `chevron-right`（14px），不显示文字；整条是 `Role::Button` 可点，hover `theme.hover_bg`，aria/tooltip 为“展开本地文件面板”，点击发 `toggle_local_collapsed([])`。Stacked 布局在顶部显示 30px 行：chevron + 单行 `whitespace_nowrap`/`truncate` 的“本地文件”（`Local files`），整行可点；展开后改由 pane header 的 collapse 按钮折叠。代码见 `collapsed_local_column`。
- **右键菜单锚点**：dock 行/空白菜单的 `anchor_x/anchor_y` 直接取 `MouseDownEvent::position` 的窗口坐标（不是局部/行坐标），viewport 为 `window.viewport_size()`；`sftp_row_menu_origin` 调共享 `context_menu_origin((x,y), (220, h), viewport)`，8px 边距内夹取。菜单宽 `SFTP_ROW_MENU_WIDTH=220`；高度估算 `sftp_row_menu_height`：卡片 padding 8、每项 26、项间另 2、带 `separator_before` 的项 +7（分隔线高度及其上下间距），避免贴近底边时把卡片挂出/错误翻转。菜单仍 deferred+anchored、纯 opacity 淡入/淡出 ghost、Esc/外点关闭、先关菜单再执行动作。
- 常量/单测：`SFTP_SCROLLBAR_HEIGHT=10`、`SFTP_SCROLLBAR_THICKNESS=6`、`SFTP_SCROLLBAR_INSET=4`、`SFTP_SCROLLBAR_MIN_THUMB=28`、`SFTP_COLLAPSED_RAIL_WIDTH=36`、`SFTP_ROW_MENU_WIDTH=220`。源码内有新增单测（滚动条 thumb/hit 几何、折叠栏、菜单高度/原点、结构守卫等），**本轮未运行**；仅编译、未实机。
- **2026-12-27**：SFTP 未就绪 footer 文案改为单句（不重复拼接 upload hint），见 §22.5。

---

## 21. 2026-12-26 晚工作树：MCP 授权/接管 UI + Windows 托盘/常驻（仅编译，未运行测试/未实机）

> 状态：工作树未提交（HEAD `8f8bb9b` + 未提交改动）；**本轮改动仍仅编译、未运行测试、未实机/截图**（按用户只编译不跑测试）。本节为源码核对记录，覆盖 mcp-ui（授权层/接管提示/Host config 动态 snippet）与 tray-host（Windows 托盘/常驻开关/退出链路）。`sftp3` SFTP 面板定稿见 §20.13。

### 21.1 MCP 授权模态（`view/mcp_control.rs`）

> **2026-12-28 更新**：MCP 工具集与输入语义已按 §26.5 调整（移除 `session_run`、新增 `sftp_upload` / `sftp_download`；工具总数 17 → 18）；本节“17 个静态工具”与 `session_run`/run 相关描述为历史时点，冲突处以 §26.5 为准。
> **2026-12-29 更新**：MCP 授权已改为会话级（`(conversation_id, tab_id)` grant、单活动控制 + 单 pending、审批超时），授权弹窗为 500px 卡片并移除“不再询问”checkbox；工具数 18→19（新增 `reconnect_session`）。本节 480px 卡片、checkbox、“17 个静态工具/run”、旧 `resolve_mcp_consent([accept, dont_ask_again])` 口径均为历史时点，**以 §27 为准**。

- 数据源：Host `AppProjection.mcp_controlling`（`mcp.is_controlling()`）与 `mcp_consent_visible`（`mcp.consent_visible()`）→ wire `ShellProjection` 新增同名 bool（`#[serde(default)]`）→ GPUI `state_from_projection` 写入 `ShellState.mcp_controlling` / `mcp_consent_visible`；Shell 不本地乐观改 flag。旧 payload 缺字段 → false。
- `mcp_consent_visible=true` 时，主窗 `render` 在**所有 overlay 之上最后绘制** `mcp_control::consent_overlay`：全窗 `theme.scrim` + 居中卡片（`mcp-consent-card`，Role::Dialog，480px 宽、max_w_full、p 16、`overlay_bg`、border、shadow_lg、圆角 lg）。**不弹独立 OS 窗**；工具窗的 render 提前返回、不渲染该层；每个主窗各自绘制（共享 Host flag）。
- 文案：标题 `允许 AI 控制终端`；说明 `允许 AI 代理控制 gTerm 会话？它可以运行命令、读取屏幕以及打开或关闭标签页，但无法填写密码或接受主机密钥。`（对应 `i18n.rs` 的 `"Allow an AI agent..."` 条目）；按钮 `拒绝`（次要：control_bg/control_hover_bg）与 `允许`（accent/accent_hover，SEMIBOLD）；复选 `不再询问`（14px 方框，选中 accent 底/✓，Role::CheckBox、aria_toggled）。焦点环用既有 `focus_ring_wrap`。
- 安全默认：`McpConsentFocus::Reject`；Enter/Space 只激活当前焦点（默认 Enter/Space = 拒绝），Tab/Shift+Tab 在“拒绝→允许→不再询问”间循环；Esc 或遮罩左键 = 拒绝；卡片内点击 stop_propagation；右键/中键/滚轮被吞；`control/alt/platform` 组合不触发动作。Host 重新显示弹窗（或隐藏）时本地状态 reset（不勾选、焦点 Reject）。
- 提交：`resolve_mcp_consent([accept, dont_ask_again])`，其中第二参数只在 `accept && checkbox` 时为 true（Reject 不会持久化偏好）；按钮/复选/键盘只发真实 Host UiCall，**不乐观关闭**，等 Host 投影 `mcp_consent_visible` 消失。提交后 2s（`CONSENT_RETRY_WINDOW`）内重复激活被本地守卫忽略。
- 模态范围：主窗 `on_key_down` 最优先交给 consent key handler 并消费全部键（`ctrl_q_blocked` 在 flag 为真时返回 true）；渲染层 occlude/滚轮吞；终端文本输入（`accepts_text`/IME）、终端指针/滚动条、Saved Sessions inline rename outside-click probe 在 flag 为真时被门禁；Quick Connect/菜单/弹层/终端收不到输入。Host `resolve_mcp_consent` 在 `runtime_dispatch.rs` 有显式 arm（`arg_bool(0)`，第二参数默认 false），旧 `dialog_dispatch` 后备亦有同名 arm。
- Host 状态机：`runtime/mcp.rs` 在 `AwaitingConsent` 等用户决定；`resolve_mcp_consent(Reject)` **仅当仍 AwaitingConsent 才 → Idle**（已授予控制时迟到/重复 Reject 不清控制锁；陈旧 sender 仍回 `user denied AI control`）；Accept 带 `dont_ask_again` 时更新 `mcp_auto_approve_control`。新增 Host 单测（accept/reject、dispatch 路径、stale reject、snippet 动态化）只写未运行。本轮接通的是：此前 GPUI 没有 consent UI，Host 等 `resolve_mcp_consent`，`request_control` 会永久停在 AwaitingConsent；`tools/list` 的 17 个静态工具描述不经 consent；`tools/call` 中只读查询（`get_mcp_info` / `list_saved_sessions` / `list_sessions` / `list_connected_sessions` / `get_session` / `session_status`）可无控制调用，需要控制权的工具（会话输入/输出/截图/滚动/run/connect 等，以 Host `mcp_require_control` 为准）须先 `request_control` 获授权。

### 21.2 接管提示：状态栏退出 chip + 终端“AI 正在控制”边框

> **2026-12-29 更新**：AI 控制视觉已重做为静态顶部 2px accent 细线 + 右上头像/名称胶囊、中性底状态栏 chip；移除渐变与 1.8s 呼吸。旧 `controlling_glow` 3px 渐变边框 + 呼吸与 accent chip 为历史时点，**以 §27 为准**。

- 状态栏右侧（`state.mcp_controlling` 为真时）渲染 `mcp_control::status_bar_chip`：`Role::Button`、aria_label `退出 AI 控制`（tooltip）、高 20px、`px 2`、`rounded_sm`；边框 `accent`（键盘焦点时改 `theme.focus_ring`）、底 `accent_soft`、文字 `text_primary` + SEMIBOLD `text_xs`；hover `selection_bg`；文本 `AI 控制中 — 退出` + 11px accent `close` 图标；左键发 Host `exit_mcp_control`（不乐观消失，等投影）。位置在选区/SYNC/REC 之后、尺寸/编码/后端之前。
- 键盘：`ChromeStop::StatusMcpExit` 仅在 `mcp_controlling` 为真时进入 `chrome_stops`，region = `StatusBar`，位于 status stops 末尾；F6/方向键走到它后 Enter/Space 走既有 chrome 激活 → 同样发 `exit_mcp_control`。
- 终端接管特效 `mcp_control::controlling_glow`：`theme.accent` ↔ `theme.caution` 渐变四边 3px 边框 + 内侧 1px accent 描边（opacity 0.35），右上 8px 角标 `AI 正在控制`（`Role::Status`，aria `AI 正在控制一个终端`，overlay_bg + accent 边 + accent 字 12px SEMIBOLD）；整体 1.8s 循环呼吸，opacity 0.85（起/终）↔ 0.32（半周期）；`reduce_motion=true` 静态 0.55、无动画。纯绘制 overlay（无 listener、无 hover、无 occluder，不截获指针/键盘/IME）。
- 绘制范围：单窗格终端（仅 `is_terminal && !quick_connect.visible`）加在 workspace；split 根（`mcp_controlling && !quick_connect.visible`）整块覆盖；Quick Connect 覆盖时隐藏。它只是视觉指示，不提供点击退出；退出由状态栏 chip（`exit_mcp_control`）或 MCP `release_control` 触发。

### 21.3 MCP Host config 动态化与 Settings→MCP

> **2026-12-29 更新**：Settings→MCP 新增会话授权有效期、审批超时、超时处理三项（Host 即时保存、投影回显）；本节 Host config snippet 与既有四开关保留。工作树中 `settings_mcp_boundaries_text` 现用于 MCP 状态详情（监听地址/失败原因），旧“边界长文案供 Settings 显示”口径以 §27.3 为准。

- 旧常量 `MCP_HOST_CONFIG_SNIPPET`（硬编码 18765）删除；`yshell-mcp` 导出 `mcp_host_config_snippet(host, port)` → JSON `{"mcpServers":{"gterm":{"url":"http://{host}:{port}/mcp"}}}`（pretty print）。Host `AppRuntime::mcp_host_config_text()` 取 `config_document.ui.mcp_listen.bind_host()`（Local `127.0.0.1` / LAN `0.0.0.0`）与当前 `ui.mcp_port`；`get_mcp_info.host_config` 与 Settings 投影 `settings_mcp_host_config_text` 同源（同一函数）。单测覆盖 default/Local 18765、自定义端口、LAN、切回 Local；只写未跑。默认 `mcp_port` 仍为 18765（来自配置默认值，不是硬编码在 snippet 中）。
- snippet 只含 Streamable HTTP `/mcp` URL；SSE 仍在同一 host:port 的 `/sse`（不写入 snippet）；LAN 时 host 为绑定地址 `0.0.0.0`，跨机客户端需自行替换成该机 LAN IP。Settings 的 Host config snippet 区块只读显示该文本。
- Settings→MCP 既有四开关（Enable MCP / View user connections / Control user connections / Auto-approve control）/ API key / 端口 action 经核对未变；`mcp_view_user_connections` / `mcp_control_user_connections` / `mcp_auto_approve_control` 默认仍为 false（由用户在 Settings 开启）；`mcp_enabled` 仍是 MCP 的唯一使能开关。

### 21.4 Windows 托盘与 Host 常驻（tray-host）

- 默认理解/用户要求：为控制器进程 Host 加 Windows 托盘图标；Settings→MCP 新增 `resident_in_tray` 开关，默认关；常驻时关闭所有窗口只关 UI，Host 与已启用的 MCP 留托盘；托盘在 GUI Host 运行期间始终显示；左键/双击或右键“打开 gTerm”唤起主窗，右键“退出 gTerm”真正退出 Host。仅 Windows；不做开机自启、不做非 Windows 托盘；**未做 TaskbarCreated**（Explorer 重启后图标消失直到 Host 重启）。
- 配置：`UiProfile.resident_in_tray: bool`（`#[serde(default)]`，默认 false；旧配置 false），与 `mcp_enabled` 独立；常驻不自动开启 MCP，disabled MCP 不会因常驻运行。Host `AppRuntime::resident_in_tray()` 读配置；`set_resident_in_tray(enabled)` 仅在值变化时写 `config_document.ui.resident_in_tray` 并 `config_store.save`，随后置 `ui_dirty` 并返回投影；不碰 `mcp_enabled`、不启动 MCP；supervisor tick 实时读。Host `HostService.resident_in_tray() = tray_host && runtime.resident_in_tray()`；`tray_host` 仅 `run_host_headless(spawn_shell=true)` 且 `cfg!(windows)` 置 true；`gterm --host` headless 不显示托盘、永不常驻（即使配置 true）；非 Windows 无托盘也不常驻。
- `host/tray.rs`（Windows）：独立 `yshell-host-tray` 线程 + 隐藏顶层消息窗 `YShellHostTrayWindow`；`Shell_NotifyIconW`（NIM_ADD/DELETE），tooltip `gTerm`；图标 `LoadImageW` 取 gterm.exe 内嵌资源 ID1（`assets/icons/gterm.ico`），缺失回退 `IDI_APPLICATION`；左键抬起/双击去抖 450ms 后 `TrayBridge.open_window()`（同 ShellInbox 推 `ShellCommand::OpenWindow` 并唤醒 Host；无 Shell 时 supervisor `drain_shell_inbox` 重新 spawn GPUI Shell，已有 Shell 附着时由 Shell IPC 转成 `OpenWindow` 通知）；右键 `CreatePopupMenu`：`打开 gTerm` / `退出 gTerm`（TPM_RETURNCMD）；退出走 `TrayBridge.request_quit()` 原子标志 + wakeup。托盘菜单字面量为中文硬编码（不随 UI 语言切换）。托盘失败（线程/注册/NIM_ADD）只 warn，Host 继续无图标运行。Drop 发 WM_CLOSE→DestroyWindow→NIM_DELETE/PostQuitMessage，join 最多 800ms，超时 detach 不阻塞 Host shutdown。非 Windows 的 TrayHandle 为空实现但仍编译。
- 生命周期：GUI Host 启动时（spawn_shell=true）即 `TrayHandle::start`，不论常驻是否开启，托盘在 Host 存活期间一直显示；常驻仅影响窗口关闭后的存活。`SetWindowCount{count:0}` 仅在 `!resident_in_tray()` 时 `begin_shutdown`；Shell 子进程退出在常驻下仅记日志不请求退出。本次 spawn 在附着前失败（`shell_spawn_failed`）、30s attach deadline 超时或 `Exhausted` → 报错并 begin_shutdown（常驻也不静默挂起）；托盘重新拉起 Shell 重新起 30s 期限。自然零窗口退出仅 `!resident && saw_shell && shell_count==0 && window_count==0`。常驻下继续 16ms tick（`reconcile_mcp_daemon` 照常按 `mcp_enabled` 运行，已启用的 MCP 继续服务；不会因窗口归零停止 MCP）。
- 退出路径：托盘“退出 gTerm” → `TrayBridge.request_quit` → supervisor `take_tray_quit_request` → `HostCommand::RequestShutdown` → `begin_shutdown`（常驻也退）。显式应用 Quit：GPUI `main.rs` 的 `ShellAction::Quit`（主窗/工具窗/全局 Ctrl+Q 三种 arm）调 `HostWorker::quit_application()`：先 `HostCommand::UiCall{host_request_shutdown}` 再 `shutdown()`（worker FIFO 先让 UiCall 拿回执再 teardown）。Host `drain_shell_jobs` 拦截 `host_request_shutdown`：立即 `reply.send(Ok(null))`、记 500ms `shell_quit_deadline` 并继续 tick；`supervisor_tick` 在 Shell 子进程退出或 500ms 到期时 `RequestShutdown` → `begin_shutdown`。自然最后窗口关闭（`close_main_window`→worker.shutdown、`confirm_quit` 确认后的 CloseWindowNow、`handle_gpui_window_closed` 无主窗、`HostWorker::Drop`、`HostEvent::Exited/Disconnected`）不发送 `host_request_shutdown`。`begin_shutdown` 既有顺序不变：先停 MCP daemon，再请求 worker 断开、3s 宽限后强制终止、最后关 bridge。
- 确认：`dialog_dispatch.rs request_close_window` 的 is_last：`active>0 && confirm_quit && !resident` 才返回 confirm_quit；`resident = cfg!(windows) && runtime.resident_in_tray()`，所以 Windows+常驻关闭最后窗口直接 close_now（只关窗口/标签，Host 留托盘）；非常驻/非 Windows 保持确认。显式 Quit 不弹 confirm_quit。边界：headless `gterm --host` + 手工 `gterm --shell` 且配置 resident=true 的调试组合也会跳过该确认（Host 仍不常驻、按旧逻辑正常退）。
- 设置/投影：Host `AppProjection.settings_resident_in_tray` → wire `ShellProjection.settings_resident_in_tray`（`#[serde(default)]`）→ SettingsView；Settings→MCP 在 Enable MCP 下方渲染 toggle（id `settings-resident-in-tray`，统一 `settings_toggle_row`/Role Switch/aria/focus 环），始终显示（不随 MCP 禁用）；EN `Keep running in the tray after closing windows` / ZH `关闭窗口后继续驻留托盘`；说明 EN `Close all windows and keep the Host and an enabled MCP endpoint running in the background. Reopen or quit from the tray. MCP does not run when it is disabled.` / ZH `关闭所有窗口后 Host 与已启用的 MCP 继续在后台运行；可从托盘打开或退出。未启用 MCP 时不会运行 MCP。`。`SettingsEdit::ResidentInTray(bool)` → UiCall `set_resident_in_tray([bool])`，立即持久化，不走 Settings Save 草稿。新增 focus stop `ResidentInTray` 及单测（只写未跑）。

### 21.5 未验证 / 边界

- 本轮（mcp-ui、tray-host、sftp3）仅编译，未运行任何测试（含新增 Host/config/tray bridge/projection/settings/sftp 单测）、未实机/截图、未 commit。Windows 托盘尚未在真实桌面验证；无 TaskbarCreated 重注册；无开机自启、无多实例托盘管理；托盘菜单中文硬编码；MCP consent 仅主窗、不弹独立 OS 窗，未实机；`tools/list` 静态 17 工具描述不需 consent，只读 `tools/call` 不需控制，写入/输出/截图等需先获控制（按 Host `mcp_require_control`；排查结论，未实机）；v1 仍只要求 Windows；`mcp_view/control/auto-approve` 默认 false。

---

## 22. 2026-12-27 实测修复（folder-inherit / manager-return / PANE 整槽命中 / Settings 内嵌预览 / SFTP 未就绪文案 / terminal-preserve / DPI 实测备注 / 手柄命中 / 本地化补漏 / dataflow）

> 状态：工作树未提交（HEAD `587a342` + 未提交改动）；**本轮改动仍仅编译、未运行测试、未实机/截图**（按用户只编译不跑测试；lead 正在跑全量 fmt/check/clippy）。以下为源码核对记录，不代表已验收。此前 §20.10 的“没有 per-section explicit 标记/按值反推会丢 Custom”已由 §22.1 修复；§20.2 的“落点命中仍仅 28×28 按钮”已由 §22.3 更新；§20.9 的 Settings 预览现在实际显示（§22.4）。

### 22.1 Folder Editor 页级 Custom 标记（folder-inherit）

- `FolderExplicitSections { appearance, terminal, logging }`（`crates/yshell-config/src/schema.rs` 公开，`lib.rs` re-export）；`FolderProfile.explicit_sections` 字段带 `#[serde(default, skip_serializing_if = "FolderExplicitSections::is_default")]`；`.folder.toml` 的 `FolderMetaFile` 同名字段读写（`sessions.rs`）。旧 `.folder.toml` 无该字段读为全 false；全 false（Inherit）时不写 `[explicit_sections]`，有 Custom 才写该表。
- `open_folder_editor`（`runtime/folder_editor.rs`）：stored marker 为 true 时强制该页所有 draft fields `explicit=true`（即使值等于父级，页开关显示 Custom）；`appearance` 覆盖 color_scheme/font_family/font_size/backup_font，`terminal` 覆盖 scrollback_lines/max_cells，`logging` 覆盖 enabled/format/directory；marker=false 仍沿用旧值差推断（own == parent → inherit，own != parent → explicit）。
- `save_folder_editor` / `save_new_folder_editor` 校验成功后把 marker 设为 `!inherit_*`（`folder_editor_explicit_sections()`）；`reset_all_folder_editor` 与逐字段回 Inherit（`SetInherit`/`Reset`）使页开关回 Inherit，保存时 marker 写 false 保持旧行为；Appearance 页 Custom 不会把 Terminal/Logging marker 标 true；继承解析/生效值逻辑未改。
- 兼容语义：`folder_editor_draft_overrides` 仍会因 Appearance 显式而把整个 `TerminalProfile`（含 parent 的 scrollback 值）物化进 `folder.terminal`（Custom Appearance + Inherit Terminal 时值仍写入 terminal override），但 marker 让重开时仍显示该页 Inherit，不再靠值区分；旧配置（无 marker）仍按值差推断，“Custom 但值等于父级”仍读成 Inherit，新保存不受此限。
- 测试：5 个新 Host 单测（`runtime/tests/theme.rs` 的 new/edit/logging-equal/legacy-compat/reset）只写未跑。

### 22.2 Sessions Manager 新建文件夹返回并定位（manager-return）

- 仅来自 SessionsManager tool window 的 `NewFolder` / `NewFolderIn`（顶部、空白菜单、文件夹右键 New Folder Here）在 `handle_tool_action` 经 `arm_folder_manager_return` 设置 `SharedUi.pending_folder_manager_return`（`PendingFolderManagerReturn { owner, parent_id, before_folder_ids, phase, phase_since, sent_at }`）；主菜单 New Folder 不触发；owner 主窗 `remove_main_window` / `handle_gpui_window_closed` 清 pending；同一时刻只有一个 pending，新 action 替换旧的。
- 纯函数 `advance_pending_folder_manager_return` + pump 每 tick 的 `advance_folder_manager_return`：`AwaitingEditor` 等 `folder_editor_visible && folder_editor_is_new`（已有编辑模式不误认），`open_new_folder_editor:` error 清 pending 立即重开，6s（`FOLDER_RETURN_EDITOR_OPEN_TIMEOUT`）超时清 pending 重开；`EditorOpen` 等 `folder_editor_visible=false`，若 `folder_editor_status_kind_text=="folder-defaults-created"` 取 `folder_editor_status_param_1_text` 为新名字，否则（取消/Esc/X/校验失败草稿取消）只重开管理器、不动搜索/选择；搜索为空且能立即用 `locate_created_folder` 定位时直接 `select_saved_session_by_id`/已选中则重开，否则需要时发 Host `update_session_search([])` + `expand_all_saved_folders([])` 进入 `LocatingCreated` 等待投影，再 `SelectFolder` 等 owner 投影搜索空、editor 关且新 folder 行 `selected`；`ReopenManager` 只发一次 `open_tool_window(SessionsManager)`。
- `locate_created_folder(tree, created_name, parent_id, before_folder_ids)`（`view/sessions_manager.rs`）按父级、Host 验证名与 id 不在 before 的唯一新增文件夹匹配，不选已有/歧义行；`LocatingCreated`/`SelectingCreated` 阶段各 4s（`FOLDER_RETURN_FINISH_TIMEOUT`）兜底重开 manager，但可能尚未选中新行且 Host 往返未必完成。
- 管理器初始游标/滚动：`open_seeded` 以 `initial_cursor(tree)`（优先 Host selected）初始 cursor，`SessionsManagerScrollState.queue_reveal` 只对 selected 行排队；行出现在可见树时 `reveal_pending` 调一次 `handle.scroll_to_item(index)`，普通打开无 Host selection 不强制滚动；若 manager 已被手动重开，`sessions_manager_focus_selected_row` 将本地 cursor 移到 Host selected 行并 queue reveal；`open_tool_window` 对已有窗口只 activate。`build_tool_window` 初始投影优先 owner `cached_projections`，缺失再回退 latest。未改 wire/Host close 协议。
- 测试：`main.rs` 9 个状态机/armed/error/timeout 测试与 `sessions_manager.rs` 8 个 locate/cursor/reveal/clear 等辅助测试只写未跑。

### 22.3 PANE 整槽拖放命中（lead）

- 拖源不变（工具条 28×28 显隐按钮）。`visibility_drop_target`：先精确命中 28×28 按钮/空槽占位（与旧一致）；否则接受指针落在任意非源槽的 `slot_preview_rect` 整槽预览区域（整槽现在同时是提示与落点，不再“仅提示”）；多个 preview 重叠取面积更小/更具体的槽（例如可见 Top 预览整列、隐藏 Bottom 预览下半时，下半命中隐藏 Bottom、上半命中 Top）；面积相等（两侧都隐藏）取 canonical 工具条按钮最近的槽；源槽永不命中；返回 target 仍带 slot 与最近 canonical 按钮。
- `panel_drag_overlay` 整槽 `accent` 0.14 填充 + 2px 边框保持；`panel-drag-target-frame` 的 28×28 描边只在 `target.contains(rel_x, rel_y)`（指针确实落在返回 target 的按钮内）时绘制，整槽其他位置只画整槽预览；chip、hover fade、Esc/失败释放弃权不变；overlay 纯绘制、无 hitbox。
- 测试 `drop_hit_testing_is_button_sized_not_positional_bands` 改名 `drop_hit_testing_accepts_the_whole_slot_preview_and_keeps_button_hits`，覆盖整槽/重叠/都隐藏/源槽/外部 miss；只写未跑。

### 22.4 Settings → Appearance 内嵌终端预览

- wire `ShellProjection` 新增 `settings_appearance_preview: Option<ThemePreviewFrame>` + `settings_appearance_preview_background: [u8; 3]`（结构体 `#[serde(default)]`，缺字段默认 None / [0,0,0]），来自 Host 已有 `AppProjection.settings_appearance_preview` / `settings_appearance_preview_background`（`settings_appearance_preview_frame()` 在 Appearance 可见时渲染，字体/字号用 §20.9 的固定默认值）；GPUI `SettingsView.preview` / `preview_background` 映射。
- Appearance 页在 Terminal styles 组（`Manage terminal styles...` 行）下方新增 divider + `Preview` / `预览` 小标题 + 高 126px 的 `settings-appearance-preview` 框（`SETTINGS_APPEARANCE_PREVIEW_HEIGHT=126`）；Host frame 经既有 `theme_manager_dialog::theme_preview_image` RGBA→BGRA 转 `img(...object_fit(ObjectFit::Contain))`，底色 `rgb_color(view.preview_background)`；无 frame 回退底色 + `settings_tr("No preview frame from the host.")`（中文“主机尚未提供预览。”）；不本地绘制示例文本。Settings 控件尺寸未改。三处预览（Settings / Session Editor / Theme Manager）现已都实际显示。
- wire contract 新增 sample/assert/wrong-type/empty-defaults 覆盖；Settings 映射测试补 preview 字段；只写未跑。

### 22.5 SFTP 未就绪底部单句文案

- `sftp_panel.rs::footer_hint`：`!available && shows_local_directory()` 时不再把“SFTP 未就绪，本地文件仍可使用。”与 upload hint“SFTP未就绪，无法上传。”拼接，改为单句：EN `SFTP is not ready. Local files are still available, but uploads are unavailable.` / ZH `SFTP 未就绪，本地文件仍可使用，但无法上传。`（`sftp_tr` 加该词条）；隐藏本地栏仍用 download hint；listing error 优先不变；测试改为整句断言且“SFTP 未就绪”只出现一次（未跑）。

### 22.6 断线未关闭标签保留终端屏幕（terminal-preserve，用户需求）

> **D63 口径更新**：此处及下方记录的“保留终端屏幕”仅表示**不主动清空/重置/重建旧输出缓冲**；不作“只读历史段/冻结画面/保证保留全屏最后画面/跨段全局行号”的承诺，窗口缩放、终端自身清屏、回滚上限裁剪后的具体内容不保证。当前口径以 §25.6 为准。

- 用户原话：“会话已经断开的tab如果没有关闭，无论重连的是否还是原来那个会话，都不要清空屏幕”。
- **同会话重连**（`reconnect_active_session`；`reconnect_tab_session` → `reconnect_session_by_key` → `reconnect_active_session`）：不再调 `reset_terminal_view`，改 `SessionRuntime::keep_terminal_screen_for_reattach(reason)`：只重置 `terminal_parser`、清 `reported_cwd`、`frame_id += 1`；`terminal_grid`（内容/光标/回滚缓冲/终端模式）、`viewport_offset`、`selection`、`selection_anchor`、`selection_drag_moved` 保留。`disconnect_shell` 仍只丢 shell + 清 reported_cwd；新 shell 输出接在旧画面上。
- **异会话复用已断开的旧 Terminal 标签**：`PreservedTerminalScreen { terminal_grid, viewport_offset, selection, selection_anchor, selection_drag_moved }`（只显示状态；不带 parser/日志/连接/SFTP/隧道/MCP 水位）；`SessionRuntime::snapshot_terminal_screen_for_rebind(&self)` 是 **clone 只读快照**（lead 加固：不 move，激活在成功换绑前少数可失败步骤失败时旧 runtime 屏幕不丢）；`restore_terminal_screen(screen)` 把旧 grid 接到新 runtime：以新会话 `terminal_limits` / `wrap_wide_lines` 为准（旧 scrollback 可能按新上限裁剪）、按新 runtime 已按视口 seed 的 PTY 尺寸 resize、清 reported_cwd、用新 parser、对 viewport/selection 做 clamp、bump frame、置 `carried_terminal_screen=true`。
- 调用点：`adopt_reused_tab_terminal_screen(runtime, reuse_tab_id)` 在 `activate_runtime_session_inner` 配置限额之后、**打开新 shell / poll 首屏输出之前**；`local_terminal::attach_local_runtime` 也在 resize/poll 首屏之前（提前算 `reuse_tab_id`）；`rebind_runtime_tab` 只回收旧会话并原地换绑，不再 capture/restore。覆盖 saved session、Quick Connect、密码/主机密钥重试后激活、本地终端等复用路径；New Tab 首次接入/新开 tab/关闭 tab 不承接；旧 SFTP tab 的隐藏 grid 不承接（旧 Terminal→新 SFTP runtime 仍保留该隐藏快照，SFTP 视图不显示）；`mode_switch::switch_tab_to_terminal` 仅在 `take_carried_terminal_screen()` 为 true 的第一次切回跳过清屏（`cfg(test)` 与 `cfg(not(test))` 两分支都 gate），普通 SFTP→Terminal 仍保持既有清屏。
- 已知边界：旧 shell 的终端模式（alt screen / bracketed paste / cursor keys 等）会随 grid 保留；新会话 limits/wrap 优先（旧 scrollback 可能按新上限裁剪）；激活失败时旧屏因 clone 快照不丢；`reset_terminal_view` 仍被 `clear_visible_terminal`（Clear Terminal、普通模式切换清屏等）既有清屏路径调用，重连/复用换绑不再调用它。
- 测试：`reconnecting_clears_the_terminal_view` 改为 `reconnecting_keeps_the_terminal_screen_cursor_and_viewport`；tabs/local/terminal tests 新增多个（异会话保留、首屏接续、New Tab 空白、关闭不携带、旧 SFTP 不承接、Terminal→SFTP→Terminal 一次保留、本地终端承接等）只写未跑。

### 22.7 DPI / 尺寸实测结论（不改代码）

- 用户反馈控件/按钮偏小并问是否未适配系统缩放。lead 实测（2026-12-27）：该机 `GetDpiForWindow(gterm)=96`、注册表 AppliedDPI=96、屏幕 2560×1440 @100%；GPUI 使用 `window.scale_factor()`，终端/预览按 scale 渲染；**不是缩放链路失效，是 100% 下基准紧凑**（tab strip 34、dock header 32、menu item 28、Settings choice 24、正文 13px 等）。用户明确选择“暂不动尺寸”；本轮无尺寸改动；不写成视觉观感已解决；其他缩放倍率/多屏未验证。

### 22.8 仍未验证

- 上述修复仅编译（lead 正在跑全量 fmt/check/clippy），未运行任何测试（含新增 Folder/Session Manager/panel_drag/wire/settings/terminal-preserve 单测）、未实机/截图、未 commit/push；未重建发布物。DPI/尺寸结论来自 lead 单机实测（96 DPI/100%）与用户决定，docs 未复测。

### 22.9 分屏/调宽手柄命中带加宽 + 示意线弱化（lead；用户反馈“右侧上下分屏还是拖不动、示意线太明显”）

- 背景：实测 `587a342` 在 100% DPI 下拖拽逻辑本身正常（精确点在右侧 5px 线中心 y 可写 `right_split_ratio`，偏 1px 就完全落空）；问题为 5px 命中带太窄 + 悬停时 5px 全亮 accent 实线太抢眼。
- `view/dock_resize.rs`：`SPLIT_HANDLE_THICKNESS` 5→**11px**（三处内部上下/左右分屏的透明命中带）；新增 `RESIZE_HANDLE_LINE_THICKNESS = 2.0`（所有调宽/分屏手柄的可见线厚）；`DOCK_HANDLE_THICKNESS` 仍 **5px**（外圈停靠栏调宽带宽度不变）。split geometry / `ratio_at` / `slot_preview_rect` 的间隔用 11（`view/panel_drag.rs` 预览与拖拽数学同步更新）。
- `view/shell.rs`：`split_resize_handle` 与 `dock_resize_handle` 的命中元素改为透明 flex 居中容器 + 2px 圆角内线；内线颜色 accent：分屏悬停 opacity 0.48 / 拖动 0.8；外圈调宽悬停 0.45 / 拖动 0.8。`HandleFadeState` 120ms 纯 opacity 淡入淡出 / `reduce_motion` 立即开关保持；透明命中区仍可 hover；cursor `ResizeRow`/`ResizeColumn` 不变；tooltips/aria：split 已有 i18n 词条“拖动以调整上下窗格高度”/“拖动以调整左右窗格宽度”，dock 的 `Drag to resize the dock` / `Drag to resize the bottom dock` 经 `shell_tr` 新增中文“拖动以调整停靠栏宽度”/“拖动以调整底部停靠栏高度”。拖拽流程 Host `panel_split_preview([side,0,pointer])` / `panel_split_commit` / Esc 还原保持。
- 测试更新：`dock_resize.rs` 常量断言（split 11 / dock 5 / line 2）、分屏中点 735（左边）/687（底边）等按 11 计算；`panel_drag.rs` slot preview 测试按 `SPLIT_HANDLE_THICKNESS` 11 计算；只写未跑。

### 22.10 GPUI 中文本地化补漏（i18n-audit + lead shell 补漏；用户反馈“好多地方没翻译”）

- 审计范围：GPUI view 源码字面量缺失 key 修复前 2→0（审计 34 个 view 文件据 i18n-audit 汇报）；`i18n.rs::EXTRA` 本轮新增一批词条（当前源码计数净增约 37 条，含 dataflow 4 条与 lead shell 补漏；未改协议/模型，en-US 保持原 msgid）。
- 修复代表：原生 picker 标题/筛选器（私钥文件 / 会话图标 / 字体文件 / 所有文件）；私钥状态 fragment（encrypted unlocked/locked、not encrypted、passphrase stored/provided/missing/not-required 等）；Host 认证/连接失败固定原因（requires interactive authentication、host key confirmation、connection failed 等）；主题/字体/文件错误句子（未知配色方案 ID、font file not found/dir/inside Windows Fonts、数值范围等，新增 `language::localize_theme_field_error` 统一处理 `appearance.*`/`terminal.*`/`logging.*: <message>`）；Host key prompt 正文用投影字段重建中文（Copy Details 内容同样中文）；Host Connect All 实时汇总与固定失败原因本地化；私钥未列状态 kind 回退 `language::localize_status`（覆盖 `private-key-public-copied`、`private-key-dialog-failed` 等 5 kind）；测试结果/部署摘要/移除警告/导入失败前缀；SFTP properties 值 Directory/File/Symlink/Other；Logging Stop 模式 Automatic/Manual/Off（保留英文模型 helper）；Session/Folder Editor 主题字段和 logging format `raw`/`sanitized` 显示；窗口退出确认 Host consequences bullets/note（`window_manager::consequence_bullet_display` / `consequence_note_display`）；工具窗口关闭过渡标题本地化；标签/筛选器等。
- lead 在 `shell.rs` 补 5 处：分屏空态 `The Host has not sent a terminal snapshot for this pane yet.` → “Host 尚未为此窗格发送终端快照。”（`i18n::EXTRA`）；Quick Connect Host 解析错误中文 helper（invalid host/port 带引号参数映射，未知 error 原文保留）；Quick Connect `last_used` 相对时间中文（刚刚 / 1 分钟前 / N 分钟前 / 1 小时前 / N 小时前 / 昨天 / N 天前，未知原文保留）；Tunnels 行名前缀按 `kind_id` 本地化（本地/远端/动态；无 kind/unknown/id fallback 原样）；Close Tabs 确认的 bullets/note 改用 `window_manager` display helpers；`Dynamic`→“动态”。新增 shell 单测（错误/相对时间/隧道名 zh+en passthrough）只写未跑。
- 本地化边界（不夸大为“全部 100% 英文清零”）：协议/技术/品牌/用户内容不译（SSH/SFTP/MCP/API/ANSI/UTF-8、算法/指纹、字体名、命令示例、路径/地址/配置键、用户会话/主题名、SSH server 原文）；原始错误详情保留；folder_editor 某些 `folder-defaults-out-of-range` 的 Host 范围参数 `0 and 5000000` / 普通数字错误仍可能显示 raw 英文（既有测试约束）。本轮审计修复高确定性可见缺口并保留 raw detail 边界。
- 新增/更新本地化测试（只写未跑）约 12 组：i18n audit keys、host key prompt body、private key sentences、connect all summary、settings rejections、logging mode、sftp property kind、folder logging format/font error、window_manager quit consequences、session theme field/lookup errors、shell quick connect/tunnel helper 等。

### 22.11 状态栏当前终端数据流动指示器（dataflow，已实现）

- 需求（用户）：“像 Xshell 看到当前 tab 正在上传输入还是接收输出”。
- Host `SessionRuntime`：记录 `last_input_activity`（`write_terminal_input` 成功且写入非空字节：键盘/粘贴/输入同步/MCP/登录脚本/本地 PTY；0 字节、写失败、无 shell、VT parser 自动应答不算）/ `last_output_activity`（`poll_shell_output` 收到非空输出字节并进入解析；空轮询不算）；`TERMINAL_ACTIVITY_HOLD=500ms`，`terminal_dataflow_at(now)` 以 `<500ms` 保持窗口返回方向旗标。投影只对当前投影窗口的活动标签为 Terminal 的会话计算（非终端活动标签如 Quick Connect/SFTP/无会话恒 false，切 tab 不串；D60/D61 起 New Tab 是本地默认 shell，当前投影在连接层隐藏时按终端计算其数据流（连接层可见时不亮），自动测试已通过；实机/截图待验证）。
- Host `AppProjection` / wire `ShellProjection` / GPUI `StatusInfo` 新增 `terminal_input_activity: bool` / `terminal_output_activity: bool`（wire `#[serde(default)]`，旧 payload 缺省 false）。`poll_all_terminal_outputs_dirty` 每 tick 调 `sync_terminal_activity_dirty`，仅在起亮/到期变化置脏一次（首见窗口键建基线不置脏；持续输出保持亮不再额外投影；空闲只是小 map 比较）；GPUI 无 timer/动画。
- GPUI 状态栏右侧位置：选区→SYNC→REC→MCP→**数据流 ↑/↓**→C×R/编码/后端（`shell.rs::status_bar`）；`view/dataflow.rs` 新模块：`upload` ↑ / `download` ↓ 现有 SVG 12px、`gap 3px`；活跃方向 `theme.accent` 全亮；空闲 `theme.text_muted` + 容器 opacity 0.45；两向可同时亮；容器 id `status-dataflow`、`Role::Status`、aria + tooltip（中文：无数据流动 / 正在发送输入 / 正在接收输出 / 正在发送输入并接收输出；en 原 msgid），无新增 ChromeStop（只读信息，不进 F6）；`reduce_motion` 下同一静态帧（Host 500ms 保持是状态窗口不是视觉过渡）；Quick Connect/SFTP/无活动双暗；New Tab（本地默认 shell）在连接层隐藏时按终端计算数据流（连接层可见时不亮），自动测试已通过；实机/截图待验证。main-shell §9 与设计语言 §5.4/§17 已同步。
- Host/wire/GPUI 测试只写未跑：Host IO 字节/衰减/0字节/切 tab、tick 起亮/静默/到期（`session_runtime.rs` + `runtime/tests/terminal.rs`）、wire decode/roundtrip/wrong type/empty defaults（`terminal_dataflow_activity_fields_decode_and_roundtrip`）、terminal_frame 映射（`projection_maps_terminal_dataflow_flags_to_status_with_idle_defaults`）、`view/dataflow.rs` 4 单测（四状态 en/zh、方向点亮、accent/muted、图标资源）。

> 本节 22.9–22.11 与 §22.1–§22.8 同属 2026-12-27 工作树改动：**仅编译、未运行测试/未实机/未 commit**（lead 正在跑全量 fmt/check/clippy）；22.9–22.11 的新增单测只写未跑。状态见 status §2.13/§2.15。

---

## 23. 2026-12-27 会话树层级与横向占用

> 状态：用户要求本轮**禁止编译、禁止测试**，以下只记录源码与设计改动；未编译、未运行任何测试、未实机/未截图、未提交。不写成已交付或已验收。

### 23.1 统一规则

- Sessions dock 与 Sessions Manager 的保存会话树共用 `view/session_tree.rs`：内容起点为 `4 + 8 × depth`（原 dock `6 + 10 × depth`、Manager `8 + 16 × depth`），每加深一级只增加 8px。dock 树容器左右内边距从 8 收到 6px；Manager 列表内边距保持 4px。会话行仍只保留图标 + 名字。
- 对 `depth > 0` 的行，每一级祖先在行内 `left = 9 + 8 × level` 画一条贯穿整行的 1px 竖线（对齐父级 chevron 的缩进栏）；颜色为 `text_muted` 32% 透明度（不新增颜色 token）。树行之间不再留纵向 gap，竖线在相邻行之间连续；选中、hover、焦点、拖放反馈与重命名不改变。
- Manager 文件夹行的折叠/展开标记从 Unicode `▾/▸` 改为 `chevron-down`/`chevron-right` SVG（12px），与 dock 一致；文件夹行、会话行与未知只读行都使用同一套缩进和引导线。
- 不新增 Host 状态、不改变交互/右键/拖拽/Host 调用与行顺序；仅调整视觉层级与横向占用。

### 23.2 实现位置与未验证

- 共享：`crates/yshell-gpui/src/view/session_tree.rs`（缩进、引导线、颜色）；`view/mod.rs` 声明模块。
- 两处调用：`view/shell.rs::sessions_body`（dock）与 `view/sessions_manager.rs` 的树列表（Manager）；引导线只覆盖祖先层级，根行不画。
- 按要求本轮不运行编译、fmt/check/clippy 或任何测试；未实机验证，未截图。上述规则仅源码落地，后续需按项目规则补编译、测试与实机截图验收。

---

## 24. 2026-12-27 内置会话图标族与选择器

> 状态：本轮按用户要求**禁止编译、禁止测试**；以下只记录源码与设计改动，未编译、未运行任何测试、未实机/未截图、未提交，不写成已交付或已验收。

### 24.1 图标族（16 个内置选项）

- 新增 15 个 `ui/icons/svg/session-*.svg`，默认项继续使用已有 `terminal`，合计 **16 个内置选项**；加上已有图标，嵌入资产总数为 **49**。全部保持 20×20 viewBox、1.5px 圆头/圆角描边、单色白墨 alpha mask、无 `<text>`，与现有 v2 chrome 图标同一画法。

| 索引 | 持久化 id | GPUI 资产 | 标签 (en → zh) |
|---|---|---|---|
| 0 | `terminal`（空值也为默认） | `terminal` | Default → 默认 |
| 1 | `server` | `session-server` | Server → 服务器 |
| 2 | `database` | `session-database` | Database → 数据库 |
| 4 | `cloud` | `session-cloud` | Cloud → 云 |
| 5 | `container` | `session-container` | Container → 容器 |
| 6 | `network` | `session-network` | Network → 网络 |
| 7 | `firewall` | `session-firewall` | Firewall → 防火墙 |
| 8 | `storage` | `session-storage` | Storage → 存储 |
| 9 | `backup` | `session-backup` | Backup → 备份 |
| 10 | `monitor` | `session-monitor` | Monitor → 监控 |
| 11 | `proxy` | `session-proxy` | Proxy → 代理 |
| 12 | `bastion` | `session-bastion` | Bastion → 堡垒机 |
| 13 | `workstation` | `session-workstation` | Workstation → 工作站 |
| 14 | `web` | `session-web` | Web → Web |
| 15 | `mail` | `session-mail` | Mail → 邮件 |
| 16 | `vpn` | `session-vpn` | VPN → VPN |
| 3 | 自定义图片路径 | 选择器/树/标签回退 `link` | Custom image → 自定义图片 |

- 语义：服务器为双盘位机架；数据库为圆柱叠层；容器为等轴立方体；网络为三节点互连；防火墙为错缝砖墙；存储为硬盘盘片；备份为时钟+回环箭头；监控为脉冲屏；代理为双向箭头；堡垒机为城垛塔楼+拱门；工作站为笔记本；Web 为浏览器窗口；邮件为信封；VPN 为挂锁。
- 旧 Slint 值 `globe` / `home` / `code` / `folder` / `link` 保留原图标映射；任意其它非空值按自定义图片路径处理，树/标签仍回退 `link`（自定义图片本身未在树内渲染，保持既有边界）。

### 24.2 选择与持久化

- `SessionProfile.icon` 仍保存稳定 id，不新增配置字段。Host `runtime/session_icon.rs` 的 `SESSION_ICON_PRESETS` 是内置索引/ id /资产名唯一来源：`0` 默认、`3` 留给自定义图片、`1`/`2`/`4..=16` 为内置预设。`editor_icon_index` 按 id 回填；未知非空值仍回填 3；`update_editor_icon_index` 写对应 id，0 清空，3 保留已选路径或清空等待 Browse；无效索引沿用落到默认。`editor_icon_custom_text` 仅 index 3 显示。
- Session Editor General：左侧标题 + 22px **实际图标预览** + “Shown in the session list.”；右侧为 **8×2 网格**（30px 方形瓦片、18px 图标、4px 间距、`control_bg` 轨道）；选中 `accent_soft` 底 + 1px `accent` 描边 + accent 图标，未选中 `text_secondary`；hover 用 `control_hover_bg`；每格有角色/aria + 本地化原生 tooltip。保存中禁用。
- **Custom image** 为网格下方的独立按钮（`link` 图标 + 文案；选中同款 accent_soft/描边），点击发既有 `update_editor_icon_index([3])`，仍展开既有自定义路径输入 + 原生 Browse + 提示；Reset to default 仍在底部。网格不新增 Tab 停靠点（与原 segmented track 一致），只有 index 3 时自定义路径进入焦点。
- GPUI 侧索引上限 16；标签 `Default/Server/Database/…/VPN` 用 `editor_tr` 本地化（Server/Database 等新增中文）；点击只发 `update_editor_icon_index`，选中态仍等 Host 投影，不乐观切换。

### 24.3 树 / Manager / 标签实际显示

- Sessions dock 与 Sessions Manager 的会话行（及拖拽 pill）使用 `view/icons.rs::session_row_icon_name`：**预设/自定义图标优先**；仅空或 generic `terminal` 才按保存会话类型取图标（SSH=`terminal` / Telnet=`globe` / 串口=`connect`，D66 口径）；不再固定画 terminal，选中/焦点着色规则不变；文件夹仍用 folder 图标。
- 主标签条与分屏叶标签条改用 `TabItem` / `SplitTab` 的 `icon_name`（从既有 Host 投影 `tabs[].icon_name` / 叶 `tabs[].icon_name` 透传，空/未知回退 `terminal`）；New Tab 仍显示 `plus`；SFTP 的 `upload` 等有效投影名按原样显示。图标尺寸沿用 14px（seed 编辑器网格 18px），host 未报值时回退。
- `view/icons.rs::known_icon_name` 统一把 Host 图标名收敛到已嵌入资产，避免空值/旧投影触发 debug 断言。

### 24.4 未验证 / 边界

- 用户明确**禁止编译、禁止测试**：本轮未运行编译、fmt/check/clippy、任何单测/合同测试、未实机、未截图、未 commit/push。只静态核对了 SVG XML 结构/数量与源码缺口；资产嵌入表、Host 索引映射、Session Editor 网格、树/Manager/Tab 渲染与测试预期均未编译验证。后续需按项目规则补编译、测试（含更新过的 index 4/16 与图标数量断言）、实机看图标辨识度/主题对比/选择器布局。

---

## 25. 2026-12-27 新连接能力工作面（D60–D67 代码已落地；编译与静态门禁已通过（2026-12-27），自动测试通过（2503 passed / 0 failed / 2 ignored），未实机/未验收）

> 状态：本节按用户最新决定（D60–D67）记录设计口径；本轮代码已落地（`yshell-encoding`、`yshell-transport`、Host 目标路由/回退、GPUI 工具栏/连接层/串口高级区/SSH 算法区、SSH 算法策略、保存会话类型扩展及相关文档等），**编译与静态门禁已通过（2026-12-27）；自动测试通过（2503 passed / 0 failed / 2 ignored），未实机/未截图，未验收**，不写成已交付、已验收或已验证通过。临时设计稿 [tmp/design-new-page-powershell-telnet-serial.md](../../tmp/design-new-page-powershell-telnet-serial.md) 中“内置 PowerShell / 连接始终替换聚焦标签（已开始使用也替换）/ 只读历史段与冻结画面 / 工具栏在 workspace 标签条下方”等句已被用户后续决定覆盖；该文件为旧临时稿，已被本节与 [`yshell-current-status.md`](../product/yshell-current-status.md) §2.17、D60–D67 覆盖，不修改原稿，不作权威。§1–§24 中旧单输入 Quick Connect 卡片（历史 560px 形态）、`Ctrl+O`、Connect All、跨段模型等旧句与本节冲突时以本节为准；历史 Phase 记录保留。未验证范围见 [`gpui-migration-plan.md`](../migration/gpui-migration-plan.md) §8。

### 25.1 平台默认本地 shell（D60）

- 新页面、新标签、冷启动、新窗口始终先启动并显示**已运行的本地默认终端/shell**：Windows 使用系统默认本地终端/shell，macOS/Linux 使用平台默认终端/shell。
- 标签初始标题为“新标签”。连接成功后标题改为目标连接的标题；用户重命名后以用户改名为准。
- **不内置 PowerShell**：不发布、不打包 PowerShell。废除内置 PowerShell 7 LTS 的自包含随包，以及对应的许可证/第三方声明、完整性清单、启动检查、`-NoLogo -NoProfile -NoClear` 等全部内置做法。
- 本地 shell 不做旧代码页转换。
- 本地 shell 的启动失败/退出/子进程回收保持既有标签规则；不再以“内置 PowerShell 退出”作为设计前提。具体错误呈现以当前工作树代码为准，编译与静态门禁已通过（2026-12-27），自动测试通过（2503 passed / 0 failed / 2 ignored），实机/截图待验证。

### 25.2 新页面、快速连接层与设置（D61）

- 新页面/新标签/冷启动/新窗口都是本地默认 shell 页面。**快速连接不是标签类型**，是覆盖在该页本地默认 shell 上的**唯一层**（per-tab overlay，Host 投影，GPUI 渲染）；本地 shell 已在层下运行。
- 层顶部直接选择协议：**SSH / Telnet / 串口**，下方显示对应协议字段（SSH 当前字段为 Host/Port/Username/Encoding，无认证字段；Telnet 主机/端口/编码/本地回显；串口端口/波特率/数据位/校验/停止位/流控/编码/本地回显/发送换行，校验当前支持范围 None/Odd/Even，Mark/Space 不提供；详见 §25.7–§25.9）。**不存在**额外的“切换快速连接/切换协议”概念，也没有其它独立连接面板。
- Settings → General 增加“**新页面显示快速连接**”，默认开，Host 持久化，只影响之后创建的页面（已显示的页面不随设置变化）。Host 配置字段为 `new_page_quick_connect`（当前工作树已落地，默认 true），投影/持久化编译与静态门禁已通过（2026-12-27），自动测试通过（2503 passed / 0 failed / 2 ignored），实机/截图待验证。
- 设置开启：新页面先显示连接层，底层本地默认 shell 已启动；设置关闭：新页面直接显示本地 shell，不显示连接层。
- 关闭连接层只隐藏层：**不清屏、不重启本地 shell、不关闭标签**，立即露出本地 shell。连接层取消/关闭不结束底层本地 shell。
- 入口统一为工具栏“新建连接”（§25.3）。**删除 `Ctrl+O` 与 File 菜单的 Quick Connect 入口**；旧单输入 Quick Connect 卡片（历史 560px 形态）不再作为设计依据。当前 GPUI 形态是本地 shell 之上的覆盖层/覆盖卡片：约 620px 宽、圆角、`overlay_bg`/边框/阴影 + 全窗遮罩，居中于 workspace（不是整页/全屏无卡片），关闭只隐藏；旧单输入卡片仅在 Host `quick_connect_fields` 为空时作为 legacy 兼容回退。
- 快速连接默认使用 `SessionProfile.encoding` 的默认 UTF-8 和现代默认 SSH 算法（`SessionProfile.algorithms=None` 表示现代默认）；来源为已保存会话时按该会话配置（§25.7、§25.9）。SSH 快速连接表单只有 Host/Port/Username/Encoding，无认证字段。
- 层内协议表单/焦点/键盘细节：见 §25.11；当前 GPUI 投影字段与布局已按工作树代码记录，编译与静态门禁已通过（2026-12-27），自动测试通过（2503 passed / 0 failed / 2 ignored），实机/截图待验证。

### 25.3 连接工具栏（D61）

- **位置**：主窗口**菜单栏正下方、横跨整窗、位于左右 Dock 之上**（左右 Dock 从工具栏下方开始）。每个主窗口一条，作用于当前聚焦叶标签；仍是五项固定动作。
- **五项固定顺序**：**新建连接、断开、重连、保存为会话、字符编码**。按钮固定占位、**不隐藏**（禁用也保留占位）；启用/禁用与连接状态由 Host 投影权威，GPUI 不乐观改状态。窄窗下五项仍可达（压缩间距/短文案等方案编译与静态门禁已通过（2026-12-27），自动测试通过（2503 passed / 0 failed / 2 ignored），待实机/截图确认，不能隐藏语义）。工具栏不塞 SFTP/分屏/查找等额外入口。
- **新建连接**：打开 §25.2 连接层（可选 SSH/Telnet/串口）。聚焦标签可复用（未连接/本地默认 shell/已断开）时在原地本地 shell 上开层；不可复用或没有聚焦标签时，在当前窗口新开本地默认 shell 标签并聚焦，再开层（§25.4）。
- **断开**：对活动且已连接的远端连接（SSH/Telnet/串口）或在线 SFTP 可用；本地 shell、连接中、认证中不可用；SSH/Telnet/串口断开回退本地 shell；SFTP 断开后保持 SFTP 诚实断开态、不回退本地 shell（§25.5）；不弹确认。
- **重连**：只要当前标签有 retained target 就可用（不要求已断开）；按 §25.4 目标原则路由：可复用的聚焦标签（未连接/本地 shell/已断开标签，含已断开 SFTP）原地绑定；正常连接/连接中/认证中/在线 SFTP 按全局规则在当前窗口新开标签并聚焦后绑定；SFTP 重连成功后的视图为新连接终端（不再是 SFTP 视图）；正常连接/连接中不能用重连替代原连接（按原则新开标签）。无自动重连。
- **保存为会话**：仅当前连接为手动创建/手动填写目标（非已保存会话打开）时可用；点击打开预填的**新建会话编辑器**，不直接落盘、不打断当前连接；保存后当前连接不改绑。连接前的“保存为会话”按钮在连接层面板内，打开同一编辑器（§25.9）。
- **字符编码**：仅对活动且已连接的远端终端（SSH/Telnet/串口）可用；本地 shell、SFTP、回退本地 shell、连接中/认证中不可用。下拉显示当前编码；切换立即作用于后续字节，不重连、不清屏、不重解释已有输出；更新当前连接参数，供后续重连/手动保存使用；**不自动改写已有保存会话**。Host 调用/持久化边界已按工作树代码接入，编译与静态门禁已通过（2026-12-27），自动测试通过（2503 passed / 0 failed / 2 ignored），实机/截图待验证。
- **旧入口移除**：`Ctrl+O` 与 File 菜单 Quick Connect 删除；旧 Quick Connect 菜单项/快捷键不显示；旧 `File→Quick Connect` 仅历史/作废，不作现行证据。Connect All 移除见 §25.9。当前 File 菜单保留 New Window / New Local Terminal（`Ctrl+Shift+T`）；New Local Terminal 当前代码为始终新开本地终端标签（不复用），自动测试已通过；实机/截图待验证（见 §25.10）。

### 25.4 连接目标路由（D62）

- 一个标签同时只有一个活动远程连接。所有连接入口——快速连接/连接层、会话树点击、会话编辑器连接（Save & Connect/Connect）、重连、打开 SFTP/保存会话、MCP 等——在提交时由 **Host** 决定目标并保留 target；GPUI 不在提交前自行决定或改投。
- **可复用**：只有**未连接（含新页面/本地默认 shell）或已断开**的**聚焦标签**可复用。
- **不复用**（在当前窗口新开标签并聚焦，再绑定新连接；原标签完全不动）：正常连接的 SSH/Telnet/串口、在线 SFTP、连接中、认证中。原连接正常时不能悄悄替换。
- 没有聚焦标签：先创建新页面，再绑定新连接。
- 新建标签/新窗口命令：先创建并聚焦目标标签/窗口，再绑定新连接；不允许先绑定再改目标。
- 目标确定后焦点变化**不改投**；异步连接/认证/SFTP 打开等结果只回原定标签。
- 连接成功后只替换可复用标签里的本地 shell；失败（含首次失败、认证失败/取消）留在或回到本地 shell，不留在死标签；新开标签失败也回到本地 shell。
- 会话树点击、会话编辑器连接、MCP 等入口都遵守同一目标原则；具体调用命名/异步任务键已按工作树代码落地，编译与静态门禁已通过（2026-12-27），自动测试通过（2503 passed / 0 failed / 2 ignored），实机/截图待验证。

### 25.5 断开回退、重连与标签表现（D62）

- 已成功连接过的 SSH/Telnet/串口：主动断开、远端关闭、网络掉线、连接异常 → 回退到**新启动的本地默认 shell**，仍在同标签/同分屏位置。
- 标签标题保持原标题；用户改过名用改名后的标题；**不靠标题变色**表达断开。用**断开角标 + 本地 shell 标记**表明已断开且当前落在本地 shell；该状态持续到标签关闭、重连成功或被新连接替换。
- 终端中的断开文字使用**普通输出颜色**（不用红色），不弹状态栏提示；文字接在旧输出之后（§25.6）。
- 保留上一次远端目标供“重连”；**不自动重连**。重连成功用远端连接替换当前本地 shell；正常连接/连接中不能原地被重连替代（按 §25.4 新开标签）。
- 首次失败、认证失败/取消：留在或回到本地 shell，不留在死标签/失败页；新标签失败仍回到本地 shell。
- SFTP 自身断线不回退本地 shell；在线 SFTP 上新连接 → 当前窗口新标签；已断开的 SFTP 标签可复用，新连接成功后该标签视图为新连接终端（不再是 SFTP）。
- **SFTP 页工具栏（最终策略）**：在线 SFTP 标签“断开”可用（断开后保持 SFTP 诚实断开态、不回退本地 shell）；“重连”只要有 retained target 就可用，在线 SFTP 标签按 §25.4 全局规则在当前窗口新开标签并聚焦后重连；SFTP 重连成功后的视图按“连接动作成功显示新连接终端”（不再是 SFTP 视图）；“字符编码”仅 SSH/Telnet/串口终端可用，SFTP 不可用；“新建连接”按 §25.4，在线 SFTP 新开标签、原 SFTP 不动；已断开 SFTP 可复用（成功后视图为新连接终端）。以上为 lead 最终设计口径；代码现状已按此落地，编译与静态门禁已通过（2026-12-27），自动测试通过（2503 passed / 0 failed / 2 ignored）、未实机验证。
- 断开角标/本地 shell 标记的具体图形、字号、断开文字与原因字段已按当前工作树记录，编译与静态门禁已通过（2026-12-27），自动测试通过（2503 passed / 0 failed / 2 ignored），待实机/截图确认；不写未确认的具体英文句式/像素。

### 25.6 旧输出缓冲与替换语义（D63）

- 替换、重连、断开回退、失败回本地 shell 时：**不主动清空、不重置、不重建之前的输出缓冲区**。旧输出留在原终端 grid/scrollback，新输出接在后面。
- 不采用“只读历史段 / 冻结画面 / 当前活动终端”分段模型；**不保证**后续窗口缩放、终端自身清屏、回滚上限裁剪后留下哪些具体内容；**不保证**保留全屏程序的最后画面。
- 滚动、复制、查找沿用现有终端缓冲区正常行为；不做跨段模型，不做跨段全局行号。旧临时稿的“历史段/跨段全局行号/冻结画面”作废。
- 编码切换不主动清屏、不重解释已有输出；只作用于后续字节。
- 终端自身的 Clear/清屏、回滚裁剪、窗口 resize 仍按终端正常行为；不能宣传为“永不丢失”。

### 25.7 统一字符编码（D64）

- SSH/Telnet/串口共用统一编码层（`yshell-encoding` 已落地；编译与静态门禁已通过；自动测试通过（2503 passed / 0 failed / 2 ignored））；`SessionProfile.encoding` 默认 UTF-8。
- 支持字符集目录：Unicode、GB18030/GBK、Big5、日文/韩文、ISO-8859、Windows 代码页及 OEM 代码页等；实际目录以运行时编码目录为准，不写死 UTF-8/GBK，不宣称未核实的具体数量/平台验证。
- 流式解码：解码器状态跨读取块保留；多字节字符被拆在数据块之间也不能乱码/丢字。输出字节先解码为 Unicode，再交给终端解析器。
- 输入、输入法提交/IME、粘贴文本、MCP 与同步输入等按当前编码编码发送（协同待验证）；不可编码字符**不发送**并给出明确提示。
- 切换编码立即作用于后续字节；不重连、不清屏、不重解释已显示内容；可在新建连接、保存会话、会话编辑器以及工具栏中设置。
- 本地 shell 不做旧代码页转换。
- 编码切换更新当前连接参数，供重连/手动保存预填使用；不自动改写已有保存会话。Host 字段/调用/持久化已按工作树代码接入，编译与静态门禁已通过（2026-12-27），自动测试通过（2503 passed / 0 failed / 2 ignored），实机/截图待验证。

### 25.8 Telnet 与串口（D64/D65）

**Telnet**

- 明确为明文 TCP；需要加密时使用 SSH。保存会话包含标题、主机、端口、字符编码、本地回显设置；密码在终端内交互输入，不保存密码。
- 协议状态机：IAC 转义、选项协商、子协商、跨数据块续接状态；NAWS 窗口尺寸上报、终端类型上报。只接受实际支持的通用选项（如 BINARY/ECHO/SGA/TTYPE/NAWS），其余选项礼貌拒绝；协商字节不进入终端显示。
- 回车、退格按 NVT 规则处理；发送按当前编码。
- 本地回显三模式：自动、强制、关闭。自动按服务器是否协商回显决定；强制本地回显时键入字符在本地可见，退格同时擦除本地显示。
- 连接失败/断开按 §25.4/§25.5。

**串口**

- Windows COM + Linux/macOS tty；端口枚举与刷新当前由快速连接层提供（编辑器中为手动端口输入，后续若补刷新再回填）；参数：端口、波特率、数据位、校验、停止位、流控。默认 115200、8 数据位、无校验、1 停止位、无流控；校验支持 None/Odd/Even；Mark/Space 不提供（旧配置中的 mark/space 仍可解析，但校验/连接/编辑器保存会拒绝）。
- 回车发送序列可配置：CR、LF、CRLF；提供本地回显开关（设备不回显时也能看见输入）。
- 高级操作区：GPUI 当前为连接工具栏正下方、workspace 标签条/分屏上方的独立 center strip（不是连接工具栏第六项），仅聚焦且已连接的串口可见；含 DTR/RTS、发送 Break、HEX 显示、HEX 发送（独立输入）、发送换行选择。HEX 显示记录 RX/TX 日志；HEX 发送使用 raw write + 发送换行；控件与普通终端内容流分开，不污染终端输出。`SerialProfile` 持久化 DTR/RTS/HEX display/两处换行（发送换行与 HEX 发送换行）/local_echo 等；Break 与 HEX 发送文本是即时操作不持久化。
- 串口是原始字节流，经统一字符编码层交给终端解析器；窗口缩放不影响设备参数/连接。
- 端口不存在、被占用、设备拔出明确报错；已连接后断开回退本地默认 shell，不自动重连；再次连接走上次目标（§25.4/§25.5）或打开已保存串口会话。
- 真实 COM/tty 枚举、驱动与硬件行为待实机验证。

### 25.9 保存会话、会话树、移除 Connect All、SSH 算法区（D66/D67）

**保存会话**

- 类型为 SSH、Telnet、串口、LOCAL（工作树 `SessionType`；LOCAL = 本机平台默认终端 Shell）；旧 SSH 会话配置兼容（缺类型按 SSH）。类型创建后固定，编辑已有会话不提供改类型；新会话创建时选择类型。LOCAL 不保存主机/端口/编码（固定 Unicode/UTF-8），只保存名称、图标、备注、终端外观/日志等通用项；打开时走平台默认本地 Shell 并沿用保存会话的标签复用规则。
- 会话树图标以**预设/自定义图标优先**；仅空或 generic `terminal` 才按保存会话类型取图标（SSH=`terminal` / Telnet=`globe` / 串口=`connect` / LOCAL=`terminal`），保证类型可区分（当前优先级见 `view/icons.rs::session_row_icon_name`，D66/D80 口径）。
- Telnet 保存标题、主机、端口、编码、本地回显；串口保存标题、端口、波特率/数据位/停止位/流控、编码、本地回显、回车发送序列；持久化高级设置 DTR/RTS/HEX display/发送换行/HEX 发送换行。Break 与 HEX 发送文本为即时操作不持久化；校验当前支持 None/Odd/Even。
- **会话页级配置与继承（D81）**：先选类型，编辑器导航随类型变化：SSH = General / Connection / Authentication / Login Script / Proxy / Tunnels / Appearance；Telnet = General / Connection / Appearance；串口 = General / Connection / Appearance；LOCAL = General / Appearance（无连接页、无编码）。General 只含 Folder / Session type / Name / Icon / Notes；Connection 页只含该协议连接参数（SSH/Telnet 主机/端口/编码，Telnet 本地回显；串口全部串口参数+编码）。每页（Connection / Authentication / Login Script / Proxy / Tunnels / Appearance）整页 Inherit/Custom：Inherit 只读跟随文件夹链（无文件夹默认值时用内置默认），Custom 以当前生效值为初值整页显式，并持久化页级显式标记（旧配置无标记按旧语义推断：SSH/Telnet/串口连接默认显式，SSH 存有用户名/认证/算法时认证页默认显式）。Authentication 页整体包含 Username / Auth method / 算法。非 SSH 不显示、不聚焦、不校验、不泄漏 SSH 专属页；新建草稿切换类型时清理 SSH 草稿。类型创建后固定；串口编辑器端口为手动文本输入。
- **文件夹默认值覆盖全部类型**：FolderProfile 的默认值包含共享页（Appearance/Terminal/Logging）与各类型专属页：SSH 连接/认证（用户名、认证、算法）/登录脚本/代理/隧道、Telnet 连接（主机/端口/回显/编码）、串口连接（全部串口参数+编码）；名称/图标/备注属于单个会话不做默认。文件夹编辑器保留共享默认值组，并在编辑已有文件夹时提供“会话默认值”入口（SSH/Telnet/串口）；入口以 Session Editor 的文件夹默认值模式编辑对应类型的默认值页（页级 Inherit/Custom 相对父文件夹，不涉及 General/Appearance/共享页），保存写回该文件夹后返回文件夹编辑器。
- **字符集列表与焦点**：内层字符集列表固定高度独立滚动（`max_h 176px`，内层收到 wheel 时 `stop_propagation`，内层到边缘也不滚外层）；选中/聚焦高亮只改变颜色/背景/覆盖式 `focus_ring`，不改变边框宽度、内边距、文字或控件布局；焦点框是绝对定位 overlay，编码行保留固定 1px border slot。具体细节与实机/截图边界见 §25.14。
- 快速连接里手动创建的 SSH/Telnet/串口连接支持两种另存：连接前点连接层面板“保存为会话”，连接后点工具栏“保存为会话”；都打开**预填的新建会话编辑器**，不直接落盘、不打断当前连接；保存后当前连接不改绑。
- 已保存会话在会话编辑器中管理；连接入口走 §25.4。
- **移除全部连接 / Connect All**：删除 Host 方法、菜单、会话树、Sessions Manager 入口；不做任何协议的一键批量连接，不留禁用占位或“即将支持”文案。旧 Stage A/E 的 Connect All 记录只是历史，不再作为现行功能/验收项。

**SSH 算法区（仅 SSH，D67）**

- 每个 SSH 连接/保存会话有 KEX、主机密钥、加密、MAC、压缩五类**有序允许列表**；每类可上移/下移调整优先级；界面只列**编译的 libssh2 实际支持**的算法（实际 55 项：KEX 12、HostKey 14、Cipher 15、MAC 11、Compression 3，其中 legacy 24；`ssh-dss` 不在目录，`rijndael-cbc@lysator.liu.se` 别名在目录内；`yshell-ssh/src/algorithms.rs` 已按当前编译构建核对）；算法区当前位于 Authentication 分节内且仅 SSH。
- 默认只启用现代算法：KEX 八项（`curve25519-sha256`、`curve25519-sha256@libssh.org`、`ecdh-sha2-nistp256/384/521`、`diffie-hellman-group16-sha512`、`diffie-hellman-group14-sha256`、`diffie-hellman-group-exchange-sha256`）；主机密钥 Ed25519、ECDSA、RSA-SHA2（含对应证书）；加密 ChaCha20-Poly1305、AES-GCM、AES-CTR；MAC SHA-2 系列（含 ETM）；压缩 `none`。
- 旧算法（目录内 legacy 24 项，如 `ssh-rsa`、CBC、Blowfish、RC4、CAST、3DES、HMAC-SHA1、HMAC-MD5 等；`ssh-dss` 不在目录）默认不启用，必须显式勾选并显示旧算法标记；具体可选名称以编译的 libssh2 实际支持为准。
- 每类分别设置 libssh2 偏好；客户端→服务器与服务器→客户端使用同一允许集合。
- 空列表、不受支持名称、客户端与服务器交集为空时报明确错误；不退回 libssh2 默认、不自动放宽到其它算法。
- 已保存会话中不再受运行库支持的算法：连接前报出具体算法名，不静默删除/替换。
- known_hosts 信任独立于算法允许列表；主机密钥算法允许列表只决定协商范围，不等于信任。
- 公钥认证签名算法不在该五类传输算法列表中。
- SSH 快速连接默认使用现代算法（已保存会话配置优先）；`SessionProfile.algorithms` 的 `None` 表示现代默认；算法默认/旧标记/错误文案/字段名及真实 SSH 夹具验证待测试/实机/截图回填；目录数量/名称已按当前编译构建核对。

### 25.10 旧入口与作废口径清单（D61/D63/D66）

- 删除：`Ctrl+O` Quick Connect、File 菜单 Quick Connect。
- 当前 File 菜单保留 New Window / New Local Terminal（`Ctrl+Shift+T`，见 `crates/yshell-gpui/src/view/menu.rs`）；New Local Terminal 当前代码为始终新开本地终端标签（不复用；`LocalAttachMode::TerminalNew`），自动测试已通过；实机/截图待验证。旧 `File→Quick Connect` 仅历史/作废，不作现行证据。
- 删除：Connect All 在菜单、会话树文件夹右键、Sessions Manager 与 Host 方法中的全部入口；不做任何一键批量连接。
- 作废旧单输入 Quick Connect 卡片（历史 560px 形态）/File 菜单入口；当前 GPUI 为本地 shell 之上的覆盖卡片（约 620px、圆角、遮罩，见 §25.2），legacy 单输入只在 Host `quick_connect_fields` 为空时兼容。作废“连接始终替换聚焦标签（已开始使用的终端也替换，不新开标签）”，改按 §25.4。
- 作废“只读历史段 / 冻结画面 / 保证保留全屏最后画面 / 跨段全局行号”，改按 §25.6。
- 不复活 `docs-old/` 或 WinUI/Fluent 原型；旧 Phase/Stage 验收记录不得作为本轮证据。

### 25.11 键盘、焦点、窄窗、i18n、可访问性

- **连接层可见时**：键盘/焦点归连接层（协议选择、对应字段、保存/连接/取消等）；其余命令不落到下方终端，`Ctrl+Q` 按既有全局规则。Esc/关闭只隐藏层，不清屏、不重启、不关闭标签。协议切换/Tab 顺序/字段焦点为设计/修复要求，当前细节编译与静态门禁已通过（2026-12-27），自动测试通过（2503 passed / 0 failed / 2 ignored），实机/截图待验证，不写成已实现。
- **`Ctrl+Alt+]`**：仅主窗口终端工作区、聚焦叶标签为可断开已连接远端终端时等价工具栏断开→回退本地 shell；modal/Quick Connect/文本输入/菜单/popup/Dock/工具窗等不触发，不是其它位置全局快捷键（详见 §25.13）。
- **工具栏**：五项按钮固定顺序、固定占位不隐藏；禁用按钮可读、无 hover/action，tooltip/aria 说明具体禁用原因（如本地 shell 不适用、连接中）；窄窗下五项保持可达；键盘 Tab/方向键/Enter 访问每个按钮与编码下拉当前项为设计要求。当前 GPUI 有工具栏 ChromeStop 停靠点，但完整键盘可达性/焦点顺序/快捷键及窄窗方案编译与静态门禁已通过（2026-12-27），自动测试通过（2503 passed / 0 failed / 2 ignored），仍实机/截图待验证；不写成已实现。
- **编码下拉**：触发框显示当前项，展开列出运行库编码目录并在当前项有选中态（沿用既有下拉的 `accent_soft`/勾选/语义，见 [`gpui-design-language.md`](gpui-design-language.md) §20）；只读 Host 投影，选择发 Host 调用不乐观；禁用时保留当前项占位但不可展开/不可改；键盘可达性与实际编码目录待验证。
- **断开标记**：断开角标 + 本地 shell 标记；不用标题变色、不用红色断字、不弹状态栏提示；状态不只靠颜色表达。
- **文案**：简体中文、直接、简洁、说人话；禁用原因用短句；不写营销语或长说明；新词条必须入 i18n 表（en-US 保留原 msgid 或对应词条），不新增未入库硬编码；协议名/算法名等保留原文。实际词条覆盖自动测试已通过；实机/截图待验证，不写成全部完成。
- **可访问性**：新按钮/下拉/协议表单/角标/本地 shell 标记/断开状态均应有 Role/aria/键盘可达与 tooltip（设计要求，当前自动测试已通过；实机/截图待验证）；不新增未验证的 UIA 承诺，按既有 a11y 规则实现并列入验收。
- **自动测试已通过；实机/截图待验证项（不写成已实现/已验证）**：MCP 授权/接管键盘可达、同步输入与统一编码的协同、Session Editor 各控件键盘可达性、串口编辑器端口枚举/刷新（当前在快速连接层提供，编辑器为手动输入）；New Tab 本地 shell 数据流已按代码接入，自动测试已通过；实机/截图待验证。
- **窄窗/DPI/多屏**：工具栏五项与连接层协议表单在窄窗下仍可操作、不溢出遮挡；具体尺寸/断点/实机结果编译与静态门禁已通过（2026-12-27），自动测试通过（2503 passed / 0 failed / 2 ignored），实机/截图待验证；不写未核实像素/截图。
- 工具栏只这五项，不新增 SFTP/分屏/查找入口；分屏时作用对象是当前聚焦叶标签。

### 25.12 最后标签关闭与 `window_close_requested`（D62 补充）

- 关闭当前窗口最后一个标签（单标签关闭；带活动连接的先经既有关闭确认，确认后执行）→ Host 移除该标签并把该窗口记为 `requested_window_close = window_id`，投影 `window_close_requested` 为 true；随后走正常窗口关闭流程退出该窗口（最后窗口仍按既有 quit/确认/resident_in_tray 规则；不留下空主窗）。
- **只有**右键/菜单“关闭所有标签（Close All Tabs）”（`scope=all`）在清空后创建新的本地默认 shell 新页面并保持窗口打开；Close All 清空/重开不设置 `requested_window_close`（或清除该请求）。
- MCP `close_tab` 保持重开新页的旧行为，不改为关窗。
- F6/Close Left/Right/Others、Close Disconnected 等非 Close All 清空也按最后标签关窗（`reopen_new_tab_on_empty` 仅对 all 为 true；确认路径同样保存该标志）；启动时空工作区或新页面创建失败的临时空态不误设 `requested_window_close`，不会误关窗。
- GPUI：主窗按投影 `window_close_requested` 一次性触发 `HostCommand::RequestCloseWindow`；`window_close_notified` 保证同一 episode 只触发一次、投影回落时复位，且与原生关闭 `close_request_pending` 防重；Close All 清空/开新页后会清除该信号，不重复关窗。

### 25.13 连接过程终端提示与 `Ctrl+Alt+]`（D61/D62）

- **Connecting 提示**：远程连接发起时，在本标签终端内容末尾追加 `Connecting to <host>:<port>...`（Telnet/SSH；串口使用可读端口参数标签如 `COM3 115200 8N1`）。每次连接尝试（新 runtime/重连/新标签）只显示一次；同一 runtime 的密码、主机密钥、键盘交互重试不重复追加。
- **established 提示**：实际建立成功（shell 已连接）后、在远程 banner/MOTD 输出之前显示 `Connection established.`，随后显示 `To escape to local shell, press 'Ctrl+Alt+]'.`；每尝试一次只显示一次，认证/主机密钥/键盘重试不重复；失败或取消不显示 established（丢弃待显示项）。
- 这两类提示只写入本地终端 grid/解析器（普通输出色），不发送远端，不写 transcript、不写 RX HEX/串口日志、不计入输出数据流；不主动清空旧屏，接在已有内容之后；SFTP 页无终端，跳过提示。
- **`Ctrl+Alt+]`**：仅在主窗口的终端工作区、聚焦叶标签是已连接且可断开的远端终端时生效（精确 ctrl+alt、无 shift/meta 的 `]`/bracketright），等价于工具栏“断开”→同一个 `DisconnectActiveSession`/Host `disconnect_active_session`→按 §25.4/§25.5 回退本地默认 shell；不是其它位置的全局快捷键。
- 当 modal、Quick Connect 连接层、文本输入、菜单/popup、Dock 焦点/拖拽、工具窗、串口 HEX 输入等占用键盘或不在终端工作区时不触发；连接提示第三行引用的 `Ctrl+Alt+]` 真实可用。

### 25.14 测试 / 实机 / 截图待验证项（自动测试已通过；未实机/未截图/未验收）

- Host 投影字段/启用条件与调用边界、连接层覆盖卡片/legacy 单输入、串口高级区位置与持久化/即时操作区分、编码目录与切换调用、SSH 算法目录/默认集合（实际 55 项：KEX 12、HostKey 14、Cipher 15、MAC 11、Compression 3，legacy 24；`ssh-dss` 不在目录，`rijndael-cbc@lysator.liu.se` 别名在目录内；`None`=现代默认）、断开角标/本地 shell 标记/断开文案、工具栏窄窗压缩方案、a11y 角色/快捷键；SFTP 工具栏最终策略（在线断开、重连有 retained target、在线标签新开标签重连、成功后显示新连接终端、编码不可用）按代码现状已核对（`protocol_connect.rs::reconnect_target_on_tab` 不再进入 SFTP 视图），自动测试已通过；实机/截图待验证。
- 自动测试已通过；实机/截图待验证（不写成已实现/已验证）：Session Editor 控件键盘可达性、MCP 授权/接管键盘可达、MCP/键盘/同步输入与统一编码协同、串口编辑器端口枚举/刷新（当前在快速连接层提供，编辑器为手动输入）、i18n 新词条实际覆盖等自动测试已通过；实机/截图待验证；New Tab 本地 shell 数据流已按代码接入，自动测试已通过；实机/截图待验证。
- 打包产物无 PowerShell 资源的实际清点；自动测试已通过（2503 passed / 0 failed / 2 ignored），编译与静态门禁已通过（2026-12-27），仍未实机/未截图/未验收；基本功能测试→实机/截图待执行，清单见 [`gpui-migration-plan.md`](../migration/gpui-migration-plan.md) §8。当前状态：**代码已落地，自动测试通过，未实机/未截图/未验收；不写已验证通过/已交付/已验收**。

## 26. 2026-12-28 本轮交互整改（用户决定；本轮源码改动，已编译未测试未实机）

> 状态：以下记录 2026-12-28 用户决定与对应工作树改动；**本轮已运行 cargo check --offline --workspace --all-targets 与 cargo build --offline --workspace 并通过，未运行测试或 cargo fmt，未实机、未截图、未验收、未重建发布物**。各项源码改动已完成并做只读静态复核，以下区分已落地行为与未验证项；不写成已实现/已交付/已验证。与 §20.8（枚举 segmented pill、数字 stepper）、§21.1（17 个静态工具、`session_run`）冲突处以本节为准，历史保留。

### 26.1 终端滚轮：即时跟手（已核对工作树 `main.rs` / `terminal_input.rs`）

- **默认体验**：移除 16ms 平滑队列与逐行 Host 往返；一次滚轮事件折算为整行后，立即以一次 `scroll_active_terminal_fast`（`TerminalInputAction::Scroll`）发给 Host，不排队、无 momentum/渐出动画；不再有“每行一次 Host 往返”的默认节奏。
- **行数折算**：`ScrollDelta::Lines(y)` 的 `y` 直接作为行数（Windows 后端已按系统滚轮行数换算，默认 3；不再乘 3）；`ScrollDelta::Pixels` 按活动终端逻辑单元高度折算（`cell_size().height / scale`；非有限/非正高度回退 `WHEEL_PIXELS_PER_LINE = 20.0`）。非有限/零增量忽略；小数余量跨事件结转到凑成整行（`WheelScroll` 只保留余量）；反向立即丢弃旧方向余量；结果钳到 `i32` 范围。
- **方向与边界**：正 = 向上/进入回滚，负 = 向下，与 Host 一致；上下界仍由 Host `scroll_active_terminal_fast` 夹取，Shell 不预判/不伪造位置；到顶到底行为不变。
- **取消余量**：终端按键、滚动条拖拽或点轨道跳转清空未凑整的小数余量（不再有 pending momentum 可取消）。
- **reduce motion**：滚轮即时且无动画，因此没有单独的滚轮 reduce-motion 分支；`[ui] reduce_motion` 仍控制弹层/对话框/面板等其它 GPUI 动效，两种取值下滚轮都是即时跟手。
- **旧行为**：Slint 的“只取方向 × ±3、16ms timer 逐行 drain、pending ±120”平滑队列不再是默认体验（旧实现/注释仅历史；旧平滑队列单测已由 `WheelScroll::take_lines` 新测试替换，只写未运行）。

### 26.2 Settings 信息架构与控件（已核对工作树：Terminal/General/Advanced 关键渲染与控件状态）

- **Terminal 页承载终端配置**：终端鼠标中键/右键、多行粘贴、超宽行、最大回滚行数、最大单元格数、恢复终端默认值都归 Settings → Terminal；**Advanced 不再放回滚缓冲等终端配置**，只保留诊断/运行时路径等只读信息（工作树 Advanced 的焦点链已无编辑项）。回滚缓冲等终端设置只在 Terminal 页找，不跨 Advanced。
- **数字项改为可输入文本框**（工作树已核对 `SettingsNumberField` / `SettingsNumberDraft`、数字字段焦点/键盘/选区/校验与 Host 草稿编辑映射、`settings_number_row` 渲染文本框与越界提示；已编译未测试）：字体大小、最大回滚行数、最大单元格数都可直接输入十进制整数，不再用只能 −/+ 的受限 stepper；支持光标移动、选区、全选、复制/剪切/粘贴；范围 6–72 / 100–1,000,000 / 100,000–100,000,000；空/越界显示简短就地提示且不向 Host 提交；合法输入只发既有 Host 草稿调用（`update_settings_appearance_font_size` / `update_settings_scrollback_lines` / `update_settings_scrollback_max_cells` 对应编辑），不乐观、不自行落盘；保存后字体大小应用于已打开终端。Enter 不提交数字草稿（沿用行焦点/保存流程）。
- **枚举项改为下拉选择器**（工作树已核对 `settings_choice_row` / `choice_menu_*` 下拉状态、高亮/锚点、渲染与 Host 编辑映射；已编译未测试）：语言、外观模式（随系统/浅色/深色）、终端鼠标中键/右键、多行粘贴、超宽行、SFTP 冲突动作、外部编辑器、MCP 监听地址等（工作树共 9 处枚举行）全部由右侧 segmented pill 改为触发框（当前值 + chevron）+ 浮层选项列表；当前项高亮/勾选，↑↓/Enter/Esc/Tab/外点关闭；只在选择时发既有 Host 调用（`set_ui_language`、`update_settings_appearance_mode`、`update_settings_sftp_conflict_action` 等），不乐观切换。旧 segmented pill/stepper 的渲染与焦点停靠不在生产路径。视觉沿用现有字体选择器/编辑器下拉，不新增控件体系。
- **文案收敛**：Settings 页只保留必要、简洁的说明，说人话、术语专业；不显示 Host 校验/持久化/投影等实现细节，不写冗长解释；错误/提示给最小必要信息（如 `6–72 像素，保存后应用于已打开的终端。` / `更改立即生效，无需保存。`）。旧兼容文案可留在本地化表但不渲染。
- **状态**：Terminal 页已实际使用 `settings_choice_row`（Auto-copy on select、中键/右键、多行粘贴、超宽行）与 `settings_number_row`（最大回滚行数/单元格数）+ 恢复终端默认值；General 的 Language 已用 `settings_choice_row`；Advanced 只读显示调试日志状态与日志目录（开关在 General）；9 处枚举均走 `settings_choice_row`，旧 segmented/stepper 渲染不在生产路径。以上为工作树核对；已编译、未测试、未实机、未截图，旧兼容文案/测试的清理以最终工作树为准，不写成已完成/已验收。

### 26.3 Session Editor（已核对工作树：枚举下拉、鼠标拖选、分区一行描述）

- **视觉与 Settings 一致**：沿用 Settings 的配置行/输入框/开关/下拉；工作树已核对把 Session Editor 的枚举控件（会话类型、认证方式、串口参数、Telnet 回显、字符编码、隧道类型、私钥/代理、图标、方案 fallback 等）迁到与 Settings 一致的触发框 + 下拉浮层（`EditorChoiceDropdownKind` / `EditorChoiceDropdown` 状态/模型与 `session_editor_dropdown_row` / `session_editor_choice_dropdown` 渲染；选择只走既有 Host 调用、等投影，不乐观）。六个分区（General/Authentication/Login Script/Proxy/Tunnels/Appearance）新增与 Settings 标题层级一致的一行描述（`SessionEditorSection::description()` 在内容头部渲染）。
- **单行输入框标准编辑**：支持全选（Ctrl+A / 右键 Select All）、光标移动（方向键/Home/End/单词跳转）、Shift 选区/鼠标拖选、复制/剪切/粘贴；掩码字段继续禁止复制/剪切；不改变既有 IME/校验/保存语义。鼠标拖选已接：文本单行输入框 canvas 按下记录锚点，window mouse move 扩选、mouse up 结束，保存中不扩选（`text_dragging`）。
- **提示精简**：只留必要说明，删除技术实现与内部流程措辞；错误/禁用原因短句，不新增长 helper。
- **状态**：枚举下拉、鼠标拖选与分区一行描述已在工作树核对；**其余长提示/实现措辞的清理范围以最终工作树为准**，不写成全部完成；已编译、未测试、未实机。

### 26.4 菜单前导槽与左右工具条（已核对工作树 `menu.rs` / `shell.rs` / `assets.rs` / `icons.rs`）

- **统一前导槽（规则覆盖所有弹出/右键菜单）**：每个非分隔菜单行都预留与可勾选项一致的 12px 前导槽；可勾选项画 ✓ / 空占位，普通项放图标或留空，标签起始位置一致；图标与 ✓ 不同时出现；禁用图标用 `text_disabled`，选中/悬停着色沿用现有规则；常见项补图标。编码菜单、快捷连接协议选择等纯选择列表沿用当前项 ✓。
- **主壳已落地范围**：`menu.rs::MenuItem` 增加 `icon: Option<&'static str>`（`debug_assert` 已注册资产）；Top/Tab/Terminal/Sessions/Panel 菜单共 64 处图标前导；`shell.rs` 的 Shell popup 行统一 12px 前导槽（有图标画图标、无图标按可勾选项画 ✓/空占位）；`assets.rs` 新增 `info`、`power` 两个图标（`ICONS` 51 个），`view/icons.rs` 计数断言同步为 51。
- **范围边界**：其它工具窗/管理器自绘菜单与文本右键等沿用各自既有样式（部分已有图标前导），本轮未统一；不写成“全部菜单已统一”。
- **左右工具条分组（按 Slint 行为）**：`shell.rs::tool_stripe_rows` 按 Top 组（LeftTop/RightTop）→ 仅当 Bottom 组非空时一条 13px 高槽内 1px 发丝分割线（20px 宽，`theme.border`）→ Bottom 组（LeftBottom/RightBottom）→ 弹性占位 → 仅当 Corner 非空时角分割线 → Corner 组（BottomLeft/BottomRight，固定底部）。**只有上半组（Bottom 为空）时隐藏 Top/Bottom 分割线**；空槽不伪造按钮。默认布局：左 = Sessions + SFTP，右 = Tunnels/Quick Commands + Transfers。新增 `tool_stripe_rows_keep_top_and_bottom_together_above_the_corner` 单测只写未运行。

### 26.5 MCP：移除命令执行、按键式输入与仅 SSH 的 SFTP 工具（已核对工作树 `yshell-mcp` / `yshell-app`）

- **移除命令执行**：删除 `session_run` 工具、`METHOD_SESSION_RUN`、`IpcResult::SessionRun` 与 Host `dispatch_session_run` 轮询等待循环；MCP 不再有“发送命令并等待 quiet/regex/timeout/自动 Ctrl+C”的 command-runner，也不再有 `append_newline` 参数。`session_output` 只读、不等待、不执行。
- **文本 = 模拟按键，不默认回车**：`session_input` 逐字符按目标会话当前编码/键盘模式发送字面文本，永不追加 Enter、不等待输出；要提交/控制程序，先 `session_input` 文本，再 `session_send_key`（`enter`/`tab`/`escape`/`backspace`/方向/`home`/`end`/`pageup`/`pagedown`/`f1–f12`/`insert`/`space`/`ctrl+c`/`ctrl+d`/`alt+…` 等）。文本控制字符/私用区字符走 `send_key`（`session_input` 报 `invalid_text`）；空文本拒绝；不可编码字符整批拒绝、不发送任何字节（先 `mcp_validate_typed_text`，再整批编码，再一次写入）；传 `append_newline` 返回 `invalid_arguments`。
- **连接未完成拒绝 MCP 输入**：`session_input` / `session_send_key` 先过 `mcp_require_connected_terminal`（`SessionState::Connected` 且 blocker 为 `none`；已连接的本地终端也可键入）；SFTP 工具经 `mcp_ssh_sftp_config_for_tab` 做同类连接检查（还要求非本地、非 provider 的真实 SSH 终端）；connecting、password/host-key 阻止、disconnected/failed 对键入返回结构化 `not_connected`，SFTP 的 local/telnet/serial/provider 返回 `unsupported_session`（均含 `state`/`blocker`/`tab_id`），**不发送任何输入/按键**，避免只执行后半段。agent 先 `get_session`/`list_sessions` 看 `state="connected"`、`connected=true`、`blocker="none"`。
- **SFTP 上传/下载（仅 SSH）**：新增 `sftp_upload` / `sftp_download`（`METHOD_SFTP_UPLOAD` / `METHOD_SFTP_DOWNLOAD`，返回 `IpcResult::SftpTransfer`）。要求已取得控制且目标在允许控制的用户连接范围（`mcp_require_control` + `mcp_allow_control_tab`）；只接受**已连接、非 provider 的真实 SSH 终端标签**（local/telnet/serial/provider、非终端/SFTP 视图 → `unsupported_session`；连接未完成 → `not_connected`；缺 `tab_id` 等 → `invalid_arguments`）。参数为 `tab_id` + 关联的显式本地/远端文件路径：upload 的 `local_path` 必须是可读普通文件，download 的本地路径不能是目录；`remote_path` 规范化后必须是文件路径而非目录（末尾 `/`、根 `/` 拒绝）。
- **覆盖策略**：默认 `overwrite=false` 使用 SFTP `Skip`（不覆盖已有文件）；只有显式 `overwrite=true` 才使用 `Overwrite`；`overwrite` 非布尔报 `invalid_arguments`。
- **队列与结果**：转交既有 SFTP worker / 传输队列（与 GUI Transfers 同一队列）；返回 `transfer_id`、真实队列状态（queued/running/paused/completed/failed/cancelled 等，不是“已完成”承诺）、`local_path`/`remote_path`/`overwrite`/`policy`/`completed`；完成情况在 gTerm Transfers 中查看，调用不等待；入队失败返回 `sftp_queue_failed`。
- **权限**：沿用 MCP 控制授权与用户连接开关；`sftp_upload`/`sftp_download` 同时受“控制用户连接”和“控制授权”约束（只读查看开关不单独放行写入）。
- **边界文案**：`MCP_BOUNDARIES_TEXT`、`get_mcp_info`、工具描述/输入 schema 已同步；明确“能：已连接终端按键式交互、查看状态/回滚/截图、已连接 SSH 标签上的 SFTP 上传下载、断开/复制标签；不能：GUI 代填密码/接受主机密钥、向连接未完成/被阻挡的会话输入、输入文本自动回车执行命令、控制隧道、在 local/telnet/serial 上传下载、无 GUI 运行、多 agent 同时控制”。Host `mcp_status_detail` 把边界文案投影为 `settings_mcp_boundaries_text` 供 Settings→MCP 显示。工具总数 17 → **18**；`tools/list` 免 consent 的静态描述仍成立。
- **状态**：以上均工作树源码改动（含新增协议/HTTP/Host 单测，只写未运行）；本轮已编译、未测试、未实机、未截图。

### 26.6 附：Windows MSI 卸载（非主壳交互；本轮已核对 `packaging/windows/gterm.wxs` / `xtask/src/installers.rs`）

- 交互式卸载（应用和功能或 `msiexec /x`）保留 Maintenance 流程，选择 Remove 进入 `GTermUninstallDlg`：复选框“Keep my settings and session data”默认勾选；显示默认数据目录，并说明 `--config-dir` 自定义目录不删；Back/Cancel 可返回/取消。
- 只有清空复选框（`GTERM_DELETE_USER_DATA=1`）且是真正完整卸载（`REMOVE=ALL` 且非升级替换 `UPGRADINGPRODUCTCODE`）时，才用 `util:RemoveFolderEx` 删除当前 Windows 账号默认数据目录 `[PersonalFolder]gTerm`（标准为 `%USERPROFILE%\Documents\gTerm`）；**升级不清理**；其它 Windows 账号数据不删。静默 `/qn` 不弹窗、默认保留，自动化需显式设置 `GTERM_DELETE_USER_DATA=1`。
- 边界：提升安装上下文解析 `PersonalFolder`，Documents 重定向（如 OneDrive）或换管理员账号卸载时可能删除不到实际数据而遗留；只有 Windows MSI 有该交互/清理，deb/rpm、DMG、portable 没有，按平台常规卸载并保留用户数据。
- 状态：**未构建 MSI、未运行卸载流程、未实机**。

### 26.7 本轮验证状态与边界（不要当成已完成）

- 本轮已运行 cargo check --offline --workspace --all-targets 与 cargo build --offline --workspace 并通过；**未运行测试，也未 cargo fmt**；工作树改动（含新增单测）均未执行，未实机/未截图/未验收、未重建发布物。新增单测只写未跑，不写“通过”。
- 待验证：真实鼠标滚轮/触控板、DPI 缩放后行高折算、方向/边界/reduce motion 即时跟手与按键/滚动条清余量；Settings 数字框渲染/选区/粘贴/越界提示/Host 草稿保存、枚举下拉键盘与屏幕左右翻转、旧 stepper/segmented 不再渲染；Session Editor 下拉、鼠标拖选、标准编辑与提示文案；主壳/工具窗菜单前导槽对齐与全部图标资产、Top-only 隐藏分割线、角按钮固定底部；MCP `tools/list` 18 工具、无 `session_run`、`session_input` 不回车 + `send_key`、连接中/受阻/本地拒绝且无部分发送、SSH-only SFTP 上传下载、`overwrite=false` Skip 与 `true` Overwrite、权限/队列真实状态、Settings 边界文案；MSI 交互式保留/清除、取消、升级不清理、`/qn` 默认保留、`--config-dir` 不删、重定向 Documents 边界。未验证前不写成已实现/已交付/已验证。

---

## 27. 2026-12-29 MCP 会话级授权、无窗口创建与 AI 控制视觉（用户决定；工作树源码改动；已通过编译检查与相关定向测试，未实机/未截图/未验收）

> 状态：以下记录 2026-12-29 用户决定与工作树实现；文档仅按当前工作树只读核对（整合后复核）。**已运行 cargo check --offline --workspace --all-targets、cargo build --offline --workspace、cargo fmt --all -- --check 及相关定向测试并通过；未运行全量 workspace 测试与 clippy 门禁，未实机、未截图、未验收**；不写成已实现/已交付/已验证。规则/视觉见 [`gpui-design-language.md`](gpui-design-language.md) §22；范围/决策见 [`yshell-current-status.md`](../product/yshell-current-status.md) §2.20、D75–D77；模块接线见 [`overview.md`](../architecture/overview.md) 末尾 2026-12-29 增补。与 §21.1/§21.2/§26.5 冲突处以本节为准（历史保留）。

### 27.1 会话级授权语义

- **模型**：同一时刻仅一个活动 AI 控制（带 `tab_id`）与一个待审批请求；授权记录（grant）按 `(conversation_id, tab_id)` 保存并带 TTL。旧“单 client 全局控制锁”“批准一次后全局有效”口径作废。
- **`request_control`**：必填 `tab_id`（缺失/空 → `invalid_arguments`；非终端 tab → `not_found`；不允许控制的用户连接 → `user_connection_denied`），可选 `conversation_id`（缺省回退 MCP client/session id）、`agent_name`、`agent_icon`。无有效 grant 且目标已连接时弹主窗授权（`mcp_auto_approve_control=true` 时直接授予）；允许后写入 `(conversation_id, tab_id)` grant、写入活动控制（含 tab/agent 信息）并完成 pending 回复；同一对话同一 tab 在有效 grant 内再次调用（**必须再次调用**）跳过手动弹窗直接授予；无有效 grant 时目标必须已连接且无阻挡，否则结构化 `not_connected`。
- **`release_control`**：只清除活动控制，**保留 grant**；提供 `tab_id` 时须与当前活动 tab 一致。用户从状态栏点击 Exit（`exit_mcp_control`）结束活动控制并撤销当前活动 grant（与 release 区分；同时取消待审批并回复 `control_denied`，其它 conversation 的 grant 不动）。
- **审批超时**：`mcp_consent_timeout_secs`（默认 60，1–3600）由 Host tick 检查 pending 截止时间并自动回复被阻塞的 MCP 调用；`mcp_consent_timeout_allow` 默认 false（超时拒绝），为 true 时超时按允许处理；超时按允许处理也不持久化全局自动批准设置。`mcp_auto_approve_control` 仍保留为全局显式跳过审批选项。授权弹窗没有 “Don’t ask again”。
- **错误**：缺参 `invalid_arguments`；另一 client 持有活动控制 `control_held`；已有 pending `approval_pending`；无活动控制 `control_required`；拒绝/超时拒绝/Exit 取消 `control_denied`；无有效 grant 且断开会话请求控制 `not_connected`；用户连接不允许控制 `user_connection_denied`；连接/复制/重连失败分别 `connect_failed`/`duplicate_failed`/`reconnect_failed`；目标 tab 缺失或 pending 目标消失 `not_found`（pending 期间目标 tab 消失由 tick 回复 `not_found` 并清除弹窗）。
- **清理**：`mcp_tick_at` 清理过期 grant、已关闭 tab 的 grant，以及 tab 已不存在的活动控制/pending（断线但 tab 仍存在的控制保留）；用户关闭 tab 时移除对应 grant/活动控制；MCP client 断开时清理其活动控制/pending、保留 grant 以便同对话重连复用（`release_mcp_control_for_client`）。

### 27.2 创建 / 复制 / 重连 / 无窗口开窗

- **`connect_saved`**：不再预要求活动控制（仅当另一 client 持控制时 `control_held`）；调用即进入会话级授权 pending（`kind=create`，全局 auto approve 时直接创建）。弹窗目标标题/详情来自保存会话 profile；允许后实际创建/打开，标记 AI 来源，写入新 tab 的 grant 并把当前 agent 设为该 tab 的活动控制；拒绝/超时拒绝不创建 tab（回复 `control_denied`）。成功返回 `TabOpened`。
- **`duplicate_session`**：同样对新复制会话授权（`kind=duplicate`，auto approve 直接复制）；目标标题/详情取源 tab；允许后实际复制、标记 AI 来源、写入新 tab grant 并设为活动控制；拒绝/超时拒绝不创建新 tab。成功返回 `TabOpened`。
- **`reconnect_session(tab_id)`**（新增工具）：要求调用 client 当前活动控制该 tab（否则 `control_required` / `control_held`）；仅断开的可重连目标走保留目标直接重连，无需新的用户授权；成功返回 `TabOpened`（可能同 tab，也可能按既有路由在新 tab 打开；新 tab 时活动控制/grant 随结果 tab 迁移，工作树核对）。断线时活动控制与 grant 保留（若此前未 release）；若已 release，agent 须再次调用 `request_control(tab_id)`，有效 grant 使其免手动弹窗（即使 tab 已断开也可自动授予），然后再调用 `reconnect_session`。没有有效 grant 的断开会话不能新请求授权（先需连接时的授权记录）。
- **无窗口开窗**：无任何 Shell 窗口时，创建/授权（`request_control`、`connect_saved`、`duplicate_session` 及其允许路径）与 `reconnect_session` 会在 runtime 记 open-window 请求；`HostService` tick 消费后仅当 `shell_registry.total_windows()==0` 才推 `ShellCommand::OpenWindow` 请求 Host 打开 GUI 窗口，已有窗口不额外开。

### 27.3 工具与协议（18 → 19）

- 新增 `reconnect_session`（`METHOD_RECONNECT_SESSION` → `IpcResult::TabOpened`）；`tools/list` 由 18 增至 **19** 个工具。
- `request_control` 输入 schema：必填 `tab_id`；可选 `conversation_id`、`agent_name`、`agent_icon`。`release_control`、`connect_saved`、`duplicate_session`、`session_*`（含 `session_input`/`session_send_key`/`session_output`/`session_status`/`session_scroll`/`session_screenshot`/`disconnect_session`）及 SFTP 工具描述同步为“会话级授权；grant 复用仍需调用 `request_control`；无窗口会开窗；审批超时/断开重连”等口径。
- **Harness 身份**：`agent_name` 去除控制字符、trim、上限 80 字符；`agent_icon` 仅接受内嵌图标名（`[A-Za-z0-9_-]{1,32}`）或小型 `data:image/{png,jpeg,webp,gif};base64,...`（Host 校验长度/字符；未知或无效丢弃，不联网抓取）。MCP `initialize.clientInfo` 的 `title` 优先、否则 `name` 作为缺省 agent name，`icons[0].src` 作为缺省 agent icon；只注入 `request_control`/`connect_saved`/`duplicate_session` 中未显式传入的字段，显式工具参数优先。
- **`MCP_BOUNDARIES_TEXT`**：更新为会话级授权、同一对话有效期内再次 `request_control` 免手动弹窗（release 后 grant 仍在）、断开会话需先有有效 grant 再 `request_control` 后 `reconnect_session`、创建/复制会先做会话级授权且无窗口会开窗、允许后自动控制新会话、仍不能跳过 `request_control`/跨会话复用授权/代填密码或接受主机密钥/控制隧道等；`get_mcp_info.boundaries` 返回该文案。*工作树核对（待整合确认）*：`mcp_status_detail` 现返回监听地址/失败原因等状态详情，占用既有 `settings_mcp_boundaries_text` 投影槽，不再把边界长文案展示到 Settings；`settings_mcp_boundaries_text` 的旧语义按最终整合工作树为准。

### 27.4 统一异步回复与无窗口开窗链路

- MCP 工具调用统一走 `handle_mcp_request_with_reply(request, reply)`：`mcp_server.rs` 的 `McpInbox::drain` 对 `McpJob::Handle { request, reply }` 调用 Host 方法；普通工具同步处理后立即经 reply 回复；`request_control` / `connect_saved` / `duplicate_session` 进入 pending（保存 `reply: mpsc::Sender<IpcResponse>`），在允许 / 拒绝 / 超时 / 自动授予时发送最终回复，不阻塞 UI 线程。旧 `BeginControl` / 旧桥专用同步等待路径移除；旧的同步 `handle_mcp_ipc` 对这三个异步方法返回 `internal`（提示必须走异步授权路径）。
- `HostService::supervisor_tick` 每 tick 调 `runtime.mcp_tick(Instant::now())` 处理审批超时与清理，并取 `take_mcp_open_window_request()`；仅 `shell_registry.total_windows()==0` 时推 `ShellCommand::OpenWindow`，已有 Shell/窗口不重复开。runtime 在需要弹授权 / 创建 / 重连时置 open-window 请求；不改变既有无窗口启动 / 托盘规则。
- Settings：`runtime_dispatch.rs` 新增 `update_mcp_control_grant_minutes`、`update_mcp_consent_timeout_secs`、`set_mcp_consent_timeout_allow` 三个 Host 方法（字符串十进制 / 布尔参数），`runtime/mcp.rs` 即时写入 `config_document.ui` 并落盘（值变化才保存），返回投影；配置读取对 `mcp_control_grant_minutes` / `mcp_consent_timeout_secs` 的 0 回退默认、越界 clamp（1–1440 / 1–3600）。Settings 三个控件不参与 Save 草稿。

### 27.5 Settings → MCP 与投影字段

- 新增控件：**会话授权有效期**（分钟，默认 60，1–1440，文本框）、**审批超时**（秒，默认 60，1–3600，文本框）、**超时处理**（下拉 Deny/Allow，默认拒绝；`set_mcp_consent_timeout_allow`）。数字为文本框：只接受十进制整数；空/非法/越界就地简短提示且不提交；Enter 提交 `update_mcp_control_grant_minutes` / `update_mcp_consent_timeout_secs`（`HostArg::Str`）并等待投影回显，不乐观改值；下拉同理等投影。Settings 既有四开关（Enable MCP / View user connections / Control user connections / Auto-approve control）保留，`mcp_auto_approve_control` 仍是全局显式跳过审批。
- 投影新增/调整（Host `AppProjection` → wire `ShellProjection` → GPUI `ShellState`）：`mcp_controlling_agent_name`、`mcp_controlling_agent_icon`、`mcp_controlling_tab_id`、`mcp_consent_agent_name`、`mcp_consent_agent_icon`、`mcp_consent_target_title`、`mcp_consent_target_detail`、`mcp_consent_kind`、`mcp_control_grant_minutes`、`mcp_consent_timeout_secs`、`mcp_consent_timeout_allow`；Settings 镜像 `settings_mcp_control_grant_minutes_text`、`settings_mcp_consent_timeout_secs_text`、`settings_mcp_consent_timeout_allow`。`mcp_controlling` 改为按当前投影窗口 active tab 计算（`mcp_controlling_for_tab`，前景终端氛围/退出口）；`mcp_controlling_tab_id` 为当前活跃 MCP 控制的目标 tab（可后台）；`mcp_consent_visible` 仍由 Host pending 驱动。

### 27.6 UI 视觉与授权弹窗

- **终端 / 分屏控制指示**：前景受控终端四周为蓝紫柔光氛围（固定 AI 蓝 `#5B8CFF` / 紫 `#A66BFF` 的内向 inset shadow；无硬边框、无实色色条、无动画）；右上实心 accent ribbon 显示 `{agent} 正在控制终端`（空名回退 `AI 正在控制终端`）+ close 图形；`Role::Button`，aria/tooltip `退出 AI 控制`，点击发 `exit_mcp_control`；`ChromeStop::StatusMcpExit` 保持，F6 + Enter/Space 可退出且在 ribbon 上画 `focus_ring`。除 ribbon 外纯绘制、不拦截点击/键盘/滚轮/IME；Quick Connect 覆盖时隐藏；单窗格 / split 根分别由 `controlling_indicator` 渲染。
- **受控 Tab**：由 `mcp_controlling_tab_id` 定位，即使该 tab 未选中/在后台也显示：accent 描边 + accent_soft 底 + 内发光 + 关闭按钮前的 14px 蓝紫双星 `sparkle` 图标（1.8s opacity 0.55↔1.0 轻闪；`reduce_motion` 静态 0.95）；不再用文字 badge 或整块扫光带；普通 `ai_origin` 的 “AI” 标记只在未受控时显示；Tab 上不显示 “本地 shell” 徽标。
- **状态栏**：移除 AI 控制退出 chip；底部不再显示任何 AI 控制/退出文案，统一由终端顶部 ribbon 结束控制。Host 授权成功的状态文案同步为 “AI control is active. Exit from the badge at the top of the terminal.”。
- **授权弹窗**：主窗最上层全窗 scrim + 居中 500px 卡片（`view/mcp_control.rs`）：28px 头像 + harness 名称 + 请求类型（control/create/duplicate）→ 标题 → 目标会话标题/详情 + 仅授权这个会话 → 能力说明 → 保留分钟/超时秒数及超时允许/拒绝两行 → footer Reject/Allow；默认焦点 Reject、Esc/遮罩拒绝、Enter/Space 仅激活焦点、Tab 仅 Reject↔Allow、无 “Don’t ask again”、2s 防重、不乐观关闭；提交 `resolve_mcp_consent([accept, false])`。
- **头像**：`data:image/...` 经 `plugin_ui::decode_png_base64` 本地解码，按线程缓存（有界，失败也缓存）；未知/空/失败回退内嵌 `code` 图标，不联网抓取，不新增 SVG。头像/名称同时用于授权弹窗与终端右上 ribbon。
- **旧口径覆盖**：§21.1 的 480px 卡片/复选框/旧状态机、§21.2 的 `controlling_glow` 渐变边框/呼吸/accent chip、§26.5 的 18 工具与旧授权描述均为历史时点，以本节及 §22 为准（历史保留）。

### 27.7 证据与未验证边界

- **已核对（只读当前工作树，并行改动可能仍在落盘）**：`crates/yshell-config/src/schema.rs` 三个配置字段/默认值/范围；`crates/yshell-app/src/runtime/mcp.rs`（active/pending/grants、Exit/release、超时 tick、创建/复制/重连、清理、请求/回复）；`crates/yshell-app/src/mcp_server.rs` 与 `handle_mcp_request_with_reply`；`crates/yshell-app/src/host/service.rs` tick 开窗；`crates/yshell-app/src/runtime/projection.rs`、`crates/yshell-gpui-wire/src/projection.rs`、`crates/yshell-gpui/src/terminal_frame.rs`、`view/state.rs` 字段映射；`crates/yshell-mcp/src/{http,protocol}.rs` 工具/schema/身份注入/边界文案；`crates/yshell-gpui/src/view/{mcp_control.rs,settings_dialog.rs,shell.rs}` 新视觉与设置控件。**但未运行编译/静态门禁/测试**（状态已通过编译检查与相关定向测试，未实机/未截图/未验收）。
- **未验证**：未实机/未截图/未验收；未验证真实弹窗渲染/焦点与 Tab 环/Esc/遮罩/Enter 行为、500px 卡片在窄窗/DPI 下的布局、头像 data URI 本地解码/缓存/失败回退与内嵌图标、状态栏 chip 与指示器在浅深主题/分屏/Quick Connect 下的显示、Settings 三个新控件键盘/校验/投影回显、Host tick 超时真实触发与 `mcp_consent_timeout_allow`、无窗口时自动开窗及已有窗口不重复开、`connect_saved`/`duplicate_session` 允许后自动活动控制与拒绝不建 tab、`reconnect_session` 同/新 tab 返回、Exit 撤销 vs release 保留、工具 19 个 `tools/list` 与边界文案、以及工作树最终整合。**未验证前不写成已实现/已交付/已验证**。

---

## 28. 2026-12-30 墨纸主题与统一表单体系（用户需求；工作树实现）

> 范围：全局浅/深色主题 + Settings、Session Editor、Folder Editor、Theme Manager 编辑器、Logging、Proxies 编辑器、Private Keys 子表单、Quick Commands 编辑卡片、Known Hosts 添加/编辑表单。  
> 视觉/规则： [`gpui-design-language.md`](gpui-design-language.md) §23、[`form-pages.md`](form-pages.md)。本轮只改视觉、分类、文案与必要的共享组件，不改协议、Host 动作语义、保存/取消/焦点/键盘路由。

### 28.1 全局墨纸双主题

- **宣纸 Light**：`window_bg #ecedea`、`surface_bg/menu_bg/overlay_bg #fafaf8`、`border #dedfd9`、`control_bg #f0f0ec`、`input_bg #ffffff`、`text_primary #1a1c1e`、`text_secondary #454b51`、`text_muted #5e6872`；暖石底 + 纸白卡片 + 石墨文字。
- **墨曜 Dark**：`window_bg #0d1014`、`surface_bg #141920`、`menu_bg/overlay_bg #1a2029`、`border #27313d`、`control_bg #202732`、`input_bg #0e1319`、`text_primary #e9eef4`、`text_secondary #b5c0cd`、`text_muted #8996a6`；底/内容/浮层三级台阶，低饱和冰蓝 accent。
- **强调色**：默认雾蓝（light `#2e5d80` / dark `#93b9e0`）；六个预设全部降饱和：Teal `#1f6f6d/#77c6c2`、Purple `#69528f/#b3a1d8`、Green `#2e6b50/#84c9a6`、Orange `#955520/#e1a778`、Magenta `#88466d/#d9a1c5`。`yshell-ui` 默认/预设与 `AppThemeState` 默认同步；Host 动作和投影协议不变。
- 状态色 light `#18794e/#9c5800/#bc2f3a`、dark `#5fd39a/#e8b45f/#f27d82`；终端渲染颜色仍由 Host 终端主题决定。
- 对比度门禁继续由 `view::theme::tests` 锁定；新色板保持主文字 AAA、次/说明 AA、accent/状态色 ≥4.5:1、禁用 ≥2.5:1、wash 柔和。

### 28.2 共享表单组件与分类

- **组件入口**：`view/settings_style.rs`（保留历史模块名）提供 `group`、`divider`、`toggle_row`、`input_row`、`switch_control`、`form_control_surface`、`form_button`/`FormButtonTone`、`form_footer`、`form_page_header`、`form_section`、`form_content_body`、`form_nav_rail`、`form_nav_header`、`form_nav_group_label`、`form_nav_item`。所有尺寸/间距/颜色来自 `theme.rs` token 和共享常量（导航 188、内容页边 28、控件高 32、按钮高 30、圆角 6/卡片 10）。
- **骨架**：原生工具窗 full-bleed，左导航 188px + 页头（22px 标题 + 可选 12.5px 说明）+ 可滚动分区（12px 分区标题 + 卡片）+ 56px 左右页脚。内嵌回退保留居中卡片。
- **字段五类**：Switch（36×20，整行可点，`Role::Switch` + `aria_toggled`）、Choice（32px 触发框 + 下拉浮层）、Value（32px 输入框，240–320px；数字短值 150px，就地一句校验）、Action（30px 主/次/危险按钮）、Info（右对齐只读值）；色板/终端预览为特殊视觉子面板。
- **Settings 导航信息架构**：`ALL` 重排为 `General → Appearance → Terminal → SFTP → Security → MCP → Advanced`（键盘 ↑↓/Tab 循环同序）；显示分组为「应用 / 访问 / 系统」。Tab 枚举/标签/描述与 `settings_style::form_nav_item` 选择态（2px accent 标记 + accent_soft 底）一致。
- **页面**：
  - Settings 七页：通用（启动/确认/界面/诊断）、外观（主题/终端外观）、终端（交互/回滚/重置）、SFTP（文件浏览/传输）、安全（主密码/已存条目）、MCP（服务器/权限/状态）、高级（诊断）。
  - Session Editor：统一页头、左导航、分区卡片、32px 输入/选择、30px 按钮、共享页脚；General/Auth 文案精简，字符编码/认证字段仍走 Host 草案。
  - Folder Editor：原生页头 22px + 一句说明、三组 `form_section` 卡片、32px 输入/选择、30px 按钮、共享页脚；保留页级 Inherit。
  - Theme Manager 编辑器：22px 页头 + 固定预览区 + Name/Role colors/ANSI colors 卡片 + 共享输入/按钮/页脚；预览功能不动。
  - Logging：22px 页头、Destination/Options 卡片、32px 输入、共享开关与页脚；Stop Logging 改 Primary（非破坏性操作不占危险语义）。
  - Proxies / Private Keys / Quick Commands / Known Hosts 添加/编辑表单：使用同一页头/分区数量/输入/按钮/页脚/卡片语言；保留各自原生/内嵌尺寸、焦点链、键盘提交、右键文本菜单、Host 动作、错误与测试反馈槽位。

### 28.3 文案与本地化

- 删除复述标签、实现自述（Host/投影/草稿/持久化）和冗长兼容说明；标签为名词短语；说明最多一句，中文 ≤24 字、英文 ≤70 字符；错误保留“错在哪 + 怎么办”。安全提示（主密码不可撤销、私钥口令仅写缓冲、删除不可撤销）保留必要信息。
- 新增/修改的 GPUI UI 英文串已补入 `view/i18n.rs` 中文表（导航分组、页头说明、字段说明、错误、Known Hosts/Quick Commands/Logging 等）；Theme Manager/Proxies/Private Keys 的本地 `*_tr` 表同步补齐。未新增未入库翻译串。

### 28.4 验证与边界

- **代码/定向验证**：`cargo check --offline -p yshell-gpui --target-dir target` 通过；`cargo clippy --offline -p yshell-gpui -p yshell-gpui-wire -p yshell-gpui-host -p yshell-ui --all-targets --all-features --target-dir target -- -D warnings` 通过；`cargo test --offline -p yshell-gpui --target-dir target` **1184 passed / 0 failed / 1 ignored**；全 workspace `cargo test --offline --workspace --locked --target-dir target` 全部测试二进制 ok（**2645 passed / 0 failed / 2 ignored**，56 个测试二进制）；`cargo fmt --all -- --check` 通过；最终 `gterm-ui` 构建通过。
- **实机截图**：证据保存于 `crates/yshell-gpui/docs/form-ink-paper-*.png`，含浅/深色 Settings 通用、外观、Session Editor 通用与 Folder Editor 新建（浅色）；截图使用 `gterm-ui` 构建 + 隔离 `tmp` 配置 + `PrintWindow` 按可见边框裁切（Windows 96 DPI）。
- **未验证/边界**：仅 Windows 96 DPI 实机；DPI≠1、多屏、macOS/Linux 未验证；Host 数据显示的未知/动态错误文本仍按 Host 原文；Theme Manager 当前 Host 投影只含 Name + 角色色 + ANSI 色，无字体/其他分区；未修改任何协议/后端业务语义。

---

## 29. 2026-12-31 全应用主壳与弹窗视觉升级（用户需求；工作树实现）

> 范围：主窗口全部 chrome（菜单栏、连接工具栏、标签条、工具条、Dock 头/空态、状态栏、菜单/右键、Quick Connect）与弹窗（About、Text/Confirm、CloseTabsConfirm、Find、Keyboard Shortcuts、Auth 认证、MCP 授权/状态 chip，以及 §29.4 的 Sessions Manager、SFTP 深层对话框与关闭确认）。规则见 [`gpui-design-language.md`](gpui-design-language.md) §24/§25；不改协议、Host 动作、焦点/键盘/默认安全选择等语义。

### 29.1 主窗口 chrome

- **尺寸**：菜单栏 34px、连接工具栏 42px、标签条 38px、状态栏 28px、工具条 40px、Dock 头 34px；`state::metrics::{TABBAR_H,STATUS_H}`、`split_workspace::SPLIT_TABBAR_H` 与 shell 常量同步。
- **菜单栏**：`surface_bg` + 下边发丝线；12.5px medium 标题、28px 高、6px 圆角，hover `hover_bg`、打开/焦点 `accent_soft`；版本号仅为右端 11px `Consolas` muted 文字，不加底、圆角或内边距。
- **连接工具栏**：`window_bg` 凹槽底 + 下边发丝线；30px 高按钮、7px 圆角、10px 横内边距；`新建连接` 用 `accent_soft` 主入口并带细 accent 边，其他按钮透明底、hover `surface_bg` + hairline；组间 1px 竖分隔；禁用 `text_disabled`。
- **标签条**：`window_bg` 底 + 下边线；活动标签为 30px 高纸面卡片（`surface_bg` + 1px border + semibold），非活动透明、hover `hover_bg`；关闭 `×` 仍为既有控件（本轮保持行为）；`+` 新标签保持 24px hit。
- **工具条/Dock**：工具条宽 40px、按钮 30×30/8px 圆角，活动 `accent_soft` + accent 边/图标；Dock 头 34px 带 14px 面板图标 + 12px semibold 标题；空态改为 18px 线框图标（无底框）+ 13px medium 标题（Sessions/Tunnels 等）。
- **状态栏**：左侧连接状态为 6px 状态点 + 11.5px medium `text_primary` 文字（无胶囊底/边框），目标文字 muted；右侧 11.5px muted 读数，其中网格尺寸与编码用 `Consolas`；REC/SYNC/MCP/数据流沿用真实 Host 投影并继承新 token。
- **菜单/右键**：沿用统一 8px 圆角浮卡（surface + menu_border + shadow），Quick Connect 下拉等仍走既有键盘/动作与滚动目录。

### 29.2 弹窗与提示

- **共享 `view/dialog_style.rs`**：`modal_card`（12px 圆角、`overlay_bg`、`menu_border`、`shadow_lg`）、`header_badge`（34px，accent/critical/neutral 三态）、`header_text`（19px + 12.5px 说明）、`dialog_header`、`modal_actions`。常规提示只使用 `header_text`；`dialog_header`/徽标仅用于认证、MCP 身份、Quick Connect、危险确认等关键场景。表单 continue 复用 `settings_style::{form_button, form_control_surface, form_footer}`。
- **Quick Connect（主窗连接层）**：600px 宽、14px 圆角、24px 内边距、`menu_border` + shadow；`link` 34px 徽标 + 22px 标题 + 24px `close` SVG；协议切换改为 32px 高内凹 segmented track（active 纸面 pill + semibold，三个协议项等分轨道）；字段标签 13px、输入 32px/6px 圆角；Connect（主）/Save as Session（次）/Close（次）统一 30px，底部快捷键提示 11.5px muted；全部 Host 字段/焦点/IME/文本右键不变。
- **About / TextPrompt / ConfirmPrompt / CloseTabsConfirm**：About/TextPrompt 内嵌使用 `modal_card` + 无徽标 19px 标题 + `modal_actions`；ConfirmPrompt/CloseTabsConfirm 属危险确认，保留 critical 徽标。原生窗使用 22px 标题 + 56px 形式页脚；About 版本区改为普通 muted 信息行（不再套圆角框）；CloseTabsConfirm 详情进 8px 圆角 `control_bg` 分组、checkbox 16px + accent 勾选；安全默认/Enter 不确认/焦点顺序不变。
- **Auth 认证**：`auth_dialogs.rs` 五类弹窗统一页头/卡片/输入/30px 按钮/页脚；native 22px 标题+一句说明，内嵌 12px 浮卡 + 34px 徽标；保留密码掩码、Host Key 首次/变更、主密码 Set/Change/Remove/Reset、多方式挑战的文案与全部安全行为。
- **MCP 授权**：500px 浮卡 + 34px 头像徽标 + 19px 标题 + `Target session` 32px 只读字段 + 权限/策略分组 + 30px Reject/Allow；默认焦点 Reject、Tab 仅两键、Esc/遮罩拒绝、不乐观关闭、2s 防重保持；状态栏 AI chip 改 22px 中性胶囊。
- **Find**：原生 560 窗口用 22px 页头、32px 搜索框、28px 选项 chips、32px 结果行与 56px 页脚（Close 左 / Previous/Next/Search 右）；内嵌回退用浮卡 + 无徽标 19px 标题；搜索计数/across/键盘动作不变。
- **Keyboard Shortcuts**：22px 页头、32px 搜索、32px 内凹 segmented 范围筛选、10px 圆角表格卡（Command/Scope/Keys/Status 列头，32px 行、selected 持久 1px 焦点槽不抖布局，快捷键列用 `Consolas`）、56px 页脚（录制/冲突/清除/重置确认全保留）。
- **文案/本地化**：精简认证页头说明、Quick Connect 与列表提示；`Scope` 等新串已补中文表；复用既有 Host 动态文案与错误文本。

### 29.3 验证与未验证

- **验证**：`cargo fmt --all -- --check` exit 0；GPUI/wire/host/ui 定向 `clippy --all-targets --all-features -- -D warnings` exit 0；全 workspace `cargo test --offline --workspace --locked --target-dir target` exit 0（**2648 passed / 0 failed / 2 ignored**，56 个测试二进制）；`cargo build --offline -p yshell-gpui --bin gterm-ui` 通过。
- **实机证据**：`crates/yshell-gpui/docs/chrome-ink-paper-*.png`（Windows 96 DPI，隔离配置，`PrintWindow` 裁切）：主窗浅/深色 + Quick Connect 浅/深色 + Find 深色 + Keyboard Shortcuts 深色 + About 深色 + Master Password 认证深色 + Sessions Manager 浅/深色 + Quick Commands 编辑器浅色（本轮深化后）。
- **design-taste 复审（2026-12-31）**：按“先修最大问题”改三处：菜单版本号去胶囊；Quick Connect 协议三等分；页面/原生弹窗标题 20→22px、浮卡标题 18→19px。受影响的 `chrome-ink-paper-*.png` 与 `form-ink-paper-settings-general-{light,dark}.png` 已用最终构建重拍；保留意见见 [`gpui-design-language.md`](gpui-design-language.md) §24.4。
- **未验证/边界**：MCP 授权弹窗、SFTP 五个深层对话框与 WindowClose 确认未在本次真实 Host 流程中逐一触发截图（由编译、结构/单元测试覆盖）；真实微软拼音/日文 IME 全量、DPI≠1、多屏、macOS/Linux 未验证；未知/动态 Host 错误文本仍按原文。

### 29.4 后续深化：少容器、强排版、深层弹窗统一

> 承接 §24.4 保留项，完整规则见 [`gpui-design-language.md`](gpui-design-language.md) §25。

- **常规提示去徽标**：Find/About/TextPrompt 的内嵌回退改用 `header_text`；状态栏连接态去胶囊；About 版本区去圆角容器；Dock 空态去 34px 徽标；菜单版本号/网格/编码/快捷键键列使用 `Consolas`。
- **Sessions Manager**：原生全幅增加 22px 页头 + 摘要、32px 搜索、10px 圆角列表卡与 56px `form_footer`；内嵌回退为 `modal_card` + 无徽标 19px 标题。删除确认原生/回退统一为 shared 页头/浮卡与 30px 按钮，默认 Cancel 与 Enter/Space 不确认保持。
- **SFTP 深层对话框**：Properties/Chmod/本地新建与重命名/删除确认/冲突解决统一 22px 页头、28px 内边距、32px 控件、56px 页脚、30px 按钮与 tonal danger；窗口尺寸预算调整为 Properties 480×340、Chmod 480×330、Conflict 520×440、本地 prompt/删除 520×380。
- **WindowClose 确认**：原生全幅 22px 页头 + 28px body + 56px footer；内嵌 `modal_card` + critical 徽标 19px 标题 + `modal_actions`；后果列表收入 8px 圆角 `control_bg` 分组，16px checkbox 与默认安全行为保持。
- **编辑器**：Folder Editor、Logging、Theme Editor、Private Keys 子对话框、Quick Commands 编辑/分组/删除确认标题统一 22px；Quick Commands 卡片改用 `group`/`form_footer`/共享 30px 按钮，删除确认使用 tonal danger 并去掉重复分隔线。
- **验证与边界**：见 §29.3 与 [`gpui-design-language.md`](gpui-design-language.md) §25.4；SFTP 深层对话框与 WindowClose 确认未逐一实机截图，由测试与共享组件覆盖。

### 29.5 AI 控制视觉、点击时序与表单焦点复查（2026-12-31 后续）

> 完整视觉/交互规则见 [`gpui-design-language.md`](gpui-design-language.md) §26；本节的 AI 控制部分同时覆盖 §27.6 与历史上 §21.2 的旧口径。

- **AI 控制**：前景受控终端改为纯柔光氛围（固定蓝紫 `#5B8CFF` / `#A66BFF` inset shadow，无硬边框/色条/呼吸）；顶部实心 ribbon 显示 `{agent} 正在控制终端` + close 图形，点击即 `exit_mcp_control`，`StatusMcpExit` 可在 ribbon 上显示焦点环。移除状态栏 AI 控制 chip。受控 Tab 由新增投影 `mcp_controlling_tab_id` 定位（可后台/未选中）：accent 描边 + accent_soft + 内发光 + 14px 蓝紫双星 `sparkle` 图标轻闪（`reduce_motion` 静态）；Tab 上不再显示 “本地 shell” 徽标，也不再加文字 badge。
- **投影/文案**：Host `mcp_active_tab_id()` → `AppProjection`/`ShellProjection`/`ShellState` 的 `mcp_controlling_tab_id`；`mcp_controlling` 保持前景 active-tab 语义。授权成功状态改为 “AI control is active. Exit from the badge at the top of the terminal.”（中文本地化同步）。
- **点击时序**：共享 `form_button`/`toggle_row` 及主壳、连接工具栏、Tab、快速连接、各管理器与弹窗里的按钮/开关/分段/Tab 类控件统一改为 `.on_click`（鼠标抬起且仍在控件内才触发）；文本输入 caret/选择、拖拽/分隔条/滚动条、右键/中键、popup menu 行、遮罩关闭等仍保留按下语义。Shell 的 `primary_button`/`secondary_button`/`critical_button` 统一委托共享 `form_button`（30px/6px/13px semibold），去掉额外 `focus_ring_wrap`。
- **表单与窗口**：输入行/触发器外层不再叠第二圈焦点边框，改为淡 accent wash + 内层单框；空字段 caret 改到 placeholder 左侧；`ShellAction::About` 在主窗提前标记 native 归属，消除打开 About 前主窗闪一帧内嵌遮罩。
- **验证与边界**：见 [`gpui-design-language.md`](gpui-design-language.md) §26.4 与最终门禁记录；AI 控制截图使用隔离配置注入受控状态，非真实 MCP 链路验收；真实 Host 授权退出、后台 Tab 标记与混合 DPI/多屏未逐一实机验证。
