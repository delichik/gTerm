# GPUI 迁移路线与功能对齐矩阵

> 更新：2026-12-27（`spike/gpui-poc`，未 commit；**2026-12-27 新连接能力工作面 D60–D67 代码已落地；编译与静态门禁已通过（2026-12-27），测试暂未运行（按用户要求），未实机/未验收**；**Stage F final identity-3 PASS-with-notes；D50：当前版本 GPUI-only，Slint 源码暂留磁盘但已移出编译/发布/启动链（无 feature 开关）；D50 后尚未重建新 final/dist、未 verifier 复验**；Stage E / Phase 20 终审 PASS-with-notes / 已签收（唯一验收者 verifier-11，task-91，report-stage-e.md；BUG-E1 修复后定向复验 PASS，无剩余产品 BUG）；Stage D/C/B/A 已签收）
> 范围真相源：[`../product/yshell-current-status.md`](../product/yshell-current-status.md)；设计：[`../design/gpui-design-language.md`](../design/gpui-design-language.md) + [`../design/main-shell.md`](../design/main-shell.md)；架构：[`../architecture/overview.md`](../architecture/overview.md)  
> 原则（D41/D50）：复用 Host、IPC、SSH/SFTP 后端、终端解析/CPU 渲染；UI 按 GPUI 0.3.0 范式重建；协议不改。当前版本只发布/启动 GPUI `gterm-ui-gpui`；Slint `gterm-ui` 已移出编译/发布/启动链（源码暂留磁盘，无回退、无 feature 开关）。**本文件不把“已接线”写成“已验收”。**
> **2026-12-27 新连接能力工作面（D60–D67；代码已落地；编译与静态门禁已通过（2026-12-27），测试暂未运行（按用户要求），未实机/未验收）**：D60–D67 见 [`../product/yshell-current-status.md`](../product/yshell-current-status.md) §2.17；设计见 [`../design/main-shell.md`](../design/main-shell.md) §25、[`../design/gpui-design-language.md`](../design/gpui-design-language.md) §20；**编译与静态门禁已通过（2026-12-27），测试暂未运行（按用户要求），未实机/未验收，不把历史 Stage F/Stage E 签收作为本轮证据；本轮验收清单见 §8**。

---

## 1. 阶段与当前状态

| 阶段 | 内容 | 状态 / 证据 |
|---|---|---|
| **2026-12-27 新连接能力工作面** | 平台默认本地 shell（不内置 PowerShell）、快速连接层与连接工具栏、Host 连接目标路由、断开回退/重连、旧输出缓冲不清空、统一编码、Telnet、串口、保存会话类型扩展、SSH 算法允许列表、移除 Connect All | **代码已落地；编译与静态门禁已通过（2026-12-27），测试暂未运行（按用户要求），未实机/未验收，未重建发布物**（D60–D67；验收清单见 §8） |
| Phase 0 | 静态帧 PoC（`spikes/gpui-poc`） | 已完成（历史）；仅历史，不参与产品构建 |
| Phase 1–2 | GPUI Shell MVP + Host IPC 客户端/worker 加固（重连、attachment identity、有界 shutdown 等） | 已完成；`yshell-gpui-host` 15 tests（含 `reattach_race`）、真实 Host 重启/关闭实测 |
| Phase 3a–3b | 主壳 v2 第一批 + 后续批次（菜单/右键、Sessions、快捷键、D40 早期接入等） | 已完成；verifier-3 两轮；之后 Phase 4–17 继续扩展 |
| Phase 4–10 | Auth 基础、Settings、Saved Sessions、Find/Logging、i18n 静态 UI、Tab rename + D40 六槽位菜单/持久化 | 已完成并验收（verifier-4/5/7/8/9 等）；详细摘要见 `crates/yshell-gpui/README.md` |
| Phase 11–15 | 标签条归位、Settings 七分区 + MCP/主密码生命周期、Session Editor 高级分区、Folder Editor、Known Hosts/Proxies/Terminal Styles/Private Keys、真实 SFTP/Transfers、主题/字体入口 | 已交付；各阶段 verifier-10/11 PASS-with-notes；BUG-12/14/15 修复并定向复验；Phase 15 的 C/D/E 在 Stage A 构建统一验证 |
| **Phase 16 / Stage A** | SFTP 远端操作、Sync Input、Sessions Manager/Connect All、Quick Commands、Auth Remember/实机多轮、Icon Browse、真实 in-flight 传输（8MiB/pause/resume/cancel/bulk）、RSA 4096 真 OS keychain 长 secret | **已完成（首轮 FAIL → 修复 → 终审 PASS-with-notes / 已签收，task-45，`report-stage-a-final.md`）**；首轮 BUG-A1/A2/A3/D1 全部修复定向复验；非阻断 note N1 见 status §2.1 |
| **Phase 17 / Stage B** | 真实分屏、原生多窗口、独立原生 Settings 工具窗、窗口关闭/退出确认、D40 用户修正（仅 28×28 显隐按钮可拖 + 同尺寸蓝框）、字体/字号/zoom、Reduce motion、zh-CN/en-US + 48 status、native tooltip/Alt/Ctrl+Tab/AccessKit | **首轮 FAIL（仅 BUG-B4-1）→ Host 修复 → 终审 PASS-with-notes / 已签收（task-55，`report-stage-b-final.md`）**；BUG-B4-1 两次冷重启实测关闭；109 张 docs 截图（+18） |
| **Phase 18 / Stage C** | **发布接入与最终总验收**：根 workspace 16 members（+3 GPUI crates）、根 `[patch.crates-io]`、统一 `Cargo.lock`/ICU 2.2 共存、`xtask` 覆盖、`cargo xtask dist`/portable/安装器加入 GPUI、`gterm` 默认 GPUI primary + Slint fallback、测试/文档/截图最终一致性 | **verifier-11 终审 PASS-with-notes / SIGNED OFF（`%TEMP%\verifier-11\report-stage-c.md`；54 shots/106 out/45 logs；BUG-C1 About 文案已修并关闭；无未关闭产品 BUG）** |

### Stage C 关键实现事实（已验收）

- `Cargo.toml`：members/default-members + `yshell-gpui` / `yshell-gpui-host` / `yshell-gpui-wire`；三个嵌套 `[workspace]` 删除；根 `[patch.crates-io]` 指向 `crates/yshell-gpui/vendor/gpui` 与 `vendor/gpui-macros`；`Cargo.lock` 重新生成并包含 gpui 0.3.0 path packages。vendor `gpui/Cargo.toml` 的 `icu_segmenter` 要求放宽为 2.2.0（与 Slint 的 ICU 2.2 依赖图共存；所用 LineSegmenter API 不变）。
- `host::ensure` / `host::service`：候选顺序 **GPUI primary → Slint fallback**；两者用 `--config-dir <dir> --attach`；GPUI 缺失跳过、spawn 失败立即下一候选、附着前退出触发 fallback；所有候选失败才 startup failure；已附着退出仍关 Host；`--host` headless；in-process 调试路径 Slint。`host::ensure` 5 个新单测。
- `xtask/src/dist.rs` / `installers.rs` / packaging：`ROLE_BINARY_NAMES` 4 + gterm = **5 exe**；dist 构建 `-p yshell-app -p yshell-gpui`；`--version` smoke 跳过唯一无 metadata CLI 的 `gterm-ui-gpui`；Windows WXS/Linux spec/deb/macOS staging/PORTABLE.txt 同步；xtask 25 tests。
- GPUI lint：`unsafe_code=deny` + 2 处局部 documented FFI allow；`dead_code=allow` + 21 个命名 clippy 风格 allow（无 `allow(warnings)`）；wire/host 小修；GPUI/wire/host `clippy -D warnings` 通过；行为测试基线 730/0/1。
- 当前冻结 debug：GPUI **01:37:47 / 614,157,221 B / `6F7098D0…`**，Host **00:50:33 / 1,212,858,952 B / `8BC91C6C…`**，mcp **00:50:33 / `718D0D24…`**；Slint 回退不变 21:38:42 / `76BE4A0A…`，worker 不变 `F0050C75…`。`%TEMP%\verifier-11\stage-c\bin\` 是官方文件名快照。

---

| **Phase 19 / Stage D** | **发布后剩余缺口整包**：11 个独立原生 D47 工具窗（Settings/Logging/Find/Sessions Manager/Known Hosts/Proxies/Terminal Styles/Private Keys/Session Editor/Folder Editor/Auth）；窗口关闭不再询问 checkbox+Host 持久、Ctrl+Q 仅 modal/tool window 拦截；live 多轮 keyboard-interactive Auth bridge（Host-only live 2轮+cancel PASS；GPUI typed rounds 被接受但旧 30s timeout→修复已入 build 已由 task-64 实测 PASS）+ Auth key-path Browse 真 picker→selected path→key-only connected+Cancel keeps path（task-64 PASS）；en-US 动态清理 transfers/find/logging/SFTP/Host Keys/Private Keys/Proxies + status templates 48→107；F6/Shift+F6 roving 环、F10/纯 Alt tap、tooltip 尾部、vendor GPUI aria_disabled→真 UIA IsEnabled=false；Theme Manager auto-scroll、role/ANSI 原生 ChooseColorW、主+Backup 字体 `.ttf/.otf` Browse/Clear；Sessions Manager Edit/Duplicate/Delete/Open SFTP parity、Quick Commands Duplicate/Copy/View toggle、Tunnels 真转发未 provision 边界；Host full-lib **574/0 GREEN**（10 stale test-only） | **产品终审 PASS-with-notes（task-64，`report-stage-d.md`，无产品 BUG）；首轮整包 FAIL 仅文档字符损坏（已修复）；docs-only 终审 PASS-with-notes / 已签收（task-66，`report-stage-d-final.md`）** | GPUI **12:40:57 / 619,617,963 B / sha `C8A22A4EB89DC44E8A53571F12F71EE6FBAD51FA91A2ED248495C4D8093D0519`**；Host **12:42:04 / 1,214,732,732 B / sha `63B111427BBE5B502590585FC1D6E68EC98DD8E716D72FBD535CAA8E7D03E090`**；mcp **12:42:04 / 1,214,514,949 / `D8646F69…`**；Slint fallback **12:09:53 / 1,214,504,267 / `FFF2A66C…`**；快照 `%TEMP%\verifier-11\stage-d\bin\`。GPUI **774/0/1**；wire 45；gpui-host 15；Host full 574/0/0；`cargo xtask check` 与 `xtask test` PASS。**边界**：仍 in-shell Quick Connect/About/简单 prompts/close-tabs 确认/window+quit 确认/Quick Commands add-edit-delete/SFTP 局部 prompts/docks；S2 慢间隔 timeout/Browse 已由 task-64 实测 PASS；Tunnels 真实转发未 provision、groups 扁平；theme custom font save/backup 部分 E2E；a11y 环范围、aria_disabled 仅 popup rows、live en-US only；mixed-DPI/独立进程二启未实机；`cargo xtask check`/`xtask test` PASS（lead 补 Slint 14 个缺失 status 分支+15 个 AI-glow Theme token）；CI 无 test job；Stage C dist zip 未随 Stage D 重打包。 |


| **Phase 20 / Stage E** | **所有剩余缺口全量整包 + 用户 UXD49 返工**：Tunnels 真 -L/-R/-D（SessionWorker/SSH forwarders/真实流量）；SFTP 16KiB/park/覆盖/RemoteMove-Delete/Tree/late race；i18n 424+13/Hardcode；a11y F6 split/status/dock/Quick Groups/UIA Invoke-Expand/ListItem/aria_disabled/tooltip；19 native D47 windows + full-bleed/fixed-size modal-owner block（Find/SessionsManager/QuickCommands modeless）+ real second-process + DPI+IME+context menus+text_edit all single-line+material clean；motion 160/140ms/reduce；Quick Groups 完整/本地终端/Inline rename；Host -43 flush + Saved-row auth；Theme/Font full persistence；input dead-key vendor patch + MSIE/AltGr/paste; terminal triple-click/middle/right/scrollbar/smooth/URL; CI test+fixture jobs/repo fixture/xtask fixture/debug path removed | **终审 PASS-with-notes / 已签收（唯一验收者 verifier-11，task-91，tmp\\verifier-11\\report-stage-e.md；BUG-E1 修复后定向复验 PASS，无剩余产品 BUG）** | GPUI **15:24:24 / 640,622,024 B / `714FD3A572DB2196548434D98B33371F421B7D55F56BD378476B0DF0272E3486`**；Host **14:13:05 / 1,216,325,754 / `981F027B…AF68C`**；fallback **1,216,097,747 / `0B590335…A259`**；worker **1,216,096,853 / `1CE5236F…B416`**；mcp **1,216,101,933 / `58ADC258…674D`**；快照 `tmp\\verifier-11\\stage-e\\bin\\`。GPUI **881/0/1**；Host full **594/0/0**；wire **42+5**；gpui-host15；xtask30；**xtask test/ci 1978/0/2**；xtask check/fixture PASS；fmt clean。**BUG-E1 修复（定向复验 PASS（BUG-E1 CLOSED））**：SessionEditor internal discard/login-step/tunnel 改为 native window 内 full-bleed pages（无 scrim/card/inner title/×；in-shell fallback 保留）；**边界**：Tunnels in-process/noauth/manual; SFTP finalize/untested combos; unknown/raw/11 Slint @tr; NVDA/部分 UIA/only representative; mixed-DPI; theme color OK final live; multiline PrivateKeys; OSC8; hosted CI/MSVC/Linux/macOS/xtask test --live/installers; **Stage E dist rebuilt + verify PASS**; Stage A–D matrices not all rerun. |
| **Stage F / Stage E 余项（除发布/明确不做外，2026-12-24）** | Tunnels RFC1929/CONNECT/BIND/UDP 0x07/auto-start+resume/in-process(SFTP-only)/remote-refused/GPUI 鼠标；SFTP connect 可中断+检查点+原子树 swap/回滚+orphan sweep+元数据+move/delete 条目进度+35 live；终端 OSC8/悬停/键盘/中文、wrapped 三击、每叶滚动条、逐叶 banner、splitter ghost/Esc、动态 Move；Q7 >2 叶独立快照 3 叶 live；IME inline preedit+真实 MS Pinyin(Auth/QC/Logging/terminal)+日文探针；Private Keys 多行 caret/selection/menu/错误块；i18n 1581 Slint+raw+New Tab+长文案 8；a11y Find/Logging/SessionsManager Tab 环+Sessions expand+UIA/Theme live；**Q9 SFTP 叶真正内嵌真实 SFTP 工具（identity-2，live 12/12）** | **独立 verifier（task-7，`tmp\\stage-f\\verifier\\REPORT.md`）结论：PASS-with-notes（FINAL identity-3；Q9/A1/L6 已 PASS；剩余 T4/Q13 + 少量边界/未验证；若要求清单每项完整实现则 T4/Q13 属范围 FAIL）**：最终身份（identity-3）GPUI 13:02:28 `DCC5D58B…` / gterm 13:00:31 `AC286664…`；GPUI 943/0/1、Host 607/0、wire 47、gpui-host 15、ssh 80/0/1、config 75/0、sftp 22+19、terminal 129/0；live（identity-3）Settings Tab 12/12、BUG-G-1 5/5、L6 静态 PASS、Q9 12/12、PK 11/11、tunnels、terminal 10/10、Q7 10/10、SFTP 35/35；identity-2 Q9 12/12、A1 Auth/QC 10/10；identity-1 IME 30/30、i18n en/zh 0 残留、Theme/a11y；verify-gaps live 本地终端/Quick Groups/SFTP 对话框/Q8/Q10/Q11/真删等见报告。final 源=identity-3（fmt 后构建） | **仍未完成/边界**：A1 已 PASS（含 Settings 7 sections identity-3）；L6 23→3；剩余 T4（UDP 仅 0x07/BIND 单测）/Q13（Slint 不对等）+ 少量未验证边界（动效精确计时、Stage A–D 全量 smoke、Q10/Q11 identity-3 未重跑等）；i18n 长说明仅剩 3 条；Slint 回退不对等；Tunnels UDP 真实中继/GPUI SOCKS5 输入框/kbdint 空 secret 二连；SFTP 单阻塞调用/commit 段不可取消、RemoteCopyFile/Tree percent -1；IME 多行 paste/本地 prompts/split overlay/主窗 fallback；PK 多行鼠标拖选/点定位/undo；NVDA/读屏用户确认 N/A；发布/CI/安装器/mixed-DPI 不在本轮 |

## 2. 功能对齐矩阵（Stage C 后）

图例：✅ 已交付（有真实 Host/SSH 或独立验证证据）；🟡 已实现/部分验证或仍有明确边界；⬜ 未迁；➖ 本版不做。

| 领域 | 现状 | 说明 / 边界 |
|---|---|---|
| 默认 Shell / 启动 / IPC | ✅ | D50：`gterm` 只启动 GPUI `gterm-ui-gpui`；GPUI 缺失/启动失败/附着前退出 → 明确失败，无 Slint fallback；Slint 源码暂留但不编译/不发布/不启动；`--host` headless；Host/IPC/协议不改。D50 后尚未重建新 final/复验 |
| 终端快照 / 渲染 / 尺寸 / 鼠标选择 | ✅ | 1:1 逻辑尺寸、RGBA→BGRA、CJK/宽字符/ANSI、OS theme、DPI 变化重绘（DPI≠1 未实机）；拖选/双击/三击/单击、auto-copy |
| 键盘输入 / IME / 粘贴 / 滚轮 | ✅/🟡 | keydown → Host，claims_keydown 防双打；commit-only IME；Ctrl+C/V/Shift+Insert/滚轮语义；真实微软拼音/日文 IME、AltGr 实机未验 |
| 主壳 v2 / 菜单 / 右键 / 快捷键导航 | ✅ | 文件/编辑/会话/视图/工具/帮助；标签/终端/Sessions 右键；↑↓/Enter/Esc+hint+shortcut；Stage B native tooltip、Alt chips、Ctrl+Tab、AccessKit roles |
| Quick Connect / 连接层（D61） | 🟡 代码已落地；编译与静态门禁已通过（2026-12-27）；测试暂未运行（按用户要求）；未实机/未验收 | D61 起改为覆盖本地默认 shell 的连接层；当前 GPUI 是约 620px 覆盖卡片 + 遮罩（不是整页/全屏），legacy 单输入只在 Host fields 为空时兼容；入口统一工具栏“新建连接”，删除 Ctrl+O/File 菜单入口；旧 ✅ 仅描述历史旧单输入卡片，不作为新验收证据；见 §8。 |
| 平台默认本地 shell / 无内置 PowerShell（D60） | 🟡 代码已落地；编译与静态门禁已通过（2026-12-27）；测试暂未运行（按用户要求）；未实机/未验收 | 新页面/新标签/冷启动/新窗口为平台默认本地 shell，标签初始“新标签”；不发布/不打包 PowerShell，移除内置做法；未验证 |
| 连接目标路由 / 断开回退 / 重连（D62–D63） | 🟡 代码已落地；编译与静态门禁已通过（2026-12-27）；测试暂未运行（按用户要求）；未实机/未验收 | 可复用仅未连接/本地 shell/已断开聚焦标签；否则新开标签；异步不回改目标；断开回退本地 shell、保留上一次目标、不自动重连；SFTP 工具栏最终策略见 main-shell §25.3/§25.5；旧输出不主动清空、不冻历史段；未验证 |
| 统一编码 / Telnet / 串口（D64–D65） | 🟡 代码已落地；编译与静态门禁已通过（2026-12-27）；测试暂未运行（按用户要求）；未实机/未验收 | `yshell-encoding` 共用流式编码层；Telnet 明文 TCP/协商/回显；串口 COM/tty/参数/高级区（校验 None/Odd/Even；Mark/Space 不提供，旧配置解析后校验/连接拒绝）；快速连接层端口枚举/刷新、编辑器手动输入；待测试/实机验证 |
| 保存会话类型 / SSH 算法 / 移除 Connect All（D66–D67） | 🟡 代码已落地；编译与静态门禁已通过（2026-12-27）；测试暂未运行（按用户要求）；未实机/未验收 | SSH/Telnet/串口类型与旧 SSH 兼容；会话树图标预设/自定义优先（空/generic terminal 才按类型）；编辑器 SSH 保留认证/登录脚本/代理/隧道四个分节，主机密钥不在编辑器状态、SFTP 不是编辑器分区；SSH 五类有序允许列表（实际目录 55 项：KEX 12/HostKey 14/Cipher 15/MAC 11/Compression 3，legacy 24；`ssh-dss` 不在目录，`rijndael-cbc@lysator.liu.se` 别名在；严格报错）；移除 Connect All 及 Host 方法/入口；未验证 |
| Settings 七分区 / 独立原生工具窗 | ✅ | General/Appearance/Terminal/Security/MCP/Advanced/SFTP；Stage B `gTerm - Settings` 原生独立窗单实例（D47）；MCP 端口/key、主题管理入口；部分输入/草稿边界见 status §3 |
| Auth 四场景 / Remember / 主密码生命周期 / host key | ✅/🟡 | password/host-key/master unlock、auth_prompt（password-only/key-only/keyboard-interactive 已保存多轮真夹具）、Remember 交互、Forgot→Reset、Set/Change/Remove/Reset；**Stage D：live per-round keyboard-interactive bridge（Host-only 2 轮+cancel、GPUI fast typed rounds connected + slow 43.6s gap connected，源码 timeout 修复已实测 PASS）与 AuthPrompt key-path Browse（真 Win32 picker→selected path→key-only connected+Cancel keeps path）task-64 PASS**；仍余真实 IME/平台 paste/AltGr、live cancel-round 仅 Host-only 实测、in-process prompter 单测。 |
| Saved Sessions / Sessions Manager（Connect All 已移除，D66） | ✅/🟡 | 树/搜索/状态行/双击激活/编辑/复制/删除/文件夹管理；Stage A Host 权威 Connect All 与 summary 对账（历史；**D66 移除 Connect All 及 Host 方法/菜单/会话树/Sessions Manager 入口，不做一键批量连接**）；**Stage D Sessions Manager parity：Edit/Duplicate/Delete（本地红确认 Enter/Space 不确认、Esc cancel、pending/timeout/stale cancel）/Open SFTP（selected-session-only；原生工具窗）；task-64 Duplicate/Edit/Delete 实测 PASS**；本表旧“Manager 不重复 Edit/Duplicate/Delete 按钮”已被 Stage D 取代；Auth prompt vs summary 类别 N1 历史 note。 |
| SFTP dock / 远端操作 / 冲突 / 属性 / Chmod | ✅/🟡 | 真实双栏列表/导航/上传下载/冲突跳过/重命名/覆盖/属性/Chmod SETSTAT；Stage A mkdir/rename/delete/remote edit/save/cancel/冲突 cancel；真实远端传输日常边界见 §4 |
| Transfers / in-flight 控制 | ✅/🟡 | 真实队列行/进度/错误/逐行/批量/清除；Stage A 真实 8MiB 上传/下载 pause/resume/cancel/两并发批量，SHA 一致；pause/cancel 只在 64KiB chunk/tree 边界，paused worker 占线程，RemoteMove/Delete 不可 pause |
| 标签 / 关闭确认 / 重命名 | ✅ | 标签+每叶 tab strip、关闭确认模态/红色按钮/不勾选 dont-ask?（tab confirm 的 dont_ask_again 是 view-local）、重命名文本提示框；窗口级确认见下 |
| 分屏 | ✅/🟡 | Stage B 真实上下/左右两叶、每叶 tabs + 主副快照、聚焦输入互不串、splitter ratio 拖拽、Close Current Pane、Move to Pane N；>2 叶共用副快照、sync banner 不逐叶、SFTP 叶仅 notice、splitter Esc 不取消、无 tab drag-to-split |
| 原生多窗口 / 迁窗 / 关闭确认 / 工具窗 | ✅/🟡 | File→New Window、每窗独立投影/tabs、Move to New Window/Main Window、空副窗自动关闭；**Stage D：11 个独立原生 D47 工具窗（Settings/Logging/Find/Sessions Manager/Known Hosts/Proxies/Terminal Styles/Private Keys/Session Editor/Folder Editor/Auth），单实例/原生 X/Esc/主窗无重复 overlay；非末窗关闭确认新增 `不再询问` checkbox→`confirm_close_window([id,true])`→`confirm_close_session=false`（task-64 PASS）；Ctrl+Q 仅 modal/tool window 期间被吞（Settings 内不退出、main 正常退出 PASS）**；末窗退出确认 Host bullets 不变（无 checkbox）；仍余真实二启独立进程（worker tests 16/16）、mixed DPI/多屏未实机。 |
| D40 面板 / 六槽位 / 可见性 / 持久化 | ✅/🟡 | 六槽位 stripe、面板菜单、Host `panel_action` 持久化；用户修正：仅 28×28 显隐按钮可拖、同尺寸 28×28 蓝框（含空槽 placeholder）、PANE/header/edge 不可拖、无旧宽高 resize/大框；其它应用内/OS 拖放未迁 |
| Tools 管理器 | ✅/🟡 | Known Hosts、Proxies、Terminal Styles、Private Keys、Logging 全部迁；Row/详情/生成/导入/导出/部署/重命名/测试/移除/口令；Export 仅公钥，Deploy fixture 无 etec 成功路径未验，无行右键，同失败文案重试可能 6s，单行/列表不自动滚动等边界见各 README |
| Find / Logging | ✅/🟡 | **Stage D：Find/Logging 已为独立原生 D47 工具窗（`gTerm - Find` 720×620、`gTerm - Logging` 760×680）**；Find Ctrl+F/4 开关/F3/across 模型；Logging Start/Stop/options；task-64 实测 native Find en-US（No matches…）、Logging native X/Esc、Logging 托管时主窗输入正常无泄漏；仍余部分长尾 tooltip/输入边界。 |
| Quick Commands / Sync Input | ✅ | Quick Commands 真实 Host CRUD/排序/运行/持久化（单行/无分组）；**Stage D：View 菜单 checkable Quick Commands 入口 + Duplicate（持久化 copy after source/unique Copy N/≤80/rollback）+ Copy command clipboard（task-64 View toggle PASS；Duplicate/Copy owner E2E+Host tests）**；groups 仍为扁平模型边界；Sync Input 菜单/右键+40px banner+SYNC chip+tab badge+pause/resume/stop（split 不逐叶） |
| Session Editor / Folder Editor / Icon Browse | ✅/🟡 | 六分区、继承/代理/隧道/登录脚本/三态外观/Notes/Test/Save&Connect/dirty discard；文件夹三态默认值；Stage A 原生 Win32 Icon Browse；**Stage D：Session Editor 与 Folder Editor 均为独立原生 D47 工具窗；Session Editor dirty Esc/X→discard 子对话框保留（task-64 Edit 打开/Esc 关实测）；Folder Editor native layering 未由 task-64 独立实开（同 projection 路径）**；完整光标/IME 旧文本模型边界仍在。 |
| Theme / Terminal Styles / 字体 / 缩放 / Reduce motion | ✅/🟡 | Terminal Styles 管理器（真实预览/应用默认/克隆/编辑/删除）；**Stage D：列表自动滚 selected/default；role/ANSI 色块原生 Win32 ChooseColorW（OK→canonical hex→draft→现有 Host actions；cancel no change）；主+Backup 字体原生 `.ttf/.otf` Browse/Clear（Host custom+backup 持久/已开终端 PrimaryFont::File 测试；Backup 可编辑；部分 Save/reopen 与 Backup Browse 未完成真机 E2E）；长路径 chip 截断；task-64 Terminal Styles 原生窗 auto-scroll/Clone/真实颜色对话框取消实测 PASS**；边界：非 Windows picker/swatch 不可用、ttf/otf only、Windows Fonts 保护目录、ownerless dialog；zoom 仅终端逻辑字号。 |
| i18n | ✅/🟡 | zh-CN/en-US 实时切换、系统偏好、持久化；**Stage D：status templates 48→107 kinds+param；transfers/find/logging/SFTP/Host Keys/Private Keys/Proxies 动态中文清理并 task-64 en-US 实测（Find no-match、Logging Session:、SFTP pane、Quick Commands）+切回 zh-CN 保持 Consolas18/reduce true**；仍余未知/raw Host detail 英文、部分 optional 复数/manager inline kinds 英文、settings MCP validation/commit/appearance-SFTP 与 theme delete-confirm/fallback/role-color aria 硬编码中文；完整 Host 动态本地化未做。 |
| Accessibility | ✅/🟡 | AccessKit roles/labels/expanded/keyshortcuts、native ~400ms tooltip、Alt+F/E/S/V/T/H chips、Ctrl+Tab/Ctrl+Shift+Tab；**Stage D：F6/Shift+F6 roving chrome 环（menu titles→open tabs→+→5 stripes→dock→terminal；Tab/arrows/Home/End/Enter/Space/Esc）；F10 与纯 Alt tap-release arm、plain access letters 开菜单、chords 不 arm；tooltip 尾部；vendor GPUI `aria_disabled` → popup rows 真 UIA `IsEnabled=false`；task-64 F6/Tab/F10/Alt tap/无泄漏实测 PASS**；仍余 plain Tab/IME 在 terminal 不变、环不含 status chips/面板行/split per-leaf strips/dialog interiors/popups；UIA ExpandCollapse on title 不开 popup；aria_disabled 仅 popup rows；UIA/NVDA 全量交互未做；live en-US only。 |
| 平台 | 🟡 | 仅 Windows GNU + fxc 实测；MSVC/Linux/macOS 未在本轮验证；Ubuntu CLI 构建可能需额外依赖 |
| 发布接入 | ✅ **已签收（D50 后待重建）** | 根 workspace、xtask、dist、安装器；D50：发布 **4 exe**（gterm + gterm-ui-gpui + worker + mcp），Slint 已移出编译/发布/启动；旧 Stage E dist zip（5 exe）未重建，发布前需重建并 verify |
| 真未迁项 | ⬜ | 其它应用内/OS 拖放与 tab drag-to-split；Host Tunnels 真实转发 provision；完整 Host 动态本地化（未知/raw/manager inline/部分硬编码）；真实 IME/AltGr/混合 DPI/平台 paste；MSVC/Linux/macOS CI；真实二启独立进程/multi-monitor；SFTP transfer chunk/paused-worker 边界；仍 in-shell 的 Quick Connect/About/简单 prompts/close-tabs 确认/window+quit 确认/Quick Commands add-edit-delete/SFTP 局部 prompts/docks（详见 status §3）。 |

---

## 3. 验收方式（统一要求，Stage C 更新）

1. **默认启动**：`target\debug\gterm.exe --config-dir <dir>` 成为该 config dir 唯一 Host 并由 Host spawn GUI；当前版本（D50）必须实际看到 `gterm-ui-gpui.exe` 由真实 Host 附着（真实 SSH 夹具）；GPUI sibling 缺失/失败时确认**明确启动失败、不启动 Slint**。手动验证可保留 `gterm --host` + `gterm-ui-gpui --config-dir`。
2. **真实 SSH 夹具**：外部 `%TEMP%` 仅 127.0.0.1 Go SSH/SFTP 服务（`golang.org/x/crypto/ssh`/`pkg/sftp`），确定性交互壳支持 PTY/window-change、ANSI/中文；临时 RSA 客户端密钥 + ECDSA host key；fingerprint 预置临时 `known_hosts.toml`；夹具/helper/密钥不入库；仓库暂无可复现一键 E2E 脚本（边界）。
3. **真实输入**：`PostMessageW`/`SendMessage`（非 ASCII 用 W 版）或系统输入驱动真实 keydown/WM_CHAR/鼠标/滚轮/剪贴板；用 Host `get_projection`/`get_terminal_snapshot`/helper `dump.ps1` 等对照投影和终端 body；不只看截图/纯函数。
4. **唯一验收者**：每阶段整包交唯一 verifier-11；实现者/lead 不做签收；`report-stage-a-final.md`、`report-stage-b-final.md`、Stage C `report-stage-c.md`、Stage D 产品报告 `report-stage-d.md` + docs-only 最终复核 `report-stage-d-final.md`。
5. **截图**：`PrintWindow` 后按既定脚本裁黑边（不裁标题栏/内容）；主窗 1280×831、native Settings 980×751 分开计数；旧图不得冒充当前。
6. **测试/门禁快照（Stage D 当前；Stage C 历史 730/45/15、Host full 553/10 保留在 §2.3 及旧记录）**：`yshell-gpui` **774 passed/0 failed/1 ignored**；`yshell-gpui-wire` **45**（40 projection+5 terminal）；`yshell-gpui-host` **15**；Host full lib **574 passed/0 failed/0 ignored GREEN**（10 个既有 stale test-only 修复）；`cargo xtask check`（fmt --all + clippy workspace all-targets/all-features --locked -D warnings）**PASS**；`cargo xtask test`（offline workspace --all-features --locked）**PASS**（lead 补 Slint 14 个缺失 status-message 分支 + 8 处 AI-glow 渐变移入 `ui/theme.slint` 15 个 Theme token）；CI workflow 无 test job 边界未改。
7. **回归/清理**：终端输入一次、Settings 首开/保存、D40 修正、分屏/多窗关键路径；E2E 后确认壳/Host/worker 退出、bridge/配置/剪贴板恢复、stderr 无 panic、target 快照哈希不变。
8. **诚实**：未验证项（真实 IME、DPI≠1、AltGr、组合键全量、非 Windows、其它独立工具窗、UIA 交互等）必须写明；不把“已接线/可编译”写成“已交付”；不把临时验证桥写成发布能力。

---

## 4. 未验证项 / 当前边界（明确不知道或没验过）

> **本轮（2026-12-27 新连接能力工作面）**：编译与静态门禁已通过（2026-12-27），测试暂未运行（按用户要求），未实机/未验收，清单与验收范围见 §8；不得沿用历史 Stage 签收作为本轮证据。

- **Stage E 后真实未验/边界**：Tunnels in-process debug/SFTP-only 无 SessionWorker→honest unavailable；SOCKS5 no-auth CONNECT only（BIND/UDP/userpass 拒绝）；manual Start/Stop only；SFTP connect/scan/stat/mkdir/atomic rename/finalize 不可中断；tree parked-cancel/RemoteCopyFile/Tree pause-resume 未 live；cleanup reconnect best-effort；mode/owner/timestamps 不完整；simultaneous late race 未强制；i18n unknown/raw Host details & inline validation raw English；11 个新增 Slint @tr 分支未提取 pot/zh（GPUI 已覆盖，Slint fallback may show English）；native OS picker captions 外部英文；完整 Host 动态本地化未穷尽。
- **可访问性/输入**：NVDA voice unavailable（UIA COM evidence）；部分 dialog interiors 自有 Tab loops/popup patterns；hover tooltip 仅代表性 live 像素；Quick Commands header Hide 仅 unit；live KnownHosts SelectionItem 仅一 manager；Japanese IME 未安装；tool-window 真实 MS Pinyin composition 仅 WM_IME_CHAR/dead-key/PostMessage；multiline 字段（PrivateKeys ImportPasteText 等）旧模型；真实 OS 键鼠全量组合键/AltGr/DPI 未全测；masked 字段有意禁 copy/cut；真实 mixed-DPI/第二屏未实机。
- **窗口/桌面**：**BUG-E1 已修（定向复验 PASS（BUG-E1 CLOSED））**：SessionEditor 内部 sub-layers（discard/login-step/tunnel）在 native SessionEditor 为 full-bleed pages（无 scrim/card/inner title/×），不再列边界；Quick Connect workspace page/SFTP-Transfers docks 非 OS 窗（设计）；SFTP Host/local prompt/QuickCommands 未在 final build 重新 click（owner 23:00/23:44 live evidence; verifier boundary）；hosted CI windows/ubuntu/macOS 未跑，MSVC/Linux/macOS 未实跑；`cargo xtask test --live` 需 Docker/POSIX 未跑；安装器 MSI/deb/rpm/dmg 未重建；**Stage E dist portable zip 已重建 + verify PASS**（新 zip `BB037870…` / 35,705,006 B / 2026-12-22 16:01:58；`tools\dist\verify-portable.ps1` PASS；旧 Stage C zip 已被替换）；metadata 无 platform-filter 访问 accesskit_macos 离线缓存缺（online CI 可）；`YSHELL_TEST_INPROCESS_SSH` test-only 开关仍在。
- **主题/终端**：ChooseColorW OK→persist/reopen 未在 Stage E final build 重跑（Stage D 已实测 #12abff/ANSI cancel；Host all-20 swatches test）；editor Save/reopen/apply live partial；non-Windows picker cfg fallback only unit；ownerless dialog palette in-process only；Backup 可编辑；OSC8 hyperlinks 未解析；scrollbar 仅 single pane；整行仅视觉行不合并 wrapped；无 hover cursor/键盘链接；Open Link hint English fallback。
- **分屏/旧边界**：>2 叶共用副快照；sync banner 不逐叶；SFTP 叶 honest notice；splitter Esc 不取消；无 tab drag-to-split；无 width-resize/ OS drag-out（用户决定）；Tunnels 无 on-connect auto-start；Stage A–D full matrices 未全部重跑（仅 verifier 回归 smoke + 既有签收证据保留）；真实 fixtures full UI E2E 仍 manual/verifier，`cargo xtask fixture --selftest` 仅证明 protocol/fixture surface。
- 历史 Stage C/B/A 报告中的旧测试基线保留为历史，不代表当前；本文件当前测试以 Stage E 门禁为准。

## 5. 风险与依赖

| 风险/依赖 | 影响 | 应对 |
|---|---|---|
| Host full-lib 回归门禁 | 易误判/掩盖回归 | Stage D/E 已修复 10 个 stale 测试并布满 594/0/0；`cargo xtask test/ci` 1978/0/2；后续任何失败都需列清单并真实 E2E 定向验证，不再用“基线失败”名义放过 |
| Host/SSH -43 偶发 | E2E tab failed，可能误判 GPUI | 单开 Host 任务；记录 build/夹具日志；不当已修/GPUI 回归 |
| 真实 IME/DPI/非 Windows 未验 | 不能宣称跨平台/输入全量 | 文档明确边界；后续专项验证 |
| E2E 夹具未入库 | 复现/CI 困难 | `%TEMP%` 隔离；文档记录快照/命令；不提交密钥/临时配置 |
| 默认/回退路径变化 | 影响发布启动 | D50：GPUI-only（无 fallback）；`host::ensure`/`service` 单测 + exported dist E2E；`--host` headless；改动启动/发布链必须重建、更新文档并重新验收；D50 后尚未重建新 final/dist |
| 统一 workspace 带来依赖图偏差 | vendor ICU 2.2 放宽、GNU/fxc/MSVC 工具链 | 已记录 vendor偏差；离线构建环境显式 RUSTC/RUSTDOC；改 MSVC/升级前重验 |
| lint allowances / 测试债 | 大量风格 allow 可能隐藏问题 | 仅命名允许、无 allow(warnings)；记录清单；新代码不得新增 |
| 文档/截图漂移 | 把旧 Phase/旧构建当现状 | 本文件 + status + docs/design 为权威；历史只留摘要并注记；最终 verifier audit |

---

## 6. 待产品/用户确认

1. **主壳 v2 视觉**：中性 Zinc/石墨 + 原生标题栏 + 窗内菜单栏 + SVG 图标已经用户认可并通过 verifier；**152 张 = 132 既有（**121×1280×831** + **3 张 980×751 native Settings** + **8 张 varied native Stage D**：Known Hosts 980×771、Logging 760×711、Find 720×651、Sessions Manager/Terminal Styles/Session Delete Confirm 3×1040×791、Session Editor 800×751、Auth 760×671；Stage D 新选 17 张=9 主窗+8 原生）** `shell-v2-*.png` 可用；Stage C 选入 6 张主窗图；Stage D 新选 17 张（9 主窗+8 原生）。  
2. **IME**：commit-only 是否足够；是否要内联 preedit、候选窗跟随真实光标、QC IME（当前未做）。  
3. **迁移顺序**：Phase 4–20 已交付；Stage A/B/C/D/E 已签收；Stage E / Phase 20 终审 PASS-with-notes / 已签收（verifier-11 task-91，report-stage-e.md；BUG-E1 修复后定向复验 PASS）；不复活旧大段半成品。  
4. **默认切换**：用户“继续完成 GPUI 迁移”已授权 Stage C；D50（2026-12-24）用户决定当前版本 GPUI-only，Slint 源码暂留磁盘但已移出编译/发布/启动链（无回退、无 feature 开关）。恢复 Slint 需用户新决策并重新实现/构建/验收。  
5. **快捷键/焦点细节**：Stage D/E 已修 Ctrl+Q modal guard、F10/Alt tap、F6 ring 等；仍余部分 dialog interiors Tab loops/快速菜单字母有限/某些长尾控件；快捷键矩阵未全量 OS 实测。

---

## 7. 变更记录（近期）

- 2026-12-18/19：Phase 1 MVP、Phase 2 worker 加固、Phase 3a/3b 主壳 v2 第一批；`crates/yshell-gpui/README.md` 记录。
- 2026-12-19/20：Phase 4–15（Auth、Settings、Editor、Folder、Known Hosts/Proxies/Theme/Private Keys、SFTP/Transfers、i18n、Find/Logging）依次验收；详见 main-shell §16。
- 2026-12-20：Stage A（Phase 16）终审 PASS-with-notes / task-45；Stage B（Phase 17）首轮 FAIL（仅 BUG-B4-1）→ Host 修复 → 终审 PASS-with-notes / task-55，109 张图 +18；Stage C 再选 6 张（总 115）。
- 2026-12-21：Stage C（Phase 18）实现冻结 → **verifier-11 终审 PASS-with-notes / 已签收（`report-stage-c.md`）**：根 workspace 16 members / `xtask` / `dist` / 安装器 / Host 默认 GPUI + Slint fallback；BUG-C1 About 文案已修并复测关闭；zip `515D376B…` 解包默认启动 PASS；D48 记录默认切换。

- **Stage D / Phase 19（产品终审 PASS-with-notes，task-64，`report-stage-d.md`，无产品 BUG；首轮整包 FAIL 仅文档字符损坏（已修复）；docs-only 终审 PASS-with-notes / 已签收（task-66，report-stage-d-final.md） `report-stage-d-final.md`）**：在 Stage C 已签收的默认 GPUI+Slint fallback 基础上七条并行工作流落地：desktop-18 11 个独立原生 D47 工具窗+不再询问 checkbox+Ctrl+Q modal guard；auth-19 live keyboard-interactive bridge+key-path Browse（Host-only 2 轮+cancel PASS；GPUI fast typed rounds connected + slow 43.6s gap connected 实测 PASS；Browse 真 picker→selected path→key-only connected+Cancel keeps path PASS）；i18n-19 清 en-US 动态中文+107 status kinds；a11y-19 F6/F10/Alt-tap 键盘环+vendor aria_disabled 真 UIA disabled；theme-19 auto-scroll/ChooseColorW/主+Backup 字体 Browse；parity-19 Sessions Manager parity+Quick Commands Duplicate/Copy/View+ Tunnels 无假转发边界；tests-19 清 10 个 stale Host 失败→full lib 574/0/0 绿+`cargo xtask check`/`test` PASS（lead 补 Slint 14 个缺失 status 分支+15 个 AI-glow Theme token）。新选 17 张 Stage D 截图入 docs（总 132=121×1280×831+3×980×751+8 varied native）；docs 修复后 docs-only 终审 PASS-with-notes / 已签收（task-66）。无 commit。

- **Stage E portable dist（2026-12-22 16:01:58，after BUG-E1 fix；rebuilt + verify PASS）**：`dist\gterm-0.0.0-dev.c3cc6a8-windows-x86_64-portable.zip` 35,705,006 B / sha256 `BB0378702A34C8C32FBFFC7FA4BB8573EF2456840CCCFB290D2C20AB5250FD1A`；45 entries、5 exes、smokes；`SHA256SUMS.txt`；`tools\dist\verify-portable.ps1` PASS；旧 Stage C 515D376B… 被替换；日志 `tmp\stage-e-dist`。
- **Stage E / Phase 20（终审 PASS-with-notes / 已签收（verifier-11 task-91，report-stage-e.md）；用户 UX D49 返工）**：全量补齐剩余缺口并返工原生对话框：Tunnels 真实 -L/-R/-D；SFTP/Transfer 16KiB/park/覆盖/RemoteMove-Delete/Tree/late guard；i18n 424+13；a11y F6 split/status/dock/Quick Groups + UIA Invoke/Expand/ListItem + aria_disabled + tooltip；19 native D47 windows + real second-process + DPI/IME；**D49 原生对话框 full-bleed/content-fit/原生 titlebar only/固定无 min-max-resize/模态禁主窗 vs Find+SessionsManager+QuickCommands 无模式、文本 context menus 全单行字段、motion 160/140ms+reduce_motion、文案简洁**；Quick Groups/本地终端/Sessions inline rename；Host -43 flush 根因 + Saved-row auth；Theme/Font full persistence；input vendor dead-key patch + real Pinyin/AltGr/paste + text_edit 全单行字段；terminal 三击整行/中右键策略/滚动条/平滑滚轮/URL；CI test+fixture jobs/repo fixture/xtask fixture/debug removal。门禁：GPUI 881/0/1、Host full 594/0/0、wire47、gpui-host15、xtask30、xtask test/ci 1978/0/2、xtask check/fixture PASS、fmt clean；builds GPUI 15:24:24 `714FD3A5…`、Host/worker/mcp/fallback 14:13:05；snapshot `tmp\verifier-11\stage-e\bin`（验收后大二进制副本已清理）。Stage E dist zip 已重建 + verify PASS（`BB037870…` / 35,705,006 B；旧 Stage C zip 被替换）。
- **2026-12-24 Stage F + D50 Slint-drop**：Stage F final identity-3（GPUI 13:02:28 `DCC5D58B…` / Host 13:00:31 `AC286664…`；GPUI 943/0/1、Host 607/0、xtask check PASS、verifier PASS-with-notes）。随后用户决定 D50：当前版本 GPUI-only，Slint 源码暂留磁盘但直接移出编译/发布/启动链（无 feature 开关）：`yshell-app` 删除 `slint`/`slint-build`/`copypasta`/`rfd`/`raw-window-handle` 与 features，`autobins=false`，删除 `gterm-ui` `[[bin]]`；`build.rs` 不再编译 Slint UI；`lib.rs` 不再声明 Slint-only 模块；`host/ensure.rs`/`service.rs` 只启动 GPUI，缺失/失败/附着前退出 → 明确错误；发布 4 exe、安装器/portable/verify 同步。D50 后门禁：`cargo check -p yshell-app --all-targets` PASS、`cargo test -p yshell-app --lib` 576/0（原 607 含 31 个 Slint-only 模块测试）、`cargo test -p xtask` 30/0、`cargo xtask check` PASS、`cargo tree -p yshell-app -i slint` 无匹配、Cargo.lock 无 slint/i-slint/rfd/copypasta；`cargo build -p yshell-app --bins` 只出 3 bin。**未重建新 final/identity-4、未重建 dist（旧 Stage E zip 仍 5 exe）、未 verifier 复验**；日志 `tmp/stage-f/slint-drop/`。
- **2026-12-27 会话树层级与横向占用（工作树；按要求未编译、未测试）**：Sessions dock 与 Sessions Manager 共用 view/session_tree.rs，缩进改为 4 + 8 × depth（原 10/16px 两级不一致），每级祖先行内 1px 连续引导线（left = 9 + 8 × level、text_muted 32%），Manager 折叠箭头统一 12px SVG；dock 容器左右 6px、树行无纵向 gap。会话行仍只留图标+名字，Host 投影/交互不变。设计见 [main-shell.md](../design/main-shell.md) §23、[gpui-design-language.md](../design/gpui-design-language.md) §18，状态见 [yshell-current-status.md](../product/yshell-current-status.md) §2.14。未编译、未运行任何测试、未实机/未截图、未提交；待后续编译/测试/实机与截图验收。
- **2026-12-27 新连接能力工作面（D60–D67；代码已落地；编译与静态门禁已通过（2026-12-27），测试暂未运行（按用户要求），未实机/未验收）**：平台默认本地 shell（不内置 PowerShell）、连接层与工具栏（菜单栏下方/中央 workspace 顶部/不横跨 Dock）、Host 连接目标路由、断开回退/重连、旧输出缓冲不主动清空（不冻历史段）、统一编码、Telnet、串口、保存会话类型扩展、SSH 算法允许列表、移除旧 Quick Connect 入口与 Connect All、GPUI 工具栏/协议表单/状态/编辑器。设计见 [main-shell.md](../design/main-shell.md) §25、[gpui-design-language.md](../design/gpui-design-language.md) §20、[overview.md](../architecture/overview.md) 文末增补，状态见 [yshell-current-status.md](../product/yshell-current-status.md) §2.17；验收清单见 §8。**编译与静态门禁已通过（2026-12-27），测试暂未运行（按用户要求），未实机/未截图、未验收、未重建发布物**，不写成已交付/已验收。SSH 算法目录实际 55 项（KEX 12/HostKey 14/Cipher 15/MAC 11/Compression 3，legacy 24；`ssh-dss` 不在目录、`rijndael-cbc@lysator.liu.se` 别名在）；串口 parity 支持 None/Odd/Even；SFTP 重连成功显示新连接终端（不再进入 SFTP 视图）；New Tab 本地 shell 数据流已接入（连接层隐藏时）。

---

## 8. 2026-12-27 新连接能力工作面验收清单（代码已落地；编译与静态门禁已通过（2026-12-27），测试暂未运行（按用户要求），未实机/未验收）

> 状态：设计口径见 [`../product/yshell-current-status.md`](../product/yshell-current-status.md) §2.17 / [`../design/main-shell.md`](../design/main-shell.md) §25 / [`../design/gpui-design-language.md`](../design/gpui-design-language.md) §20 / [`../architecture/overview.md`](../architecture/overview.md) 文末增补。**本轮代码已落地，编译与静态门禁已通过（2026-12-27）；测试暂未运行（按用户要求），未实机/未截图、未验收、未重建发布物；以下测试/实机项均为待执行，不是 PASS，不写“已验证通过/已交付/已验收”。** 历史 Stage F/Stage E/Stage A–D 签收与旧截图不作为本轮证据。余下按顺序：单元/合同测试 → 基本功能（Host + 真实/本地资源）→ 人工实机/截图复核。

### 8.1 门禁与静态核查（编译与静态门禁已通过（2026-12-27）；人工静态核对项待执行）

- [x] 按项目规则执行 fmt / check / clippy（`-D warnings`）：2026-12-27 `cargo fmt --all -- --check` exit 0；`cargo check --offline --workspace --all-targets --locked` exit 0；`cargo clippy --offline --workspace --all-targets --all-features --locked -- -D warnings` exit 0。不得用“只写未跑测试”冒充通过。
- [x] 编译受影响 crates（最终包名以 workspace 为准：`yshell-encoding`、`yshell-transport`、`yshell-ssh`、`yshell-config`、`yshell-app`、`yshell-sftp`、`yshell-gpui-wire`、`yshell-gpui`）：2026-12-27 `cargo build --offline -p yshell-app --bins` exit 0；`cargo build --offline -p yshell-gpui --bin gterm-ui-gpui` exit 0。
- [ ] 静态核对：实际模块名/字段名与文档一致；无内置 PowerShell 可执行文件/许可证/第三方声明/完整性清单/启动检查残留；打包清单/安装器/portable/verify 不含 PowerShell；旧 Quick Connect 入口（File 菜单/`Ctrl+O`）与 Connect All 入口、Host 方法无残留；新增投影字段与 i18n 词条已入库；旧临时设计稿的冲突句未被复制为现行规范。
- [ ] 不写“已实现/已交付/已验收/已测试/已实测”；编译与静态门禁结果仅记录为“已通过（2026-12-27）”，不写成产品 PASS；测试/实机结果出来后回填状态与证据。

### 8.2 自动/合同/单元测试范围（测试暂未运行（按用户要求）；当前不写 PASS）

| 主题 | 需覆盖 |
|---|---|
| 平台默认本地 shell / 无内置 PowerShell | Windows 系统默认本地 shell；macOS/Linux 平台默认 shell（平台可用时）；新标签初始标题“新标签”；不查找/不依赖/不启动内置 PowerShell；无 `-NoLogo -NoProfile -NoClear`、目录检查、许可证/完整性资源断言；打包无 PowerShell 资源 |
| 新页面 / 连接层 / 设置 | `new_page_quick_connect` 默认 true、Host 持久化、只影响之后创建的页面；层显隐 Host 投影；当前 GPUI 为本地 shell 之上的约 620px 覆盖卡片 + 遮罩（不是整页/全屏），关闭层只隐藏、不清屏/不重启/不关标签；顶部协议选择 SSH/Telnet/串口与对应字段（SSH Host/Port/Username/Encoding，无认证字段）；legacy 单输入仅在 Host `quick_connect_fields` 为空时兼容；无额外切换概念/独立面板 |
| 连接目标路由 | 可复用（未连接/本地默认 shell/已断开聚焦标签）vs 不复用（正常连接/连接中/认证中/在线 SFTP）→ 当前窗口新开标签并聚焦；无聚焦先建新页面；新建标签/新窗口先创建聚焦再绑定；提交后焦点变化不改投；异步结果只回原目标；原标签不动；失败/认证失败/取消回到本地 shell；新开标签失败也回本地 shell |
| 断开回退 / 重连 | 主动断开/远端关闭/断网/异常回退新启动本地 shell（同标签/同分屏位）；保留原标题/用户改名；断开角标 + 本地 shell 标记；普通色断字、无状态栏提示；保留上次目标、不自动重连；重连成功替换本地 shell；正常连接/连接中不可原地重连（新开标签）；SFTP 自身断线不回退、在线 SFTP 新连接→新标签、已断开 SFTP 可复用且成功后视图为新终端；**SFTP 页最终策略**：在线 SFTP 断开可用（断开后保持 SFTP 诚实断开态），重连只要有 retained target 就可用（在线标签按全局规则新开标签重连），SFTP 重连成功后视图为新连接终端、不再是 SFTP 视图，编码仅 SSH/Telnet/串口终端可用（main-shell §25.3/§25.5） |
| 旧输出缓冲 | 替换/重连/回退/失败回本地 shell 时不主动清空/重置/重建 grid/scrollback；旧输出保留、新输出接续；窗口 resize/终端自身清屏/回滚裁剪不保证具体保留内容；滚动/复制/查找沿用现有缓冲；编码切换不清屏、不重解释；无冻结历史段/跨段全局行号 |
| 统一编码 | `SessionProfile.encoding` 默认 UTF-8；实际编码目录枚举（Unicode/GB18030/GBK/Big5/日文/韩文/ISO-8859/Windows 代码页/OEM 代码页；以运行时目录为准）；流式解码跨块保留状态、多字节拆块不乱码/丢字；编码输入/IME/粘贴；不可编码字符不发送并提示；切换立即作用于后续字节、不重连不清屏；SSH/Telnet/串口共用；本地 shell 不转换；连接参数/重连/手动保存预填/不改写已保存会话的边界；MCP/键盘/同步输入与当前编码协同待验证 |
| Telnet | 明文 TCP 与本地明文服务端；保存字段/密码终端内交互；IAC 转义/选项协商/子协商/跨块续接；NAWS/TTYPE；只接受通用支持选项、其余礼貌拒绝且协商字节不入终端；NVT 回车/退格；按当前编码发送；本地回显自动/强制/关闭（强制时本地显示+退格擦除）；失败/断开走目标路由与回退 |
| 串口 | Windows COM + Linux/macOS tty；端口枚举/刷新当前在快速连接层（编辑器手动端口输入，平台可用性待验证）；参数与默认 115200/8/无校验/1 停止/无流控；校验仅 None/Odd/Even（Mark/Space 不提供，旧配置解析后校验/连接拒绝）；端口不存在/占用/拔除报错；CR/LF/CRLF；本地回显；GPUI 高级区为连接工具栏下方、workspace 标签条/分屏上方的独立 center strip（仅活动已连接串口）；HEX 显示记录 RX/TX 日志、HEX 发送独立输入（raw write + 发送换行）；`SerialProfile` 持久化 DTR/RTS/HEX display/两处换行/local_echo 等，Break 与 HEX 发送文本为即时操作不持久化；原始字节经编码层；缩放不影响设备；断开回退本地 shell、不自动重连 |
| 保存会话 / 移除 Connect All | SSH/Telnet/串口类型；旧 SSH 缺类型兼容；类型创建后固定；Telnet/串口字段往返；通用外观/日志三类生效；当前 Session Editor 仅 General/Authentication/Login Script/Proxy/Tunnels/Appearance；SSH 保留 Authentication/Login Script/Proxy/Tunnels 四个专属分节；主机密钥策略不是编辑器状态（Host 保存时保持旧值/None），SFTP 不是当前编辑器分区，非 SSH 不显示 SSH 专属分节；快速连接手动连接连接前/后另存打开预填编辑器、不落盘/不打断/不改绑；会话树图标预设/自定义优先，仅空/generic terminal 按类型（SSH=terminal/Telnet=globe/串口=connect）；Connect All 的 Host 方法/菜单/会话树/Sessions Manager 入口彻底移除、无任何一键批量连接 |
| SSH 算法 | 五类默认现代集合（KEX 八项、主机密钥 Ed25519/ECDSA/RSA-SHA2 含证书、加密 ChaCha20-Poly1305/AES-GCM/AES-CTR、MAC SHA-2 含 ETM、压缩 none）；旧算法不默认、显式勾选 + 旧算法标记；目录来自编译的 libssh2 实际支持（实际 55 项：KEX 12、HostKey 14、Cipher 15、MAC 11、Compression 3，legacy 24；`ssh-dss` 不在目录，`rijndael-cbc@lysator.liu.se` 别名在目录内）；`SessionProfile.algorithms=None`=现代默认；SSH 快速连接默认现代算法（已保存会话配置优先）；算法区位于 Authentication 内且仅 SSH；上移下移；每类 libssh2 偏好且 CS/SC 同集合；空列表/不支持名称/交集为空明确报错、不回落默认、不自动放宽；已保存会话中不再支持名称连接前报具体名、不静默删换；known_hosts 独立；公钥认证签名算法不在五类；快速连接默认/已保存配置；真实 SSH 夹具 |
| GPUI / i18n / a11y | 五按钮固定占位不隐藏、Host 权威启用态、窄窗可达；编码下拉当前项/选中/切换；断开角标+本地 shell 标记、标题不变色、断字不用红色、无状态栏提示；SFTP 页最终策略（断开/重连/编码）；Session Editor 当前六分节、SSH 算法区位于 Authentication；会话树图标优先级；连接层覆盖卡片/legacy 单输入；串口高级区；新词条中英文；键盘/焦点/aria/tooltip/reduce_motion；Session Editor 控件键盘可达性、MCP 授权/接管键盘可达、MCP/键盘/同步输入与编码协同、串口编辑器端口枚举为待测试/实机验证项；New Tab 本地 shell 数据流已按代码接入（连接层隐藏时按终端计算），待测试/实机验证；均不写成已实现 |

### 8.3 基本功能/实机（手动）范围（待执行，当前未实机）

- 平台默认本地 shell：Windows 冷启动、新窗口、新标签；若可运行则覆盖 macOS/Linux 平台默认 shell；确认标签初始“新标签”、本地 shell 已运行、设置开关默认开/持久化/只影响后续页面、连接层关闭只隐藏；New Tab 本地 shell 数据流已按代码接入（连接层隐藏时按终端计算；连接层可见时不亮），待测试/实机验证。
- 目标路由：真实 Host + SSH 夹具下从新页面/本地 shell/已断开标签复用与从正常连接/连接中/认证中/在线 SFTP 新开标签；无聚焦标签、新建标签/新窗口；异步过程中切换焦点不改投、结果回原目标；分屏聚焦叶；SFTP 页最终策略（在线 SFTP 断开保持诚实断开态；重连有 retained target 时在线标签新开标签重连；SFTP 重连成功后显示新连接终端；SFTP 编码禁用）。
- 断开/回退/重连/失败：真实连接后主动断开、远端关闭/服务端断开/网络异常；首次失败、认证失败/取消；新标签失败；检查同标签/分屏位回退本地 shell、原标题/改名、断开角标 + 本地 shell 标记、普通色断字、无状态栏提示、保留上次目标、不自动重连；重连成功替换本地 shell；正常连接/连接中不可原地重连。
- 旧输出缓冲：上述替换/重连/回退/失败场景下旧输出仍在、新输出接续；检查终端自身清屏/窗口缩放/回滚裁剪后的实际表现，不要求固定保留内容；编码切换不清屏不重解释。
- Telnet：本地明文服务端（需真实本地服务端/夹具）验证 IAC/选项/子协商、NAWS/TTYPE、拒绝选项、协商字节不进终端、回显三模式、NVT、编码发送、断开回退。
- 串口（硬件可用性待确认）：真实端口/回环设备可用时验证端口枚举/刷新（当前在快速连接层；编辑器为手动端口输入）、默认参数、校验仅 None/Odd/Even、CR/LF/CRLF、本地回显、GPUI 高级区位置（连接工具栏下方 center strip）、DTR/RTS/Break/HEX 显示（RX/TX 日志）/HEX 发送（独立输入，raw write + 发送换行）/发送换行与终端流隔离、SerialProfile 持久化 vs Break/HEX 发送即时操作、拔除/占用/不存在报错、断开回退、不自动重连；无硬件时如实记“未验证”，不得写 PASS。
- SSH 算法与夹具：真实 SSH 服务端/夹具验证默认现代算法、显式旧算法勾选、旧算法标记、上移下移、空列表/不支持名称/交集为空报错、已保存不支持名称连接前报错、known_hosts 独立、公钥认证签名算法不在五类、SSH 快速连接默认现代算法/已保存配置、`SessionProfile.algorithms=None`=现代默认；界面目录来自编译的 libssh2 实际支持（实际 55 项：KEX 12、HostKey 14、Cipher 15、MAC 11、Compression 3，legacy 24；`ssh-dss` 不在目录，`rijndael-cbc@lysator.liu.se` 别名在目录内）；SSH 服务端支持的旧算法组合不足时记录限制，不伪造。
- 统一编码：真实终端流验证 GB18030/GBK、Big5、日文/韩文、ISO-8859、Windows/OEM 等可用字符集（按运行时目录）；`SessionProfile.encoding` 默认 UTF-8；多字节字符拆块、输入/IME/粘贴、不可编码字符不发送并提示、编码切换只影响后续字节；MCP/键盘/同步输入与编码协同；本地 shell 不转换。
- 保存会话/移除 Connect All：编辑器当前六分节（SSH 保留 Authentication/Login Script/Proxy/Tunnels；主机密钥策略不是编辑器状态（Host 保存时保持旧值/None）、SFTP 不是当前分区；非 SSH 不显示 SSH 专属分节）、保存往返/旧 SSH 兼容/类型固定、会话树图标优先级（预设/自定义优先；空/generic terminal 按类型 SSH=terminal/Telnet=globe/串口=connect）；连接前/后面板/工具栏另存；确认 File 菜单/会话树/Sessions Manager/Host 方法中均无 Connect All 或任何一键批量连接。
- 打包与发布物：检查 portable/安装器/校验脚本无 PowerShell 资源/许可/清单；清点启动链不再检查内置 PowerShell；打包后冷启动验证；未重建发布物前不写已完成。
- UI/可访问性/窄窗/i18n：真实窗口检查工具栏位置（菜单栏下方、中央 workspace 顶部、不横跨 Dock）、五项固定顺序与禁用态、窄窗仍可达、编码下拉当前项、连接层（约 620px 覆盖卡片 + 遮罩/legacy 单输入兼容）协议表单、断开角标/本地 shell 标记、SFTP 页工具栏最终策略、键盘焦点/aria/tooltip、中英文词条；Session Editor 控件键盘可达性、MCP 授权/接管键盘可达、同步输入与编码协同、串口编辑器端口枚举待验证；New Tab 本地 shell 数据流已按代码接入，待测试/实机验证；只使用真实截图，不新增虚假截图/测试数据。

### 8.4 当前未验证 / 风险（编译与静态门禁已通过；测试暂未运行；未实机/未验收，待测试/实机回填）

- 平台默认本地 shell：Windows 未实测（编译与静态门禁已通过）；Linux/macOS 的平台 shell 与 tty 未验证；本地 shell 启动/退出/失败呈现待测试/实机验证。
- Telnet：本地明文服务端/夹具尚未验证；IAC/子协商跨块、NAWS/TTYPE、回显模式、协商字节隔离均待真实会话测试。
- 串口：真实硬件可用性、COM/tty 枚举与驱动行为待实机；端口枚举/刷新当前在快速连接层、编辑器手动输入；校验 None/Odd/Even（Mark/Space 不提供，旧配置解析后校验/连接拒绝）；HEX RX/TX 日志、独立 HEX 发送、高级区位置与 SerialProfile 持久化/即时操作区分待测试；无硬件时保持“未验证”。
- SSH 算法与夹具：运行库实际算法目录/默认集合已按当前编译构建核对（55 项：KEX 12/HostKey 14/Cipher 15/MAC 11/Compression 3，legacy 24；`ssh-dss` 不在目录，`rijndael-cbc@lysator.liu.se` 别名在目录内）；真实服务端对默认/旧算法的支持与错误路径待夹具验证；已保存不支持名称报错待测试；`SessionProfile.algorithms=None`=现代默认待测试。
- 编码拆块：实际编码目录与流式解码跨块行为待代码与测试；`SessionProfile.encoding` 默认 UTF-8；IME/粘贴/不可编码提示待实机；MCP/键盘/同步输入与编码协同待测试；各代码页覆盖范围不得夸大。
- 回退/重连/历史不清屏：目标路由全矩阵、失败回本地 shell、断开回退、重连、旧输出保留/不保证内容边界均未实机；SFTP 页断开/重连成功后视图为新连接终端、编码不可用待实机（代码现状已按此落地）；New Tab 本地 shell 数据流已按代码接入，待测试/实机验证。
- 打包无 PowerShell 资源：源码/打包/安装器/校验清点未执行；旧发布物未重建。
- UI：工具栏/连接层视觉、窄窗、键盘/焦点/a11y、i18n、真实截图均未验证；SFTP 页状态、覆盖卡片/legacy 单输入、会话树图标优先级、Session Editor 控件键盘可达、MCP 授权/接管键盘可达、MCP/键盘/同步输入与编码协同、串口编辑器端口枚举待验证；New Tab 本地 shell 数据流待测试/实机验证；不写未核实像素/截图。
- 以上测试/实机项均未执行（本轮代码已落地，编译与静态门禁已通过（2026-12-27）；测试暂未运行（按用户要求）；未实机/未验收），当前不写 PASS/已验证通过/已验收/已交付；历史签收与旧截图不覆盖本轮工作面。
