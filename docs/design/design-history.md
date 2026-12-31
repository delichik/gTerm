# 设计史核对（2026-12-19）

> 目的：用户要求“用单独的成员仔细研究提交记录，理解现在应该有什么样的设计”。
> 本文记录 **git 提交历史能证明什么 / 不能证明什么**，以及本轮 GPUI 迁移如何取舍。
> 结论先行：**提交历史里的最后视觉方向是 WinUI 3 / Fluent 2 原型；GPUI、Zed 中性风、原生标题栏与 D41–D44 均不在任何历史提交里**。D41/D43 来自用户在本轮会话中的明确指示；按“用户最新决策 > 历史”，GPUI 迁移保留中性 GPUI v2 视觉，但**必须继承历史里的信息架构与功能范围**（D40 六槽位工具条、Dock 五面板、独立工具窗、七分区 Settings、中文主语言等）。本文把两者分开，避免再把“我们的新设计”误写成“历史依据”。

## 1. 提交记录事实（只读核对，2026-12-19）

- 全部分支/远端/tag/stash/reflog：`origin/dev == dev == HEAD == c3cc6a8`；`win/ui2`、`win/ui2-w19` 已合入；`refs/archive/win-ui-opt`（`18c1cd6`, 11-03）是未合并的旧备选线，不是更新设计。
- `git log --all -S'gpui'`、`-S'D41'` … `-S'D44'` 均为空；没有 GPUI / Zed 风格 / 原生标题栏的提交。
- 最后一次视觉方向提交：`9e896da`（11-26）“align theme tokens, basic controls, and motion with WinUI 3”；`9622042`（10-15）自绘 WinUI 标题栏；`a8e4b42`（12-04）仍修 titlebar 双击/DWM。
- `8cbc5d1` 把 `docs/prototypes/**` 设为唯一 UI 真源；旧 `docs-old/agents/prototypes.md` 明写原型是 WinUI 3 / Fluent 2。
- `d109769`（12-09）D40：“移除独立 SFTP 标签 + **JetBrains 风格 6 槽位图标条停靠（已落地）**”；`panels.rs` 常量 36pt、五面板、默认槽位 LeftTop=Sessions / RightTop=Tunnels / BottomLeft=SFTP（隐藏）/ BottomRight=Transfers / RightBottom=Quick Commands。
- 历史视觉/几何：WinUI token（`#f3f3f3/#202020`、accent `#005fb8/#60cdff`）、32pt 条带、28pt 状态栏、1440×900 主窗、自绘标题栏、独立固定尺寸 OS 工具窗（无 scrim）、中文主语言 + 英文 catalogs、Settings 七分区（General/Appearance/Terminal/Security/MCP/Advanced/SFTP）、未实现占位项隐藏（`1b0b7f3`，12-07）。
- 注意：**新 docs 在 2026-12-19 11:14 写入了 D41–D44**，其中 D40 摘要曾把“6 槽位图标条”读反，已在 `docs/product/yshell-current-status.md` 更正；D39 的图标方向也被改写为“旧”，需按历史理解为 WinUI/Fluent 品牌图标（若未来回退视觉，应一并恢复）。

## 2. 本轮用户决定（会话内，覆盖历史视觉）

用户在本轮明确要求：

1. 正式迁移到官方 **GPUI 0.3.0**（非 PoC）；
2. **放弃旧 UI（包括 WinUI3 设计）**，直接使用 GPUI 官方效果；
3. **不使用 Longbridge `gpui-kit`**；
4. 不照抄 Slint 代码，要理解逻辑；
5. 文档旧目录移为 `docs-old/`，重写文档，不再使用旧视觉原型文档。

因此本轮 D41/D43 的“中性 GPUI/Zed 风 + 原生标题栏 + 无 WinUI3/Fluent/Longbridge”是**用户最新决定**，不是历史依据；不得把 WinUI 原型当视觉权威。若用户之后表示要回到提交历史里的 WinUI/Fluent 视觉，需要显式重写 D43 并恢复自绘标题栏/工具窗/WinUI token。

## 3. 历史中仍应继承的内容（与视觉无关的产品设计）

即使视觉换成 GPUI 中性风，以下历史 IA/交互仍应保留并逐步补齐：

- **D40 布局**：左右 Tool Stripe（36pt）+ Left/Right/Bottom 停靠 + 五面板（Sessions / Tunnels / SFTP / Transfers / Quick Commands）；SFTP 不再是独立标签，而是 Dock 面板；Tab 只有 terminal/new。
- **独立工具窗**：Settings（wide）、Auth（standard）、About（standard）、close-confirm（compact）等为独立固定尺寸窗口、无整窗 scrim；GPUI 当前用 in-shell modal 是过渡实现。
- **Settings 七分区**：General / Appearance / Terminal / Security / MCP / Advanced / SFTP。
- **Auth 四场景**：Password only / Multi-method / Key only / Challenge only；含 ssh-agent、Key 下拉/管理、非末轮 Continue。
- **中文主语言 + 英文 catalogs**（`ui.language` 支持 zh-CN）；Host 文案映射与 i18n 是迁移欠账。
- **菜单**：真实快捷键列 + 键盘导航 + Alt 助记符 + tooltip；未实现占位项按历史最新提交隐藏（不是一墙 disabled）；当前 GPUI 仍显示禁用占位，待对齐。
- **QC** 是 `new` tab 的工作区页（Recent Connections），不是 overlay；**Find** 是 Xshell 风格无模式对话框，不是 inline bar；历史范围中 **Session Editor、Logging、SFTP/Transfers、Known Hosts/Proxies/Terminal Styles 管理器、Folder Editor、Auth、Settings** 已由 GPUI Phase 4–15 迁移（含 Private Keys 管理器）；仍未迁移：Sessions Manager、Split/多窗、Quick Commands 内容、同步输入、AI 辉光、独立 OS 工具窗（详见 §4）。
- **D40 首版落地情况（2026-12-19 12:04 build）**：已加入左右 Tool Stripe（Sessions/SFTP；Tunnels/Quick Commands/Transfers）与 Bottom dock 渲染；Focus 模式隐藏；**尚未**实现 LeftBottom 槽、拖拽换槽/Move to、比例拖拽/持久化；SFTP/Transfers/Quick Commands 仍是占位空态（not available yet，不是假数据）；打开 SFTP 会触发 Host 将整个 runtime session 置 disconnected（`sftp.rs:1556-1574`），关闭后双击重连恢复。tab-bar 原有的 Sessions/Docks/Focus 重复开关已移除（Focus 仍在 View 菜单）。

## 4. 当前 GPUI v2 与历史/用户决定的 audit

| 项 | 历史（WinUI 线） | 用户本轮决定 | 当前 GPUI v2 | 处理 |
|---|---|---|---|---|
| 视觉 token | WinUI/Fluent、32/28、1440×900 | 放弃旧 UI，GPUI 官方效果 | Zinc/石墨、30/34/24、1280×800、原生标题栏 | **保留当前**（用户覆盖）；不称历史依据 |
| 主壳 IA | D40 六槽位工具条 + 五面板 | 未反对 IA；D46 标签条只占 workspace 列 | 六槽位按 Host `stripe_buttons` 真实渲染 + 面板菜单移动/折叠/隐藏/持久化（Phase 10）；SFTP/Transfers 真实面板（Phase 11）；标签条归位（Phase 11）；Quick Commands 空态；无真实拖拽 | 继续补 D40 真实拖拽/Quick Commands；D46 已执行 |
| 弹窗载体 | 独立 OS 工具窗、无 scrim | 未明确 | in-shell modal/scrim | 待迁独立窗口（P1） |
| 语言 | 中文主语言 + 英文 | 未明确 | 静态 UI 中文 v1（catalog 1229 + 各模块本地 tr；Host 动态 status/错误 detail、路径/品牌仍英文；无 en-US 切换） | 待补 Host 动态本地化、en-US 切换与翻译流程 |
| Settings | 7 分区、1100×820/700 | 未明确 | **7 分区**、760×600；Phase 11：MCP Port/API key 可编辑/清除、真实调试目录显示；Phase 13：Security 主密码 Set/Change/Remove/Reset 对话框（真实 Host 落盘/校验/重启解锁）；Phase 15：Appearance `管理终端样式…` 入口打开主题管理器盖在 Settings 上（Esc 只关主题管理器） | 分区/文本输入/主密码已齐；待迁 1100×820/700 独立工具窗形态、完整光标编辑、经理操作入口 |
| Auth | 4 场景 + key/agent/challenge | 未明确 | password prompt + host-key + master unlock + auth_prompt 四场景（multi-method 实机；password-only/key-only/keyboard 多轮单测）+ **Phase 12 Forgot→Reset 主密码重置**（确认卡、Enter 不确认、清密后移除 verifier） | 待补 password-only/key-only/keyboard 实机、Remember 交互、独立窗口 |
| Folder Editor | 文件夹级默认值（外观/终端/日志） | 未明确 | Phase 12 760×640 in-shell 模态；三组三态行、继承/显式/重置、choice chevrons、Save/Reset all/Close、pending/错误/超时；文件夹右键 Folder Defaults；E2E 保存 `.folder.toml`/重开保持显式/继承 | 已迁 v1；限制：无可视滚动跟随、末尾文本/无 IME preedit、Root/Session 无入口 |
| Known Hosts 管理器 | Tools 已知主机（按 host:port 分组） | 未明确 | Phase 13 880×640 in-shell 模态：真实分组/条目/详情/路径/状态/计数；Add/Edit/Import/Export Host 投影子对话框；Remove/Clear 本地确认红色按钮 Enter 不确认；Tools 菜单启用；真实 Host E2E 落盘 | 已迁 v1；verifier-11 PASS（真实 Host 分组/添加/编辑/移除/清空/导入导出/确认无泄漏）；限制：无右键菜单、Import/Export 手输路径、末尾文本/无光标/IME preedit；Private Keys/Proxies/Terminal Styles 管理器未迁 |
| 菜单 | 快捷键、键盘导航、隐藏占位项 | 未明确 | 6 菜单、6 快捷键 + Ctrl+F + Ctrl+Shift+S、↑↓/Enter/Esc、hint footer、下划线选中；仍显示禁用占位；无 Alt 助记符/tooltip | 继续补 Alt/tooltip、决定是否隐藏占位 |
| Proxies 管理器 | Tools 代理（SOCKS4/4a/5/HTTP CONNECT；测试/复制/移除确认） | 未明确 | Phase 14 960×640 in-shell 模态：真实行/状态/测试结果；640×440 编辑器（协议 chips、掩码只写密码、DNS 经代理、Host 错误/save_enabled）；复制/移除走 Host prepare+from_menu 两调用；Host 投影移除确认与被引用阻止；真实 Host 落盘 proxies/*.toml | 已迁 v1；限制：summary 中文计数、无右键菜单、直接 dispatch 缺失用两调用；被引用全链路verifier 验收 PASS |
| Terminal Styles 管理器 | Tools/Settings 终端样式（主题管理、ANSI/角色色、预览） | 未明确 | Phase 14 960×680 in-shell 模态：28 内置/用户主题行+色块+内置/默认徽标、真实 Host RGBA 预览；应用为默认/复制为自定义/760×680 编辑器（名称+4 角色+16 ANSI hex+色块）/删除确认 Enter 不确认；落盘 themes/*.toml + terminal.color_scheme | 已迁 v1（Tools 入口）；限制（历史；Stage D 已补 auto-scroll、原生 ChooseColorW、自定义+Backup 字体 Browse、Settings→Appearance 入口已接，见 Phase 19 行）：未知状态 fallback 英文等 |
| Private Keys 管理器 | Tools 私钥（密钥清单/详情/口令/生成/导入/导出/部署/移除） | 未明确 | Phase 15 960×680 in-shell 模态：真实行（label/algorithm/fingerprint/口令/材料/used_by/selected）+ 详情/公钥/测试结果/口令管理；Generate 580×460 + 结果 580×340（ED25519/RSA、口令掩码）；Import 620×580（文件/粘贴 tabs、masked 多行、记住口令 chip）；Export 540×360；Deploy 600×500（目标 chips+指令预览）；Rename 520×260；Remove 520×250 红确认 Enter/Space 不确认；显式高度修复 footer 鼠标命中；真实 Host prepare+from_menu 两调用；Host 新 remember dispatch | 已迁 v1；限制：无行右键菜单、同字节失败文案重试可能 6s、导入粘贴 masked 只写、复制公钥本地 clipboard、部署确认可能耗时；verifier-10 核心 PASS-with-notes；verifier-11 最终复验 FAIL/未签收（BUG-15-C RSA unknown algorithm、BUG-15-D remember OFF 仍存口令、低 BUG-15-E deploy target 重复；源码已修随 Stage A 整包验收；ED25519 加密/键盘单 Esc/有效 Import/Export 公钥/Deploy 错误路径/回归 PASS） |
| Phase 16 / Stage A 剩余交互整包 | 原生 titlebar；v2 tokens 不变 | 沿用 D41/D43/D47 | Stage A 终审 PASS-with-notes / 已签收（task-45；首轮 BUG-A1/A3/D1/A2 修复并定向复验 PASS）；新增 SFTP 远端操作工具栏/prompts/红删/远端编辑条、Sync Input 40px banner+SYNC chip+tab badge、Sessions Manager 960×680 modal、Quick Commands 真实面板/inline editor/红删、Auth Remember 交互、Session Editor Icon Browse 原生 Win32 后台 picker、真实 in-flight TransferGate 与 8MiB E2E；GPUI 12:11:17/F7483CE6…、Host 12:14:33/3B1A4E95…、mcp DD91B7BB…；GPUI 661/0/1、wire 41；唯一验收者 verifier-11 终审 PASS-with-notes / 已签收（`report-stage-a-final.md`） | 边界：live per-round kbdint 未接；Auth prompt key-path browse 未接；传输 pause/cancel 仅 chunk/tree 边界、paused 占线程；split 无逐叶 banner；Quick Commands 单行/无菜单新入口；当时 Stage B 未开始（后续已实现并签收，见下两行） |
| Phase 17 / Stage B 窗口/布局/平台整包 | 原生 titlebar；v2 tokens 不变 | D41/D43/D47 | **首轮 FAIL → 修复 → 终审 PASS-with-notes / 已签收（task-55，`report-stage-b-final.md`）**：真实分屏、原生多窗口/独立原生 Settings 工具窗、窗口关闭/退出确认、D40 仅 28×28 显隐按钮拖拽（用户修正：PANE 不可拖、目标同尺寸 28×28 蓝框、无大框/旧比例释放规则）、字体族/字号+zoom/Reduce motion、语言 zh/en/system+48 primary status、tooltip/Alt/Ctrl+Tab/AccessKit；BUG-B4-1 修复后两次冷重启实测 PASS。GPUI 22:39:38/`B1B85717…`、Host 23:45:59/`50580BB5…`、mcp `A6D3B327…`；GPUI 730/0/1、wire 45 | 边界：仅 Settings 独立 OS 窗；>2 叶共用副快照；sync banner 不逐叶；SFTP 叶 notice；splitter Esc 不取消；无可拖 tab 至分屏；zoom 仅终端字号/无自定义字体 browse/Backup 只读；en-US 动态中文残留在 transfers/find/logging 与未知 Host 英文；AccessKit 未 UIA 交互检验/无 aria-disabled/长菜单字母有限/无完整 Tab 遍历；Alt 按放后不 arm；无 dont-ask-again；Ctrl+Q 立即退出；混合 DPI/二启未实机 |
| Phase 18 / Stage C 发布接入与最终总验收 | 原生 titlebar；v2 tokens 不变 | D41/D43/D47/D48 | **终审 PASS-with-notes / 已签收（唯一验收者 verifier-11，report-stage-c.md）**：根 workspace 16 members（+yshell-gpui/-host/-wire）、根 patch + Cargo.lock、ICU 2.2 vendor 兼容、xtask/dist/安装器/portable 加入 GPUI、gterm 默认 GPUI primary + Slint fallback、`--host` headless；GPUI 01:37:47/`6F7098D0…`、Host 00:50:33/`8BC91C6C…`、mcp `718D0D24…`；GPUI 730/0/1、wire 45、gpui-host 15、xtask 25、host::ensure 5、Host full 553/10 既有；clippy -D warnings 通过 | 阶段收尾中：默认启动/回退真实 E2E、portable 包与最终 docs audit 由 verifier-11 `report-stage-c.md` 验收；其余真缺口见 status §3（独立 OS 工具窗除 Settings、其它拖放、split/i18n/a11y/平台等边界）|
| Phase 19 / Stage D 发布后剩余缺口 | 原生 D47 工具窗扩展至 11 个；v2 tokens 不变 | D47/D48 | **实现冻结，verifier-11 **产品终审 PASS-with-notes**（task-64，`report-stage-d.md`，无产品 BUG；docs 修复后 docs-only 终审 PASS-with-notes / 已签收（task-66））**：11 原生工具窗（Settings/Logging/Find/Sessions Manager/Known Hosts/Proxies/Terminal Styles/Private Keys/Session Editor/Folder Editor/Auth）；不再询问 checkbox、Ctrl+Q modal guard；live kbdint bridge+Auth key-path Browse；en-US 动态清理+107 status kinds；F6/F10/Alt-tap roving 环+vendor aria_disabled UIA；Theme auto-scroll/ChooseColorW/自定义+Backup 字体 Browse；Sessions parity+Quick Duplicate/Copy/View toggle；Host full-lib 574/0 GREEN；GPUI 12:40:57/`C8A22A4E…`、Host 12:42:04/`63B11142…`、mcp 12:42:04/`D8646F69…`、Slint fallback 12:09:53/`FFF2A66C…`；GPUI 774/0/1；`cargo xtask check` 与 `cargo xtask test` PASS（lead 补 Slint 14 个缺失 status 分支+15 个 AI-glow Theme token）；产品终审 PASS-with-notes；docs 修复后 docs-only 终审 PASS-with-notes / 已签收（task-66）；截图 132（121×1280×831+3×980×751+8 varied native，Stage D 新选 17） | 边界：仍 in-shell Quick Connect/About/简单 prompts/close-tabs 确认/window+quit 确认/Quick Commands add-edit-delete/SFTP 局部 prompts/docks；Auth 慢间隔 timeout/Browse 已由 task-64 实测 PASS；Tunnels 真实转发未 provision；theme custom font save/Backup Browse 部分 E2E；a11y 环范围/aria_disabled popup rows only；mixed-DPI/真实二启未实机；`cargo xtask test` PASS/CI 无 test job；Stage C dist 未重打包 |
| **Stage E portable dist（已重建 + verify PASS）** | `dist\gterm-0.0.0-dev.c3cc6a8-windows-x86_64-portable.zip` 35,705,006 B / sha256 `BB0378702A34C8C32FBFFC7FA4BB8573EF2456840CCCFB290D2C20AB5250FD1A`；`tools\dist\verify-portable.ps1` PASS（45 entries、5 exes、smokes）；旧 Stage C 515D376B… 被替换；日志 `tmp\stage-e-dist` | — | 2026-12-22 16:01:58 after BUG-E1 fix |
| Phase 20 / Stage E 所有剩余缺口 + D49 UX 返工 | 原生 D47 工具窗 19 个；full-bleed dialog；v2 tokens 不变 | D41/D43/D47/D48/D49 | **终审 PASS-with-notes / 已签收（verifier-11 task-91，report-stage-e.md；BUG-E1 修复后定向复验 PASS）**：Tunnels 真 -L/-R/-D；SFTP 16KiB/park/overwrite/RemoteMove-Delete/Tree；i18n 424+13；a11y F6 split/status/dock/Quick Groups + UIA Invoke/Expand/ListItem/aria_disabled；19 native windows + real second-process + DPI/IME；**用户 D49：原生对话框 full-bleed、content-fit fixed-size（禁 min/max/resize）、模态禁主窗 vs Find/SessionsManager/QuickCommands 无模式、text context menus、motion 160/140ms/reduce motion、简洁文案**；Quick Groups/本地终端/Sessions rename；Host -43 flush fix + Saved-row auth；theme/font full persistence；IME dead-key vendor patch/AltGr/paste/text_edit all single-line；terminal triple-click/middle-right policy/scrollbar/smooth/URL；CI test+fixture jobs/repo fixture/xtask fixture/debug removal; GPUI 15:24:24 `714FD3A5…`、Host 14:13:05 `981F027B…`；GPUI 881/0/1、Host full 594/0/0、xtask test/ci 1978/0/2；xtask check/fixture PASS | 边界：Tunnels in-process/socks noauth/manual；SFTP non-interruptible/tree parked-cancel/tree pause not live；unknown/raw/inline validation/11 Slint @tr；NVDA/部分 UIA; mixed-DPI; theme color OK final live; multiline PrivateKeys paste/Japanese IME; OSC8/single-pane scrollbar; hosted CI/MSVC/Linux/macOS/xtask test --live/installers; Stage E dist zip rebuilt + verify PASS; A–D matrices not all rerun |
| 真缺口 / 边界（Stage C 后） | 历史已交付项持续累积 | 未明确 | 已迁：Session Editor v1.1/Stage A Icon Browse、Folder Editor、Settings 七分区 + 原生独立工具窗 + Security 主密码全生命周期 + Appearance 字体/字号/Reduce motion/语言、Auth 四场景 + Forgot→Reset + Remember + 实机保存多轮、Known Hosts/Proxies/Terminal Styles/Private Keys/Logging 全部 Tools 管理器、Find、真实 SFTP/Transfers（远端操作、冲突、Chmod、in-flight 8MiB pause/resume/cancel/批量）、Sync Input、Sessions Manager/Connect All、Quick Commands、Split/多窗/迁窗/窗口关闭确认、D40 用户修正、tooltip/Alt/Ctrl+Tab/AccessKit、根 workspace/xtask/dist + GPUI 默认 primary/Slint fallback（Stage C 终审 PASS-with-notes / 已签收）；仍缺/边界：除 Settings 外其余独立 OS 工具窗、其它应用内/OS 拖放、Tunnels 真实转发、Host 全面动态本地化、完整 Tab 遍历/aria-disabled、真实 IME/DPI/非 Windows、>2 叶副快照共用、split 逐叶 banner、Auth live kbdint prompt/key-path Browse、传输 chunk 边界等（详见 status §3–§4） | 后续批次 |

## 5. 本轮已做的历史修正

1. 更正 `docs/product/yshell-current-status.md` D40（6 槽位工具条 + SFTP dock，非“移除工具条”）。
2. 主壳加入左右 Tool Stripe（36pt；5 个真实面板按钮）与 Bottom dock 渲染；移除 tab-bar 的 Sessions/Docks/Focus 重复开关（Focus 仍在 View 菜单）。
3. 增加菜单快捷键（Ctrl+O/S/,/B、F5、F11）与 ↑/↓/Enter 菜单键盘导航、hint footer；菜单项显示已接线的快捷键。
4. Settings v1（**7 分区**）与 Auth（password/host-key/master unlock）实现；详见 `main-shell.md` 与 `crates/yshell-gpui/README.md`。
5. 新文档与 `docs-old/` 的权威关系不变；`docs-old/prototypes` 只作历史证据。

## 6. 仍待确认/下一步

- **视觉方向**：用户早先明确“放弃旧 UI（包括 WinUI3 设计），直接用 GPUI 官方效果”；本文按此执行。若用户最新意思是“回到提交历史的 WinUI/Fluent 设计”，请明确，我们将重写 D43 并恢复 WinUI 视觉/标题栏/工具窗；在此之前不擅自回退。
- Stage D **产品终审 PASS-with-notes（task-64，`report-stage-d.md`，无产品 BUG；首轮整包 FAIL 仅文档字符损坏（已修复）；docs-only 终审 PASS-with-notes / 已签收（task-66，report-stage-d-final.md））**：11 个独立原生 D47 工具窗、Ctrl+Q modal guard、live kbdint bridge（Host-only 2 轮+cancel、GPUI fast typed rounds connected、slow 43.6s gap connected）、Auth key-path Browse 真 picker→selected path→key-only connected+Cancel keeps path、en-US 动态清理+107 status kinds、F6/F10/Alt-tap roving 环与 UIA aria_disabled、主题 auto-scroll/ChooseColorW/自定义+Backup 字体 Browse、Sessions parity、Host full-lib 574/0/0 GREEN、xtask check/test PASS；17 张 Stage D 截图已选入 docs（总 132）。仍余 P0/P1：Tunnels 真实转发 provision；OS Explorer 拖放；真实 IME/AltGr/混合 DPI；MSVC/Linux/macOS CI；真实二启进程级 E2E；Host 全面动态本地化；Theme Save/reopen+Backup Browse 部分 E2E；docs-only 终审 PASS-with-notes / 已签收（task-66）。
- **Stage A / Stage B 已完成并经唯一验收者 verifier-11 终审 PASS-with-notes / 已签收**（Stage A task-45；Stage B task-55，BUG-B4-1 修复后两次冷重启实测）；Stage C / Phase 18 终审 PASS-with-notes / 已签收（verifier-11，report-stage-c.md）（根 workspace/xtask/dist/安装器 + GPUI primary/Slint fallback，D48）。Stage E 后真缺口/边界见 status §3：Tunnels in-process/SOCKS no-auth/manual；SFTP 不可中断阶段/tree 未 live 组合；unknown/raw/部分 inline 英文/11 Slint @tr；NVDA/部分 UIA/mixed-DPI；multiline PrivateKeys paste/Japanese IME；OSC8/单 pane 滚动条；hosted CI/MSVC/Linux/macOS/安装器/Stage E dist 已重建 + verify PASS。
- 后续（Stage D 产品终审后）：Tunnels Host 真实转发 provision、OS 拖放、仍 in-shell 的简单 prompts/QC/About/SFTP 局部 prompts、完整 Host 动态本地化、UIA/NVDA 与更完整键盘遍历（含 panel rows/dialog interiors）、真实 IME/AltGr/混合 DPI、真实二启进程级、MSVC/Linux/macOS 构建；按阶段/用户决策另行排期。不半成品启用。
- 已完成：Phase 4–11 的全部功能（Settings 七分区+MCP 文本输入、Auth 四场景、Session Editor 高级六分区、Find/Logging、Tab rename、D40 六槽位/持久化、SFTP/Transfers 面板、标签条归位）。
