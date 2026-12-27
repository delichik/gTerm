# 设计 Agent 规则（GPUI v2；替代旧 prototypes.md）

> 适用范围：任何 GPUI UI 设计 / 新页面 / 改布局、交互、视觉、文案、启用规则的工作。  
> 旧 `docs-old/agents/prototypes.md` 的“UI 设计只改 HTML 原型”规则**已失效**；`docs-old/prototypes/**` 的 WinUI3 / Fluent 原型**不再使用**。

## 0. 唯一设计依据

1. **视觉 / 交互语言**：[`../design/gpui-design-language.md`](../design/gpui-design-language.md) —— GPUI v2 唯一设计依据。
2. **主壳结构与交互**：[`../design/main-shell.md`](../design/main-shell.md) —— 布局、菜单/右键、Sessions 工具栏、状态 chips、About、关闭确认、Quick Connect、验收清单。
3. **范围/状态**：[`../product/yshell-current-status.md`](../product/yshell-current-status.md) —— 有没有、做不做、真缺口、已知问题、决策。
4. **实现事实**：`crates/yshell-gpui/src/view/{theme.rs,shell.rs,state.rs,menu.rs,icons.rs}`、`ui/icons/svg/`、`main.rs`。Token 实际值以 `theme.rs` 为准；视觉/交互意图以 `docs/design/*` 为准；不一致时按设计修正实现或登记差距，不能反过来用实现合理化漂移。
5. **Slint 现有实现**（`ui/**`、`crates/yshell-app`）只作**行为参考**（文案、启用条件、状态机）；其 WinUI3/Fluent 视觉**不是** GPUI 设计依据。

**权威顺序**：用户最新决策/需求 > status（范围）+ `docs/design/*`（设计） > 实现与测试 > `docs-old/`（只读历史，冲突时忽略）。

## 1. 方向红线（D41/D43）

- 使用**官方 GPUI 0.3.0** 范式：中性 Zinc/石墨色层级、原生系统标题栏 + 窗口内菜单栏、紧凑工具栏、1px 细边框、柔和单一 accent、SVG 图标（`ui/icons/svg`，49 个；含 15 个内置会话图标，alpha mask + theme tint）、popup/context menu、modal、状态 chips。
- **不采用** WinUI3 / Fluent 视觉原型、Mica、自绘标题栏/窗口按钮、Fluent 图标/配色。
- **不使用** Longbridge `gpui-kit`；不引入其他 UI 组件库/设计系统来覆盖现有 tokens。
- 浅/深色 + Host accent 跟随 `settings_appearance_mode_index` 与 `active_accent_light/dark`；终端颜色由 Host 快照/渲染器决定，app theme 不改终端。
- 不把 `docs-old/prototypes/**` 作为设计依据；不按旧原型“补齐”任何 GPUI 视觉/交互；不从旧文档复制内容回来当现状。

## 2. 设计流程（先文档，后实现）

1. **对齐范围**：读 status；确认是已交付/进行中/真缺口/本版不做。不要把 `docs-old` 的愿景或“本版不做”项复活。
2. **先改设计文档**：视觉/交互变更先更新 `docs/design/gpui-design-language.md` 或 `main-shell.md`（tokens 同步到 `view/theme.rs` 与对比度测试），再改代码；不要只改代码留口述。
3. **不新建 HTML 原型**：设计表达用 `docs/design/*.md` 的规范/表格/验收清单 + 真实 GPUI 截图；不再维护 `docs/prototypes/` 一类 HTML 原型。
4. **禁用项优先于假实现**：未迁移动作保持可见但 disabled + 具体 hint（已建模，说明缺哪个能力）；**tooltip 尚未接线**，当前不悬停展示原因，不要写成“悬停提示已实现”。不调不能完成的 Host 方法、不显示假成功、不乐观改 Host 状态。
5. **不发明状态**：空态/等待/错误用真实 Host 数据；没有就如实空态（`No tabs open` / `Waiting for terminal` / `No session data` 等）。
6. **实现 + 验证**：GPUI 代码 + 单测/合同测试；关键交互做真实 Host + 真实 SSH/真实输入 E2E；独立 verifier 复测；截图按规则裁边。验收清单见 `main-shell.md` §14。
7. **回写文档**：范围/决策变化 → status（Dn）；进度/证据/未验证项 → migration plan；不要夸大完成度。

## 3. 禁用项与文案规则

- 启用条件来自 Host 投影 flag（`ShellFlags`）或本地视图状态；未迁移项 `enabled=false`、`action=None`、`hint` 写明缺少的能力（如 `"Split panes are not migrated to GPUI yet."`）。`hint` 目前只在菜单模型中，**tooltip 未接**。
- 禁用视觉：`text_disabled`，无 hover/pointer/action；仍可读（≥2.5:1）；不禁用整块布局。
- 状态不靠颜色单独表达：点/图标 + 文字（`Connected` / `Idle` / `SYNC` / `REC`）。
- 文案：当前 GPUI 为英文硬编码（i18n 未迁）；不中英混排；不新增未入库的翻译串；沿用 Slint 行为文案时保持单复数/标点一致（如 `Close Session` / `Close Tabs`）。
- 破坏性确认：Enter 不确认；Esc/遮罩/Cancel 取消；不要求用户手输确认词。

## 4. 截图与证据

- 用 `PrintWindow` 捕获，再**裁掉不可见窗口外圈黑边**；不把黑边带入文档/验收，也不裁掉窗口内容/原生标题栏。
- `crates/yshell-gpui/docs/shell-v2-*.png` 是 **v2 第一批当前证据**（2026-12-19，10:29–10:33，10:29:03 E2E build）；`shell-terminal.png` 等 4 张是保留的 **v1 基线**，不要拿 v1 图冒充 v2。视觉再改时重拍对应 v2 图并更新设计语言 §8 与 README。
- 记录 build 时间、配置目录、结果、截图路径；未验证项如实写（真实微软拼音/日文 IME、DPI≠1、多窗等）。

## 5. 设计评审清单

1. 属于 status 的哪类（已交付/进行中/真缺口/本版不做）？
2. 是否先更新了 `docs/design/*`？是否使用了 `theme.rs` token 而非魔法值？新 token 是否有对比度/层级测试？
3. 是否遵循原生标题栏、紧凑密度、SVG 图标、浅深/accent、禁用规则？是否误用旧 WinUI3/Fluent/`gpui-kit`？
4. 是否伪造 Host 状态/动作？未迁移项是否 disabled + 具体 hint（模型；tooltip 未接不写成已显示）？
5. 键盘/焦点/模态优先级是否不泄漏（Esc、外部点击、Enter 不确认、Ctrl+Q 已知例外）？
6. 是否有真实 E2E / 独立 verifier / 无黑边截图证据？未验证项是否写明？
7. 是否更新 status / migration plan / 相关 `docs/agents`？是否没有改动 `docs-old/`？
