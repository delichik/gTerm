# gTerm 文档地图

> 仓库：`D:\NewSpace\yshell` · 分支：`spike/gpui-poc` · 更新：2026-12-27（**当前：2026-12-27 新连接能力工作面 D60–D67 代码已落地（encoding/transport/Host/GPUI/SSH 算法/文档等）；编译与静态门禁已通过（2026-12-27），自动测试通过（2503 passed / 0 failed / 2 ignored），未实机/未验收**；历史 Stage F final identity-3 PASS-with-notes（见 `tmp/stage-f/verifier/REPORT.md`）；D50：当前版本 GPUI-only，Slint 源码暂留磁盘但已移出编译/发布/启动链；D50 后尚未重建新 final/dist、未复验；Stage E / Phase 20 终审 PASS-with-notes / 已签收（唯一验收者 verifier-11，task-91，report-stage-e.md）；Stage D / Phase 19 产品终审 PASS-with-notes / 已签收（task-64/66/67）；Stage A/B/C 已签收）
> 状态：**当前版本只发布/启动 GPUI `gterm-ui-gpui`**（D50；发布 4 个 exe：`gterm` + `gterm-ui-gpui` + `gterm-session-worker` + `gterm-mcp-daemon`）。Slint `gterm-ui` 的源码/UI 文件暂留磁盘作参考，但已从 `yshell-app` 的依赖、build script、模块树和 `[[bin]]` 移除，**不编译、不发布、不回退**（无 feature 开关；全量删除源码可后续）。GPUI 缺失/启动失败/附着前退出 → 明确启动失败，不启动 Slint。Stage E / Phase 20 + Stage F 历史签收见 status §2；D50 改动尚未重建新 final/dist，发布前需重建并复验；所有改动尚未 commit。
> **2026-12-26 工作树（仅编译，未运行测试/未实机）**：dock2 / appearance2 / editor2 见 [`product/yshell-current-status.md`](product/yshell-current-status.md) §2.11、[`design/main-shell.md`](design/main-shell.md) §20、[`design/gpui-design-language.md`](design/gpui-design-language.md) §15；SFTP 面板（sftp3）定稿补记见 main-shell §20.13。**2026-12-26 晚**：mcp-ui（MCP 授权/接管 UI、动态 Host config snippet）与 tray-host（Windows 托盘/常驻）见 status §2.12、main-shell §21、gpui-design-language §16、[`architecture/overview.md`](architecture/overview.md) 文末 2026-12-26 晚增补。
> **2026-12-27 实测修复（仅编译，未运行测试/未实机）**：folder-inherit（Folder Editor 页级 Custom 标记）、manager-return（Sessions Manager 新建文件夹返回定位）、PANE 整槽拖放命中、Settings Appearance 内嵌预览、SFTP 未就绪单句文案、terminal-preserve（断线未关闭标签保留终端屏幕）、DPI 96/100% 实测备注（暂不动尺寸）见 [`product/yshell-current-status.md`](product/yshell-current-status.md) §2.13、[`design/main-shell.md`](design/main-shell.md) §22、[`design/gpui-design-language.md`](design/gpui-design-language.md) §17、[`architecture/overview.md`](architecture/overview.md) 文末 2026-12-27 增补。
> **2026-12-27 会话树（按要求未编译、未测试、未实机）**：Sessions dock 与 Sessions Manager 统一 8px/级紧凑缩进、1px 连续祖先引导线、Manager 折叠箭头改 SVG；见 [`product/yshell-current-status.md`](product/yshell-current-status.md) §2.14、[`design/main-shell.md`](design/main-shell.md) §23、[`design/gpui-design-language.md`](design/gpui-design-language.md) §18。
> **2026-12-27 追加（仅编译，未运行测试/未实机）**：分屏/调宽手柄命中带加宽与示意线弱化、GPUI 中文本地化补漏、状态栏终端数据流动 ↑/↓ 指示器（dataflow）见 [`product/yshell-current-status.md`](product/yshell-current-status.md) §2.13/§2.15、[`design/main-shell.md`](design/main-shell.md) §22.9–§22.11、[`design/gpui-design-language.md`](design/gpui-design-language.md) §17、[`architecture/overview.md`](architecture/overview.md) 文末 2026-12-27 增补。
> **2026-12-27 内置会话图标（按要求未编译、未测试、未实机）**：新增 15 个 `session-*` SVG（共 16 个内置选项）、Session Editor 8×2 图标网格 + 独立 Custom image 入口，Sessions dock / Sessions Manager / 标签条 / 分屏叶标签实际显示 Host `icon_name`；见 [`product/yshell-current-status.md`](product/yshell-current-status.md) §2.16、[`design/main-shell.md`](design/main-shell.md) §24、[`design/gpui-design-language.md`](design/gpui-design-language.md) §19。
> **2026-12-27 新连接能力工作面（D60–D67；代码已落地；编译与静态门禁已通过（2026-12-27），自动测试通过（2503 passed / 0 failed / 2 ignored），未实机/未验收）**：不内置 PowerShell/平台默认本地 shell、快速连接层与连接工具栏（菜单栏正下方、横跨整窗、位于左右 Dock 之上）、Host 目标复用与回退/重连、旧输出不清空（不冻历史段）、统一编码/Telnet/串口、保存会话类型扩展、SSH 算法允许列表、移除 Connect All。见 [`product/yshell-current-status.md`](product/yshell-current-status.md) §2.17、[`design/main-shell.md`](design/main-shell.md) §25、[`design/gpui-design-language.md`](design/gpui-design-language.md) §20、[`architecture/overview.md`](architecture/overview.md) 文末增补、[`migration/gpui-migration-plan.md`](migration/gpui-migration-plan.md) §8。文档已按 lead 最终口径校正 SFTP 工具栏、SSH 专属编辑器分区、会话树图标优先级、覆盖卡片与串口高级区；当前代码已落地，编译与静态门禁已通过（2026-12-27），自动测试通过（2503 passed / 0 failed / 2 ignored），未实机/未验收。SSH 算法目录实际 55 项（KEX 12/HostKey 14/Cipher 15/MAC 11/Compression 3，legacy 24；DSA 不在目录，rijndael 别名在）；串口 parity 支持 None/Odd/Even；SFTP 重连成功显示新连接终端（不再进入 SFTP 视图）；New Tab 本地 shell 数据流已接入（连接层隐藏时）。工具栏位置已统一为菜单栏正下方、横跨整窗、位于左右 Dock 之上；Session Editor 按协议分组（共用区 + 明确协议连接参数区 + SSH-only 分节）、字符集内层独立滚动、选中/聚焦高亮不占布局；最后标签关闭经 `window_close_requested` 投影走正常关窗（仅 Close All 重开本地 shell；MCP close_tab 保持原行为）；连接过程 `Connecting to ...` / `Connection established.`（含 Ctrl+Alt+] 提示）本地提示与 Ctrl+Alt+] 等价断开并回退本地 shell 已落地。

**Stage E / Phase 20 冻结快照（verifier-11 task-91 终审 PASS-with-notes / 已签收；report-stage-e.md；BUG-E1 修复后定向复验 PASS）**：GPUI `2026-12-22 15:24:24 / 640,622,024 B / 714FD3A572DB2196548434D98B33371F421B7D55F56BD378476B0DF0272E3486`；Host `14:13:05 / 1,216,325,754 / 981F027B8DF232C6EBBC7D62F5330DAE186E9A65D0585A943E8F0A91DB8AF68C`；Slint fallback `1,216,097,747 / 0B59033585DF1BA104009F4217AEBAE81A14CE5D4DF610E4A2F86C1C6278A259`；worker `1,216,096,853 / 1CE5236FD63C5B1ACD0AFBD33F73CCAC6C25875CDDB607902A3687F211CEB416`；mcp `1,216,101,933 / 58ADC2580FDEC58E8E17B599802CD394AB859A3E24C8AF595329D02F123F674D`（快照 `tmp\verifier-11\stage-e\bin\`（验收后大二进制副本已清理））；GPUI **881/0/1**、Host full **594/0/0**、wire **42+5**、gpui-host 15、xtask 30、`cargo xtask test/ci` **1978/0/2**、`xtask check`/`fixture --selftest` PASS、fmt clean；Stage E dist portable zip 已重建 + verify PASS。**Stage E portable dist rebuilt + verify PASS**：`gterm-0.0.0-dev.c3cc6a8-windows-x86_64-portable.zip` 35,705,006 B / `BB0378702A34C8C32FBFFC7FA4BB8573EF2456840CCCFB290D2C20AB5250FD1A` / 45 entries / `verify-portable.ps1` PASS（旧 Stage C 515D376B… 被替换）。**task-91 首轮 FAIL 仅 BUG-E1**（SessionEditor nested discard scrim+card），修复后新 GPUI 15:24:24 `714FD3A5…`，定向复验 PASS（BUG-E1 CLOSED）；Stage E 新选入 docs **20** 张（总 **152**；明细 `crates/yshell-gpui/README.md` §20.4）。

**Stage D / Phase 19 历史快照（已签收 task-64/66/67，保留）**：GPUI `12:40:57 / 619,617,963 B / C8A22A4E…`；Host `12:42:04 / 1,214,732,732 B / 63B11142…`；mcp `12:42:04 / 1,214,514,949 / D8646F69…`；Slint fallback `12:09:53 / 1,214,504,267 / FFF2A66C…`；测试 GPUI 774/0/1、wire 45、gpui-host 15、Host full 574/0/0；docs 132 图。

**Stage E / Phase 20（已签收）权威入口**：范围/真缺口/边界/决策 D49 见 [`product/yshell-current-status.md`](product/yshell-current-status.md) §2.5/§3/§4/§6；原生对话框与 D49 UX 规范见 [`design/gpui-design-language.md`](design/gpui-design-language.md) 与 [`design/main-shell.md`](design/main-shell.md) §16.25；实现/验收日志/证据路径见 [`../crates/yshell-gpui/README.md`](../crates/yshell-gpui/README.md) §20；迁移 Phase 20 行/边界见 [`migration/gpui-migration-plan.md`](migration/gpui-migration-plan.md)。工作规则：SDK 只在 `D:\SDK`、项目临时文件放项目根 `tmp/` 并及时清理、UI 说明说人话且简洁（[`../AGENTS.md`](../AGENTS.md)）。

## 这次文档重置

2026-12-19 用户明确要求：**旧 `docs/` 整体移动为 `docs-old/` 归档，按 GPUI 迁移重写新文档，不再使用旧视觉原型文档。**

- `docs-old/` 只读保留历史（旧 `prototypes/` 的 WinUI3 / Fluent 原型、旧 status、旧交互契约、旧 Slint 规则等）。
- 本目录 `docs/` 是新的、针对当前 GPUI 迁移重写的文档；**不要从 `docs-old/` 复制旧内容回来当现状**。
- `docs-old/prototypes/**` 的 WinUI3 / Fluent 视觉与交互原型**不再作为新 UI 的设计依据**；仅在追溯历史时查阅。
- 旧文档的归档声明见 [`docs-old/ARCHIVED.md`](../docs-old/ARCHIVED.md)。

## 文档地图

| 文档 | 用途 | 什么时候读 |
|---|---|---|
| [`product/yshell-current-status.md`](product/yshell-current-status.md) | **产品范围与状态真相源**：定位、GPUI 历史已签收范围、真缺口、已知问题、决策 D1–D67 | 任何任务开始前 |
| [`product/release-and-ci.md`](product/release-and-ci.md) | 当前 CI / Release / Dev build 事实（GPUI-only；Slint 已移出编译/发布/启动；根 workspace/xtask/dist） | 改发布、打包、CI 或判断发布物时 |
| [`design/gpui-design-language.md`](design/gpui-design-language.md) | **GPUI v2 视觉/交互唯一设计依据**：tokens、层级、字体、间距、圆角、图标、菜单/modal/chips、禁用规则 | 任何 GPUI UI 设计 / 视觉 / 交互改动前 |
| [`design/main-shell.md`](design/main-shell.md) | **GPUI 主壳结构与交互规范**：主壳/菜单/标签/Dock/Settings/多窗/分屏/管理器与 Phase 记录、验收清单 | 改主壳布局 / 交互 / 文案 / 验收时 |
| [`design/shortcuts.md`](design/shortcuts.md) | **快捷键系统唯一设计依据**：命令/键位模型、上下文优先级、Xshell 8 默认键位、清除与改键、快捷键工具窗 | 改快捷键、键位、菜单快捷键显示或快捷键工具窗时 |
| [`design/design-history.md`](design/design-history.md) | **设计史核对**：git 历史里的 WinUI/Fluent 最后视觉线及用户本轮 D41/D43 决定；D40 六槽位工具条/五面板/独立工具窗/中文等历史 IA 哪些必须继承 | 讨论“现在应该是什么设计” / 与历史对齐时 |
| [`architecture/overview.md`](architecture/overview.md) | 当前实际架构：Host / SessionWorker / MCP daemon / Shell、IPC、GPUI 数据流、重连、shutdown | 改接线、协议、生命周期、排查问题前 |
| [`migration/gpui-migration-plan.md`](migration/gpui-migration-plan.md) | 迁移阶段、功能对齐矩阵、验收方式、未验证项与风险 | 排期、认领任务、判断“做没做/怎么验”时 |
| [`agents/README.md`](agents/README.md) | Agent 专项规则索引 | 动手前 |
| [`agents/frontend.md`](agents/frontend.md) | GPUI 前端改动规则（真实 E2E、截图、Host 权威、不伪造状态） | 改 `crates/yshell-gpui/**` 时 |
| [`agents/backend.md`](agents/backend.md) | 后端 / Host / 协议 / 测试规则 | 改 `crates/**`、`xtask/**`、协议时 |
| [`agents/design.md`](agents/design.md) | 设计文档流程（替代旧 `prototypes.md`） | 任何 UI 设计 / 新页面 / 改布局交互时 |
| [`agents/build-artifacts.md`](agents/build-artifacts.md) | 构建目录、GPUI 实际构建命令、产物与清理规则 | 构建 / 测试 / 打包前 |
| [`docs-old/ARCHIVED.md`](../docs-old/ARCHIVED.md) | 历史归档声明 | 只在需要查旧决策时 |

## 权威顺序（冲突时从高到低）

1. **用户最新决策 / 需求**（当前对话与任务指令）。
2. **产品范围与状态**：[`docs/product/yshell-current-status.md`](product/yshell-current-status.md)。
   回答“有没有、本版做不做、是不是真缺口、Slint 还是 GPUI、哪些是已知问题”。
3. **GPUI 设计**：[`docs/design/gpui-design-language.md`](design/gpui-design-language.md)（**GPUI v2 视觉/交互唯一设计依据**）
   + [`docs/design/main-shell.md`](design/main-shell.md)（主壳结构与交互规范）。
   回答“长什么样、怎么交互、启用还是禁用、为什么”。
4. **实现与测试**：`crates/yshell-gpui*/**`、`crates/yshell-app/**`、`crates/yshell-terminal/**` 等源码与测试。
   实现是“现在实际怎样”的证据，但不能反过来推翻 2/3；不一致时按 2/3 修正实现或登记差距。
   Slint 实现（`ui/**`、`crates/yshell-app` 中暂留的 Slint 源文件）已移出编译/发布/启动链（D50），只作**行为/历史**参考；其 WinUI3/Fluent 视觉不是 GPUI 的设计依据。
5. **`docs-old/**`**：只读历史。与以上任何一项冲突时**一律忽略**；不得作为新 UI 设计、范围或验收依据。

补充规则：

- 范围冲突：**status 优先**；设计冲突：**`design/gpui-design-language.md` + `design/main-shell.md` 优先**。
- `architecture/overview.md` 与 `migration/gpui-migration-plan.md` 是事实/计划说明；与 status 的范围结论冲突时以 status 为准，并回改说明文档。
- `docs-old/prototypes/**`（WinUI3/Fluent 原型）**不再使用**；不要按旧原型“补齐”任何 GPUI 视觉或交互。
- 旧 `docs/agents/prototypes.md` 的“UI 设计只改原型”规则已失效，由 [`agents/design.md`](agents/design.md) 取代。
- 不使用 Longbridge `gpui-kit`；GPUI 官方 0.3.0 本身不带控件库/设计系统，v2 是官方示例 + Zed 风格中性色的适配（见设计语言）。

## 按任务找入口

| 我要… | 先读 |
|---|---|
| 知道现在能做什么、不能做什么 | status §1–§4 |
| 加 / 改一个主壳菜单项、右键菜单、状态 chip | `design/main-shell.md` → `design/gpui-design-language.md` → `agents/frontend.md` |
| 改颜色 / 间距 / 字号 / 图标 / modal 样式 | `design/gpui-design-language.md` + `crates/yshell-gpui/src/view/theme.rs`、`ui/icons/seg/` |
| 改 / 清除 / 录制快捷键，或改菜单快捷键显示 | `design/shortcuts.md` |
| 改 Host 接线、重连、shutdown、投影字段 | `architecture/overview.md` → `agents/backend.md` |
| 安排下一批迁移 / 做功能对齐评估 | `migration/gpui-migration-plan.md` |
| 设计新页面 / 连接工具栏 / 编码 / Telnet / 串口 / SSH 算法 | `product/yshell-current-status.md` §2.17 → `design/main-shell.md` §25 → `design/gpui-design-language.md` §20 → `migration/gpui-migration-plan.md` §8 |
| 构建 / 跑测试 / 截图 / 找产物 | `agents/build-artifacts.md`、`agents/frontend.md` |
| 查旧决策 / 旧原型 | `docs-old/`（只读历史，不作权威） |

## 维护约定

- 范围 / 状态 / 新决策 → 更新 `docs/product/yshell-current-status.md`（决策递增 Dn；不要复活旧需求长文）。
- 视觉 / 交互规范 → 先改 `docs/design/*`，再改代码；tokens 的实际值以 `crates/yshell-gpui/src/view/theme.rs` 为准，文档与代码不一致时同步收口。
- 架构 / 协议 / 生命周期变化 → 更新 `docs/architecture/overview.md`。
- 迁移进度 / 验收证据 / 未验证项 → 更新 `docs/migration/gpui-migration-plan.md`；不把“已接线”写成“已验收”，不把测试夹具写成发布能力。
- 不修改 `docs-old/`（归档只读）；不在新文档中引用不存在的文件；不把旧愿景当现状。
- 临时问题跟踪 `problems.md` 仅本机使用，不提交。
