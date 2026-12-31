# GPUI v2 设计语言

> 更新：2026-12-24 09:45（`spike/gpui-poc`；**Stage E / Phase 20 终审 PASS-with-notes / 已签收（verifier-11 task-91，report-stage-e.md；首轮仅 BUG-E1 → 修复后定向复验 PASS）**：Stage D 已签收；新增 native dialog full-bleed/固定尺寸/模态-无模式/文本右键菜单/动效规范（D49）、Tunnels/SFTP/i18n/a11y/Quick Groups/本地终端/Host -43/Saved auth/theme/font/IME/dead key/text_edit/终端交互/CI fixtures；GPUI 15:24:24 `714FD3A5…`、Host 14:13:05 `981F027B…`；GPUI 881/0/1、Host full 594/0/0、xtask test/ci 1978/0/2；dist `BB037870…` verify PASS；docs 152 图）
> 地位：**GPUI Shell v2 的视觉与交互唯一设计依据**（D41/D43）。适用于 `crates/yshell-gpui/**` 及后续迁入 GPUI 的 UI。  
> GPUI `gterm-ui-gpui` 是当前版本唯一发布/启动 Shell（D50；Slint `gterm-ui` 源码暂留磁盘但已移出编译/发布/启动链，无回退）；旧 `docs-old/prototypes/**` 的 WinUI3 / Fluent 视觉原型**不再使用**，Longbridge `gpui-kit` **不使用**。
> Token 的**实际值**以 [`crates/yshell-gpui/src/view/theme.rs`](../../crates/yshell-gpui/src/view/theme.rs) 为准；本文记录设计意图、规则与当前基线。两者不一致时：以 `theme.rs` 为“现在实际”，以本文为“应达成”，并在实现/文档收口时统一，不允许默默漂移。
> **2026-12-24 晚（已过编译/静态检查；未测试/未实机）**：工具窗 full-bleed/固定尺寸、菜单纯透明度动效、行级操作进右键菜单、Sessions dock 只留树、选区统计、Tunnels 图标按钮/tooltip、SFTP 本地目录开关/拖拽、Theme Editor 实时预览等改动在工作树中；已通过 `cargo check`/`cargo fmt --check`/`cargo clippy -D warnings`（仅编译/静态检查，未运行任何测试），未提交、未实机验证、未截图；规则见 §12 与 [`main-shell.md`](main-shell.md) §17。
> **2026-12-25 工作树（仅编译，未运行测试/未实机/未截图）**：状态栏左下不再显示 Host 操作说明句；dock 边缘可拖拽调宽/高；工具窗内容适配尺寸 + owner 锚点 + DPI/最大化防御；Saved Sessions 会话行可拖到文件夹（pill 预览 + `accent_soft` drop 高亮）；SFTP 跟随终端 cwd、底栏常驻提示移除；规则见 §13 与 [`main-shell.md`](main-shell.md) §18。**editor-ux**：Session Editor 的 Username 移入 Authentication、新建文件夹改用 Folder Editor 新建模式，规则见 §14。
> **2026-12-26 工作树（仅编译，未运行测试/未实机/未截图）**：dock 配对槽位比例分屏 + 三条内部分隔条、六手柄 120ms opacity 淡入淡出、PANE 整槽落点预览、Pane 关闭 × 重做、Top 菜单固定锚点、Sessions 会话行只留图标+名字、原生标题栏跟随应用主题、Settings 字体下拉与统一 segmented pill、预览固定默认字体/16px、Session/Folder Editor 共享 Settings 风格 + 页级 Inherit + 下拉选择器 + Appearance 预览；规则见 §15 与 [`main-shell.md`](main-shell.md) §20；SFTP 面板（sftp3）已定稿、MCP 授权/接管与 Windows 托盘/常驻等 2026-12-26 晚增补，规则见 §16 与 main-shell §20.13、§21。
> **2026-12-27 实测修复（仅编译，未运行测试/未实机/未截图）**：Folder Editor 页级 Custom 标记、Sessions Manager 新建文件夹返回并定位、PANE 整槽拖放命中、Settings Appearance 内嵌 126px 预览、SFTP 未就绪 footer 单句、断线未关闭标签保留终端屏幕；DPI 96/100% 实测（基准紧凑，用户暂不动尺寸）。规则见 §17 与 main-shell §22、status §2.13。
> **2026-12-27 会话树层级（按用户要求未编译、未测试、未实机/未截图）**：Sessions dock 与 Sessions Manager 统一每级 8px 缩进、每级祖先 1px 连续引导线、Manager 折叠箭头改 SVG；规则见 §18 与 main-shell §23、status §2.14。
> **2026-12-27 内置会话图标（按用户要求未编译、未测试、未实机/未截图）**：新增 15 个 `session-*` 线性图标（与默认 `terminal` 共 16 个内置选项）、Session Editor 8×2 图标网格 + 独立 Custom image 入口，并让 Sessions dock / Sessions Manager / 主标签条 / 分屏叶标签显示 Host `icon_name`；规则见 §19 与 main-shell §24、status §2.16。
> **2026-12-27 新连接能力工作面（代码已落地；编译与静态门禁已通过（2026-12-27），自动测试通过（2503 passed / 0 failed / 2 ignored），未实机/未验收）**：连接工具栏、快速连接层、编码下拉、断开/本地 shell 标记等视觉与交互约束见 §20 与 [`main-shell.md`](main-shell.md) §25、status §2.17。不新增重样式，沿用现有 tokens/控件密度/按钮/下拉组件。
> **2026-12-28 本轮交互整改（用户决定；本轮源码改动，已编译未测试未实机）**：终端滚轮即时跟手（默认无 16ms 平滑队列）、Settings 信息架构与可输入数字框/枚举下拉、Session Editor 与 Settings 一致并支持标准单行编辑、菜单统一前导槽与左右工具条分组、MCP 移除非交互式命令执行并改按键式输入 + 仅 SSH 的 SFTP 上传/下载、Windows MSI 卸载询问是否保留数据（默认保留）；规则见 §21 与 [`main-shell.md`](main-shell.md) §26、[`yshell-current-status.md`](../product/yshell-current-status.md) §2.18、[`overview.md`](../architecture/overview.md) 增补。本轮已运行 cargo check --offline --workspace --all-targets 与 cargo build --offline --workspace 并通过，未运行测试或 cargo fmt，未实机、未截图、未验收，不写成已交付/已验证。
> **2026-12-29 本轮 MCP 会话级授权与 AI 控制视觉整改（用户决定；工作树源码改动；已通过编译检查与相关定向测试，未实机/未截图/未验收）**：MCP 授权由全局锁改为“同一时刻单活动控制（带 `tab_id`）+ 单会话 pending 审批”，grant 按 `(conversation_id, tab_id)` 保存（默认 60 分钟，`mcp_control_grant_minutes` 1–1440）；`request_control` 必带 `tab_id`、`release_control` 仅释放活动控制并保留 grant、用户 Exit（`exit_mcp_control`）结束活动控制并撤销当前 grant；`mcp_consent_timeout_secs`（默认 60，1–3600）由 Host tick 超时自动回复，`mcp_consent_timeout_allow` 默认拒绝、可配允许，超时不持久化全局自动批准，`mcp_auto_approve_control` 保留为全局显式跳过、弹窗移除 “Don’t ask again”；`connect_saved`/`duplicate_session` 改会话级授权（允许后自动授予新 tab 活动控制 + grant，拒绝/超时拒绝不建 tab），新增 `reconnect_session`（工具 18→19）；无窗口时 Host tick 请求开窗（已有窗口不额外开），MCP 异步统一 `handle_mcp_request_with_reply`；Settings→MCP 新增会话授权有效期/审批超时（文本框）/超时处理（拒绝/允许下拉）；UI 改静态顶部 2px accent 细线 + 右上头像/名称胶囊、中性底状态栏 chip、500px 授权弹窗、头像 data URI 本地解码并缓存。规则见 §22（覆盖 §16/§21 旧 MCP 授权/接管口径，历史保留）与 [`main-shell.md`](main-shell.md) §27、[`yshell-current-status.md`](../product/yshell-current-status.md) §2.20、D75–D77、[`overview.md`](../architecture/overview.md) 2026-12-29 增补。本文仅按当前工作树只读核对，**未实机/未截图/未验收；编译、门禁与测试状态已通过编译检查与相关定向测试，未实机/未截图/未验收**，不写成已交付/已验证。
> **2026-12-30 墨纸主题与统一表单体系（工作树实现；已通过编译/静态门禁/自动测试与浅深色实机截图）**：全局浅色改“宣纸”（暖石底 + 纸白面 + 石墨字），深色改“墨曜”（冷调墨蓝黑 + 银灰字），默认及 6 个强调色预设统一降饱和；表单页采用左导航分组 + 页头一句话 + 分区卡片 + 五类字段行（开关/选择/输入/动作/只读），Settings 导航重排为“应用 / 访问 / 系统”三组。完整 tokens 与规则见 §23 和 [`form-pages.md`](form-pages.md)；旧 §2.2 的 Zinc 数值与旧 Settings 顺序仅作历史基线；验收证据见 §23.4。
> **2026-12-31 全应用主壳 chrome 与弹窗体系（工作树实现；已通过 fmt/clippy/全量测试/实机截图）**：主窗口菜单栏 34px、连接工具栏 42px、标签条 38px、状态栏 28px、工具条 40px、Dock 头 34px，标签/导航/状态栏 chip/空态/Quick Connect/About/确认与提示弹窗统一墨纸视觉；认证、Find、快捷键、MCP 授权弹窗统一 12px 浮卡 + 19px 模态标题，或 22px 页头 + 30px 按钮 + 页脚。同日按 design-taste 方法复审：版本号去胶囊、Quick Connect 协议三等分、标题层级拉开（见 §24.4）。
> **2026-12-31 墨纸深化与深层弹窗统一（工作树实现；已通过 fmt/clippy/全量测试与实机截图）**：落实 §24.4 保留项——常规提示去掉 34px 徽标，状态栏连接态、About 版本区和 Dock 空态去掉容器；版本号/网格/编码/快捷键键列等宽化；Sessions Manager、SFTP 五个原生深层对话框、窗口关闭/退出确认、Folder/Logging/Theme Editor/Private Keys/Quick Commands 统一到同一套页头/浮卡/控件/按钮与 tonal-danger 语义。规则见 §25，证据见 §25.4。
> **2026-12-31 AI 控制视觉、点击时序与表单焦点修正（工作树实现；已验证）**：受控 Tab 增加 14px 蓝紫星芒闪烁（`sparkle` 图标）并支持后台受控（新增 `mcp_controlling_tab_id`）；前景受控终端改为蓝紫柔光氛围、顶部 ribbon 承载 `{agent} 正在控制终端` 与退出口令；移除状态栏退出 chip。按钮统一共享 30px/6px 并改为抬起触发；表单行焦点改为淡色 wash、空输入 caret 回左、去掉 Tab 的“本地 shell”徽标、About 打开不再闪一帧遮罩。规则见 §26。

---

> **阅读提示**：本文件 Phase/Stage 历史章节中“未接线/未实现/待做/字体族 chips/目标同尺寸 28×28 蓝框/逐字段继承”等句子是当时阶段快照，不代表当前；最新以 §22（2026-12-29 MCP 会话级授权与 AI 控制视觉）、§21（2026-12-28 本轮交互整改）、§20（2026-12-27 新连接能力工作面）、§19、§18、§17、§15、§16（2026-12-26/27）、§12–§14 与 [`yshell-current-status.md`](../product/yshell-current-status.md) §2.11–§2.20 为准。§15/§20 中枚举 segmented pill、数字 stepper 等旧口径以 §21 为准；§5.3/§6 等处的旧 Quick Connect 卡片句以 §20/main-shell §25 为准；§16/§21 中 MCP 全局锁、480px 授权卡片、“不再询问”、渐变/呼吸接管提示与旧工具数（17/18）等由 §22 覆盖。

## 0. 原生窗口 chrome（2026-12-20 用户决定，强制）

- **所有窗口和 title 使用原生，不自绘**：主窗口及未来的独立 OS 工具窗一律使用 OS 原生标题栏/边框/拖拽区与系统最小化/最大化/关闭按钮；**不绘制自定义标题栏，不做无边框 caption，不接管窗口拖拽**。
- 当前主窗已符合：GPUI 使用 Windows 原生标题栏，窗内菜单栏/工具条是客户区内容，不属于标题栏。
- 当前所有工具窗（Settings/Auth/Editor/Find/Logging/管理器/提示等）均为独立原生 OS 窗（D47/D49；native titlebar only、内容 full-bleed）。仅连接层（覆盖在本地默认 shell 上的 per-tab 连接层，D61/§20）与 in-shell fallback 卡片仍按页内覆盖层处理，不是 OS 窗口；其内部 header 只是页内标题，不冒充窗口 title。
- 与 D41/D43 不冲突：整体视觉仍为 GPUI v2 中性风；此条只约束窗口装饰/标题栏归属。

## 1. 方向与原则

GPUI 0.3.0 **没有控件库、没有 `Theme` 类型、没有设计系统**；官方示例用裸 `div()`、少量颜色、1px 细边框、单一 accent 与 `.hover()` 表面变化来搭界面。v2 在此惯用法上做**官方 GPUI / Zed 风格的中性、紧凑、层次清晰**的适配：

1. **中性 Zinc / 石墨色层级**：去掉 v1 的紫色调暗色与冷灰浅色；除单一蓝 accent 与状态色（success/caution/critical）外不引入装饰色。
2. **原生标题栏 + 窗口内菜单栏**：沿用 GPUI 默认系统原生标题栏（`gTerm`，系统窗口按钮）；不自绘 caption / 拖拽条 / Mica。窗口内从全宽菜单栏开始；其下 body 为左右 Dock + 中间 workspace 列；**连接工具栏位于菜单栏正下方、横跨整窗、位于左右 Dock 之上（D61/§20）**；**标签条属于中间 workspace 列**（不侵占左右 Dock/PANE），左右 Dock 从连接工具栏下方通高。
3. **紧凑但有呼吸**：4px 基准网格、1px 发丝线、24–34px 的 chrome 行高、4–8px 圆角、密集但不挤。
4. **真实数据、诚实状态**：不画假行、假连接、假状态、假尺寸；Host 没给就显示真实空态/等待态；未迁移动作禁用并说明原因（见 §7）。
5. **层级靠 surface + 细边框 + 阴影**：浮层永远是「surface + 1px border + shadow」，不是只换底色；hover 与 selected 可区分。
6. **accent 克制**：accent 用于主按钮、选中/激活 wash、勾选/链接/焦点环与少量强调；不把大块背景染成高饱和 accent。
7. **状态不靠颜色单独表达**：状态点/图标 + 文字（如 `Idle`/`Active`/`Error`、`SYNC`、`REC`、`connected`）。
8. **可读性优先**：对比度目标由 `theme.rs` 的测试锁定（见 §2.4）；禁用项可辨识但绝不与可用项混淆。

---

## 2. 色彩系统

### 2.1 三层 surface（低 → 高）

| 层 | Token | 用途 |
|---|---|---|
| L0 窗口底/沟槽 | `window_bg` | 菜单栏、窗口最底、dock 与 workspace 之间的 gutter |
| L1 平铺 chrome | `surface_bg` | 标签条、dock 面板、状态栏、平铺内容区 |
| L2 浮层 | `menu_bg` / `overlay_bg` | 下拉/右键菜单、modal 卡片、连接层卡片（D61 起替代旧 Quick Connect 卡片）；暗色比 chrome 高一阶，浅色靠 `menu_border` + 阴影与白底区分 |

交互 wash：`hover_bg`（透明控件/行/标签的 hover，约 6% 墨色）、`menu_hover_bg`（菜单/列表单行 hover，中性）、`selection_bg`（菜单/列表中更强选中 wash）、`accent_soft` / `tab_active_bg`（活动标签、soft 选中、AI/kind chip）。  
`menu_bg`、`menu_border`、`menu_hover_bg`、`tooltip_bg/text`、`text_disabled`、`selection_bg`、`focus_ring` 为 v2 追加 token。主壳 v2 第一批已接入：弹出菜单用 `menu_bg` + `menu_border` + `shadow_lg`，行 hover `menu_hover_bg`，顶层菜单打开态 `selection_bg`；实际取用见 `shell.rs` 与 `theme.rs` 注释。

### 2.2 Token 基线（light / dark）

> 值来自 `theme.rs`（2026-12-19 10:30 快照）。Host accent 非零时 accent 族会派生，见 §2.3；其余中性色不变。

| Token | Light | Dark | 说明 |
|---|---|---|---|
| `window_bg` | `#f4f4f5` | `#18181b` | 窗口 gutter / 菜单栏底 |
| `surface_bg` | `#ffffff` | `#202024` | 标签条、dock、状态栏 |
| `tab_active_bg` | `#e0e9fc` | `#353e4f` | 活动标签 = accent_soft wash |
| `border` | `#e4e4e7` | `#303038` | 全局 1px 发丝线 |
| `hover_bg` | `#18181b` @ 6% | `#ffffff` @ 6% | 透明控件 hover |
| `control_bg` | `#f0f0f2` | `#2c2c33` | 次按钮/中性 chip 底 |
| `control_hover_bg` | `#e4e4e7` | `#383840` | 次按钮 hover |
| `input_bg` / `input_border` | `#ffffff` / `#d4d4d8` | `#18181b` / `#3f3f49` | 文本输入 |
| `overlay_bg` | `#ffffff` | `#28282f` | 连接层卡片（D61）、modal、About |
| `scrim` | `#09090b` @ 40% | `#000000` @ 60% | modal 遮罩 |
| `menu_bg` | `#ffffff` | `#28282f` | 弹出菜单底 |
| `menu_border` | `#dcdce2` | `#3d3d47` | 菜单发丝线（比 `border` 略强） |
| `menu_hover_bg` | `#f2f2f5` | `#303038` | 菜单行 hover（中性，不与 selection 混） |
| `selection_bg` | `#cfddfb` | `#3b4458` | 菜单/列表强选中 wash |
| `focus_ring` | `#2563eb` | `#89b4fa` | 键盘焦点环（1–1.5px） |
| `text_primary` | `#18181b` | `#e4e4e7` | 主文字、活动项 |
| `text_secondary` | `#3f3f46` | `#b4b4bd` | 次文字、空闲标签、区块标题 |
| `text_muted` | `#666672` | `#9999a5` | 说明、计数、快捷键、占位 |
| `text_disabled` | `#9898a3` | `#74747f` | 禁用项（比 muted 更暗，仍可读） |
| `accent` | `#2563eb` | `#89b4fa` | 默认蓝 accent；Host 可覆盖 |
| `accent_hover` | `#2157cf` | `#97bdfb` | 默认派生 hover |
| `accent_text` | `#ffffff` | `#000000` | accent 填充上的文字/图标 |
| `accent_soft` | `#e0e9fc` | `#353e4f` | 柔和 accent wash |
| `success` | `#15803d` | `#4ade80` | 连接/成功 |
| `caution` | `#b45309` | `#fbbf24` | 警告/进行中 |
| `critical` | `#c81e1e` | `#f87171` | 危险/失败/破坏性 |
| `tooltip_bg` / `tooltip_text` | `#18181b` / `#fafafa` | `#f4f4f5` / `#18181b` | 反相 tooltip |
| `terminal_bg` / `terminal_fg` / `terminal_muted` | `#111111` / `#cccccc` / `#8b8b8b` | 同左 | 仅 Shell 的等待/空态背景；真实终端颜色由 Host 决定 |

### 2.3 明暗与 Host accent

- **来源**：Host 投影 `settings_appearance_mode_index`（`0` 跟随系统 / `1` light / `2` dark）与 `active_accent_light` / `active_accent_dark`；OS 明暗来自 `Window::appearance()` 并 `observe_window_appearance` 监听；系统模式切换会重新解析主题并重绘。
- **零 accent**（旧/缺失投影）：保留调色板内置 accent，不把按钮画成黑色。
- **派生规则**（`Theme::from_app_theme`）：
  - `accent_text`：accent 相对亮度 > **0.179** 取纯黑，否则纯白（WCAG 交叉点；不要用旧的 0.45 阈值）。
  - `accent_hover`：accent 向**标签色相反方向**混 12%——白字时变暗、黑字时变亮，hover 不降低标签对比度。
  - `accent_soft` / `tab_active_bg`：accent 混入 `surface_bg` 14%（light）/ 20%（dark）。
  - `selection_bg`：accent 混入 `menu_bg` 22%（light）/ 20%（dark）。
  - 状态色不随 accent 变。
- **终端颜色不被 app theme 改写**：终端前景/背景/光标/ANSI 单元颜色来自 Host 终端快照与 `yshell-terminal` 渲染器（支持 OSC 11 等动态背景）；`terminal_bg/fg/muted` 只是 Shell 自己的空态/等待态背景。App theme 只改 Shell chrome。
- 自定义终端字体/配色/主题管理/缩放仍在 Settings 域，GPUI 未迁（见 status §3）。

### 2.4 对比度目标（`theme.rs` 测试锁定）

- 不透明对：主文字 ≥ **12:1**（AAA 7:1 以上）在所有 base surface；次文字 ≥ **7:1**；muted ≥ **4.5:1**（gutter/chrome/popup）。
- accent wash（`tab_active_bg`、`accent_soft`、`selection_bg`）上：主文字 ≥ 7:1、次文字 ≥ 4.5:1。
- accent、`focus_ring`、状态色在所有 surface ≥ **4.5:1**（比 WCAG 非文本 3:1 更严，因为它们也染 12px 状态文字/图标）。
- 禁用文字：比 muted 更暗，chrome ≥ 2.5:1、暗色菜单 ≥ 3:1；不可与 muted/主文字混淆。
- 边框/分隔线：`border` 与底 ≥ 1.2:1；`menu_border` 与 `menu_bg` ≥ 1.25:1 且不等于 `border`。
- 任何 accent（6 个预设）下派生 wash 保持柔和（soft 对比 1.05–1.8），文字仍达标。新增/调整 token 必须更新这些测试。

---

## 3. 布局、间距、字号、圆角

### 3.1 主壳骨架（自顶向下）

```
[OS 原生标题栏：gTerm · 系统最小化/最大化/关闭]     ← 不自绘
[菜单栏 30px：File Edit Session View Tools Help · …… · gTerm <version>（无品牌图标）]
[body：左 Dock | 中间 workspace 列（连接工具栏 → 标签条 34px → workspace（终端 / 连接层）→ 底部 Dock） | 右 Dock]
[状态栏 24px：● 连接态 目标 ······ 选区/SYNC/REC/MCP/数据流/尺寸/编码/后端]
[浮层：弹出菜单 / 连接层 / 关闭确认 modal（按优先级覆盖）]
```

- 窗口自上而下：菜单栏 → 连接工具栏（D61/§20；横跨整窗、位于左右 Dock 之上，固定五项）→ body（左右 Dock + 中间 workspace 列：标签条 → workspace（终端位图，或覆盖在本地默认 shell 上的连接层）→ 底部 Dock）。
- 左右 Dock 通高；Bottom Dock 只占中间 workspace 下方（`state.layout()`）；Dock 标题 30px + 面板体；隐藏/显示由 Host 投影 `layout` 驱动（`TogglePanel` 走 Host `toggle_panel_visible`）。
- `Focus Mode` 隐藏 tool docks，保留 workspace + 状态栏；`Full Screen` 调 `Window::toggle_fullscreen`；二者为本地窗口/视图状态。
- 窗口默认 1280×800，最小 720×480；不拉伸终端位图，余量用 Host 渲染器返回的表面底色。

### 3.2 尺寸/密度（设计目标 vs 当前实现）

> 当前实现常量：`shell.rs::MENU_BAR_H = 30`、`state.rs::metrics::{TABBAR_H=34, STATUS_H=24, TAB_MAX_W=200, SIDEBAR_W=240, RIGHT_DOCK_W=260, BOTTOM_DOCK_H=220}`；Dock 标题/面板头 30。`theme.rs` 的指南表把菜单栏写 32、Dock 标题写 32——属于待收口的轻微偏差，**以实际代码常量为准**并在后续统一。

| 元素 | 高度（目标） | 内边距 / 间距 | 圆角 | 字体 |
|---|---|---|---|---|
| 菜单栏 | 30（指南 32） | 条 `0 10`；标题项 `4 8`、间距 2 | 项 5 | 12.5px，weight 500 |
| 标签条 | 34 | 条 `0 8`；标签 `0 10`；标签间距 3–4；图标–标签 6 | 标签 6；关闭 4 | 13px |
| 状态栏 | 24 | `0 10`；chip `0 6`；chip 间距 6；组间距 10 | chip 4 | 11.5–12px |
| Dock 标题 | 30（指南 32） | `0 10`；图标–标签 6 | — | 12px，weight 600，`text_secondary` |
| Dock/会话行 | 26 左右 | `0 8`；间距 6–8；树每级缩进 8（§18） | 4 | 13px；选中 `accent_soft`/`selection_bg` |
| 弹出菜单 | 项 27–28，min-width 224–236，max 380 | 面 `4`；项 `4 8`；图标列 16；图标–标签 8；快捷键右对齐 | 面 6；项 4 | 标签 13px；快捷键 11.5px |
| Tooltip | 自适应 | `4 8`；max 280 | 4 | 12px，反相 |
| Modal / 浮层卡片 | 自适应 | `16–20`；标题–正文 8；footer 8 | 8 | 标题 14–16px / 600；正文 13px |
| 文本输入 | 26–28 | `0 8` | 5–6 | 13px |
| 图标按钮 | 22（14 图标）/ 24（16 图标） | 方形，`size = icon + 8` | 4 | — |

- **间距刻度**：2 / 4 / 6 / 8 / 10 / 12 / 16（4px 基准）。
- **圆角**：4 = chips、菜单行、图标按钮；6 = 标签、菜单面、按钮；8 = 卡片、overlay、modal；6px 状态点为 full。
- **字阶**：正文/菜单项 13；菜单栏 12.5 medium；区块标题 12 semibold `text_secondary`；说明/计数 12 `text_muted`；状态栏 11.5；tooltip 12；快捷键 11.5（可用等宽对齐）；modal 标题 14–16 semibold；AI 徽标 10 semibold。行高正文约 1.35、密集单行 chrome 约 1.2。活动/选中用 `text_primary`，空闲用 `text_secondary`；避免长句全大写标题（Sessions dock 的旧 `SAVED SESSIONS` 工具栏已于 2026-12-24 晚移除）。
- **阴影**：浮层 `shadow_md`/`shadow_lg` + 1px 边框；不单靠换底色。菜单/卡片不用大面积模糊/渐变/Mica。

---

## 4. 图标（SVG）

- **唯一来源**：`ui/icons/svg/*.svg`，共 **49 个**：`blank, check, chevron-down, chevron-left, chevron-right, clear, close, code, connect, copy, download, edit, eye, file, folder, globe, home, link, minus, more, paste, pause, play, plus, refresh, search, session-backup, session-bastion, session-cloud, session-container, session-database, session-firewall, session-mail, session-monitor, session-network, session-proxy, session-server, session-storage, session-vpn, session-web, session-workstation, settings, shield, sync, terminal, trash, up, upload, warning`。其中 15 个 `session-*` 是内置会话图标（默认会话仍用 `terminal`）。
- **规格**：20×20 viewBox、1.5px 圆头描边、单色白墨（`stroke="#ffffff"` 或单白填充）；GPUI 把 SVG 当 **alpha mask** 用元素 `text_color` 上色，所以**不需要 per-theme 图标文件**，颜色传 theme token（空闲 `text_secondary`、活动 `text_primary`、accent/状态色按语义）。
- **嵌入**：`crates/yshell-gpui/src/assets.rs` 用 `include_bytes!` 编译进二进制（`Assets` 注册到 `application().with_assets(...)`）；`view/icons.rs` 提供 `icon(name, size, color)`、`icon_button(...)`；未知名字 debug 断言、release 回退 `blank`。
- **尺寸**：`ICON_SM = 14`（标签关闭、状态 chip、菜单尾部）；`ICON_MD = 16`（工具栏、右键菜单前导）；`ICON_LG = 18`（空态/overlay）。命中区 = 图标 + 8px（22/24/26）。
- **规则**：同一行只用一种图标尺寸；菜单/工具条的图标列固定宽度对齐；不混用 emoji/Unicode 符号作为长期主图标。**v2 已接入的 SVG**：标签 `terminal`/`plus` 图标与连接态着色、标签关闭、新建标签 `+`、各管理器图标工具栏（Known Hosts/Proxies/Private Keys/Theme Manager/Sessions Manager/Quick Commands/Session Editor）、Tunnels Start/Stop/Add、Sessions 树 folder/terminal 等（见 `shell.rs::icon_action_button` 与 `view/icons.rs`）；部分旧按钮仍保留 `×` 等文本符号，后续继续替换，不把文本符号当设计规范。
- 旧 `docs-old/prototypes/_icons/` 的 Fluent 图标不用于 GPUI v2。

---

## 5. 组件规范

### 5.1 原生标题栏与菜单栏

- 原生 OS 标题栏：标题 `gTerm`；系统窗口按钮；不自绘 caption、不做自定义拖拽区、不做 Mica。**2026-12-26**：标题栏明暗跟随应用解析后的主题 `theme.dark`（Windows backend 实现；其它平台 no-op；Theme mode=System 仍随 OS），不再固定跟 OS；未实机，见 main-shell §20.6。
- 窗内菜单栏（高 30）：**无品牌图标**（2026-12-25 用户要求移除左侧 accent `terminal` SVG 及容器）；左侧直接从六个菜单标题 `File / Edit / Session / View / Tools / Help` 开始（标题自身的 `px_2` 提供 hover 内边距，bar 左 padding 保留）；右侧 `gTerm <version>`（来自 Host `app_version_text`，空则隐藏）。
- 标题项：12.5px、weight 500、`text_secondary`；hover `menu_hover_bg` + `text_primary`；打开时 `selection_bg` + `text_primary`；点击切换开/关；同一时间只开一个顶层菜单。
- 菜单内容与启用规则见 [`main-shell.md`](main-shell.md) §3；禁用项必须有具体 hint（已建模，说明缺哪个能力），不能只说“暂不支持”。原生 tooltip（约 400ms）已接：菜单标题、禁用原因、图标按钮等可悬停显示说明（见 §5.4）。

### 5.2 Popup / Context menu

- **形态**：浮层卡片 `menu_bg` + `menu_border` + `shadow_lg`；圆角 6；面 padding 4；已接入 `shell.rs::popup_layer`（`menu_bg`/`menu_border`/`shadow_lg`；行 hover `menu_hover_bg`；打开态/选中态 `selection_bg`）。
- **行**：高 27–28；`px 8`；圆角 4；标签 13 `text_primary`；可带前导图标列 16；可选右侧快捷键 11.5 `text_muted`；可带 check 列（✓ accent）；hover `menu_hover_bg`（或当前 `hover_bg`）；破坏性项用 `critical` 文字/图标；disabled 用 `text_disabled`、无 hover、无指针、无 action。
- **分隔线**：1px `border`，上下 margin 4 8（当前实现为 9px 高的分隔行）。
- **宽度**：顶层/标签右键 236，终端右键 224（设计范围 224–380）；打开时按 viewport clamp，左右/上下至少留 8px，不出屏。
- **打开/关闭**：点击菜单栏标题或右键目标打开；点击外部（透明 scrim）或**菜单栏空白处**关闭；Esc 关闭；选中任意可用项后先关菜单再 dispatch；**Top 菜单已打开时 hover 另一个标题即时切换（无动画）**；右键菜单定位到指针位置；顶层菜单锚定在标题下方（`MENU_BAR_H + 2`；**2026-12-26**：点击标题、hover 切换、键盘打开统一用 `keyboard_menu_anchor_x(menu)` 的固定近似锚点，不再用鼠标 click x）。
- **动效（2026-12-24 晚）**：菜单/右键菜单**纯透明度淡入**（`POPUP_MS=140ms`）/淡出（`CLOSE_MS=110ms`），无位移/缩放；`EnterKind::Popup` 位移 0；popup 位置保持原锚点。关闭逻辑立即生效，淡出只画不可交互快照（`cx.spawn + timer(close_duration())` + serial 守卫）；`reduce_motion=true` 立即静态。**覆盖**：Shell 主 popup/文本右键菜单与全部行菜单（Known Hosts/Proxies/Private Keys/Theme Manager/Sessions Manager/Quick Commands/Session Editor/SFTP）均有淡入 + 淡出；切层、Host 对话框/子页接管或目标消失时 ghost 可能不绘制或立即消失。
- **键盘**：↑/↓ 循环选择（跳过禁用/分隔）、Enter 激活、Esc 关闭，其余键吞掉（`stop_propagation`）；鼠标 hover 更新选择；底部 hint footer 显示当前选中/悬停项 hint；Alt/F10 助记符与菜单标题 tooltip 已接（Stage B/D）；`shortcut` 只对真正接线的快捷键显示。
- **优先级**：弹出菜单期间键盘归菜单（除 Esc 关闭外吞掉，不落到终端/连接层）；点击菜单项 dispatch 后关闭；模态出现时菜单应先关闭/被覆盖（见 §6）。

### 5.3 Modal / Overlay

- **关闭确认（Host 驱动）**：原生 `gTerm - Close Tabs` 工具窗（500×360，full-bleed，native titlebar only；in-shell fallback 仍为 scrim + 居中卡片）；正文含红色强调（危险后果）与普通说明；Host `details` 逐条项目符号；`note_text` 补充；`Don't ask again` 复选；footer 右对齐 `Cancel`（次按钮）+ `Close`（`critical` 破坏性按钮）。细节见 `main-shell.md` §11。
- **About（本地）**：原生 About 工具窗（440×300，full-bleed，native titlebar only；无内层标题/×/scrim/卡片）；正文 `Native terminal and SFTP client.`、版本（Host `app_version_text`，缺失显示 `Version not reported by the Host.`）；底部主按钮 `Close`。
- **连接层（D61 起，替代旧 Quick Connect 卡片）**：覆盖在标签本地默认 shell 上的唯一层（per-tab overlay），**当前 GPUI 是本地 shell 之上的覆盖层/覆盖卡片（约 620px 宽、圆角、遮罩，居中于 workspace；不是整页/全屏无卡片）**；顶部直接选择 SSH / Telnet / 串口并显示对应协议字段/操作；沿用现有 overlay 表面/边框/阴影/圆角/控件密度；不做“切换快速连接/切换协议”概念；旧单输入卡片仅在 Host `quick_connect_fields` 为空时兼容。布局与交互见 [`main-shell.md`](main-shell.md) §25.2/§25.3，视觉约束见 §20。旧 560px 单输入 Quick Connect 卡片（历史）不再作为设计依据。
- **遮罩/关闭规则**：弹出菜单支持 Esc/外部点击关闭；About 为原生 full-bleed 窗（Esc/Close/OS 关闭）；遮罩拦截点击、不关闭层；关闭（×/Close/Esc）只隐藏层，不清屏/不重启/不关标签（main-shell §25.2、§25.11；当前 GPUI 遮罩点击仅 stop_propagation，关闭为显式动作）。破坏性确认**Enter 不确认**、默认焦点不落在危险按钮；关闭确认由 Host 投影决定显隐，不乐观隐藏；About 为本地状态。模态期间键盘与鼠标不泄漏到底层（`stop_propagation` / `.occlude()`）；`Ctrl+Q` 全局 Quit 例外见 status §4。

### 5.4 按钮、输入、Tooltip、Chips

- **主按钮**：`accent` 填充 + `accent_text`；hover `accent_hover`；圆角 6；高约 28–30；文字 13 weight 500。
- **破坏性按钮**：`critical` 填充/文字；只用于确认删除/关闭等不可逆操作（如 modal 的 `Close`）。
- **次按钮**：`control_bg` + `text_primary`，hover `control_hover_bg`，1px border；Ghost 图标按钮：透明底，hover `hover_bg`，圆角 4，命中区 22/24。
- **禁用按钮/菜单项**：`text_disabled`，无 hover、无指针、无 action；不禁用整块布局；`hint` 已在模型中说明缺哪个能力，原生 tooltip 悬停展示禁用原因。不要用低对比到看不见的颜色。
- **文本输入**：高 26–28；`input_bg`/`input_border`；focus 边框 `focus_ring`（键盘焦点指示不可移除）；placeholder `text_muted`。
- **Tooltip（已接，2026-12-24 晚补齐）**：原生 GPUI tooltip 管线（约 400ms 延迟，`accessibility::with_tooltip`），反相中性底（`tooltip_bg/text`）+ `shadow_md`；12px；`4 8`；max 280；用于图标按钮、禁用原因、状态栏/错误/详情截断处的完整文本；不要用 accent。
- **状态 chips**：状态栏右侧紧凑 chip；中性底/无底，仅圆点/图标染色；`SYNC` chip 用 `accent_soft` 底 + `accent` 文字 + 目标计数；`REC` 用 `accent_soft` 底 + `critical` 文字 + `● REC`；状态点 6px（success/caution/critical/neutral）。选区统计为右侧独立只读纯文本 chip（`已选择 N 个字符 · M 行` / `Selected N characters · M lines`），无选区/非终端/断开隐藏。Chip 仅在 Host flag 为真时显示，不本地伪造。**2026-12-27 数据流动指示器**：状态栏右侧、MCP chip 与尺寸之间始终显示两个 12px 箭头（`upload` ↑ 发送输入 / `download` ↓ 接收输出）；方向有真实字节流动时点 `accent`，空闲 `text_muted` 45% 透明，可同时点亮；Host 500ms 保持后自动变暗（GPUI 无定时器、无动画，`reduce_motion` 静态一致）；只读 `Role::Status` + aria/tooltip（无数据流动 / 正在发送输入 / 正在接收输出 / 正在发送输入并接收输出；en 原 msgid），不新增焦点停靠点 / ChromeStop；只取 Host `terminal_input_activity` / `terminal_output_activity`（非终端活动 tab 恒 false；D60/D61 起 New Tab 是本地默认 shell，当前投影在连接层隐藏时按终端计算其数据流（连接层可见时不亮），待测试/实机验证）。
- **选择控件（2026-12-26）**：单选/choice 行统一“左 13px label + 12px muted desc，右 segmented pill”：track `control_bg` / `rounded_md` / 2px padding / 2px gap（`gap_0p5`）；选项 24px 高、`px 2.5`、4px 圆角、`text_xs`；选中 `accent_soft` + `text_primary` + `SEMIBOLD`，未选中 `text_secondary`、hover 提亮文字；键盘焦点为整行 1px `focus_ring`；**不用 radio dots**。覆盖 Theme mode / Language / 终端 mouse / paste / wide lines / SFTP conflict / external editor / MCP Listen；toggle 与 stepper 保留不同类型但同行布局/focus token 一致；Accent 仍是颜色 swatch。详见 §15。
- **下拉选择器（2026-12-26）**：Settings 字体族触发框（宽 320px、高 30px，当前字体 + chevron，`Role::ComboBox`）；Session/Folder Editor 的 scheme/font 触发框（高 30px，占 300px 右控件列，当前值 + chevron，`Role::Button`）。两处都用 `anchored + deferred` 窗口坐标浮层（宽 320px）+ 独立 scrim，经 `context_menu_origin` 夹取（Settings 按触发框 prepaint 坐标下方/上方翻转）；Settings 字体行 32px、最多 8 行滚动、带忽略大小写搜索；Editor picker 行 30px、最多 8 行滚动、字体带搜索；当前项 `accent_soft` + `SEMIBOLD` + 勾选。选择只发 Host 调用，不乐观。详见 §15 / main-shell §20.7、§20.10。

### 5.5 标签、Dock 行、空态

- **标签**：高 26；活动 `tab_active_bg` + `text_primary` + 1px border；空闲透明 + `text_secondary`；hover `hover_bg`；前导 SVG 图标（`terminal` / `plus`），连接中的终端图标用 `success` 着色、否则 `text_muted`（v2 已用图标着色替代独立连接圆点）；AI 来源 10px semibold `AI` 徽标（`accent_soft`）；关闭用 SVG `close` 按钮（20 热区，`stop_propagation` 不触发选标签）；`+` 新建用 SVG `plus`；旧的 `Sessions / Docks / Focus` 标签条开关已移除（D40 工具条取代）。
- **Dock 行**：选中 `accent_soft` 或 `selection_bg`；hover `hover_bg`；文件夹/会话用 chevron/图标 + 缩进（**2026-12-27 起会话树每级 8px + 1px 连续祖先引导线，§18**）；标题 `text_secondary` 12 semibold；计数/详情 `text_muted` 12。**拖放反馈（2026-12-25）**：拖起 Saved Sessions 会话行时显示跟随指针的 pill 预览（`menu_bg` + accent 边框 + `shadow_md` + terminal 图标 + 会话名，超宽截断）；目标文件夹行在 `drag_over` 时以 `accent_soft` 高亮。只支持 session → folder。**2026-12-26**：session 行只保留图标 + 名字，不再显示 `user@host` connection detail；文件夹计数徽标、选中/右键/拖拽/重命名保留（§15）。
- **Dock 边缘拖拽**：左/右 dock 的内侧边与底部 dock 的上缘各有一条窄拖拽带；光标为列/行 resize，tooltip 说明可拖动；拖动中不重排内容，只走 Host 尺寸预览，松开持久化，Esc 还原（§13）。**2026-12-26**：手柄 hover 以 120ms 纯 opacity（ease-out-quint）淡入、离开/松手淡出，按下保持全亮；静止透明但保留 hitbox，`reduce_motion` 直接开关。
- **Dock 内部分隔条与 pane 交互（2026-12-26）**：同侧配对槽位同开时按 Host 投影比例分屏，中间是分隔条（**2026-12-27 更新**：透明命中带 11px；居中 2px 圆角 accent 示意线，分屏 hover opacity 0.48 / 拖动 0.8；外圈 dock 宽高拖拽条命中带仍 5px、2px 线 hover 0.45 / 拖动 0.8；左/右列=水平 `ResizeRow`，底部=垂直 `ResizeColumn`），仅双 pane 可见可拖（`panel_split_preview` 实时、松手 `panel_split_commit`、Esc 还原）。pane 头部 ×：mouse_down 只置 pressed、仍在按钮上松开才隐藏，无 `focus_ring_wrap` 蓝框，保留 role/aria/tooltip/hover/pressed。PANE 落点预览：工具条 28×28 显隐按钮仍是唯一拖源，拖动时目标槽画完整矩形（accent 0.14 填充 + 2px accent 边框），保留原 28×28 框 + 浮动 chip，overlay 纯绘制无 hitbox。详见 §15/§17 与 main-shell §20.1–§20.3、§22.9。
- **空态**：居中、`text_secondary` 标题 + `text_muted` 说明；只在 Host 明确空/未上报时显示，文案说明真实原因；不放假数据。**例外**：Sessions dock 空态只有单行 `暂无会话数据`（en-US `No session data`），不加第二行说明；Sessions dock 只显示树，无顶部 `SAVED SESSIONS` 工具栏与底部 `New Folder` 按钮（Refresh/Expand All/Collapse All/New Folder/New Session 在空白右键菜单）。

---

## 6. 层级、焦点与交互规则

- **绘制/模态优先级**：主窗内叠加层（高 → 低）：弹出菜单/右键菜单 > 连接层 overlay（D61 起替代旧 Quick Connect）> 主壳（终端/标签/Dock）；出现模态时先关闭弹出菜单。原生工具窗各自独立成窗：模态窗禁用 owner 主窗输入（关闭恢复），无模式 Find/SessionsManager/QuickCommands 不抢主窗（固定尺寸）；窗内子层（删除确认/编辑器/子页）按各工具窗契约覆盖。
- **键盘归属**：弹出菜单可见 → ↑/↓ 选择、Enter 激活、Esc 关闭，其余吞掉（`stop_propagation`）；连接层可见 → 键盘归连接层（协议选择/字段/按钮），其余键不落到下方终端，Ctrl+Q 透传；否则交给终端 key handler（`claims_keydown` 防双打）或平台 IME。原生工具窗由自己的键路由持有（关闭确认 Enter 不确认、Esc 取消等，见 main-shell §11/§17、§25.11）。
- **鼠标**：模态/浮层卡片 `.occlude()` + `stop_propagation`；遮罩点击关闭；底层 hover 可能仍命中的边界见 status §4。终端选择仅在真实终端位图显示时启用；连接层/空态不启动选区、不滚终端。
- **焦点**：`focus_ring` 用于键盘焦点；GPUI `track_focus` 在根视图；菜单项/tab 的完整键盘可达性尚未实现（见 status §3）。不要移除 focus 指示。
- **动效**：克制、可关是产品方向；**Stage E 已补 motion 层**（dialog 160ms + 8px、panel 160ms + 6px、popup 140ms 纯透明度、ease-out-quint、受 Reduce motion 立即切换）。**2026-12-24 晚**：popup/context menu 淡出 `CLOSE_MS=110ms` 纯透明度（逻辑关闭立即生效，仅不可交互快照）；其它表面仍 state-driven unmount；hover/press 无过渡为 GPUI 边界；不要为动效牺牲输入延迟。

---

## 7. 禁用项与“未迁移”规则（重要）

1. **已迁移动作**：启用条件严格由 Host 投影 flag（`ShellFlags`）或本地视图状态决定；点击 → `ShellAction` → 真实 Host `UiCall`（或明确的本地窗口/视图动作）。`suggested_host_call` 仅作映射表，bool/剪贴板/QC 提交等由 `main.rs::host_call_for_action` 特判。
2. **未迁移动作**：保持可见但 **disabled**，`enabled=false`、`action=None`、`hint` 写明缺少哪个能力（例：`"Session Editor is not migrated to GPUI yet."`、`"Split panes are not migrated to GPUI yet."`）；不调用不能完成的 Host 方法，不显示假成功，不乐观改 Host 状态。
3. **禁用视觉**：`text_disabled`；无 hover 填充、无 pointer；保持可读（≥ 2.5:1）。`hint` 已建模，原生 tooltip（约 400ms）悬停显示禁用原因。
4. **不在本版范围**（status §5）的入口：不因迁移而“顺手启用”；若产品决定变化，先改 status 再实现。
5. **空态/错误**：真实文案 + 真实原因；错误用 `critical`；加载/等待用中性 `text_muted`；不编造 Host 数据。
6. **Host 未 provision 的能力**（如隧道转发）：即使 Host 投影 `can_start/can_stop=false`，UI 不显示启停按钮；不假设“按钮存在=能用”。

---

## 8. 截图与视觉证据

截图目录：[`crates/yshell-gpui/docs/`](../../crates/yshell-gpui/docs)。均为 `PrintWindow` 捕获后**裁掉不可见窗口外圈黑边**的图（可见窗口 1280×831；`PrintWindow` 的不可见 resize 边框 1296×839 已裁掉）；不得把黑边带入文档/验收。

### 8.1 当前 v2 证据（2026-12-19，主壳 v2 + Phase 4；12:04–12:15 build，真实 Host + SSH 夹具；auth 截图来自 auth-4 真实 E2E，已裁黑边）

| 截图 | 内容 | 说明 |
|---|---|---|
| [`shell-v2-main.png`](../../crates/yshell-gpui/docs/shell-v2-main.png) | 主壳 v2 + D40 工具条总览：原生标题栏 + 菜单栏（File/Edit/Session/View/Tools/Help + gTerm 版本）、标签条（terminal/close/plus 图标，已移除重复 Sessions/Docks/Focus 开关）、左右 36px Tool Stripe（Sessions/SFTP；Tunnels/Quick Commands/Transfers）、Sessions 工具栏、Tunnels 真实行、终端 66×37、状态栏 | 12:13:39 build；SFTP 未打开 |
| [`shell-v2-file-menu.png`](../../crates/yshell-gpui/docs/shell-v2-file-menu.png) | File 下拉菜单：Quick Connect（Ctrl+O 高亮）/ Save Active Session（Ctrl+S）/ Settings...（Ctrl+,）/ Quit；New Session.../Sessions... 禁用；底部 hint footer “Open the Quick Connect overlay.” | 12:13:39 build；**历史截图，D61 起 File→Quick Connect 已删除/作废，不作现行证据**；已接线的 shortcut 才显示 |
| [`shell-v2-tab-menu.png`](../../crates/yshell-gpui/docs/shell-v2-tab-menu.png) | 标签右键菜单：Close / Close Others / Close Tabs to the Left/Right / Close All / Close Disconnected Tabs / Reconnect / Disconnect / Duplicate Tab；Rename/Split/Move 禁用 | 当前 v2 证据；按当前标签位置/连接态计算启用 |
| [`shell-v2-terminal-menu.png`](../../crates/yshell-gpui/docs/shell-v2-terminal-menu.png) | 中文终端右键菜单（D40 版）：复制（无选区禁用）/ 粘贴 / 复制当前行 / 复制屏幕内容 / 括号粘贴 / 全选 / 选择屏幕 / 清空终端 / 清除回滚缓冲 / 查找… / 开始记录 / 停止记录日志（禁用）/ 传输文件（禁用）；hint 中文 | 当前 v2/Phase 9 证据（19:20:32 更新，覆盖旧英文截图）；仅真实终端位图右键打开 |
| [`shell-v2-view-menu.png`](../../crates/yshell-gpui/docs/shell-v2-view-menu.png) | View 菜单：Sessions/Tunnels 勾选、SFTP/Transfers/Split 禁用、Full Screen、Focus Mode；终端 Select All 蓝色选区 | 当前 v2 证据；勾选状态来自 Host/本地布局 |
| [`shell-v2-about.png`](../../crates/yshell-gpui/docs/shell-v2-about.png) | Help > About gTerm 本地模态：整窗 scrim、卡片（宽 380）、版本来自 Host、迁移说明、Close | 当前 v2 证据；不调 Host；Esc/遮罩/Close 关闭 |
| [`shell-v2-settings.png`](../../crates/yshell-gpui/docs/shell-v2-settings.png) | Settings v1（General）：整窗 scrim + 760×600 卡片；左导航 General/Appearance/Terminal/SFTP/Security；Confirm before closing tabs / Confirm before quitting / Debug logging 开关；Language 只读；Close/Save | 12:13:39 build；Appearance/Light 预览/Save 落盘 E2E 通过 |
| [`shell-v2-tool-stripe-sftp.png`](../../crates/yshell-gpui/docs/shell-v2-tool-stripe-sftp.png) | 点击左条 SFTP 后：Bottom dock 打开、SFTP 空态、active 图标 accent 高亮、终端 66×23；状态显示 Host SFTP disconnected（测试夹具不支持 SFTP） | 12:04 build；真实 Host 行为 |
| [`shell-v2-auth-hostkey.png`](../../crates/yshell-gpui/docs/shell-v2-auth-hostkey.png) | Host Key first-trust：标题/lead/prompt/target/known_hosts/algorithm/fingerprint + Cancel Connection / Copy Details / Trust Once / Trust and Save | auth-4 E2E；1280×831 |
| [`shell-v2-auth-password.png`](../../crates/yshell-gpui/docs/shell-v2-auth-password.png) | Password prompt：host_text、遮蔽输入框、Connect 空输入禁用、说明文案、Cancel/Connect | auth-4 E2E |
| [`shell-v2-auth-hostkey-changed.png`](../../crates/yshell-gpui/docs/shell-v2-auth-hostkey-changed.png) | Host Key changed：critical 标题、MITM 警告、Expected/Presented、无 Trust Once；Cancel Connection / Copy Details / Replace and Trust | auth-4 E2E；Enter 不信任 |
| [`shell-v2-auth-master.png`](../../crates/yshell-gpui/docs/shell-v2-auth-master.png) | Master Password Unlock 错误态：“Incorrect master password. Try again.”；遮蔽输入；Quit / Unlock（Forgot 暂隐藏） | auth-4 E2E |

### 8.2 v1 基线（保留，仅历史对照）

| 截图 | 内容 | 说明 |
|---|---|---|
| [`shell-terminal.png`](../../crates/yshell-gpui/docs/shell-terminal.png) | 1280×831：真实 SSH 终端 102×39、Sessions 树、状态栏 `connected` | **v1 基线**（无窗内菜单栏/右键菜单/工具栏/About）；已裁黑边，保留作前后对照 |
| [`shell-quick-connect.png`](../../crates/yshell-gpui/docs/shell-quick-connect.png) | Quick Connect overlay | **历史 v1 基线；当前连接层（D61）见 §20，不作现行证据** |
| [`shell-tunnels.png`](../../crates/yshell-gpui/docs/shell-tunnels.png) | 深色主题 + Tunnels 真实行（Local/Dynamic，Idle）+ Add tunnel | **v1 基线**；已裁黑边 |
| [`shell-theme-accent.png`](../../crates/yshell-gpui/docs/shell-theme-accent.png) | Host app theme = Light + 橙色 Accent；终端配色不变 | **v1 基线**；已裁黑边 |

> 当前 v2 证据含 6 张 10:29 build 旧图（tab/terminal/view/about，无工具条/旧菜单）与 6 张 12:04–12:15 build 新图（main/file-menu/settings/tool-stripe-sftp/auth-*）；新图带 D40 工具条/快捷键/hint footer。旧图仅作第一批历史证据，不代表最新主壳。Settings/Auth/工具条为 Phase 4 增量；Session Editor、SFTP/Transfers/Quick Commands 真实内容、多窗、分屏、Find、Logging 等仍未迁移。

---

## 9. 无障碍、i18n、平台现状

- **无障碍**：v2 已给部分元素加 `role`/`aria_label`/`aria_selected`/`aria_expanded`（根 `Role::Application`、标签 `TabList`/`Tab`、菜单项 `Button`、会话行 `Button` 等）；`focus_ring` token 已定义；**AccessKit 未迁、未验证；键盘菜单导航/焦点顺序/屏幕阅读器未验收**。这是缺口，不要写成“已无障碍”。
- **i18n**：GPUI 当前硬编码英文，未接 `.po/.pot`；新文案避免中英混排；迁移 i18n 是后续独立任务。
- **平台**：仅 Windows 实测（GNU 工具链 + `D:\SDK\win-sdk-fxc\fxc.exe`）；macOS/Linux 未验证；长期按 GPUI Windows 文档改 MSVC + Windows SDK。
- **对比度门禁**：`theme.rs` 单测覆盖浅/深 + 6 accent 的对比度与层级；改 token 必须跑 `view::theme::tests`。

---

## 10. 设计变更检查清单

1. 是否属于 status 的范围？是缺口、本版不做，还是已交付？
2. 是否先更新了 `docs/design/gpui-design-language.md` / `main-shell.md`（或确认现有规范已覆盖）？
3. 是否使用 `theme.rs` token，而不是魔法色/像素？新 token 是否补了对比度/层级测试？
4. 是否遵循原生标题栏、菜单栏、紧凑密度、SVG 图标、禁用项规则？
5. 是否伪造了 Host 状态/动作？未迁移动作是否 disabled + 具体 hint？
6. 键盘/焦点/模态优先级是否保持不泄漏（Esc、外部点击、Enter 不确认、Ctrl+Q 已知例外）？
7. 是否有真实 Host + 真实 SSH / 真实输入 E2E 或独立 verifier 证据？未验证项是否写明？
8. 截图是否已裁黑边、是否标明 v1 基线 / v2 新图？旧原型是否只作为历史、未当设计依据？
9. 是否更新了 status（范围/决策）与 migration plan（进度/证据）？

---

## 11. 设计史与 Phase 4 增量（2026-12-19）

- **设计史**：`docs/design/design-history.md`。git 全历史最后视觉是 WinUI3/Fluent 2 原型（无 GPUI/Zed/原生标题栏/D41–D44 提交）；用户本轮 D41/D43 明确覆盖视觉——GPUI 0.3.0 中性风 + 原生标题栏 + 无 WinUI3/Fluent/Longbridge kit。**视觉按当前 v2 保留；历史 IA 继续继承**：D40 六槽位工具条/五面板、独立固定工具窗、中文主语言、七分区 Settings、Auth 四场景、隐藏未实现占位、完整快捷键。
- **D40 工具条**：最左/最右 36px 竖条；左 Sessions/SFTP，右 Tunnels/Quick Commands/Transfers；28×28 按钮、16px SVG、active `accent_soft` + accent 图标；Focus 隐藏；tab-bar 的 Sessions/Docks/Focus 重复开关已移除（Focus 仍在 View 菜单）。旧截图（tab/terminal/view/about）是 10:29 build 无工具条；`shell-v2-main.png`/`file-menu`/`settings`/`tool-stripe-sftp` 为 12:04–12:15 build。
- **标签条位置（2026-12-19 用户纠正）**：全宽菜单栏下方；标签条只占中间 workspace 列，**不侵占左右 Dock / PANE**。左右 Dock 从连接工具栏下方通高，底部 Dock 在 workspace 之下。标签条是 workspace leaf 的一部分（分屏每叶各有标签条），不是窗口级 chrome。
- **菜单快捷键/导航/hint**：`Ctrl+O/S/,/B`、`F5`、`F11`；↑/↓/Enter/Esc；popup 底部 hint footer（选中/悬停项）；未接线项不显示 shortcut；仍显示 disabled 占位（历史最新倾向隐藏）。
- **Settings v1**：整窗 scrim + 760×600 卡片、**7 分区**（General/Appearance/Terminal/Security/MCP/Advanced/SFTP）；未做 MCP Port/API key 文本输入、Debug log dir 绝对路径、自由文本编辑、1100×820/700 工具窗形态。**Auth**：password/host-key/master unlock 三模态；未做 auth_prompt 四场景/reset 子对话框/独立工具窗。
- **i18n**：仍硬编码英文（P0 设计欠账）；历史中文主语言待补。
- **测试**：gpui 191 / wire 20 / host 15；最终构建 12:13:39 / sha `5C378BC81143C50E`。
- **Saved Sessions 调整（12:44:17 build）**：会话行单行（标题 + host 内联 muted 截断，max_w 110；约 26px 行高）；`SAVED SESSIONS` 工具栏下方 `New Folder` 按钮 → 本地模态（380px，输入框，Enter/Create、Esc/Cancel/×/遮罩；空输入禁用）→ Host `create_root_saved_folder([name])` 在根下创建（不嵌套在已选文件夹/会话下）；不乐观伪造；键盘门禁含 `folder_prompt_open`。新截图 `shell-v2-new-folder.png`、`shell-v2-sessions-oneline.png`，`shell-v2-main.png` 已更新为单行版；旧两行截图描述已同步。

- **Phase 6（15:07:01 build）**：Auth 多方法提示四场景（password/multi-method/key-only/ssh-agent/keyboard-interactive 多轮；auth_dialogs 45 tests）+ Session Editor v1（720×640，Name/Host/Port/Username/Auth method/Password/Private key/Agent/Keyboard-interactive，dirty discard；session_editor 37 tests）；gpui 258 / wire 22 / host 15；截图 26 张；i18n/独立工具窗/Session Editor 高级分区仍待做。

- **Phase 7（15:46:34 build）**：Find in Terminal v1（Ctrl+F、560px modal、4 开关、match 计数、F3/Shift+F3、across 模型；find_dialog 31 tests）+ Session Logging v1（Tools→Logging/终端右键 Start/Stop、600px modal、Directory/File name/格式/时间戳/记录输入确认/覆盖确认/Start/Stop；logging_dialog 32 tests）；gpui 321 / wire 24 / host 15；截图 29 张；i18n、独立工具窗、输入即搜/光标移动、Browse/Open File、across 实机等仍待做。

- **Phase 8（17:45:21 build，部分）**：i18n v1：`view/i18n.rs` zh-CN catalog 1229 + EXTRA ~130（3 tests）；菜单栏/顶部与右键菜单 label+hint/禁用原因/按钮辅助/dock 标题/空态/QC/About 已中文（`shell-v2-i18n-file.png`、`i18n-view.png`）；gpui **324** / wire 24 / host 15；截图 31 张。**未完成**：Settings/Auth/Editor/Find/Logging 正文、状态栏/Host 动态 status、部分 aria/tooltip 英文；无语言切换/独立工具窗。
- **验证状态**：Phase 7 早期由 verifier-4 r5 + verifier-5 独立证据（QUOTA 中断，无最终报告）；之后由 verifier-7/8（Phase 9）、verifier-9（Phase 10）、verifier-10/11（Phase 11）独立验收；各 Phase 行记录当时 build/结果。
- **Phase 9（18:25:24 build；并行 workmate 统一验收）**：i18n 静态 UI 完成：Settings（99 本地 tr + 57 catalog）、Auth（17）+ Session Editor（28）、Shell（28）+ 状态栏/关闭确认/QC/About/提示框、Find/Logging；菜单/按钮/面板/七分区/四场景/编辑器/查找/日志全中文（E2E：中文 Settings/Editor/Logging + File/View + 已连接状态）。终端右键新增 Copy Current Line / Copy Screen / Select Screen（HostUiCall，menu 单测）。gpui **328** / wire 24 / host 15；构建 `56A34E614DB10126`；截图 34 张。保留英文：Host 动态 status/错误 detail、Host 行数据、路径/品牌/技术标识；固定 zh-CN（无 en-US 切换）；Find 中文截图已取得并覆盖旧英文图（`shell-v2-find.png`/`find-result.png`：`3 个匹配 · 1/3`）；终端右键三项真实点击/剪贴板已由 verifier-7/8 验收（BUG-7-1 已修）。
- **Phase 9 验收修复（19:25:40 build）**：verifier-7 通过 i18n（高覆盖）、Select Screen、回归；发现 BUG-7-1（Copy Current Line/Screen 不写 OS 剪贴板）→ lead 修 host_worker/main（回读 Host mirror → HostEvent::Clipboard），实测 OS 剪贴板 17/259 字符；Settings 外观/SFTP footer 与 Security Not set/Set 中文化；实际菜单 复制屏幕内容/选择屏幕；新增 `shell-v2-terminal-menu.png`；gpui **328** / wire 24 / host 15；构建 `5F3EAB0E4E343474`；截图 34 张；verifier-8 复验通过（report `%TEMP%\verifier-8\report.md`）。保留英文：Host 动态 status/错误 detail/Host 行/路径/品牌/技术标识；无 en-US 切换/独立工具窗。
- **Phase 10（20:32:35 build；workmate tab-panel-7；verifier-9 独立验收通过）**：Tab 右键「重命名…」→ 380px 共享文本提示框（重命名标签页/初值）→ Host `rename_tab`，不乐观；E2E smoke2→renamed/final；verifier-9 补测取消/×/遮罩、Ctrl+V、CJK、≤120、控制字符、Enter 前不乐观（仅真实 IME 未测）。D40 六槽位按 Host `stripe_buttons` 真实渲染（`ShellState.panel_slots` → DockLayout/tool stripe/active）；右键 stripe 或面板标题栏 → 面板菜单（Move to Left/Right/Bottom、6 槽位、Collapse/Expand、Hide → `panel_action`），Host 落盘 `panel_slots`/`active_slots`；E2E Tunnels 左/右/底/右上、Sessions 右/重启仍右、config 逐字节恢复、SFTP bottom dock；实际拖拽仍未实现。gpui **340** / wire 24 / host 15；构建 `AF037C5C40CA8517`；截图 **41** 张（+tab-rename*、panel-*）；报告 `%TEMP%\verifier-9\report.md`。
- **标签条归属（2026-12-19 用户纠正）**：标签条只占中间 workspace 列（菜单栏仍全宽），左右 Dock 从连接工具栏下方通高，底部 Dock 在 workspace 下方。修正于 22:40；23:44:10 build 真实 Host+SSH 截图/命中验证（`shell-v2-main.png`）。
- **Phase 11（2026-12-19 23:44:10 / sha `1665EE424442C5E6`；Host 2026-12-20 08:51:00 / sha `EF20520B…` 含 BUG-11-1/2 修复；verifier-10/11 独立验收 PASS-with-notes + verifier-11 定向复验 PASS）**：视觉沿用 v2 tokens/SVG/中性风，无新视觉体系；标签条只跨中间 workspace 列（左右 Dock 通高，不侵入 PANE；verifier-10 像素几何 y=61..93 只 x=296..963、底边框 y=94 只中心）；Settings MCP 可编辑端口/掩码密钥 + Advanced 真实调试目录；Session Editor 六分区（继承栏、选项卡片、三态行、Host 投影子对话框、警告/说明条、Test/Save&Connect）；SFTP/Transfers 采用紧凑 dock 工具条/列表/选中高亮/进度条/真实空态与错误态（无 WinUI/Fluent/假数据）；截图 **49** 张（+8 新面板/编辑器/设置图、替换 main/file-menu/settings-mcp/settings-advanced；旧图旧布局已标注）；gpui **439** / wire **28** / host 15。BUG-11-1 Auth Test ANSI 与 BUG-11-2 tri-state inherit 已修已复验。未做视觉/交互：独立 OS 工具窗、拖拽换槽、D40 drag、Alt 助记符/tooltip、真实远端 SFTP E2E。
- **Phase 12（历史构建 2026-12-20 03:00:54 / sha `69D9AB15…`；Host 03:02:36 / 41A2B504…；verifier-10/11 独立验收 PASS-with-notes + 定向复验 PASS；当前构建见 Phase 13）**：沿用 v2 tokens/SVG/中性风，无新视觉体系。**Auth Reset**：最高优先级确认卡（红色标题/警告横幅、无输入、只有取消/红色重置；Enter 不确认），次级 unlock 卡继续留在下层；警告文案已按 verifier-10 反馈改为准确表述「清除所有已保存的机密（如密码和口令），并移除主密码；会话、密钥条目和设置仍保留。此操作无法撤销。」；危险操作与文案层级清晰。**Folder Editor**：760×640 卡片，header + 可滚动三组（外观/终端/日志）三态行、继承/显式/重置分段、来源/色板/hint、choice chevrons、显式文本输入；footer 全部重置/关闭/保存；无 WinUI/Fluent 风格；限制：焦点行不自动滚动跟随、append/Backspace 文本、无 IME preedit、Root/Session 无入口；组语义：终端任一字段显式保存后同组回滚字段按 Host 语义 materialize 为显式，appearance 未触字段仍继承。**真实 SFTP 验收截图**：真实远端列表、下载选中、冲突卡（取消/跳过/重命名/覆盖）、真实 Transfers 行（completed/failed + 错误 + 行操作）、属性只读卡、修改权限卡；均 1280×831；无伪造行/假成功。BUG-12-1/2/3 修复后：跳过冲突不再显示 completed 0B（改为 cancelled）；失败行 Retry 真正重提 worker（不再卡 running 0B）；单文件重命名行目标显示实际 `notes (1).txt`。截图 **56** 张（Phase 12 +7：auth-master-reset、folder-editor、folder-editor-saved、sftp-downloaded、sftp-conflict、sftp-properties、sftp-chmod；替换 sftp-panel/transfers-panel 为真实 SFTP 图；auth-master-reset 已重拍新文案）；gpui **471** / wire **31** / host 15；Host `runtime::transfer` 9 / `runtime::sftp_ops` 3。

- **Phase 13（历史构建 2026-12-20 03:58:51 / sha `D8772D58…`；Host 03:02:36 / 41A2B504…；verifier-10/11 独立验收 PASS（report-phase13.md）；当前构建见 Phase 14）**：沿用 v2 tokens/SVG/中性风，无新视觉体系。**Known Hosts 管理器**：880×640 卡片 = header（标题/路径/×）+ 工具栏（accent 添加 + 次要编辑/移除/导入/导出 + 仅清除全部 danger 红 + 主机/密钥计数 + 关闭）+ 左 368px 分组列表（`host:port` + 密钥数、算法/指纹、Host 选中行高亮）+ 右详情面板（元数据字段 + Host `details_text` fallback + 已保存密钥数）+ footer 本地化 Host status；无伪造行/假空态。**Add/Edit/Import/Export 子对话框**：560×400 卡片，字段边框高亮、下方 helper/error 红字、右下 取消 + accent 主按钮或红 danger；导入/导出为路径文本；无 rfd Browse。**Remove/Clear 本地确认**：与 Auth Reset 同一 critical idiom —— 红色警告横幅、`取消` + 红色破坏按钮（移除/清除全部），**Enter/Space 不确认**；Esc/×/取消/遮罩仅取消。**Settings Security 主密码管理**：Security 页状态徽标（未设置/已设置/已设置·已锁定）+ 按钮（未设置仅 accent `设置主密码…`；已设置 `更改主密码…` 次要 + `移除主密码…` danger + 右对齐 `重置主密码…` danger）+ 准确说明区分移除（保留文件/fallback key）与重置（删除受保护数据）；主密码子对话框置顶覆盖 Settings（底层 Settings 可透视遮罩）：Set（New/Confirm 两行掩码+≥8 字符 hint+不可恢复警告+取消/accent 设置）、Change（Current/New/Confirm 三行+helper+取消/accent 更改）、Remove（Current 一行+红色警告+取消/red 移除）、Reset（无输入红色确认卡，沿用 Phase 12 准确警告）；所有输入仅圆点不显明文，aria 服务标签；`×` 在 header 右上。**画面证据**：`shell-v2-known-hosts.png`（真实 2 组/2 密钥/详情）、`shell-v2-known-hosts-add.png`（粘贴真实 OpenSSH 公钥行）、`shell-v2-known-hosts-remove.png`（整组删除红色确认）、`shell-v2-security-unset.png`、`shell-v2-security-set.png`（Set 掩码两行）、`shell-v2-security-settings.png`（已设置三按钮）、`shell-v2-security-change.png`（三行掩码）；全部 1280×831，共 **63** 张。**限制**：Known Hosts 无右键菜单，Import/Export 手输路径，append/Backspace 文本模型、无 IME preedit；Settings Security 管理器计数只读；消息/结果 fallback 英文未知状态。gpui **510** / wire **32** / host 15。

- **Phase 14（历史构建 2026-12-20 06:23:13 / sha `4121F074…`；Host 06:18:23 / 73EEB890…；verifier-10/11 独立验收 + 修复定向复验 PASS；当前构建见 Phase 15）**：沿用 v2 tokens/SVG/中性风，无新视觉体系。**Proxies 管理器**：960×640 卡片 = header（`代理`、summary、×）+ 工具栏（accent `新建…`、次要 `编辑…`/`复制`/`测试`/`移除…`、右侧计数 + `关闭`，按 Host 状态启用/置灰/加载文案“测试中…”）+ 真实行表（名称、协议、地址、用户名、已保存密码徽标/—、DNS 经代理 开/关、被引用会话或未引用、Host 选中行高亮 + summary 行高亮）+ 空态（“还没有托管代理。新建一个即可在会话中使用。”）+ footer Host 状态/测试结果（失败 critical）。**编辑器** 640×440（显式高度保证 footer 命中）：`新建代理`/`编辑代理`，名称、协议 4 chips（选中 accent soft）、主机、端口（digits-only，placeholder 127.0.0.1 不是值）、用户名、密码（仅圆点/可选提示、已保存说明）、DNS 经代理 switch + helper、error 红字、footer `取消`/accent `保存`；无 color picker/无明文秘密。**Host 投影移除确认**：`移除代理配置“<name>”？此操作无法撤销。` red 警告 + `取消`/red `移除`（Enter/Space 不确认）；被引用阻止卡显示会话列表 + `将引用会话改为不使用代理`（无红确认按钮）。**Terminal Styles 管理器**：960×680 卡片 = header `终端样式`/counts/×；左 372px 可滚动列表（名称 + 内置/自定义/默认徽标 + 前 4 角色 + ≤8 强调色色块，Host 选中行 accent wash）；右预览面板（真实 Host RGBA 终端图像贴合 500×150 框、主题背景、缺帧仅说明不伪造文本）+ 默认名 + 角色色 chips + 强调色 chips + 提示（内置只读/自定义可编辑）；footer `应用为默认`（accent）/次要 `编辑…`/`复制为自定义`/`删除…`/`关闭`。**编辑器** 760×680：（2026-12-25 追加：顶部固定 `预览` 条，Host `theme_manager_preview` 500×150 实时帧，表单可滚动；in-shell/native 均生效）`编辑终端样式` + 自定义/内置徽标 + 样式 ID；名称输入；`角色颜色` 4 行（前景/背景/光标/选区 十六进制文本 + 实时色块）；`ANSI 颜色（16 色）` 两列 0–15（hex + 色块）；footer 仅 `取消`/accent `保存`（原“保存并应用”按钮已移除：它不切换全局默认；应用默认由管理器显式动作完成）；错误改为滚动区外独立 feedback 区（位于 footer 分隔线上方、始终完整显示红字，不被 footer 裁切）。**删除确认**：`删除终端样式` 红色警告（名称 + 引用个数 + 引用删除后改为默认样式）+ 明确“按 Enter 或空格不会确认删除；请点击红色‘删除’按钮。”（历史文案；该教学句 2026-12-24 晚已删，Enter/Space 不确认的行为不变）+ `取消`/red `删除`。**画面证据**：`shell-v2-proxies.png`（2 行/副本选中/status）、`shell-v2-proxies-editor.png`（新建编辑器实填）、`shell-v2-proxies-remove.png`（Host 投影红确认）、`shell-v2-proxies-test.png`（真实连接失败结果）、`shell-v2-proxies-error.png`（端口 0 完整错误行）、`shell-v2-terminal-styles.png`（28 内置/真实 RGBA 预览）、`shell-v2-terminal-styles-editor.png`（克隆编辑器，名称+角色/ANSI 色块）、`shell-v2-terminal-styles-saved.png`（自定义 1/应用为默认启用）、`shell-v2-terminal-styles-delete.png`（红确认+Enter 提示）；全部 1280×831，共 **72** 张。**修复/验收补充**：verifier-10 指出代理编辑器错误行被 footer 裁切→已移到滚动区外，端口 0 显示完整“⚠ 无法保存代理配置：端口必须大于 0”；Host 清引用不落盘→已持久化 session 文件（重启不复活引用）；verifier-11 指出“保存并应用”不切换默认主题/空主题名可保存→按钮移除、Host 空名校验；lead/agent 修复后定向复验 PASS（report-fixes-phase14.md）。**限制**：Proxies 复制/移除为 Host prepare+from_menu 两调用；summary 中文计数；Terminal Styles 列表不自动滚到当前选中/默认行（初始默认也在折叠下）且新建用户行同样；仅 hex/名称文本编辑，无 color picker/rfd Browse、无独立窗口；Settings→Appearance 管理入口 Phase 15 已接（见下）；未知状态 fallback 英文。gpui **574**（proxies 34、theme 28）/ wire **35** / host 15。

- **Phase 15（2026-12-20 08:53:08 / sha `A59AC2A5…`；Host 08:51:00 / EF20520B…；verifier-10 核心 PASS-with-notes；verifier-11 最终复验 FAIL，BUG-15-C/D/E 源码已修随 Stage A 整包验收）**：沿用 v2 tokens/SVG/中性风，无新视觉体系。**Private Keys 管理器**：960×680 卡片 = header（`私钥` + summary `/ 0 key(s) · 0 passphrase saved · 0 referenced by saved sessions` + ×）+ 工具栏（accent `生成…`、次要 `导入…`/`重命名…`/`测试`/`导出…`/`部署…`/`移除…`/`关闭`，空态/无选中/无材料时置灰）+ 左 400px 列表（label 粗体、算法/指纹等宽缩略、`未保存口令`/`材料存在` 徽标、被引用会话或“未被已保存会话引用”，Host 选中行 accent wash）+ 右详情（Host details_text 等宽 fallback、`公钥` 等宽块 + `复制公钥`/`已复制公钥`、`测试结果` 分段、status kind/params 本地化、inline error）+ `口令管理`（只写掩码 input + 已存/未存徽标 + `保存口令`/`忘记口令` 按钮 + 说明“口令仅保存在本地只写缓冲并完整同步给宿主，界面不回显明文”）；footer 状态 + app 状态条。**子对话框统一 580-620px 宽卡片、显式高度**（修复 auto-height footer 点击失败）：Generate 580×460（ED25519/RSA chips、标签/注释/口令/确认 masked、错误红行、取消/accent 生成）；Result 580×340（`Generated key` 标题、标签/指纹/公钥等宽块、复制公钥/完成）；Import 620×580（文件/粘贴 tabs、路径/口令 masked、**记住口令** 可交互 chip、粘贴 masked 多行文本域、错误、取消/accent 导入）；Export 540×360（公钥只读、路径、错误、取消/导出）；Deploy 600×500（目标 chips、summary/command 等宽预览、错误、取消/部署）；Remove 520×250（红色标题 `移除私钥`、红色警告框含 Host `remove_warning_text`、说明“焦点移到红色‘移除’按钮也不会确认；只有鼠标点击才会移除。”+ 取消/red 移除）；Rename 520×260 本地 prompt。全部 body 可滚、footer 固定底部、header/× 右上。**Settings→Appearance**：在“强调色”和“字号”之间新增 `终端样式` 组（左标题+说明，右 secondary `管理终端样式…` 按钮，focus ring 高亮；仅 Appearance tab 显示），点击/Tab+Enter 打开主题管理器盖在 Settings 上方；Esc 单次关闭主题管理器回 Settings（焦点环保留）。**画面证据**：`shell-v2-private-keys.png`（空管理器）、`shell-v2-private-keys-generate.png`（Generate 表单显式 h460）、`shell-v2-private-keys-result.png`（Generated key 结果）、`shell-v2-private-keys-remove.png`（红色移除确认 + Enter 提示）、`shell-v2-settings-appearance-manage.png`（Appearance 新组）、`shell-v2-settings-theme-manager.png`（主题管理器在 Settings 上）；全部 1280×831，共 **78** 张。**限制**：Private Keys 无行右键菜单；子对话框部分受控控件为文本/只写 masked 区；同一字节级失败文案重试可能等 6s；复制公钥为本地 clipboard；部署确认可能耗时；公开 key 结果标题/详情部分英文来自 Host。gpui **612**（private_keys 34、settings 37、proxies 34、theme 28）/ wire **39** / host 15。
- **Phase 15 最终复验补充（verifier-11，FAIL/未签收）**：ED25519 加密生成/完成鼠标、BUG-15-B 键盘+鼠标单 Esc、有效 Import/粘贴、Export 仅公钥、Deploy 错误/取消、回归 PASS；**BUG-15-C** RSA 生成 unknown algorithm、**BUG-15-D** Import remember OFF 仍存口令、低 **BUG-15-E** deploy 目标标签重复端口/重复项；源码修复（RSA HashAlg::Sha256、import 使用 remember 标志并复位、user@host_label 去重）已入工作树，待 Stage A 整包重建验收。未签收，不把 Phase 15 写成 PASS。

- **Phase 16 / Stage A（2026-12-20 12:11:17 / sha `F7483CE6…`；Host 12:14:33 / `3B1A4E95…`；verifier-11 终审 PASS-with-notes / 已签收；首轮 BUG-A1/A3/D1/A2 修复后定向复验 PASS）**：沿用 v2 tokens/中性风/原生标题栏；无新视觉体系。**SFTP 远端操作**：SFTP 面板次级工具栏按钮（新建文件夹/重命名/删除/编辑远端文件，图标+文字宽版/紧凑、窄版 icon-only、禁用 aria 原因）；本地 prompt 卡片（输入框、captions/错误行、取消/主按钮）；红色删除确认卡（红色标题/警告、路径列表、红色删除+取消，Enter/Space/Tab/Esc/字符均不确认）；远端编辑条（loading 文本/`Remote edit: remote <-> local`、保存编辑/取消编辑）+ 8s pending；冲突卡新增 × + Esc/backdrop cancel。**Sync Input**：中心列 tab strip 下方 40px banner（icon+“Input Sync”+Ctrl/Alt 警示+目标数/来源标题+Pause/Resume+End all sync+On/Off），状态栏 SYNC 可点击 chip（active/notice、paused 样式、targets），tab strip 18px sync badge（`sync_role_text`）；Session 菜单/终端右键 toggle/Pause/Resume/Stop，tab 右键 Sync Input for This Tab + reason hint；非模态不抢文本/IME。**Sessions Manager**：960×680 in-shell modal，header+saved count、搜索框 caret/×/Refresh/Expand all/Collapse all/New Session/New Folder、树行（状态点+中文标签 空闲/连接中/已连接/失败/需要认证/已断开 + 英文错误/原因）、空态/无匹配、Host summary、底部 Close/Connect/Connect All；Connect All pending/6s 诚实提示；菜单 File Sessions…、Session Sessions Manager…/Connect All、folder Connect All。**Quick Commands**：右下面板从“暂无快捷命令”空态变为真实列表（行 label+command 等宽缩略、Run/Edit/Delete/↑↓ icon 按钮、禁用 hint、count/run-unavailable footer）；inline editor 卡片（label/command 单行输入、in-line Host error、取消/保存）；红色删除确认（仅鼠标/取消；Enter/Space 不确认）；运行成功/失败诚实 status。**Auth Remember**：Auth prompt 中“记住密码”行变为可交互 pill+focus ring+“连接时保存。”hint（Host 投影 flag，无 optimistic）。**Icon Browse**：Session Editor 外观 Custom image 的 `浏览` 按钮启用（原生 Win32 打开文件对话框，Image filter；后台线程 picker，不阻塞 GPUI；取消不改路径；选择后本地字段/Host draft，Save 落盘），替换旧禁用 hint。**没改**：主窗/titlebar 仍原生（D47）；新 UI 全部 in-shell/原生对话框，不新增自绘 OS 窗口 chrome。**画面证据**：Phase 16 新 UI 截图已选 13 张入 docs（`shell-v2-stage-a-*.png`，共 **91 张**，1280×831）。**验收**：首轮 `report-stage-a.md` FAIL → 修复 → verifier-11 终审 **PASS-with-notes / 已签收**（`report-stage-a-final.md`）：PASS SFTP/Sync/Quick Commands/Sessions Manager 搜索与执行/Auth+Icon/edge 21/21/回归；FAIL BUG-A1 RSA 长材料真实 OS keychain 2560 限制、BUG-A3 remote-edit 第二次保存 pending 卡住、BUG-D1 Connect All summary 不诚实、低 BUG-A2 deploy summary 重复端口；已由 verifier-11 定向复验 PASS，Stage A 终审 PASS-with-notes / 已签收。gpui **661**（sync 12、sessions_manager 16、quick_commands 8、sftp_panel 27 等）/ wire **41** / host 15。
- **Stage B / Phase 17（2026-12-20 22:39:38 / sha `B1B85717…`；Host 23:45:59 / `50580BB5…`；mcp 23:45:59 / `A6D3B327…`；verifier-11 终审 PASS-with-notes / 已签收（task-55；首轮仅 BUG-B4-1，修复后两次冷重启实测 PASS））**：沿用 v2 tokens/中性风/原生标题栏；无新视觉体系。**分屏**：真实两叶布局、每叶独立 tab strip（按 Host leaf tabs）、2px accent 聚焦框、聚焦叶主终端快照/其它叶副快照、splitter 拖拽（Host 比例）、Close Pane、Move to Pane N、QC/SFTP/empty honest notices。**原生多窗口**：File→New Window 第二原生 `gTerm` 窗（Windows 原生标题栏/窗口按钮）；tab context Move to New Window/Main Window；独立 **`gTerm - Settings`** 原生工具窗（980×720，单实例，原生 titlebar，非 in-shell 卡片）；窗口关闭确认 overlay `关闭窗口`（非末窗有连接：Enter/Space 不确认，仅鼠标关闭/Esc 取消）与 `退出 gTerm`（末窗 Host bullets，取消/鼠标退出）；无自定义 caption/D47。**D40 用户修正**：仅 28×28 tool-stripe 显隐按钮可拖；PANE 标题/正文/边缘不可拖；拖拽时目标高亮是**同尺寸 28×28 蓝色描边框**（含空槽占位，border only），不是大蓝框；drop 后 Host 槽位生效并持久化；click toggle、右键菜单、Esc 取消保持。**Settings 外观**：字体族 chips（Consolas / DejaVu Sans Mono）、字号 stepper 16→18（终端 zoom/字号保存后即时应用到已开终端）、Reduce motion 开关（Host 持久化；控制新 Settings 140ms 淡入）；备份字体只读、无自定义字体文件 browse。**语言**：General segmented 系统默认/简体中文/English；菜单/静态 chrome/对话框 live zh-CN/en-US；保留 en-US 动态中文残留边界。**A11y/键盘**：原生 400ms tooltip（菜单标题/行含禁用原因/stripe 图标/tab/icon 按钮）、Alt+F/E/S/V/T/H 助记符+行字母 chips、Ctrl+Tab/Ctrl+Shift+Tab、AccessKit 角色/标签/expanded/keyshortcuts。**截图**：Stage B 新 UI 截图待 verifier 验收产出后选入 docs（**109**：106×1280×831 + 3×980×751）；终审 PASS-with-notes / 已签收（task-55）。gpui **730**/ wire **45** / host 15；Host full lib 548/10（既有基线）。

- **Stage C / Phase 18（2026-12-21 01:37:47 / sha `6F7098D0…`；Host 00:50:33 / `8BC91C6C…`；mcp 00:50:33 / `718D0D24…`；终审 PASS-with-notes / 已签收（唯一验收者 verifier-11，report-stage-c.md））**：沿用 v2 tokens/中性风/原生标题栏；无新视觉体系。接入根 workspace（16 members）/xtask/dist/安装器；`gterm` 默认先启动 GPUI `gterm-ui-gpui`，缺失/启动失败/附着前退出→Slint `gterm-ui`（原生 titlebar 仍按 D47，`gTerm - Settings` 仍独立原生 Settings 窗）；`cargo xtask dist` 发布 5 个 exe + resources；GPUI 继承根 workspace 的 dev/release profile 与 lint 规则（`unsafe_code=deny` + 文档化 named allow，无 allow(warnings)）。Stage C 不新增用户可见页面/视觉变更；差异只在 starter/打包/质量门禁。截图 **115 张**（112×1280×831 + 3×980×751；Stage C 新选 6 张 1280×831：primary-default / input-once / d40-mid-28 / split-down / second-window / quit-confirm）；实现接入见 `main-shell.md` §16.24 与 `docs/product/yshell-current-status.md` §2.3。

- **Stage D / Phase 19（2026-12-21 12:40:57 GPUI / 12:42:04 Host；verifier-11 **产品终审 PASS-with-notes**（task-64，`report-stage-d.md`，无产品 BUG；docs 修复后 docs-only 终审 PASS-with-notes / 已签收（task-66）））**：沿用 v2 tokens/中性风/原生 titlebar（D47）无新视觉体系。**工具窗扩展**：Settings→11 个独立原生工具窗（Logging/Find/Sessions Manager/Known Hosts/Proxies/Terminal Styles/Private Keys/Session Editor/Folder Editor/Auth；单实例、原生 X/Esc 路由；主窗无重复 overlay/key）。**窗口确认**：非末窗关闭确认新增 `不再询问` checkbox（Host 持久 `confirm_close_session=false`）；最后窗口退出确认不变。**Auth**：多轮 keyboard-interactive 提示（真 live bridge：Host-only 2 轮+cancel、GPUI fast typed rounds connected、slow 43.6s gap connected PASS）与 key-path Browse（真 Win32 picker→selected path→key-only connected+Cancel keeps path，task-64 PASS）；边界见 status §2.4。**键盘/可访问**：F6/Shift+F6 环与 Tab/方向键 roving focus ring（1px `theme.focus_ring`+selection wash）；F10 与纯 Alt tap-release 菜单武装、plain access letters、tooltip 尾部；vendor GPUI `aria_disabled` 使 popup 禁用行呈现真 UIA `IsEnabled=false`。**主题/字体**：Theme Manager 列表自动滚到 selected/default；role/ANSI 色块打开原生 Win32 ChooseColorW；Settings Appearance 主字体与 Backup 字体提供原生 `.ttf/.otf` Browse/Clear；长路径 chip 截断。**会话/快捷命令**：Sessions Manager 行操作 Edit/Duplicate/Delete(红确认)/Open SFTP；Quick Commands 行 Duplicate/Copy command + View 菜单 checkable toggle；Sessions 计数 en/zh。**边界**：仍 in-shell 的 Quick Connect/About/简单 prompts/close-tabs 确认/Quick Commands add-edit-delete/SFTP 局部 prompts/docks；Tunnels 真实转发未 provision；split/mixed-DPI/真实二启边界同 Stage C；AccessKit 环范围/disabled 仅 popup rows；自定义字体保存/Backup Browse 部分 E2E 未完成。**测试**：GPUI 774/0/1、wire 45、gpui-host 15、Host full **574/0/0 GREEN**、`cargo xtask check` 与 `cargo xtask test` PASS；**Slint fallback 12:09:53 / 1,214,504,267 / `FFF2A66C…`**（早于 Slint 模板/Theme token-only 修复）；docs 截图 **132 张（**121×1280×831** + **3 张 980×751 native Settings** + **8 张 varied native Stage D**：Known Hosts 980×771、Logging 760×711、Find 720×651、Sessions Manager/Terminal Styles/Session Delete Confirm 3×1040×791、Session Editor 800×751、Auth 760×671；Stage D 新选 17 张=9 主窗+8 原生）**，Stage D 新选 17 张见 crates README §19.4。


### Stage E / Phase 20（2026-12-22 15:24:24 GPUI / 14:13:05 Host；verifier-11 task-91 终审 PASS-with-notes / 已签收，report-stage-e.md；BUG-E1 修复后定向复验 PASS）与 **D49 原生对话框/交互返工（用户 2026-12-21 晚修正）**

> 用户强烈否决旧版“原生窗口里塞 in-shell 小卡片”的做法，并指出窗口能力/模态/右键菜单/动效/文案问题。以下为强制规范，Stage D 旧 in-shell 模态示意仅作历史、不再用于原生独立窗；未迁 in-shell fallback（如有）保持原行为。

- **原生对话框构成**：native OS titlebar 是唯一标题栏；内容 full-bleed，仅正常 padding；**禁止**整窗 scrim/黑底、围绕内容的卡片边框/阴影、内层标题/重复 ×；窗口按内容定尺寸（Auth password 580×320 outer ~586×349；unlock 340、master 420、hostkey 460、multi 540 scroll；About 440×300、TextPrompt 440×240、Confirm 460×260、CloseTabs 500×360、WindowClose 520×420、Settings 980×720、Logging 760×680、Find 560×280（across 结果列表时 560×500）、SessionsManager 960×680、KnownHosts 980×740、Proxies/TerminalStyles/PrivateKeys 1040×760、SessionEditor 800×720、FolderEditor 860×740、Auth、SFTP 760×640、QuickCommands 480×560）。32 字节内边距统一、长内容可滚动、125%/150% DPI 不裁切。
- **窗口能力**：modal 对话框 `WindowKind::Dialog` + `is_resizable=false` + `is_minimizable=false`；vendored Windows platform 忽略 `SC_MAXIMIZE/SC_MINIMIZE`（无 WS_THICKFRAME/WS_MAXIMIZEBOX/WS_MINIMIZEBOX，EX_DLGMODALFRAME），不允许双击最大化/拉伸。modeless 工具窗（Find/SessionsManager/QuickCommands）保持 `WindowKind::Normal`（owner main 可操作），但同样固定内容尺寸（`is_resizable=false` + `is_minimizable=false`，无拉伸/最小化/最大化）并 full-bleed（无内层标题/×/scrim/卡片）。仅 OS 原生关闭；无自定义 caption。Main/主窗正常可缩放。
- **模态分类（legacy `dialog_windows.rs`）**：**无模式（owner main 可操作）：Find、Sessions Manager、Quick Commands**；**模态（owner main 输入禁用，嵌套 modal depth，关闭全部恢复 focus）：** Auth、Settings、Logging、Known Hosts、Proxies、Terminal Styles、Private Keys、Session Editor、Folder Editor、About、TextPrompt、ConfirmPrompt、CloseTabsConfirm、WindowClose、SFTP Host/local prompts 等所有 aux。模态期间 main 鼠标/键盘/菜单 no-op；Esc/取消/错误释放 owner。Quick Connect 为 workspace 页、SFTP/Transfers 为 dock（非 OS 窗）。
- **文本右键菜单**：所有文本编辑字段（单行 + Private Keys 多行粘贴区）支持右键 Cut/Copy/Paste/Select All（zh/en 短标签、Role::Menu/MenuItem、aria shortcuts/disabled、pointer-anchored、Esc/click-outside、键盘导航）；masked 字段禁用 Cut/Copy（含私钥粘贴区），Paste/Select All 可用；Paste 仅剪贴板非空；原生工具窗在自身窗口绘制 popup；不吞终端/列表/tab 菜单。多行 Private Keys 粘贴区用共享 text_edit：行内 Home/End、Up/Down、Ctrl+Home/End、Shift 选区、Delete/Backspace、Ctrl+A/C/V/X（masked 禁 Copy/Cut）、点击 focus 置尾；鼠标拖选/任意字符点定位未做。
- **动效**：`view/motion.rs`：dialog 160ms fade+8px rise；Quick Connect 160ms+8px；dock panel 160ms+6px（左/右/底）；Settings 160ms+8px；所有 native tool overlay wrapper 160ms+8px；reduce_motion=true →立即静态。**popup/context menu（2026-12-24 晚改）**：140ms 纯透明度淡入，无位移/缩放（`EnterKind::Popup` 位移 0）；逻辑关闭立即生效，110ms 纯透明度淡出只画不可交互快照；其它表面仍 state-driven unmount；hover/press 无声明式 transition（GPUI Div 无 CSS transform，保留即时 hover/active）。
- **文案**：UI 说明必须人话、简洁，无多余解释影响界面协调。Auth helper “Used for this connection only.”；About footnote removed；菜单/右键 labels 简短；错误/禁用原因只说必要信息；未知/raw Host 错误不强行翻译。**2026-12-24 晚**：Theme Manager 删除确认的 Enter/Space 教学长句已删（Enter/Space 不确认的行为不变）；Tunnels/状态栏等截断处用 tooltip 显示完整文本。
- **Stage E portable dist**：**Stage E portable dist 已重建并 verify PASS（2026-12-22 16:01:58，after BUG-E1 fix）**：`dist\gterm-0.0.0-dev.c3cc6a8-windows-x86_64-portable.zip` **35,705,006 B / sha256 `BB0378702A34C8C32FBFFC7FA4BB8573EF2456840CCCFB290D2C20AB5250FD1A`**；`SHA256SUMS.txt` 已生成；`tools\dist\verify-portable.ps1` PASS（45 entries、5 exes byte-match release、4 个 CLI --version smoke、BUILD/README/PORTABLE 文档；GPUI smoke 故意跳过）；release exe sha256：`gterm.exe 3BE9DF1B…A6FB`、`gterm-ui-gpui.exe 36FE9043…4267`、`gterm-ui.exe 95358826…9B`、`gterm-session-worker.exe 419A244A…5222`、`gterm-mcp-daemon.exe 9E54BEF7…84EF`；日志 `tmp\stage-e-dist\dist-build-fix1.log`、`verify-portable.log`、`checksums.log`。旧 Stage C zip `515D376B…` 已被同名新 zip 替换（历史证据保留）。
- **BUG-E1（已关闭）**：native SessionEditor 的 nested discard/login-step/tunnel 已改为 full-bleed pages（无 scrim/card/inner title/×；in-shell fallback 不变）；2026-12-24 09:35 定向复验 PASS。
- **Stage E 视觉范围**：沿用 v2 tokens/中性/原生 titlebar/SVG，无新装饰体系；Tool windows 数量 19（见 main-shell §16.25）；状态/文本/焦点环沿用既有 tokens；键盘 F6 环含 split leaves/status SYNC/dock rows/Quick Groups；UIA Invoke/ExpandCollapse/ListItem selection；aria_disabled；hover tooltips。**测试**：GPUI 881/0/1、Host full 594/0/0、wire 47、gpui-host15、xtask30、xtask test/ci 1978/0/2、xtask check/fixture PASS；docs 截图 **152** = 132 既有 + 20 Stage E 新选（§20.4 明细）。**BUG-E1 已修（定向复验 PASS（BUG-E1 CLOSED））**：SessionEditor 内部子层（discard/login-step/tunnel）在 native SessionEditor 窗口内作为 full-bleed page（无 scrim/card/inner title/×；内容 heading 可留、无 ×；in-shell fallback 不变）；**仍边界**：NVDA voice unavailable；mixed-DPI 第二屏未实机；真实 MS Pinyin 在 Auth 窗仅 WM_IME_CHAR/dead-key；OSC8 未解析；Stage E dist zip 已重建 + verify PASS。

---

## 12. 2026-12-24 晚 UI 规则增补（已过编译/静态检查；未测试、未提交、未实机验证）

> 状态：以下规则对应源码已改，并已通过编译与静态检查（`cargo check --offline --workspace --all-targets`、`cargo fmt --all --check`、`cargo clippy --offline --workspace --all-targets --all-features --locked -- -D warnings` 均 exit 0、无 warning）；**仅编译/静态检查，未运行任何测试，未截图验收**；逐项实现位置与边界见 [`main-shell.md`](main-shell.md) §17 与 status §2.8。
> 最终状态：theme-editor-preview 已接；41 个改动/新增 `.rs` 已统一 rustfmt；static-review-2 静态审查（除 `sftp_panel` 最后一轮复审）未发现已知阻塞项；仍未运行测试/实机验证/截图。

- **原生工具窗**：所有工具窗（含无模式 Find/SessionsManager/QuickCommands）native titlebar 是唯一标题栏；内容 full-bleed（无 scrim/居中圆角卡片/重复内层标题/×）；仅内嵌 in-shell 卡片保留旧样式；工具窗 root 顶部统一 8px 留白。无模式三窗仍 `WindowKind::Normal`（不抢 owner 主窗），但固定尺寸、不可拉伸/最小化/最大化：Find 560×280（across-tabs 560×500）、SessionsManager 960×680、QuickCommands 480×560。子页/子对话框在 native 窗内 full-bleed，保留紧凑子页标题（不是第二层标题栏）。**2026-12-25 更新**：尺寸表改为内容适配（SessionsManager 等数值已变），并增加 owner 主窗实时锚点与 DPI/最大化防御，见 §13；本条中的尺寸数字是 2026-12-24 时点。
- **菜单动效**：popup/context menu 纯透明度淡入 140ms / 淡出 110ms，无位移/缩放；`EnterKind::Popup` 位移 0；Dialog 8px、Panel 6px 不变；reduce_motion 立即静态；位置保持原锚点；Top 菜单已打开时 hover 另一个标题即时切换（无动画）；点击外部（含菜单栏空白处）收起。覆盖 Shell 主 popup/文本右键菜单与全部行菜单（Known Hosts/Proxies/Private Keys/Theme Manager/Sessions Manager/Quick Commands/Session Editor/SFTP）；ghost 非交互，切层/Host 对话框接管/目标消失时可能不绘制或立即消失。
- **行级操作进右键菜单**：工具栏只留全局/创建动作的 icon 按钮 + tooltip，Close 在右下 footer。Known Hosts（Add/Import/Export/Clear All；行 Edit/Remove）、Proxies（+ New；行 Edit/Duplicate/Test/Remove）、Private Keys（+ Generate/Import；行 Rename/Test/Export/Deploy/Remove）、Theme Manager（+ New；行 Edit/Duplicate/Delete）、Sessions Manager（搜索 + New Session/New Folder 图标；会话/文件夹/空白三套菜单；footer Connect / Connect All + 最右 Close）、Quick Commands（行内只留 Run；行右键 Edit/Duplicate/Copy command/Move to group/Up/Down/Delete；组头右键 Rename/Move group up/down/Delete；顶部 Add/New group 图标）、Session Editor（Login 工具条只留 Add Keys/Add Wait，行右键 Edit/Duplicate/Move Up/Down/To Top/To Bottom/Delete；Tunnels 工具条只留 Add Tunnel/Clear Tunnels，行右键 Edit/Duplicate/Delete）。
- **Sessions dock**：只显示树（根行 = Saved Sessions 文件夹，folder/terminal SVG 图标）；无顶部工具栏/底部 New Folder 按钮；Refresh/Expand All/Collapse All/New Folder/New Session 在空白右键菜单；空态只有单行 `暂无会话数据`。
- **选区统计**：状态栏右侧独立只读 chip `已选择 N 个字符 · M 行` / `Selected N characters · M lines`；Host 投影 `terminal_selection_characters/lines` + fast state；无选区/非终端/断开隐藏；Ctrl+A 仍是终端 `^A`。
- **Tunnels 与 tooltip**：Tunnels Start/Stop/Add 为图标按钮 + tooltip；状态栏/错误/详情截断处 tooltip 显示完整文本；Theme Manager 删除确认删除 Enter/Space 教学长句（行为不变）。
- **SFTP**：`[ui] sftp_show_local_directory`（默认 true）、`[ui] sftp_download_directory`（默认 None/空）；隐藏本地目录时只显示远程 pane、上传禁用并提示；下载由 Host `resolve_sftp_download_dir` 解析（本地可见→当前目录；隐藏→配置目录或系统 Downloads）。Windows 拖入（Explorer→远程 pane）已接 `HostArg::StrList` + `.on_drop` → `drop_on_remote`（已过编译/静态检查，未测试未实机）；拖出到 Explorer 需 vendor 自写 OLE 且远程先落盘，本轮不做；macOS/Wayland 拖出、Linux 拖入、X11、虚拟文件边界见 main-shell §17.6；拖到终端不自动上传。
- **SFTP dock 右键菜单与工具条**：`sftp-toolbar` 统一 icon-only + tooltip，只留 Upload Selected / Download Selected / New Folder；dock 常驻 `sftp-remote-ops` 行已删，行级/空白动作进右键菜单（remote 文件/目录/多选/空白、local 行/空白各自菜单；Open、Edit Remote File、Download、Rename...、Delete...、Change Permissions、Copy、Copy Remote Path、Properties、New Folder、Refresh、Show hidden files、Paste、Parent/Root、Home、Upload to Remote、Move to Remote 等真实动作）；菜单 deferred+anchored 窗口级 scrim、viewport 夹取、纯 opacity 淡入淡出、Esc 只关菜单、右键先选中、远端项需 Host selection 与目标一致。**split leaf 例外**：保留 icon-only `remote-ops` 行（New Folder/Rename/Delete/Remote Edit/Properties/Chmod），leaf 右键仅选中不开菜单。明确跳过且未伪造：Download To.../Copy To...、Upload Here.../Upload Files...、local Delete Selected、local Rename/Properties/New Folder。详见 main-shell §17.7。（**2026-12-26 定稿**：SFTP Dock 已删除 `sftp-toolbar` 与 `remote_ops_row`，状态行与 Upload Selected / Download Selected / New Folder 按钮不再在 dock 显示；这些动作走右键菜单（拖入上传保留）。compact 状态 + Upload/Download 工具条与 `remote_ops_row`（`SftpOp` 列 + Properties/Chmod）仅 Split leaf 保留。滚动条、折叠本地栏与菜单窗口坐标锚点见 §16。）
- **Theme Editor 实时预览**：管理器右侧预览保留；编辑子页（`theme_manager_editor_card`）顶部固定 `Preview`/`预览` 标题 + `theme-editor-preview-box`（500×150），数据为 Host `theme_manager_preview` 帧（示例终端文本；无帧/坏帧回退文案，不伪造终端文本）；编辑草稿颜色时 Host palette 取自 editor draft，实时刷新；预览固定在表单上方，名称/角色色/ANSI 表单可滚动；in-shell 与 native 均生效。详见 main-shell §17.8。

---

## 13. 2026-12-25 工作树规则增补（仅编译，未运行测试/未实机/未截图）

> 状态：以下规则对应源码已在工作树中（HEAD `fb50bfe`，未提交/未 push）；**只跑编译，未运行任何测试、未实机/截图验证**；`cargo check --offline --workspace --all-targets --target-dir target` exit 0（见 status §2.9）。实现位置与边界见 [`main-shell.md`](main-shell.md) §18。`sftp-table` 的 SFTP 文件表列宽拖动、横向滚动、字号图标已定稿（工作树中），规则见本节与 main-shell §18.7。

- **状态栏**：左侧只保留连接状态点 + 连接标签 + 连接目标；不再显示每次操作的 Host 说明文字（`display_status_text` 不渲染）。右侧选区统计、SYNC chip、REC、尺寸、encoding、backend 不变；chip 仍只在 Host flag/字段为真时显示，不本地伪造。左下 "已打开…" 等长句不再出现，减少状态栏噪声。
- **Dock 边缘拖拽**：左/右 dock 的内侧边与底部 dock 的上缘各有窄拖拽带，hover/拖动中 accent 高亮、列/行 resize 光标、tooltip；拖动中只走 Host `panel_width_preview([side,width])`（整数去重、仅内存预览），松开 `panel_width_commit` 持久化；Esc 还原起始尺寸并 commit；拖动中其它键吞掉。手势状态纯本地，与 splitter 拖拽互斥；Host 是尺寸权威。**2026-12-26 更新**：三条宽/高拖拽条 + 三条 dock 内部分隔条统一 `HandleFadeState`：hover 以 120ms 纯 opacity（ease-out-quint）淡入、离开/松手淡出，按下保持全亮（静止透明保留 hitbox，`reduce_motion` 直接开关）；新增配对槽位比例分屏与内部分隔条拖动，见 §15 与 main-shell §20.1。
- **工具窗尺寸/定位**：所有工具窗按内容适配尺寸（管理器、Logging、Session/FolderEditor、各提示窗、Auth/SFTP 子对话框/WindowClose 动态尺寸），不再沿用旧浮动卡片的大尺寸表；具体数值以 `tool_window.rs` 为准。弹窗以 owner 主窗当前实时**可见外框**（含原生标题栏/边框，`Window::outer_bounds`）中心为锚点（owner 未知时 active/last-focused/first main）；弹窗可见外框中心与父窗口外框中心严格对齐，位置不再因靠边裁剪而偏移；尺寸仍限制在主窗所在显示器 work area 内。主窗移动/最大化/副屏后新弹窗跟随。打开时与稳态检查实际 client size，被最大化或大于 desired+容差 → resize 回 desired，小于 desired 的工作区 clamp 不纠正；vendored Windows 平台层在最终 DPI 下重新落位。未实机验证 mixed-DPI/第二屏。
- **Saved Sessions 拖拽**：仅会话行可拖（pill 预览），仅文件夹行可接收（`accent_soft` drop 高亮）；dock 树与 Sessions Manager 均支持，含根 Saved Sessions 与折叠文件夹；drop → Host `move_saved_session_to_folder`，Host 负责 no-op/unique 改名/失败回滚，Shell 不乐观改树。只支持 session → folder，不支持文件夹拖拽/排序。
- **SFTP 跟随 cwd**：终端 OSC 7 / OSC 9;9 → `reported_cwd` → Host 跟随；只在 active 远端 SSH tab、SFTP 视图已链接到该 tab、会话 Connected 且非本地、仍在 follow 模式，且当前目录在默认 `/`、上次跟随路径或尚未跟随时采用；手动导航后停止；未知/本地/UNC 不用；默认 `/` 是既有默认，不主动安装 shell 钩子；跟随目录列举失败回退 `/` 不标 Failed；per-tab 停放/恢复。详见 main-shell §18.4。
- **SFTP 底栏**：常驻选择摘要/提示句移除；只有真实 listing error 或 SFTP 不可用时显示底栏提示（remote-edit 条不变）；`footer_hint` 纯函数保留。不伪造错误，不把常规摘要伪装成问题。
- **SFTP 文件表（sftp-table 定稿）**：列宽拖动 per side（`SftpColumnWidths`，本地视图状态不落盘；默认 Name 120 / Size 64 / Modified 112 / Permissions 88，clamp 范围 Name 96–640 / Size 60–200 / Modified 108–260 / Permissions 76–180）；列头右缘 8px 手柄、capture 探针跟随、松手定宽、左键丢失取消还原；SFTP dock 焦点下 Esc 取消还原、其它键吞掉；拖动不触发行选择/排序、不调用 Host。横向滚动：外层 `overflow_x_scroll` + 固定 `total_width` 内容列，列头与行同步横移；普通滚轮纵向，Shift+滚轮/倾斜滚轮/触控板横向；表底 10px 自绘 overlay 滚动条（2026-12-26 定稿：6px 圆角胶囊；仅溢出时出现，可拖滑块/点轨道跳转，不调用 Host；列表右侧另有同一机制的纵向滚动条，见 §16）；dock 与 split leaf、local 与 remote 的滚动偏移各自独立。字号/图标：行高 26，行 Name 12.5px、Size/Modified/Permissions 12px，列头 12px（列头行高 24），行内图标 14.5px（16px 盒），pane 头部图标按钮 24px、SFTP 操作图标按钮 26px。详见 main-shell §18.7。**仅编译，未运行测试/未实机。**（2026-12-26 定稿：纵向滚动条、Dock 状态/工具条移除、折叠本地栏与右键菜单窗口坐标锚点已落地，见 §16；仅编译，未运行测试/未实机。）
- **菜单栏**：移除左侧 accent `terminal` 品牌图标及其外层容器（`shell.rs::menu_bar`）；bar 左 padding 保留，六个菜单标题直接起头并保持左对齐，不出现空洞/塌陷；标题、Alt/F10 助记符、hover 切换、空白点击收起、右侧 `gTerm <version>` 不变；无品牌 logo 点击目标。详见 main-shell §18.8。**仅编译，未实机。**
- **i18n**：`session-moved` 中英文补齐（普通 + 同名自动改名的 `as` 句式）；`session-moved` 是本轮唯一新增 literal status kind。

---

## 14. 2026-12-25 editor-ux：Session Editor 与新建文件夹（仅编译，未运行测试/未实机/未截图）

> 状态：对应源码在工作树中（HEAD `fb50bfe`，未提交/未 push）；仅编译确认，未运行测试/未实机。实现位置见 [`main-shell.md`](main-shell.md) §19 与 status §2.10。

- **Session Editor 分区**：General 只保留 Folder（只读，Host 有时）/Name/Host/Port；Authentication 为 继承条 → Username → Auth method 分段 → 当前方法字段（Password / Passphrase 等）。字段绑定、校验与保存调用不变；只是把所有认证方式共用的 Username 放到认证分区首位；键盘焦点顺序随之调整。（**2026-12-26 更新**：General 还包含会话图标与备注；Authentication 改为 Settings 风格；Appearance 改为页级 Inherit + 固定预览；见 §15。）
- **新建文件夹**：New Folder / New Folder Here（dock 与 Sessions Manager）打开 Folder Editor 新建模式（投影 `folder_editor_is_new`），不再用只输名字的 TextPrompt；顶部名称输入（第一焦点）+ Appearance/Terminal/Logging 三组继承/显式/重置默认项，无 IP/端口/认证等会话专有字段；footer 为 `取消`/`创建`（新建模式隐藏 Reset All）；保存校验通过后 Host 创建 `.folder.toml` 并展开父目录，取消/Esc/×/遮罩不创建；原生窗口仍是 `gTerm - Folder Editor`（zh-CN 现有 i18n 为 `gTerm - 文件夹编辑器`），内容区标题 `新建文件夹`；状态 `folder-defaults-new-name-required` / `folder-defaults-new-name-invalid` / `folder-defaults-created` 由 `folder_editor.rs` 的 `folder_tr`/`folder_fmt` 本地中文化（未改共享 `language.rs`/`i18n.rs`/`.po`）。详见 main-shell §19.2。（**2026-12-26 更新**：三组改为每页一个 Inherit 开关行 + Settings 风格配置行/分段 pill/toggle，不再逐字段继承/显式/重置分段；见 §15 与 main-shell §20.10。）

---

## 15. 2026-12-26 规则增补：dock2 / appearance2 / editor2（仅编译，未运行测试/未实机/未截图）

> 状态：对应源码在工作树中（HEAD `8f8bb9b` + 未提交改动）；**本轮改动仍仅编译、未运行测试、未实机/截图**（按用户只编译不跑测试）。实现位置与边界见 [`main-shell.md`](main-shell.md) §20，范围见 [`yshell-current-status.md`](../product/yshell-current-status.md) §2.11。
> 旧时点更正：此前文档里的“Settings 字体族 chips / 只读”、“PANE 拖拽仅 28×28 同尺寸描边、无槽位预览”、“Session Editor 每字段 Inherit/Explicit”、“Saved Sessions 会话行显示 `user@host`”、“dock 手柄 hover 只是 accent 高亮”等均已过时，以本节 + main-shell §20 为准；§16 等历史记录保留当时快照。

- **Dock 比例分屏与三条内部分隔条**：左、右 dock 列的两槽同开时按 Host 投影的 split ratio 上下分，底部行两槽同开按 ratio 左右分，单槽占满。三条内部分隔条的透明命中带为 11px（`SPLIT_HANDLE_THICKNESS`），仅双 pane 可见：左/右列上下之间水平（`ResizeRow`），底部左右之间垂直（`ResizeColumn`）；命中带内居中画 2px 圆角 accent 示意线（`RESIZE_HANDLE_LINE_THICKNESS=2`；分屏 hover opacity 0.48 / 拖动 0.8），hover/按下由 `HandleFadeState` 淡入淡出、可拖动，Host `panel_split_preview` 实时回写比例，松手 `panel_split_commit`，Esc 还原起始比例并 commit。外圈 dock 宽/高拖拽条命中带仍 5px（`DOCK_HANDLE_THICKNESS`）、2px 线 hover opacity 0.45 / 拖动 0.8。默认 0.5 / 0.5 / 0.62，ratio 0.20..0.80。指针按 GPUI 实测 body 几何换算到 Host 默认 panel area 1440×794；GPUI 当前未上报 `panel_area_resized`，是已知边界（未实机）。详见 §17 / main-shell §22.9。
- **六个 resize 手柄统一淡入淡出**：三条 dock 宽/高拖拽条 + 三条分隔条共用 `HandleFadeState`：hover 以 **120ms 纯 opacity**（ease-out-quint）淡入，按下保持全亮（不播淡入），离开/松手淡出；静止透明但保留 hitbox；`reduce_motion=true` 直接开关、无动画；拖动中离开条仍保持可见。**2026-12-27**：内线 opacity 另行按 §22.9（分屏 hover 0.48 / 拖动 0.8；外圈 0.45 / 0.8），命中带本身仍由本 fade 控制；11px 分隔条命中带 / 5px 外圈命中带均透明仍可 hover。
- **PANE 落点预览/整槽命中**：工具条 28×28 显隐按钮仍是唯一拖源。拖动时在目标 `DockSlot` 画**完整矩形**（`accent` 0.14 填充 + 2px accent 边框，`rounded_md`），并保留跟随指针的浮动 chip；同侧已有可见 sibling 时预览对应 split share（半个列/行），否则整列/整行；隐藏/未开启的 dock 也按持久布局与当前可见列预览开启后的矩形（stripe 36、左≥160 / 右≥180 / bottom≥120、5px 外圈 dock handles、内部配对分隔条按 11px 命中带扣除、ratio）。overlay 纯绘制、无 hitbox；Esc / 无效释放逻辑不变。**2026-12-27**：`visibility_drop_target` 先精确命中 28×28 按钮/空槽占位，否则接受整槽预览区域为落点（整槽不只是提示）；多个 preview 重叠取面积更小/更具体者，面积相等取距 canonical 按钮最近者；源槽永不命中；返回 target 仍带 slot 与最近按钮；`panel-drag-target-frame` 的 28×28 描边只在指针确实落在该按钮上（`target.contains(rel_x, rel_y)`）时画，整槽其余位置只画整槽预览。详见 §17 / main-shell §22.3；测试改名覆盖，未跑。
- **Pane 头部关闭 ×**：mouse_down 只置 pressed（不派发）；mouse_up 仍在按钮上才 `TogglePanel`；移出/外部松开清理，不触发。去掉 `focus_ring_wrap` 蓝色圆角边框，保留 `Role::Button` / aria / tooltip / hover / pressed 背景；键盘 `PanelStop::Hide` 保留。
- **Top 菜单锚点**：点击标题、hover 切换、键盘打开统一用 `keyboard_menu_anchor_x(menu)` 的固定近似锚点（不再用鼠标 click x）；hover 即时切换无动画保持。该锚点是按标题估算的固定值（同键盘路径），不是实测标题 bounds。
- **Sessions 会话行只显示图标 + 名字**：Sessions dock 树与 Sessions Manager 的 session 行去掉 connection detail（`user@host:port`）；文件夹计数徽标、选中/hover/右键/拖拽/重命名保留；Sessions Manager 的会话行原有错误状态文字（若有）保留。
- **原生标题栏跟随应用主题**：`PlatformWindow::set_titlebar_dark_mode(dark)` 默认 no-op；Windows backend 用独立 `titlebar_appearance` override，DWM 只在无 override 时跟随 OS `ImmersiveColorSet`；`ShellView` 以 resolved `theme.dark` 同步标题栏（observe、render、新工具窗首帧），Theme mode=System 仍随 OS；浅色 App 主题在深色 OS 下不再显示 OS 的深色标题栏。仅 Windows backend 实现 setter；未实机。
- **Settings 字体选择器**：Appearance 字体族为 320px 宽下拉触发框（当前字体 + chevron，`Role::ComboBox`，高 30px），点击 / Enter / Space 打开 `deferred(anchored)` 浮层（触发框窗口坐标由 `on_children_prepainted` 记录；下方 4px 优先，放不下翻上方，`context_menu_origin` 夹取）。浮层：搜索框（忽略大小写匹配 Host 标签或短显示名，无匹配提示）、32px 行、最多 8 行滚动、当前项 `accent_soft` + `SEMIBOLD` + accent 勾、hover 提亮、↑↓ 移动高亮、Enter 选择、Esc 只关下拉、Tab 关闭并移焦、可打印字符 / Space / Backspace 编辑搜索。选择只发 `update_settings_appearance_font_family([label])`，不乐观；Browse / pending / save 保留；旧 `FontStep` / `FontConfirm` 删除。Settings 内无独立颜色方案列表；Terminal styles 是打开 Theme Manager 的入口。
- **Settings 选择控件统一 segmented pill**：所有 radio/choice 行统一“左 13px label + 12px muted desc，右 segmented pill”。track：`control_bg`、`rounded_md`、2px padding、2px gap（`gap_0p5`）；选项 24px 高、`px 2.5`、4px 圆角、`text_xs`；选中 `accent_soft` + `text_primary` + `SEMIBOLD`；未选中 `text_secondary`，hover 提亮文字；键盘焦点整行 1px `focus_ring`；**不用 radio dots**。覆盖 Theme mode / Language / 终端 middle/right click / multi-line paste / wide lines / SFTP conflict action / external editor / MCP Listen。toggle 开关、stepper 保留不同类型但同行布局 + focus token；Accent 色板仍是颜色 swatch 选择器。Settings 无 terminal bell / new-tab mode 行；Session Editor 当前源码/投影中也未见这两项编辑（`new_tab_mode` 仅见 `yshell-config` 的 `[ui]` schema）。
- **预览字体固定默认**：三处预览（Settings Appearance / Session Editor Appearance / Theme Manager）统一 Host `preview_terminal_font()`：`OnceLock` 缓存 `resolve_font(&TerminalProfile::default())`（默认 bundled DejaVu Sans Mono，无自定义 fallback）+ `resolve_font_size(None)`；默认字号是 `DEFAULT_FONT_SIZE = 16.0`（`yshell-terminal/src/render.rs`），不是 13。用户/草稿字体与字号不影响预览；真实终端不变；调色板仍按各自实时来源。**2026-12-27**：Settings Appearance 页实际内嵌显示 126px `settings-appearance-preview` 预览框（Terminal styles 组下方 divider + `Preview`/`预览` 标题；Host 帧 + 背景、RGBA→BGRA、`ObjectFit::Contain`，无帧回退底色 +“主机尚未提供预览。”），三处预览现已都显示；见 §17 / main-shell §22.4。
- **Session / Folder Editor 共享 Settings 视觉**：新 `view/settings_style.rs`（group/divider/switch_control/label_column/toggle_row/choice_track/choice_row/choice_column_row/step_button/stepper_row/input_row），两编辑器采用与 Settings 一致的配置行 / 分段 pill / toggle / input / stepper 视觉；不再 radio dots。Session Editor 的 Authentication 用 Settings 风格重排（Username / Auth method / Password / Private key / Passphrase / inherit bar）；General 字段为 Name / Host / Port + 会话图标 + 备注（焦点 Name→Host→Port→IconCustom→Notes）；ThemeText 在 Appearance 且非 Inherit；登录脚本 tokens / Tunnel enabled 用开关；私钥/代理列表用右侧竖向 segmented pill；Host key / 保存不变。
- **页级 Inherit**：Session Editor Appearance 整页 Inherit ↔ Custom（页面级 `inherit_terminal_style`；Custom 时全部字段显式且初值 = 有效继承值；编辑自动转 Custom；回 Inherit 用 `reset_all_editor_theme`；旧 per-field API 保留兼容）。GPUI 删除逐字段 Inherit/Explicit pill；Inherit 时 Appearance 值行置灰只读且不入焦点。Folder Editor Host 新增 3 个页面 bool + `set_folder_editor_inherit(section, bool)`，每页一个继承开关行（行内无分段）；Inherit 值行只读（行仍在 Tab 焦点链，键盘编辑被忽略），Custom 编辑/选择自动整页显式；保存仍按 explicit 标志推导 override；新建/保存/取消/错误保留。**2026-12-27（folder-inherit）**：`FolderProfile.explicit_sections: FolderExplicitSections`（appearance/terminal/logging；`#[serde(default, skip_serializing_if = "FolderExplicitSections::is_default")]`，默认不写 `.folder.toml`）保存页级 Custom 标记——新建或切 Custom 后即使值等于父级，重开仍显示 Custom；Reset/逐字段回 Inherit 使页开关回 Inherit，保存时 marker 写 false；旧无 marker 配置仍按值差推断；Custom Appearance 不会标 Terminal/Logging marker，且仍会物化 terminal override，但 marker 让重开不再靠值区分。详见 §17 / main-shell §22.1。
- **Editor 选择器与预览**：Session Editor Appearance Color scheme / Font family 为宽下拉（当前值 + chevron；点击 / Enter / Space 打开）+ `anchored + deferred` 窗口坐标浮层（`context_menu_origin` 夹取；宽 320px、30px 行、最多 8 行滚动、hover、当前 `accent_soft` + 勾选；字体带忽略大小写搜索；↑↓ / Enter / Esc / 外点关闭；只发 Host `select_editor_scheme_index` / `select_editor_font_index`，不乐观；离开 Appearance / 切回 Inherit / pending / 子对话框时关闭）。Folder Editor 的 scheme/font 同规则（`FolderThemePicker`）；log format 短选项为 segmented pill。Session Editor Appearance 顶部 `Preview` / `预览` + 高 126px 预览框：Host wire `session_editor_preview`（RGBA→BGRA、`ObjectFit::Contain`、宽自适应）叠在 `session_editor_preview_background` 上；无 frame 回退背景 + 本地化 `主机尚未提供预览。`；只沿 Host frame，不伪造；`SessionEditorView.preview/background`。
- **状态**：以上均为工作树改动、**仅编译，未运行测试、未实机/截图**；SFTP 面板（sftp3）已定稿，规则见 §16；MCP 授权/接管与 Windows 托盘/常驻见 §16。2026-12-27 实测修复见 §17。

---

## 16. 2026-12-26 晚增补：MCP 授权/接管、Windows 托盘常驻、SFTP 面板定稿（仅编译，未运行测试/未实机/未截图）

> 状态：对应源码在工作树中（HEAD `8f8bb9b` + 未提交改动）；仅编译、未运行测试、未实机/截图。实现/边界见 main-shell §20.13、§21，status §2.11/§2.12。
> 旧时点更正：此前“SFTP 滚动条/折叠条/菜单锚点进行中、未定稿”“SFTP dock 仍保留 icon-only 工具栏”“SFTP 滚动条是 4px 轨道”均过时，以本节为准。

- **SFTP 自绘滚动条**：横向（表底 10px 带）与纵向（列表右侧 10px 带、列头下到横向带上方）共用一套 canvas 绘制：**6px 圆角胶囊**轨道/滑块，两端 4px inset，最小 thumb 28px；只在对应轴 `max_offset > 0` 时出现。颜色 `text_muted`：轨道 0.18、滑块 0.75、hover/drag 0.95。可拖 thumb；点轨道先把 thumb 中心跳到指针再继续拖；条外点击透传（canvas 无 hitbox）。纵向用于长列表；横向只在窄 pane/Wide 或拖宽列使内容溢出时出现（默认 Compact 内容总宽 202px 通常不显示）。
- **SFTP Dock 表面**：Dock 不再显示常驻 `sftp-toolbar`（30px 状态行、Upload/Download/New Folder 按钮已删）与 `remote_ops_row`；底部只在 `listing_error` 或 `!available` 时显示 24px 问题提示（另有 remote-edit bar）。Split leaf 保留 compact 状态 + Upload/Download 工具条与 remote ops 行。**2026-12-27**：未就绪且本地可见时 footer 用单句（EN `SFTP is not ready. Local files are still available, but uploads are unavailable.` / ZH `SFTP 未就绪，本地文件仍可使用，但无法上传。`），不再重复拼接 upload hint；隐藏本地栏仍用 download hint、listing error 优先不变。折叠本地栏：非 stacked 为 36px 整条可点的 icon-only `chevron-right` 轨（无文字；aria/tooltip“展开本地文件面板”）；stacked 为 30px 行（chevron + 单行 nowrap/truncate“本地文件”）。Dock 右键菜单锚定窗口坐标右键点，宽 220px，经 `context_menu_origin` 8px 夹取，高度估算含分隔项（每项 26px、带分隔 +7px、项间 2px、padding 8px）。
- **MCP 授权模态**：主窗最上层全窗 scrim + 居中卡片（480px 宽、overlay_bg/border/shadow_lg、圆角 lg、padding 16）；标题 15px SEMIBOLD、说明 `text_sm` secondary；按钮 28px 高、`px 3`，拒绝=secondary/control_bg，允许=accent+SEMIBOLD；复选 14px 方框（accent 选中 + ✓）；焦点用 `focus_ring_wrap`。默认焦点 **拒绝**；Enter/Space 只激活当前焦点，Esc/遮罩=拒绝，Tab/Shift+Tab 循环；2s 重复提交 guard；不乐观关闭，等 Host 投影；仅主窗，不弹 OS 独立窗。**2026-12-29 更新**：改为 500px 卡片、移除“不再询问”复选框、会话级授权与审批超时策略，见 §22；以下为历史时点。
- **MCP 接管指示**：状态栏右侧 `AI 控制中 — 退出` chip（高 20、`px 2`、`rounded_sm`、accent 边 + `accent_soft` 底、hover `selection_bg`、focus 时边改 `focus_ring`、11px accent close 图标；Role Button）；点击或 F6 走到 `ChromeStop::StatusMcpExit` 后 Enter/Space 发 `exit_mcp_control`。终端/分屏 workspace 覆盖纯绘制 `controlling_glow`：四边 3px `accent`↔`caution` 渐变 + 内侧 1px accent 描边（0.35），右上 8px `AI 正在控制` 角标（overlay_bg + accent 边/字，SEMIBOLD，Role Status）；1.8s 呼吸 0.85↔0.32，reduce_motion 静态 0.55；无 listener/occluder；Quick Connect 覆盖时隐藏。**2026-12-29 更新**：改为静态顶部 2px accent 细线 + 右上头像/名称胶囊与中性状态栏 chip，移除渐变/呼吸，见 §22；以下为历史时点。
- **Windows 托盘常驻设置**：Settings→MCP 的 Enable MCP 下方增加 toggle（统一 toggle 样式、Role Switch、focus 环、始终显示，不随 MCP 禁用）：EN `Keep running in the tray after closing windows` / ZH `关闭窗口后继续驻留托盘`；说明 EN `Close all windows and keep the Host and an enabled MCP endpoint running in the background. Reopen or quit from the tray. MCP does not run when it is disabled.` / ZH `关闭所有窗口后 Host 与已启用的 MCP 继续在后台运行；可从托盘打开或退出。未启用 MCP 时不会运行 MCP。`；默认关、与 MCP 使能独立、立即持久化（不走 Save 草稿）。仅 Windows。
- **状态**：均工作树改动、**仅编译，未运行测试、未实机/截图**；`sftp3` 已定稿；托盘仅 Windows，未做 TaskbarCreated/开机自启；`mcp_view/control/auto-approve` 默认 false。

---

## 17. 2026-12-27 实测修复规则（仅编译，未运行测试/未实机/未截图）

> 状态：对应源码在工作树中（HEAD `587a342` + 未提交改动）；仅编译、未运行测试、未实机/截图（lead 正在跑全量 fmt/check/clippy）。实现细节/边界见 main-shell §22，状态见 status §2.13/§2.15。

- **Folder Editor 页级 Custom 标记**：`FolderExplicitSections` 三 bool（appearance/terminal/logging）持久化进 `FolderProfile.explicit_sections` 与 `.folder.toml` 的 `FolderMetaFile`；默认全 false 不写 `[explicit_sections]`，有 Custom 才写表。重开时 stored=true 强制该页所有字段显式（值等于父级也保持 Custom）；旧无 marker 配置仍按值差推断。新建/切 Custom 后保存写 `!inherit_*`；Reset/逐字段回 Inherit 使页开关回 Inherit，保存时 marker 写 false；Appearance Custom 不标 Terminal/Logging，仍可能物化 terminal override，但 marker 使重开不再靠值区分；旧数据需重新保存才有 marker。只写未跑的 5 个 Host 单测。
- **PANE 整槽落点**：整槽预览矩形同时是可落点（源槽除外）；28×28 按钮/空槽精确命中优先；重叠预览取面积更小/更具体者，等面积取距 canonical 按钮更近者；返回 target 仍带最近 canonical 按钮。`panel-drag-target-frame` 的 28×28 描边只在指针确实在该按钮上时画；整槽底色/边框、chip、纯绘制 overlay、Esc/失败释放弃权不变。见 main-shell §22.3。
- **Settings Appearance 内嵌预览**：Terminal styles 组下方 divider + `Preview`/`预览` 标题 + 126px `settings-appearance-preview`（1px border、rounded_md、Host preview 背景、Host RGBA→BGRA img、`ObjectFit::Contain`；无 frame 回退底色 +“主机尚未提供预览。”）。三处预览（Settings / Session Editor / Theme Manager）现都显示；控件尺寸未改。见 main-shell §22.4。
- **SFTP 未就绪 footer 单句**：`!available && shows_local_directory()` 用单句 `SFTP is not ready. Local files are still available, but uploads are unavailable.` / `SFTP 未就绪，本地文件仍可使用，但无法上传。`；不再重复“未就绪”+upload hint；隐藏本地栏仍用 download hint；listing error 优先。见 main-shell §22.5。
- **断线未关闭标签保留终端屏幕（用户需求）**：同一会话重连只重置 parser/清 reported_cwd/bump frame，保留 grid（内容/光标/回滚/终端模式）、viewport、selection；异会话复用已断开的旧 Terminal 标签把旧 grid 接到新 runtime（clone 只读快照避免激活失败丢失），以新会话 limits/wrap 为准、按新视口 seed 的 PTY 尺寸 resize、新 parser、clamp selection/viewport、保留旧终端模式为已知边界。New Tab 首次接入/新开/关闭 tab 不承接；旧 SFTP tab 的隐藏 grid 不承接；旧 Terminal→新 SFTP runtime 保留隐藏快照但 SFTP 不显示；仅第一次由旧 Terminal 标签承接的 SFTP→Terminal 切回跳过清屏，普通切回仍清屏。见 main-shell §22.6。
- **Sessions Manager 新建文件夹返回**：仅 SessionsManager 的 New Folder/New Folder Here（非主菜单）在保存后返回 manager：清搜索（若非空）/展开全部/选中/滚动定位新 folder，再重开一次；取消/Esc/X/校验失败仅重开、不动搜索/选择；已有编辑模式不误认；6s（等 editor 出现）与两条 4s 完成兜底，超时可能未选中；同一时刻一个 pending（新替换旧），owner 主窗关闭清 pending；`open_seeded` 以 Host selected 作 cursor，一次性 `scroll_to_item` reveal，普通打开无 selection 不滚；已开的 manager 只更新 cursor+reveal，`open_tool_window` 只 activate。见 main-shell §22.2。
- **DPI/尺寸实测**：lead 实测 96 DPI/100%（2560×1440）；GPUI 使用 `window.scale_factor()`，终端/预览按 scale 渲染；为 100% 基准紧凑而非缩放失效。用户明确暂不动尺寸，本轮无尺寸改动；不写成视觉观感已解决，其他倍率/多屏未验证。
- **状态**：以上均工作树改动、**仅编译，未运行测试、未实机/截图**；含新增 Folder/Session Manager/panel_drag/wire/Settings/terminal-preserve 单测均未跑。
- **手柄命中带加宽 + 示意线弱化（2026-12-27 追加）**：三处内部分隔条透明命中带 `SPLIT_HANDLE_THICKNESS=11`，可见线 `RESIZE_HANDLE_LINE_THICKNESS=2` 圆角 accent；分屏 hover opacity 0.48 / 拖动 0.8。外圈 dock 宽/高拖拽条命中带仍 5px，2px 线 hover 0.45 / 拖动 0.8。命中带透明仍可 hover；`HandleFadeState` 120ms opacity / `reduce_motion` 立即；cursor 不变；split tooltip 沿用 i18n“拖动以调整上下/左右窗格高度/宽度”，dock tooltip 新中文“拖动以调整停靠栏宽度/底部停靠栏高度”；split ratio/drag 与 `panel_drag` 槽预览按 11px 间隔同步；`panel_split_preview`/commit/Esc 不变。详见 main-shell §22.9。
- **中文本地化补漏（2026-12-27）**：审计 34 个 GPUI view 文件（字面量缺失 key 2→0）；`i18n::EXTRA` 新增一批词条（含 dataflow 4 条）；原生 picker 标题/过滤器、私钥状态 fragment、Host 认证/连接失败固定原因、主题/文件错误（`localize_theme_field_error`）、Host key prompt 正文、Connect All 汇总、私钥 status kind、SFTP properties kind、Logging Stop 模式、Session/Folder Editor theme/logging 显示、窗口关闭确认 consequences、tool-window 关闭标题、标签/筛选器，以及 shell 的 Quick Connect 错误/相对时间、Tunnels 行名前缀、Close Tabs 说明、分屏空态文案已本地化；en-US 保留原 msgid，未知/raw detail 保留（含 folder-defaults-out-of-range 某些范围参数）；不宣称 100% 清零。测试只写未跑。详见 main-shell §22.10。

---

## 18. 2026-12-27 会话树层级与横向占用（按要求未编译、未测试、未实机/未截图）

> 状态：用户要求本轮**禁止编译、禁止测试**；规则对应源码在工作树中，未编译、未运行任何测试、未实机、未截图。实现/边界见 main-shell §23，状态见 status §2.14。

- **紧凑缩进**：Sessions dock 与 Sessions Manager 的会话树统一内容起点 `4 + 8 × depth`；dock 树容器左右内边距 6px，Manager 列表内边距 4px。原 dock 为 `6 + 10 × depth`、Manager 为 `8 + 16 × depth`；会话名不再因深层级快速被挤占。
- **连续层级引导线**：`depth > 0` 的每个祖先级在行内 `left = 9 + 8 × level` 画一条贯穿行高的 1px 竖线（对齐父级 chevron 的缩进栏）；颜色 `text_muted` 32% 透明度，不新增颜色 token。树行之间不再留 gap，竖线在相邻行之间连续。根行不画；选中/hover/焦点背景之上仍可见线，但线条固定在左侧缩进栏，不遮挡文字与图标。重命名错误附加行不属于树行，不画引导线。
- **一致的折叠标记**：Manager 文件夹行改用 12px `chevron-down`/`chevron-right` SVG，与 dock 一致；不再使用 `▾/▸` 文本符号。会话行保持无 chevron 占位（不增加横向占用），仅 terminal 图标 + 名字；Manager 的会话状态坏/错误行仍保留。
- **交互不变**：拖拽、右键菜单、单击/双击、inline rename、键盘/UIA 与所有 Host `UiCall` 不改；只改布局与视觉。无新 token，theme 对比度锁定不变；未运行任何测试验证。

---

## 19. 2026-12-27 内置会话图标族与选择器（按要求未编译、未测试、未实机/未截图）

> 状态：用户要求本轮**禁止编译、禁止测试**；规则对应源码在工作树中，未编译、未运行任何测试、未实机、未截图、未提交。实现与边界见 main-shell §24，状态见 status §2.16。

- **图标族**：新增 15 个 `session-*.svg`（server / database / cloud / container / network / firewall / storage / backup / monitor / proxy / bastion / workstation / web / mail / vpn），默认项继续用 `terminal`，共 **16 个内置选项**；全部 20×20 viewBox、1.5px 圆头圆角描边、单色白墨 alpha mask、无 `<text>`。嵌入图标共 49 个。资产名与持久化 id 的对应表见 main-shell §24.1。
- **选择器**：Session Editor General 的图标控件从 4 项 segmented track 改为左侧实图标预览 + 右侧 **8×2 网格**：30px 方形瓦片（18px 图标、4px gap、`control_bg` 轨道）；选中 `accent_soft` + 1px `accent` 描边 + accent 图标，未选中 `text_secondary`，hover `control_hover_bg`；每格带 aria/tooltip（本地化名称）。**Custom image** 是网格下方独立按钮，选中态同样用 accent_soft/描边，展开既有路径输入 + 原生 Browse；Reset to default 保留。保存中全部禁用；选中仍只发 `update_editor_icon_index` 并等 Host 投影，不乐观切换。网格不新增 Tab 停靠点（与原 segmented track 一致）。
- **索引与持久化**：`SessionProfile.icon` 仍存稳定 id，不新增配置字段；`0` 默认、`3` 自定义图片、`1`/`2`/`4..=16` 内置预设（4 cloud … 16 vpn）。Host `runtime/session_icon.rs` 是索引/id/资产名唯一来源；`editor_icon_index` 按 id 回填、未知非空回 3；`update_editor_icon_index` 写 id / 清空默认 / 保留自定义路径；`editor_icon_custom_text` 仅 3 显示。旧 `globe/home/code/folder/link` 映射保留。
- **实际显示**：Sessions dock、Sessions Manager 会话行与拖拽 pill 使用 `view/icons.rs::session_row_icon_name`：预设/自定义图标优先，仅空或 generic `terminal` 才按保存会话类型取图标（SSH=`terminal` / Telnet=`globe` / 串口=`connect`；D66 口径，选中/焦点着色不变）；主标签条、分屏叶标签使用 `TabItem`/`SplitTab` 的 `icon_name`（从既有 Host 投影透传，空/未知回退 `terminal`，New Tab 仍为 `plus`）。`view/icons.rs::known_icon_name` 统一收敛到已嵌入资产名。Session Editor 预览徽章使用当前选中图标（自定义项用 `link`）。
- **边界 / 状态**：本轮未编译、未运行 fmt/check/clippy 或任何测试（含更新过的索引 4/16、选项标签与资产数量断言）、未实机/未截图、未 commit。后续需编译、测试与实机确认图标辨识度、浅深/accent 对比和选择器布局。

---

## 20. 2026-12-27 新连接能力工作面：工具栏 / 连接层 / 连接状态（代码已落地；编译与静态门禁已通过（2026-12-27），自动测试通过（2503 passed / 0 failed / 2 ignored），未实机/未验收）

> 状态：对应用户最新决定 D60–D67；本轮代码已落地（`yshell-encoding`、`yshell-transport`、Host 路由/回退、GPUI 工具栏/连接层/串口高级区/算法区、SSH 算法策略、保存会话类型等），**编译与静态门禁已通过（2026-12-27）；自动测试通过（2503 passed / 0 failed / 2 ignored），未实机/未截图，未验收**；不写已实现/已验证通过/已验收；不描述未核实像素/截图。完整交互与验收见 [`main-shell.md`](main-shell.md) §25、[`yshell-current-status.md`](../product/yshell-current-status.md) §2.17、[`gpui-migration-plan.md`](../migration/gpui-migration-plan.md) §8。

### 20.1 连接工具栏

- **位置**：主窗口**菜单栏正下方、横跨整窗、位于左右 Dock 之上**；每个主窗口一条，作用于当前聚焦叶标签。
- **五项固定顺序**：新建连接、断开、重连、保存为会话、字符编码。按钮固定占位、不隐藏；禁用仍保留可读占位；不加 SFTP/分屏/查找等额外入口。
- **视觉**：沿用现有紧凑工具条密度/高度/圆角/边框与按钮/图标按钮样式、`theme.rs` 现有 tokens（surface、`text_secondary`、hover、disabled、focus_ring、accent）；**不新建重样式、不引入新 token/颜色/大圆角卡片**。图标用既有 SVG；文案短、说人话（新建连接/断开/重连/保存为会话/字符编码）。
- **状态**：启用/禁用/当前编码等只取 Host 投影，不乐观改；禁用仍可读（既有 `text_disabled` 与 §7 禁用规则）、无 hover/pointer/action；tooltip/aria 给出具体短原因（如本地 shell 不适用、连接中）。
- **窄窗**：五项仍可达、不隐藏语义/按钮；压缩间距/短文案等具体布局编译与静态门禁已通过（2026-12-27），自动测试通过（2503 passed / 0 failed / 2 ignored），待实机/截图确认；不写未核实断点/像素。
- **键盘/aria**：每项可聚焦（`focus_ring`）、Enter/Space 激活为设计要求；tooltip/aria_label 与可见文案一致；快捷键新增/移除按 main-shell §25.11（`Ctrl+O` 已移除）待验证；不写成已实现。

### 20.2 快速连接层

- **形态**：覆盖在标签本地默认 shell 上的**唯一层**（per-tab overlay），**当前 GPUI 是本地 shell 之上的覆盖层/覆盖卡片（约 620px 宽、圆角、`overlay_bg`/边框/阴影 + 全窗遮罩，居中于 workspace；不是整页/全屏无卡片）**；legacy 单输入只在 Host `quick_connect_fields` 为空时兼容；不是标签类型；Host 投影层显隐与协议表单，GPUI 渲染；底层本地 shell 已在运行。
- **顶部协议**：直接选择 **SSH / Telnet / 串口**，下方显示对应协议字段/操作（SSH 当前字段为 Host/Port/Username/Encoding，无认证字段；Telnet/串口按协议显示）；不存在额外“切换快速连接/切换协议”控件或其它独立连接面板。
- **视觉**：沿用现有 overlay/浮层组件规则（`overlay_bg`/1px border/`shadow_lg`/既有圆角与 padding、输入/选择控件密度与 `focus_ring`、选择控件/下拉保持 §5.4 样式）；**不新建独立设计系统或重样式**；错误用既有 `critical` 语义，成功/等待不伪造。
- **关闭层**：只隐藏，不清屏、不重启、不关闭标签；遮罩拦截点击、不关闭层；具体关闭控件（×/Close）/Esc 已按当前工作树记录，编译与静态门禁已通过（2026-12-27），自动测试通过（2503 passed / 0 failed / 2 ignored），实机/截图待验证，但不得改变只隐藏行为。
- **键盘/焦点**：协议表单归连接层，不落到下方终端为设计要求；具体字段顺序/焦点细节与 main-shell §25.11 一并编译与静态门禁已通过（2026-12-27），自动测试通过（2503 passed / 0 failed / 2 ignored），实机/截图待验证。
- 不写未核实宽高/间距像素/截图。

### 20.3 连接状态标记（断开 / 本地 shell）

- 断开回退到本地 shell 后：标签标题**保持原标题/用户改名**，**不用标题文字变色**表达断开；使用**断开角标 + 本地 shell 标记**（图标/短标签，沿用现有角标/徽标/chip 的紧凑样式与现有 tokens）。
- 断开**不使用红色/`critical`** 作为语义表达；用既有中性/静默断开态（如 `text_secondary`/`text_muted` 与中性 surface），并满足“状态不靠颜色单独表达”（图标/文字 + 角标/本地 shell 标记）。
- 终端里的断开文字使用**普通输出文字颜色**，不用红色；**不弹状态栏提示**、不新增状态栏断开提醒。
- 断开角标/本地 shell 标记需有 aria/tooltip（短句，如断开状态/当前为本地 shell），可键盘/读屏识别（设计要求）；具体图形与文案已按当前工作树记录，编译与静态门禁已通过（2026-12-27），自动测试通过（2503 passed / 0 failed / 2 ignored），实机/截图待验证。
- 不写未核实像素/截图。

### 20.4 字符编码下拉

- 位置/状态由 main-shell §25.3 定义：仅活动且已连接远端终端（SSH/Telnet/串口）可用；本地 shell/SFTP/回退本地/连接中/认证中禁用但保留占位。**SFTP 页**：在线 SFTP “断开”可用（保持 SFTP 诚实断开态，不回退本地 shell）；“重连”只要有 retained target 就可用，在线 SFTP 按全局规则新开标签重连，SFTP 重连成功后视图为新连接终端（不再是 SFTP 视图）；“字符编码”在 SFTP 不可用。
- 触发框显示**当前编码**（当前项 + chevron），沿用既有下拉/选择器样式（§5.4；具体高度/宽度以既有组件常量与实现为准，不新增重样式；编码控件宽度编译与静态门禁已通过（2026-12-27），自动测试通过（2503 passed / 0 failed / 2 ignored），待实机/截图确认）。
- 展开列表沿用既有浮层/菜单/选择器风格：列出运行库实际编码目录；当前项 `accent_soft` + `SEMIBOLD` + 勾选（或与既有下拉当前项语义一致）；键盘 ↑/↓/Enter/Esc；选择只发 Host 调用、不乐观切换；空/禁用不伪造成可选。
- 切换编码不清屏、不重解释已有输出；不重连；仅后续字节生效（main-shell §25.7）。
- 不写未核实编码数量/列表像素。

### 20.5 文案 / 窄窗 / a11y

- **文案**：简体中文、短、说人话；不写营销语/长解释/多余括号；禁用原因短句；新词条入 i18n 表，英文保留原 msgid 或对应词条；协议/算法/技术名原文保留，不硬编码未入库文本。
- **窄窗**：工具栏五项与连接层协议表单仍可达、可操作，不遮挡/溢出到不可用；具体压缩/换行/滚动方案编译与静态门禁已通过（2026-12-27），自动测试通过（2503 passed / 0 failed / 2 ignored），待实机/截图确认。
- **a11y**：新按钮/下拉/协议字段/角标/本地 shell 标记/断开状态应具备 Role/aria_label/键盘可达/tooltip（设计要求，当前自动测试已通过；实机/截图待验证）；沿用既有 focus_ring 与 reduce_motion 规则；不新增未经核实的 UIA 能力承诺。
- **自动测试已通过；实机/截图待验证（不写成已实现/已验证）**：MCP 授权/接管键盘可达、同步输入与统一编码协同、Session Editor 控件键盘可达性、串口编辑器端口枚举/刷新（当前在快速连接层提供，编辑器为手动输入）、i18n 新词条实际覆盖；New Tab 本地 shell 数据流已按代码接入（连接层隐藏时按终端计算），自动测试已通过；实机/截图待验证。
- 不新增额外工具栏入口；与现有菜单/弹层/焦点优先级冲突处以 main-shell §25.11 为准。

### 20.6 会话编辑器（分协议、继承、滚动与高亮）

- **先选类型、页面随类型变化（D81）**：General 只含 Folder / Session type / Name / Icon / Notes。SSH 有独立 Connection / Authentication / Login Script / Proxy / Tunnels / Appearance 页；Telnet 为 General / Connection / Appearance；串口为 General / Connection / Appearance；Local 为 General / Appearance。Connection 页按类型只放本类型连接参数（SSH/Telnet：主机、端口、共享编码；Telnet 另有本地回显；串口：端口/波特率/数据位/停止位/校验/流控/回显/换行/DTR/RTS/HEX 与编码），不同协议字段不共页。
- **继承（页级 Inherit/Custom）**：每个可继承页（Connection、Authentication、Login Script、Proxy、Tunnels、Appearance）有整页 Inherit/Custom；Inherit 时页面只读显示父级生效值、不进焦点，Custom 时以当前生效值为初值整页显式。Authentication 页整体含 Username / Auth method / 算法。非 SSH 不渲染/不聚焦/不校验/不泄漏 SSH 专属页与继承值；新建草稿切换类型时清理 SSH 草稿；协议类型创建后固定。
- **文件夹默认值覆盖全部类型（D81）**：FolderProfile 增加按类型的连接默认值（`ssh_connection` / `telnet_connection` / `serial_connection`）与 SSH 认证页默认值（`ssh_authentication`：用户名/认证/算法，旧 `auth`/`auth_profile_id` 继续兼容），连同既有 Appearance/Terminal/Logging 与 SSH 专属页默认值；文件夹编辑器保留共享默认值，并提供按类型打开默认值编辑器（复用 Session Editor 的页级 Inherit/Custom 页面）入口；命名/图标/备注不参与默认值。
- **字符集内层列表**：固定高度、独立滚动（`max_h 176px`）；内层收到 wheel 时 `stop_propagation`，即使滚到边缘也不滚外层。
- **选中/聚焦高亮**：只改颜色/背景/覆盖式 `focus_ring`（绝对定位 overlay 或固定 1px border slot），不改变边框宽度、内边距、文字或控件布局；控件不因聚焦位移/重排。

### 20.7 最后标签关闭、连接过程提示与 Ctrl+Alt+]

- **最后标签关闭**：Close（单标签关闭/确认后）或非 Close All 清空该窗口 → Host 记录 `requested_window_close = window_id` 并投影 `window_close_requested`，GPUI 一次性发送 `HostCommand::RequestCloseWindow` 走正常关窗流程（最后窗口沿用 quit/确认/resident 规则，不留空主窗）；同一 episode `window_close_notified` 只触发一次、投影回落复位，与原生关闭防重。仅右键/菜单“关闭所有标签（Close All Tabs）”清空后重开新本地 shell 页面并保持窗口；MCP `close_tab` 仍重开新页；F6/Close Left/Right/Others/Disconnected 等非 Close All 清空也按最后标签关窗；启动空工作区/新页创建失败不误关。
- **连接过程提示**：远程发起时终端追加 `Connecting to <host>:<port>...`（Telnet/SSH；串口用可读参数标签如 `COM3 115200 8N1`）；实际建立成功、远程 banner/MOTD 前显示 `Connection established.` 与 `To escape to local shell, press 'Ctrl+Alt+]'.`；每次尝试一次，认证/主机密钥/键盘重试不重复；失败/取消不显示 established；仅本地终端 grid、普通输出色，不发远端、不写 transcript/RX HEX/输出数据流、不主动清屏；SFTP 无终端跳过。
- **Ctrl+Alt+]**：仅主窗口终端工作区、聚焦叶标签可断开的远端连接可用（精确 ctrl+alt、无 shift/meta 的 `]`/bracketright），等价工具栏断开 → 回退本地默认 shell；modal/Quick Connect/文本输入/菜单/popup/Dock/工具窗/串口 HEX 输入等不触发，不是其它位置全局快捷键；提示中的第三行引用真实可用。

### 20.8 待验证


- 本工作面已通过自动测试（2026-12-27，`cargo test --offline --workspace --all-features --locked --no-fail-fast`：2503 passed / 0 failed / 2 ignored）以及编译与静态门禁；待基本功能、实机/截图复核，仍未实机/未截图/未验收。当前不写“已实现/已验证通过/已验收”，未验证项见 migration §8、status §2.17。

## 21. 2026-12-28 本轮交互整改（用户决定；本轮源码改动，已编译未测试未实机）

> 状态：以下为用户 2026-12-28 决策与对应工作树改动；**本轮已运行 cargo check --offline --workspace --all-targets 与 cargo build --offline --workspace 并通过，未运行测试或 cargo fmt，未实机、未截图、未验收**；各项源码改动已完成并做只读静态复核；不写成已实现/已交付/已验证。与 §15/§20 中“枚举用 segmented pill”“数字用 stepper”“MCP 17 工具/`session_run`”等旧时点描述冲突时，以本节为准（历史保留）。

### 21.1 终端滚轮：即时跟手

- **默认即时跟手**：不再把 16ms 平滑队列/逐行 Host 往返作为默认体验；一次滚轮事件先折算成整行，立即以一次 `scroll_active_terminal_fast`（`TerminalInputAction::Scroll`）发给 Host，不排队补发、不做 momentum/渐出动画。
- **增量与方向（工作树 `main.rs` / `terminal_input.rs` 已核对）**：`ScrollDelta::Lines(y)` 的 `y` 直接作为行数（Windows 后端已按系统滚轮行数换算，默认 3；不再乘 3）；`ScrollDelta::Pixels` 按活动终端逻辑单元高度折算（`cell_size().height / scale`，非有限/非正高度回退 `WHEEL_PIXELS_PER_LINE = 20.0`）。正方向 = 向上/进入回滚，负方向 = 向下，与 Host 一致。非有限/零增量忽略；小数余量按行结转到后续事件（`WheelScroll` 只保留该余量）；反向立即丢弃旧方向余量；输出钳到 `i32` 范围。
- **边界**：滚动上下界仍由 Host 的 `scroll_active_terminal_fast` 夹取；Shell 不预判、不伪造位置，到顶到底行为不变。终端按键或滚动条拖拽/点轨道会清掉未凑整的小数余量。
- **reduce motion**：滚轮即时发送、不带动画/补间，因此不再需要旧“平滑 vs reduce-motion 立即”分支；`[ui] reduce_motion` 仍控制其它 GPUI 动效（弹层/对话框/面板等）。滚轮在两个取值下都是即时跟手。
- **旧行为**：Slint 时代“每个刻度只取方向 × ±3、16ms timer 逐行 drain、pending ±120 夹取”的平滑队列不再是默认体验（仅作历史）。`terminal_input.rs` 现有 `WheelScroll::take_lines` 与新增单测（只写未运行；旧平滑队列单测已被替换）。

### 21.2 Settings 信息架构与控件

- **信息架构**：Settings → Terminal 承载终端交互（鼠标中键/右键、多行粘贴、超宽行）与回滚缓冲（最大回滚行数、最大单元格数、恢复终端默认值）；Advanced 只保留诊断/运行时路径等只读信息，不再放终端滚动缓冲等终端配置。用户找终端设置只在 Terminal 页，不跨 Advanced。
- **数字项改为可输入文本框**（本轮决定；已核对工作树数字字段状态/校验/键盘与 Host 草稿映射，`SettingsNumberField` / `SettingsNumberDraft` / `settings_number_row` 等；已编译未测试）：
  - 字体大小、最大回滚行数、最大单元格数都用可输入的十进制文本框，不用只能受限 −/+ 的 stepper；支持光标移动、选区、全选、复制/剪切/粘贴；只接受整数，范围 6–72 / 100–1,000,000 / 100,000–100,000,000；空或越界给出简短就地提示且不向 Host 提交；合法输入沿用既有 Host 草稿调用，不乐观、不自行落盘。字体大小保存后应用于已打开的终端。
- **枚举项统一为下拉选择器**（本轮决定；已核对工作树 `settings_choice_row` / `choice_menu_*` 下拉状态、渲染与 Host 编辑映射；已编译未测试）：语言、外观模式（随系统/浅色/深色）、终端鼠标中键/右键、多行粘贴、超宽行、SFTP 冲突动作、外部编辑器、MCP 监听地址等，由右侧 segmented pill 改为下拉（触发框显示当前值与 chevron；浮层当前项高亮/勾选；↑↓/Enter/Esc/Tab/外点关闭；仅选择时发既有 Host 调用，不乐观切换）。工作树已核对这 9 处枚举行（语言、外观模式、终端中键/右键/多行粘贴/超宽行、SFTP 冲突/外部编辑器、MCP 监听）均走 `settings_choice_row`，旧 segmented pill/stepper 的渲染与焦点停靠已不在生产路径。外观沿用既有字体选择器/编辑器下拉视觉，不新增控件体系。
- **文案收敛**：Settings 页只保留必要、简洁的说明，说人话、术语专业；不暴露 Host 校验/持久化/投影等实现细节，不写冗长解释；错误/提示只给最小必要信息（例：`6–72 像素，保存后应用于已打开的终端。`、`更改立即生效，无需保存。`）。旧兼容文案可留在本地化表但不渲染；工作树已增补简洁用户文案（是否还有长文案以最终工作树为准）。

### 21.3 Session Editor

- **视觉与 Settings 一致**：沿用 Settings 的配置行/输入框/开关/下拉；本轮工作树已核对把 Session Editor 的枚举控件（会话类型、认证方式、串口参数、Telnet 回显、字符编码、隧道类型、私钥/代理、图标、方案 fallback 等）迁到与 Settings 一致的触发框 + 下拉浮层（`EditorChoiceDropdown*` 状态/模型与 `session_editor_dropdown_row` / `session_editor_choice_dropdown` 渲染；选择只发既有 Host 调用、等投影）；六个分区（General/Authentication/Login Script/Proxy/Tunnels/Appearance）新增与 Settings 标题层级一致的一行描述（`SessionEditorSection::description()`）。
- **单行输入框标准编辑**（已核对工作树）：支持全选（Ctrl+A / 右键 Select All）、光标移动（方向键/Home/End/单词跳转）、Shift 选区与鼠标拖选、复制/剪切/粘贴；掩码字段仍禁止复制/剪切，不泄漏秘密。鼠标拖选已接：文本单行输入框的 canvas 在按下后记录锚点、window mouse move 扩展选区、mouse up 结束；保存中不扩选（`text_dragging`）。不改变既有 IME/校验/保存语义。
- **提示精简**：只留必要说明，删除技术实现与内部流程措辞；错误/禁用原因短句，不新增长 helper。**状态**：枚举下拉、鼠标拖选与分区一行描述已在工作树核对；其余长提示/实现措辞的清理范围以最终工作树为准；已编译未测试未实机，不写成已完成/已验收。

### 21.4 菜单前导槽与左右工具条

- **统一前导槽（设计规则，覆盖所有弹出/右键菜单）**：每个非分隔菜单行都预留与可勾选项一致的 12px 前导槽；可勾选项画 ✓ / 空占位，普通项放图标或留空，标签起始位置一致；图标与 ✓ 不同时出现；禁用图标用 `text_disabled`，选中/悬停着色沿用现有规则；常见动作补图标。纯选择列表（编码菜单、快捷连接协议选择等）沿用当前项 ✓，不强行补图标。
  - **本轮工作树核对范围**：主壳 Shell 的 popup 行（`shell.rs` 统一 12px 前导槽）与 `menu.rs` 的 Top/Tab/Terminal/Sessions/Panel 菜单（`MenuItem.icon`，共 64 处图标前导；新增 `info`/`power` 两个内置图标，共 51 个）；其它工具窗/管理器自绘菜单与文本右键等沿用各自既有样式（部分已有图标前导），本轮未统一，不写成“全部菜单已统一”。
- **左右工具条分组（按 Slint 行为；工作树 `shell.rs::tool_stripe_rows` 已核对）**：上半组（Top：LeftTop/RightTop）与下半组（Bottom：LeftBottom/RightBottom）相邻排列，中间一条 13px 高槽内的 1px 发丝分割线（20px 宽，`theme.border`）；**只有上半组（下半组为空）时隐藏该线**；随后是弹性占位；左下/右下角（BottomLeft/BottomRight）仍固定底部，非空时在其上方保留角分隔线；空槽不伪造按钮。默认布局：左 = Sessions + SFTP，右 = Tunnels/Quick Commands + Transfers。新增 `tool_stripe_rows` 单测只写未运行。

### 21.5 MCP：按键式输入与仅 SSH 的 SFTP 工具

> 状态：下列源码改动已核对工作树（`yshell-mcp` 的 protocol/lib/http、`yshell-app` 的 mcp_server/runtime/mcp）；**已编译未测试未实机**。

- **移除命令执行**：删除 `session_run`（发送命令并等待 quiet/regex/timeout、超时自动 Ctrl+C 等）工具、协议常量 `METHOD_SESSION_RUN`、`IpcResult::SessionRun` 与 Host 侧轮询循环；MCP 不再提供“输入文本并自动回车/等待输出”的命令执行功能，也不再有 `append_newline` 参数。`session_output` 只是读取，不等待、不执行。
- **文本输入是模拟按键，不默认回车**：`session_input` 逐字符按目标会话当前编码/键盘模式发送字面文本，**永不追加 Enter、不等待输出、不执行命令**。要提交命令或控制远端程序，agent 先 `session_input` 文本，再 `session_send_key`（`enter`/`tab`/`escape`/`backspace`/方向/`home`/`end`/`pageup`/`pagedown`/`f1–f12`/`insert`/`space`/`ctrl+c`/`ctrl+d`/`alt+…` 等）。文本中的控制字符/私用区字符必须走 `send_key`（`session_input` 报 `invalid_text`）；空文本拒绝；不可编码字符整批拒绝且不发送任何字节。显式传 `append_newline` 返回 `invalid_arguments`（提示改用 `session_send_key`）。
- **连接未完成时拒绝输入**：`session_input`/`session_send_key` 要求目标是真正连接完成的终端（`SessionState::Connected` 且 blocker 为 `none`；已连接的本地终端也可键入）；SFTP 工具还要求非本地、非 provider 的真实 SSH 终端。connecting、等待 password/host-key、disconnected/failed 返回结构化 `not_connected` 错误（含 `state`/`blocker`/`tab_id`），**不发送任何输入/按键**，不会出现只执行后半段；SFTP 对 local/telnet/serial/provider 返回 `unsupported_session`。agent 应先 `get_session`/`list_sessions` 确认 `state="connected"`、`connected=true`、`blocker="none"`。
- **新增仅 SSH 可用的 SFTP 工具**：`sftp_upload` / `sftp_download`（`METHOD_SFTP_UPLOAD` / `METHOD_SFTP_DOWNLOAD`、`IpcResult::SftpTransfer`）要求先取得控制且目标在允许控制的用户连接范围（沿用 `mcp_require_control` / `mcp_allow_control_tab`）；只接受**已连接、非 provider 的真实 SSH 终端标签**（local/telnet/serial/provider、非终端/SFTP 视图 → `unsupported_session`；未连接 → `not_connected`）。参数必须给 `tab_id` 与关联的显式本地/远端文件路径（远端规范化后必须是文件路径而非目录；upload 的本地路径必须是可读普通文件；download 的本地路径不能是目录）。**覆盖策略**：默认 `overwrite=false` 使用 SFTP `Skip` 策略、从不覆盖已有文件；只有显式 `overwrite=true` 才使用 `Overwrite`。转交现有 SFTP worker/传输队列（与 GUI Transfers 同一队列），返回 `transfer_id`、真实队列状态（如 queued/running/paused/completed/failed/cancelled，不是“已完成”承诺）、`local_path`/`remote_path`/`overwrite`/`policy`/`completed`；完成情况在 gTerm 的 Transfers 中查看，调用本身不等待；入队失败等返回结构化错误。
- **边界文案同步**：`MCP_BOUNDARIES_TEXT`、`get_mcp_info` 与各工具描述/输入 schema 已同步——能：列会话、按键式交互已连接的终端、查看状态/回滚/截图、在已连接 SSH 标签上上传/下载、断开/复制标签；不能：在 GUI 代填密码或接受主机密钥、向连接未完成/被阻挡的会话输入、靠输入文本自动回车执行命令、控制隧道、在 local/telnet/serial 上传下载、无 GUI 运行、多 agent 同时控制。Host 经 `mcp_status_detail` 投影为 `settings_mcp_boundaries_text` 供 Settings→MCP 显示。工具数由 17 变为 **18**（移除 `session_run`，新增 `sftp_upload`/`sftp_download`）；§16/§21 中“17 个静态工具”与 `session_run` 为历史口径。**2026-12-29 更新**：工具数改为 **19**（新增 `reconnect_session`；授权描述按会话级 grant、审批超时、无窗口开窗口径），见 §22 与 main-shell §27.3；本节 18 工具与旧授权描述为历史时点。

### 21.6 Windows MSI 卸载（安装器交互，不属于 GPUI 主壳）

> 状态：本轮已核对 `packaging/windows/gterm.wxs`、`xtask/src/installers.rs` 的对应改动；**未构建 MSI、未运行卸载流程、未实机验证**（安装器边界另见 [`main-shell.md`](main-shell.md) §26.6 与 [`overview.md`](../architecture/overview.md)）。

- **默认保留数据**：Windows MSI 交互式卸载（应用和功能或 `msiexec /x`）保留 Maintenance 流程；选择 Remove 后显示 `GTermUninstallDlg`，其中“Keep my settings and session data”复选框**默认勾选**；说明文字给出默认数据目录，并说明用 `--config-dir` 选的自定义目录不会删除。Back/Cancel 可返回或取消，取消不执行卸载。
- **显式取消保留才清理**：只有清空复选框（`GTERM_DELETE_USER_DATA=1`）且是真正的完整卸载（`REMOVE=ALL` 且非升级替换 `UPGRADINGPRODUCTCODE`）时，MSI 才删除当前 Windows 账号的默认数据目录（`[PersonalFolder]gTerm`，标准配置下为 `%USERPROFILE%\Documents\gTerm`）；**升级不清理**。自定义 `--config-dir` 目录与其它 Windows 账号的数据不删。
- **静默卸载**：`/qn` 不显示对话框，默认保留数据；自动化必须显式设置 `GTERM_DELETE_USER_DATA=1` 才清理。
- **边界**：MSI 在提升的安装上下文中解析 `PersonalFolder`；Documents 被重定向（如 OneDrive）或换管理员账号卸载时，选中的目录可能与字面 `%USERPROFILE%\Documents\gTerm` 不同，可能遗留数据。**只有 Windows MSI** 提供该交互与可选清理；deb/rpm、DMG、portable 归档不提供保留/删除询问，按各平台常规卸载方式移除，用户数据保留（Windows 默认 `%USERPROFILE%\Documents\gTerm`；Linux `$XDG_CONFIG_HOME/yshell` 或 `~/.config/yshell`；macOS `~/Library/Application Support/YShell`）。不写成已实测卸载通过。

---

## 22. 2026-12-29 MCP 会话级授权与 AI 控制视觉整改（用户决定；工作树源码改动；已通过编译检查与相关定向测试，未实机/未截图/未验收）

> 状态：以下记录 2026-12-29 用户决定与工作树实现；文档仅按当前工作树只读核对（整合后复核）。**已运行 cargo check --offline --workspace --all-targets、cargo build --offline --workspace、cargo fmt --all -- --check 及相关定向测试并通过；未运行全量 workspace 测试与 clippy 门禁，未实机、未截图、未验收**；不写成已实现/已交付/已验证。协议/交互细则见 [`main-shell.md`](main-shell.md) §27；范围/决策见 [`yshell-current-status.md`](../product/yshell-current-status.md) §2.20、D75–D77；模块接线见 [`overview.md`](../architecture/overview.md) 末尾 2026-12-29 增补。与 §16/§21 的旧 MCP 授权/接管记录冲突时以本节为准（历史保留）。

### 22.1 协议 / 授权语义（UI 侧摘要）

- **会话级授权替代全局锁**：同一时刻只有一个活动 AI 控制（活动控制带 `tab_id`）和一个待审批请求；授权记录（grant）按 `(conversation_id, tab_id)` 保存，不再用一次批准换取全局控制锁。
- **`request_control`**：必须传目标 `tab_id`（否则 `invalid_arguments`），可选 `conversation_id`、`agent_name`、`agent_icon`；`conversation_id` 缺省回退 MCP client/session id。首次无有效 grant 时弹授权（全局 `mcp_auto_approve_control` 为 true 时直接授予）；用户允许后写入 `(conversation_id, tab_id)` 的 grant 并把活动控制切到该 tab。同一对话在有效期内再次调用同一 tab 的 `request_control` 可跳过手动弹窗自动授予，但仍**必须每次调用 `request_control`**；无有效 grant 仍需弹窗。有效期默认 60 分钟，`mcp_control_grant_minutes` 可配 1–1440 分钟。
- **`release_control` 与用户 Exit 不同**：`release_control` 只清除活动控制、保留 grant；用户点击状态栏 Exit（`exit_mcp_control`）结束活动控制并撤销当前活动 grant（其它会话的 grant 不动）。
- **审批超时**：`mcp_consent_timeout_secs` 默认 60 秒（1–3600），由 Host tick 自动处理超时并回复 pending MCP 调用；`mcp_consent_timeout_allow` 默认 false（超时拒绝），可配置 true 使超时按允许处理；超时不持久化全局自动批准设置。现有 `mcp_auto_approve_control` 仍保留为全局显式跳过审批选项，授权弹窗不再有 “Don’t ask again” checkbox。
- **创建 / 复制 / 重连**：`connect_saved` 不再预要求活动控制，转为对新会话的会话级授权（全局 auto approve 时直接创建）；允许后实际创建/打开并自动把当前 agent 设为该新 tab 的活动控制、记录 grant；拒绝/超时拒绝不创建 tab。`duplicate_session` 对复制出的新会话做同样授权与自动授予。断线但 tab 仍存在时保留 grant 与活动控制；若此前已释放，agent 仍须再次调用 `request_control(tab_id)`，有效 grant 使该次调用免手动弹窗（即使 tab 已断开也可自动授予），随后 `reconnect_session(tab_id)` 直接重连（仅活动控制该 tab 的 client，成功返回 `TabOpened`，可能同 tab 或新 tab）；无有效 grant 的断开会话不能新请求授权。关闭 tab / 用户关闭 tab 清理对应 active/grant。
- **工具数 18 → 19**：新增 `reconnect_session`；`request_control` / `release_control` / `connect_saved` / `duplicate_session` / `session_*` 的描述与 `MCP_BOUNDARIES_TEXT` 同步更新为会话级授权、grant 复用仍需调用 `request_control`、无窗口会开窗、审批超时等口径。

### 22.2 授权弹窗（主窗模态）

- 保持主窗最上层全窗模态（不弹独立 OS 窗、工具窗不渲染）：全窗 scrim + 居中 **500px** 卡片（`overlay_bg` / 1px border / `shadow_lg` / 圆角 lg / padding 16），安全默认焦点 **Reject**；Esc 或遮罩左键 = 拒绝；Enter/Space 只激活当前焦点；Tab/Shift+Tab 仅在 Reject 与 Allow 间循环。移除 “Don’t ask again” checkbox，提交 `resolve_mcp_consent([accept, false])`（第二参数恒 false，不持久化全局 auto approve），不乐观关闭，2s 重复提交 guard。
- 卡片内容（自上而下）：agent 身份（28px 头像 + harness 名称 + 请求类型 `control`/`create`/`duplicate` 的本地化标签）→ 标题（允许 AI 控制此会话）→ 目标会话块（目标标题/详情 + “仅授权这个会话”）→ 能力说明（可查看终端、按键、传输文件；不能代填密码、确认主机密钥或控制其它会话）→ 两行策略说明（按 Host 投影的授权保留分钟数、审批超时秒数及超时允许/拒绝）→ footer：Reject（次要）与 Allow（accent）。目标标题/详情来自 profile 或源 tab，空值回退本地化默认。
- **agent 身份/头像**：`agent_name` 可选文本（上限 80 字符，去控制字符）；`agent_icon` 为内嵌图标名或小型 `data:image/{png,jpeg,webp,gif};base64,...`。MCP `initialize` 的 `clientInfo.name/title` 与 `icons[0].src` 作为缺省元数据注入 `request_control` / `connect_saved` / `duplicate_session`，显式工具参数优先。
- 头像本地解码：data URI 经 `plugin_ui::decode_png_base64` 在本地解码，按线程缓存（有界）；不联网抓取 URL；未知、空或解码失败回退既有内嵌 `code` 图标。不新增 SVG 资产。

### 22.3 AI 控制视觉重做

- **终端 / 分屏控制指示**：前景受控终端四周为蓝紫柔光氛围（固定 AI 蓝 `#5B8CFF` / 紫 `#A66BFF`、多层向内 inset shadow；无硬边框、无实色色条、无呼吸动画）；右上实心 accent ribbon 显示 `{agent} 正在控制终端`（空名回退 `AI 正在控制终端`）+ close 图形，整块为 `Role::Button`、aria/tooltip `退出 AI 控制`，点击直接发 `exit_mcp_control`，`ChromeStop::StatusMcpExit` 保持 F6 + Enter/Space 并在 ribbon 上画 `focus_ring`；Quick Connect 覆盖时仍隐藏；单窗格与 split 根使用不同 id。
- **受控 Tab**：`mcp_controlling_tab_id` 标记 Host 的受控 tab（即使它不在前台/未选中）：accent 描边 + accent_soft 底 + 内发光，并在关闭按钮前显示 14px 蓝紫双星 `sparkle` 图标，1.8s 轻闪（opacity 0.55↔1.0；`reduce_motion` 静态 0.95）；无文字 badge，aria/tooltip 里仍带 AI 控制说明。普通 `ai_origin` 的 “AI” 标记只在未受控时显示；`本地 shell` 徽标不再显示在 Tab 上。
- **状态栏**：不再渲染 AI 控制退出 chip；底部状态栏保持安静，退出统一由顶部 ribbon 完成。
- **投影字段**：新增 `mcp_controlling_tab_id`（无控制时为空）。`mcp_controlling` 仍只表示“当前窗口 active tab 正被控制”；`mcp_controlling_tab_id` 用于全局标记受控 tab、并在状态/复制文案中说明从终端顶部结束。Host 的 `mcp-control-granted` 文案改为 “AI control is active. Exit from the badge at the top of the terminal.”。

### 22.4 Settings → MCP 新增策略控件

- 新增三项：**会话授权有效期**（分钟，默认 60，范围 1–1440）、**审批超时**（秒，默认 60，范围 1–3600）、**超时处理**（下拉：拒绝 / 允许，默认拒绝）。数字项是文本框（不是 stepper），本地校验整数与范围；空/非法/越界就地提示且不提交；Enter 提交并等待投影回显，不走 Settings Save 草稿。
- Host 即时保存：`update_mcp_control_grant_minutes` / `update_mcp_consent_timeout_secs`（十进制字符串参数）、`set_mcp_consent_timeout_allow`（bool）。投影新增/透传：`mcp_controlling_agent_name`、`mcp_controlling_agent_icon`、`mcp_consent_agent_name`、`mcp_consent_agent_icon`、`mcp_consent_target_title`、`mcp_consent_target_detail`、`mcp_consent_kind`、`mcp_control_grant_minutes`、`mcp_consent_timeout_secs`、`mcp_consent_timeout_allow`，以及 Settings 镜像 `settings_mcp_control_grant_minutes_text`、`settings_mcp_consent_timeout_secs_text`、`settings_mcp_consent_timeout_allow`。
- `mcp_controlling` 改为按当前投影窗口 active tab 计算（per-tab 指示）；`mcp_consent_visible` 仍由 Host pending 驱动。`mcp_auto_approve_control` 保留为全局显式跳过审批（Settings 既有项），授权弹窗已无 checkbox。

### 22.5 旧口径覆盖（保留历史）

- §16 / §21 的 480px 授权卡片、复选框“不再询问”、`resolve_mcp_consent([accept, dont_ask_again])` 按 checkbox 持久化、单 client 全局控制锁、`tools/list` 17/18 个工具及 `session_run` 相关描述、accent→caution 渐变边框 + 1.8s 呼吸脉冲、`controlling_glow` 名称与 accent 状态栏 chip，均为历史时点记录，由本节覆盖；旧历史不删除。

### 22.6 状态与未验证

- 以上为 2026-12-29 用户决定与工作树源码约定；本文只做只读工作树核对，**已运行 cargo check --offline --workspace --all-targets、cargo build --offline --workspace、cargo fmt --all -- --check 及相关定向测试并通过；未运行全量 workspace 测试与 clippy 门禁，未实机、未截图、未验收**，不写成已实现/已交付/已验证。待验证包括 500px 卡片渲染/键盘/翻转、头像 data URI 解码与缓存/回退、Settings 新文本框校验与投影回显、超时由 Host tick 自动回复、无窗口开窗、重连成功及同/新 tab 返回、Exit 撤销与 release 保留语义、未知/空 agent 回退等。

---

## 23. 2026-12-30 墨纸主题与统一表单体系（工作树实现；验收摘要）

> 本节覆盖 §2.2 的旧 Zinc token 数值、§20.8/§21 的旧表单外观与 Settings 历史顺序；旧章节保留作历史记录。完整表单规范见 [`form-pages.md`](form-pages.md)。
> 实现记录：GPUI 全量测试 1184 passed / 0 failed / 1 ignored；全 workspace 自动测试全部通过（2645 passed / 0 failed / 2 ignored）；GPUI/wire/host/ui 定向 clippy `-D warnings` 通过；Settings、Appearance、Session/Folder Editor 等浅/深色实机截图在 `crates/yshell-gpui/docs/form-ink-paper-*.png`（见 §23.4）。

### 23.1 墨纸双主题

- **宣纸 Light**：`window_bg #ecedea`、`surface_bg/menu_bg/overlay_bg #fafaf8`、`border #dedfd9`、`control_bg #f0f0ec`、`input_bg #ffffff`、`text_primary #1a1c1e`、`text_secondary #454b51`、`text_muted #5e6872`。暖石底托住纸面，主次由明度和发丝线表达，不用冷白 + 纯黑的高对比工具感。
- **墨曜 Dark**：`window_bg #0d1014`、`surface_bg #141920`、`overlay_bg/menu_bg #1a2029`、`border #27313d`、`control_bg #202732`、`input_bg #0e1319`、`text_primary #e9eef4`、`text_secondary #b5c0cd`、`text_muted #8996a6`。深色不是死黑：底、内容面、浮层三层各有明度台阶，文字用银灰， accent 低饱和。
- **默认强调色**：雾蓝 light `#2e5d80` / dark `#93b9e0`；白字/黑字与 hover 仍按既有 WCAG 阈值与反色派生规则自动确定。Teal/Purple/Green/Orange/Magenta 五个预设统一降饱和（值见 `form-pages.md` §2.3），并同步 Host 默认强调色与投影。
- 其余新 token：`control_hover_bg #e5e6e1/#2a3340`、`hover_bg #1a1c1e0f/#eaf2ff0f`、`input_border #c8ccc5/#394555`、`menu_border #d2d4ce/#303b49`、`menu_hover_bg #f1f1ee/#222a35`、`text_disabled #8f969d/#647182`、`tooltip_bg/text #1a1c1e/#fafaf8` 与 `#e9eef4/#0d1014`、`scrim #0b101466/#020406d9`。
- 状态色：success `#18794e/#5fd39a`、caution `#9c5800/#e8b45f`、critical `#bc2f3a/#f27d82`。终端颜色仍由 Host 终端主题决定，不随 App 主题变。
- 对比度与层级不降低：继续由 `theme.rs` 单测锁定主文字 AAA、次/说明 AA、accent 与状态色 4.5:1、禁用在 2.5:1 以上且比 muted 更暗、边框可辨、wash 保持柔和。

### 23.2 统一表单组件

- **共享组件**（`view/settings_style.rs`，模块名保留兼容）：`form_nav_rail`、`form_nav_header`、`form_nav_group_label`、`form_nav_item`、`form_page_header`、`form_section`、`group`、`divider`、`toggle_row`、`input_row`、`switch_control`、`form_control_surface`、`form_button`、`form_footer` 等。Settings、Session Editor、Folder Editor 以及其他编辑器共享同一套表面、间距、圆角、按钮与控件高度。
- **页面骨架**：原生工具窗 full-bleed；左侧 188px 导航（标题 16px semibold + 分组标签 11px + 导航项 34px）；右侧页头（22px 标题 + 可选 12.5px 一句话说明，px 28）→ 卡片分区（标题 12px semibold 在卡片外，卡片 10px 圆角、1px border、surface_bg）→ 56px 页脚（仅必要时显示状态，主按钮最右）。无内层大标题、无 scrim、无重复页名。
- **字段分类**：Switch（36×20 开关，整行可点）、Choice（32px 高下拉触发框，240px 宽，浮层选项）、Value（32px 高输入框，240–320px；数字短值可用 150px；就地一句校验）、Action（30px 次/危险按钮）、Info（右对齐只读值）；Visual（色板/终端预览）作为特殊子面板。右列跨行对齐，焦点用 1px focus ring 且不因边框宽度改变布局。
- **按钮**：主按钮 30px 高、6px 圆角、accent 填充；次按钮 `control_bg` + 1px border；危险按钮 `critical` 12% 底/45% 边/文字；小按钮 26px。全应用统一。
- **Settings 导航**：顺序重排为“应用：通用/外观/终端/SFTP → 访问：安全/MCP → 系统：高级”；导航项增加分组标签。Settings 之外仍按 Host 投影的编辑分区顺序。
- **Session/Folder Editor**：不再使用旧大标题，页头改为“当前分区名 + 一句话”；导航使用同一组件；内容卡片使用 `form_section`；分区说明、字段说明、空态与校验文案按 §6 收敛。内部子页沿用同一骨架。

### 23.3 文案

- 标题为名词短语，不加“设置/选项”。说明最多一句，只写用户可见结果；删除 Host/投影/草稿/持久化等实现词与复述标签的句子。中文 ≤ 24 字、英文 ≤ 70 字符；范围/单位进短标签或短句；错误写“错在哪 + 怎么办”；即时生效只在易误解处说明一次。中英表同步更新，不新增未入库翻译串。

### 23.4 验收要点

- 浅/深色 Settings 与 Session Editor 截图通过：无黑边、无截断、无重叠、无英文残留长句；左导航分组、页头、分区卡、字段对齐、页脚一致。
- 主题对比度测试、GPUI 测试、Host/wire 强调色相关测试通过；键盘/焦点/保存/关闭行为不回退。
- 实机未验项（如 DPI≠1、截图覆盖范围）如实记录，不以单测冒充实机验收。
- 本轮实机：Windows 96 DPI，隔离 `--config-dir`，最终 `gterm-ui` 构建；`PrintWindow` 输出按可见边框裁切（浅色 Settings 通用 902×647、外观 902×647、Session Editor 762×647；深色同尺寸）。证据：`form-ink-paper-settings-general-{light,dark}.png`、`form-ink-paper-settings-appearance-{light,dark}.png`、`form-ink-paper-editor-general-{light,dark}.png`、`form-ink-paper-folder-new-light.png`、`form-ink-paper-logging-light.png`、`form-ink-paper-proxies-editor-light.png`、`form-ink-paper-private-keys-generate-dark.png`。未覆盖 DPI≠1/多屏/macOS/Linux；Host 动态错误文本保持原文。

---

## 24. 2026-12-31 全应用主壳 chrome 与弹窗体系（工作树实现；验收摘要）

> 本轮把“墨纸”从表单页扩展到整个应用：主窗口 chrome、Dock、标签条、终端框架、状态栏、菜单/右键、快速连接和所有提示类弹窗。原则不变：层级靠表面、发丝线、留白和单一低饱和 accent，不用渐变、Mica、装饰性大色块。

### 24.1 主窗口骨架

- **菜单栏**：高 34px，`surface_bg` 底 + 1px `border` 下边；标题高 28px、左右 10px、6px 圆角、12.5px medium；默认 `text_secondary`，hover `hover_bg` + `text_primary`，打开/键盘焦点 `accent_soft` + `text_primary`；右侧版本号 11px `Consolas` `text_muted`，不加底、边框、内边距或胶囊。
- **连接工具栏**：高 42px，`window_bg` 底 + 1px `border` 下边；按钮高 30px、圆角 7px、左右 10px、13px medium。主入口 `New Connection` 使用 `accent_soft` 底 + accent 图标/文字；其他按钮透明底、hover `surface_bg` + `border`；操作组间使用 16px 高 1px 竖分隔线；禁用 `text_disabled` 且无 hover。
- **工具条**：宽 40px，`window_bg` 底，外侧 1px `border`；按钮 30×30、8px 圆角；活动项 `accent_soft` + accent 图标，非活动 `text_muted`，hover `surface_bg`；组间仍是一条居中的短发丝线。
- **标签条**：高 38px，`window_bg` 底 + 下边 `border`；标签高 30px、左右 10px、8px 圆角、13px；活动标签为 `surface_bg` 纸面 + 1px `border` + `text_primary` + semibold，accent 图标；非活动透明底 + `text_secondary`，hover `hover_bg`；新建按钮 26×26、6px 圆角。
- **Dock**：面板 `surface_bg`，头部高 34px、左右 12/4px、12px semibold `text_secondary` + 下边发丝线；行 hover `hover_bg`、选中 `accent_soft`/`selection_bg`；底部/侧边 dock 均以 1px `border` 与工作区分界。
- **工作区**：终端渲染像素不变（Host 决定颜色/网格）；空态/Waiting/No tabs 使用居中 18px 线框图标（无底框/无圆角块）+ 13px medium 标题 + 12px muted 说明 + 可选主按钮，不用整屏平铺文字，也不再把空态做成徽标卡。
- **状态栏**：高 28px，`surface_bg` + 上边发丝线；左侧连接状态为 6px 状态点 + 11.5px medium `text_primary` 文字，目标文字 muted 并截断，不再套胶囊底/边框；右侧读数为 11.5px `text_muted/secondary`，其中网格尺寸与编码用 `Consolas`，组间距 12px，不在状态栏写操作说明句。

### 24.2 弹窗两类规则

| 类型 | 形态 | 页头 | 内容/页脚 |
|---|---|---|---|
| 原生工具窗/全幅提示（Settings、Auth、Find、Shortcuts、Sessions Manager、SFTP 深层对话框、窗口关闭确认、MCP 授权全幅子页、Text/Confirm、About、CloseTabsConfirm） | 无内层卡片/无 scrim/无第二标题栏 | 22px semibold 标题（工具窗）+ 可选一行 12.5px 说明；左对齐，内容左右 28px | 内容按卡片/字段分组；页脚 56px、右侧 30px 按钮（次按钮在左、主按钮/危险按钮最右；Sessions Manager 保留既有 Connect→Close 焦点顺序） |
| 主窗内浮层（Quick Connect、内嵌确认、MCP 授权卡片、内嵌 Search 等） | 全窗 scrim + 居中模态卡片：`overlay_bg` + 1px `menu_border` + 12px 圆角 + `shadow_lg` + 24px 内边距；宽 380–640px 按内容 | 19px semibold 标题 + 可选 12.5px 说明；常规提示（Search/About/TextPrompt 等）不带徽标；仅认证、MCP 身份、Quick Connect、危险确认等关键场景保留 34px 圆角徽标；右上关闭为 24px ghost 按钮 | 字段统一 32px 高、6px 圆角；弹窗按钮 30px 高、6px 圆角、主/次/危险 tonal；操作栏右对齐、间距 8px |

- **关闭按钮**：统一使用 `close` SVG 图标，不用文本 `×` 作长期主图标（历史 `×` 在后续清理中替换）。
- **Quick Connect**（主窗内连接层）：卡片宽 600px、圆角 14px、内边距 24px；页头 `link` 徽标 + 22px 标题 + “新建连接”语义副标题（不堆叠额外说明）；协议切换为内凹 segmented track（`window_bg` + 1px border，活动项 `surface_bg` + 6px 圆角 + semibold，三个协议项等分整条轨道），字段左标签 13px、右控件 32px；主操作 Connect 在左，Save as Session 次按钮、Close ghost 靠右；底部快捷键提示 11.5px muted 单行。
- **认证/授权/确认**：安全动作仍由 Host 决定；不改变默认焦点、Enter 不确认破坏操作、Esc/遮罩取消、不乐观关闭等既有行为。危险类弹窗使用 `critical` 徽标与主危险按钮，不用大面积红底。
- **菜单/右键/Tooltip**：菜单面 `menu_bg` + `menu_border` + 8px 圆角 + 阴影，面内边距 6px，行高 28px、6px 圆角、hover `menu_hover_bg`、选中 `selection_bg`；tooltip 保持反相中性底 12px，不使用 accent。

### 24.3 实现与验收

- 共享入口：表单 `view/settings_style.rs`；浮层弹窗 `view/dialog_style.rs`（`modal_card`、`header_badge`、`dialog_header`、`modal_actions`）；对话框按钮/输入/页脚继续复用 `settings_style::{form_button, form_control_surface, form_footer}`。
- 覆盖：主壳 `shell.rs`（菜单栏、连接工具栏、标签条、工具条、Dock 头与空态、状态栏、菜单/右键、Quick Connect、Text/Confirm、About、CloseTabsConfirm）、`auth_dialogs.rs`（password、host-key first/changed、master unlock/set/change/remove/reset、多方式 auth prompt）、`mcp_control.rs`（consent 卡片与状态栏 chip）、`find_dialog.rs`、`shortcuts_window.rs`、`sessions_manager` 等既有窗口通过共享 token 同步换肤；其余低层级确认框/管理器内的内嵌菜单沿用新 token 与既有控件，不逐个改写布局（Sessions Manager 与 SFTP 深层对话框已在 §25 进一步统一）。
- 验证：`cargo fmt --all -- --check` exit 0；GPUI/wire/host/ui 定向 `clippy --all-targets --all-features -- -D warnings` exit 0；`cargo test --offline --workspace --locked --target-dir target` exit 0（**2645 passed / 0 failed / 2 ignored**，56 个测试二进制）；`cargo build --offline -p yshell-gpui --bin gterm-ui` 通过。
- 实机证据（Windows 96 DPI，隔离配置，`PrintWindow` 裁切）：`crates/yshell-gpui/docs/chrome-ink-paper-main-{light,dark}.png`、`chrome-ink-paper-quick-connect-{light,dark}.png`、`chrome-ink-paper-find-dark.png`、`chrome-ink-paper-shortcuts-dark.png`、`chrome-ink-paper-about-dark.png`、`chrome-ink-paper-auth-master-dark.png`。MCP 授权弹窗由结构/单元测试覆盖，未在本次实机触发；未验证 DPI≠1、多屏、真实 IME 全量、macOS/Linux。

### 24.4 2026-12-31 design-taste 复审

- **先修最大问题**：菜单栏版本号去掉底/圆角/内边距，只留 11px `Consolas` muted 文字，不再像搜索框；Quick Connect 协议 tab 由靠左定宽改为 `flex_1 + min_w_0` 三等分，消除右侧大段空白；页头从 20px 提到 22px、浮卡标题从 18px 提到 19px，主窗内 Quick Connect/About/手动对话框标题统一 22px，和 13px 正文拉开一级。
- **保留的克制**：不新增装饰、色彩或卡片层；层级仍靠表面、发丝线、留白和单一低饱和 accent。弹窗徽标与胶囊只承担标识/状态，不做纯装饰。
- **仍可再深化（后续落实）**：34px 徽标 + 标题的弹窗套路、pill/圆角容器出现频率偏高、“墨纸”的身份更多来自配色而非版式、深层确认框/管理器未统一——这三项已在同日后续 §25 中处理。

---

## 25. 2026-12-31 墨纸深化：少容器、强排版、深层弹窗统一（工作树实现）

> 承接 §24.4 的保留意见。只改视觉结构、组件、字号与间距；不改协议、Host 动作、键盘/焦点路由、默认安全选择与保存语义。

### 25.1 装饰纪律：容器只在有语义时出现

- **徽标只留给关键场景**：`dialog_style::dialog_header` 的 34px 圆角徽标仅用于认证/MCP 身份/Quick Connect/危险确认（CloseTabs、ConfirmPrompt、WindowClose）；Find、About、TextPrompt 等常规浮层改用 `header_text` 的 19px 标题，不带头像/图标底框。空态不再套 34px 圆角徽标。
- **状态栏连接态去胶囊**：左侧改为 6px 状态点 + 11.5px medium `text_primary` 文字，目标文字 muted；不再使用 `control_bg`/边框/内边距。SYNC/REC/MCP 等真正可点击或状态性的 chip 保留。
- **About 去版本容器**：版本号从 `control_bg`+边框的圆角框改为普通 12px muted 信息行；Dock 空态从带底框的 34px 徽标改为 18px 线框图标 + 13px medium 标题 + 12px muted 说明。
- 其余卡片/胶囊保留语义用途：表单分区卡、弹层浮卡、选择轨道、状态 chip、信息分组（8–10px 圆角）和危险提示条；不再给纯说明性内容套圆角框。

### 25.2 墨纸排版身份

- **等宽只用于技术细节**：菜单栏版本号 11px `Consolas` muted；状态栏网格尺寸/编码与快捷键键列用 `Consolas`；路径、权限、指纹、命令示例等既有等宽内容保持。正文、标签和按钮仍用 UI 字体，不用全屏等宽制造“终端感”。
- **标题层级**：页头 22px semibold、说明 12.5px secondary；浮卡标题 19px semibold；编辑器/深层确认页同样遵守。正文 13px，说明 12px muted。
- **身份来自结构**：层级靠留白、发丝线、纸面与等宽技术细节表达；不新增装饰色、渐变、阴影堆叠或新字体族。

### 25.3 深层管理器与确认弹窗

- **Sessions Manager**：原生全幅改为 `form_page_header`（22px 标题 + `已保存会话 N` 摘要、28px 内边距）+ 32px 搜索 + 30px 工具按钮 + 10px 圆角列表卡 + 56px `form_footer`；主窗内回退为 `modal_card` + `header_text`（19px）+ 24px `close`。删除确认原生用 22px 页头 + 28px body + 56px footer，回退用 12px 浮卡 + 19px 标题（危险场景保留 critical 徽标）+ 30px 按钮。Connect/Close 的既有焦点顺序与默认焦点保持。
- **SFTP 原生深层对话框**：`properties_overlay`、`chmod_overlay`、`local_prompt_overlay`、`delete_confirm_overlay`、`conflict_overlay` 统一 22px 页头、28px 正文/页脚内边距、56px 页脚、32px 控件、30px 共享按钮与 tonal danger；按钮/输入/路径等宽/8px 信息分组全部回到共享 vocabulary。窗口高度预算同步到：Properties 480×340、Chmod 480×330、Conflict 520×440、SFTP 本地 prompt/删除 520×380（最小 420×300；SFTP 主对话框最小 440×300）。长路径换行显示但仍受 140px 列表高度 + 滚动约束。
- **窗口关闭/退出确认**：原生全幅 22px 页头 + 28px body + 56px footer + 30px 按钮；主窗内回退为 `modal_card` + critical 徽标 19px 标题 + `modal_actions`。退出后果/详情收进 8px 圆角 `control_bg` 分组，圆点用 muted；“Don't ask again” 16px 复选框与逻辑不变，默认焦点仍为 Cancel，Enter/Space 不确认破坏动作。
- **编辑器与 Quick Commands**：Folder Editor、Logging、Theme Editor、Private Keys 子对话框和 Quick Commands 编辑/分组卡的标题统一 22px；Quick Commands 编辑、分组、删除确认使用 `group` + `form_footer` + 30px 共享按钮（删除为 tonal danger），去掉会与 footer 发丝线叠成 2px 的额外分隔线。字段/错误/按钮顺序、id、aria、焦点链与 Host 动作保持。

### 25.4 验证与证据

- `cargo fmt --all -- --check` exit 0；GPUI/wire/host/ui 定向 `clippy --all-targets --all-features -- -D warnings` exit 0；全 workspace `cargo test --offline --workspace --locked --target-dir target` exit 0（**2648 passed / 0 failed / 2 ignored**，56 个测试二进制）。GPUI 单包 **1187 passed / 0 failed / 1 ignored**（新增共享 vocabulary/id 快照与 SFTP 深层结构测试）。
- 实机证据（Windows 96 DPI，最终构建，隔离配置，`PrintWindow` 裁切）：刷新 `chrome-ink-paper-main-{light,dark}.png`、`chrome-ink-paper-quick-connect-{light,dark}.png`、`chrome-ink-paper-about-dark.png`、`chrome-ink-paper-shortcuts-dark.png`；新增 `chrome-ink-paper-sessions-manager-{light,dark}.png` 与 `chrome-ink-paper-quick-command-editor-light.png`。Settings/Find/Auth 等图未受本轮影响，沿用上一轮；Quick Commands 编辑卡实机已核对。
- **未实机/边界**：SFTP 五个深层对话框和 WindowClose 确认未在本次真实 Host 流程中逐一触发截图，由结构/单元测试与共享组件覆盖；MCP 授权仍由编译/单测覆盖；真实 IME 全量、DPI≠1、多屏、macOS/Linux 未验证。

---

## 26. 2026-12-31 AI 控制视觉、点击时序与表单焦点修正（用户反馈；工作树实现）

### 26.1 AI 控制视觉

- **终端氛围**：前景受控终端四周是柔和的蓝紫光（AI 蓝 `#5B8CFF`、AI 紫 `#A66BFF` 的多层向内 inset shadow），**没有硬边框、实色色条或动画**；Quick Connect 覆盖时隐藏，单窗格与 split 根分 id。
- **顶部退出口**：终端右上 ribbon 显示 `{agent} 正在控制终端`（空名 `AI 正在控制终端`）+ close 图形，实心 accent 底/accent_text 文字；整块是 `Role::Button`，aria/tooltip `退出 AI 控制`，点击直接发 `exit_mcp_control`；`ChromeStop::StatusMcpExit` 可在 F6 环中到达并在 ribbon 上显示 `focus_ring`。
- **受控 Tab**：由 `mcp_controlling_tab_id` 定位，**即使该 Tab 未选中/在后台也显示**。样式为 accent 描边 + accent_soft 底 + 内发光 + 关闭按钮前的 14px 蓝紫双星 `sparkle` 图标（1.8s opacity 0.55↔1.0 轻闪；`reduce_motion` 静态 0.95）；不显示文字 badge、不再用整块扫光带；Tab 上不再出现 “本地 shell” 徽标。普通 `ai_origin` 的 “AI” 标记只在未受控时显示；可访问 label 仍带 AI 控制说明。
- **状态栏**：移除底部 `{agent} 正在控制 — 退出` chip 与相关渲染；底部只保留连接状态和技术读数，退出统一由顶部 ribbon 完成。Host `mcp-control-granted` 文案改为 “AI control is active. Exit from the badge at the top of the terminal.”。
- **投影**：新增 `mcp_controlling_tab_id`（Host `mcp_active_tab_id()`；无控制为空）。`mcp_controlling` 仍只表示当前窗口 active tab 正在被控制；背景受控 tab 仅靠 `mcp_controlling_tab_id` 标记；状态栏退出条件与文案不再依赖 foreground 控制态。

### 26.2 点击时序（鼠标抬起触发）

- **按钮/开关/分段/标签**：`settings_style::form_button`、`toggle_row`、`icon_action_button`、连接工具栏、快速连接协议/选项、主/分屏 Tab、会话管理器/主题管理器/代理/私钥/主机密钥/快捷命令/插件/SFTP 等可点击控件的左键激活改为 `.on_click`（按下与松开都在同一控件内才触发，拖出取消）；共享 form_button/关键嵌套按钮保留仅 `stop_propagation` 的鼠标按下监听，避免父容器提前响应。
- **仍保留按下语义**：文本输入/文本域的光标定位与拖选、输入框右键文本菜单、拖拽/分隔条/滚动条、列表行右键菜单、popup menu 行（弹出层关闭即消失）、遮罩 scrim 的外部点击关闭、窗口/卡片拦截等；这些不是“按钮”，保持既有交互。
- **Shell 对话框按钮统一**：`primary_button` / `secondary_button` / `critical_button` 全部委托 `settings_style::form_button`（30px 高、6px 圆角、13px semibold、同一焦点环策略）；Quick Connect、About、TextPrompt、ConfirmPrompt、CloseTabsConfirm 的按钮不再混用 28/30px 或叠加 `focus_ring_wrap`。CloseTabs 的 Cancel 与 Close 现在高度、圆角、字重、内边距完全一致，只有次按钮/tonal danger 语义色不同。

### 26.3 表单焦点、光标与 About 闪屏

- **一个项目只留一个框**：`settings_style::input_row`、`session_editor::editor_focus_frame`、`proxies_focus_frame`、`pk_focus_frame`、Folder Editor 行与 `settings_choice_layout` 不再在已自带 focus 边框的控件外再画一圈边框；整行只加 `theme.accent.opacity(0.06)` 淡色 wash，内层 input/trigger/toggle 保留自己的 1px `focus_ring`。
- **空字段光标**：所有“placeholder + 手绘 caret”的单行输入（Session Editor、Folder Editor、Settings、Logging、Theme Manager、Private Keys、Proxies、SFTP、Quick Connect、Sessions Manager Search、Find 等）把 caret 放在 `flex_1` placeholder **之前**，空值聚焦时 caret 固定在左侧；typed 内容仍用共享 `text_edit::line_with_caret`。
- **About 闪屏**：`ShellAction::About` 在存在 action handler 时先把 `ToolWindowKind::About` 写入本视图的 `native_tool_windows`，再交给 native 窗口承载，主窗不再在 native 窗口出现前绘制一帧内嵌 scrim/卡片；无 action handler 的隔离视图仍走原内嵌回退。

### 26.4 验证与边界

- `cargo fmt --all -- --check` exit 0；GPUI/wire/host/ui 定向 `clippy --all-targets --all-features -- -D warnings` exit 0；全 workspace `cargo test --offline --workspace --locked --target-dir target` exit 0（**2656 passed / 0 failed / 2 ignored**，56 个测试二进制）；GPUI 单包 **1186 passed / 0 failed / 1 ignored**；`gterm-ui` 构建通过。
- 实机核对（隔离配置 + Windows 96 DPI `PrintWindow`）：浅/深色 AI 控制预览（蓝紫柔光、顶部 ribbon、受控 Tab 星芒闪光；用显式注入的受控视觉状态，非真实 MCP 授权链路）、Session Editor 通用页（单层焦点边框、空字段左对齐光标）。
- **边界**：真实 MCP 授权/退出链路、后台 Tab 标记的 Host 运行时端到端仅由编译/单测与字段映射保证；弹窗菜单/列表行等保留的按下语义见 §26.2；真实 IME 全量、DPI≠1、多屏、macOS/Linux 未验证。
