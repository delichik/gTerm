# gTerm GPUI Shell（D50 GPUI-only；按 Phase 迁移记录）

> 2026-12-30 更新：官方 GPUI 二进制已由 `gterm-ui-gpui` 更名为 `gterm-ui`；Slint 版本已移除。下文历史记录中的旧二进制名与“Slint 暂留”口径以 `docs/product/yshell-current-status.md` §2.22、D79 为准。

> 阅读提示：本文按 Phase 保留当时的增量记录与“未做”清单，不代表当前；最新以 `docs/product/yshell-current-status.md` 与 `docs/design/*` 为准。

分支：`dev/win/gpui`（HEAD `c22c54a`，另有未提交工作树）· 更新：2026-12-24 晚  
状态：**D50 GPUI-only；Stage F identity-3 PASS-with-notes（历史已签收记录）**。2026-12-24 晚 MSI 同版本升级修复 `c22c54a` 已 push `dev`（Dev build run `51601498178`，Windows x86_64 success）；**本轮 UI 大改（工具窗/菜单动效/行级右键/Sessions dock/选区统计/SFTP/Theme Editor 实时预览等，见 `docs/design/main-shell.md` §17）已通过编译/静态检查（`cargo check`/`cargo fmt --check`/`cargo clippy -D warnings`；未运行任何测试），未提交、未实机验证/截图**。  
说明：下方各 Phase 小节按时间保留当时的增量记录与“未做”清单；与当前不一致处以 `docs/product/yshell-current-status.md` §2.8 与 `docs/design/*` 为准。  

![GPUI Shell v2：菜单栏、Sessions 工具栏、SVG 图标、Tunnels 与终端](docs/shell-v2-main.png)

![主壳 v2：File 菜单（可用项/暂禁用项）](docs/shell-v2-file-menu.png)

![主壳 v2：标签右键菜单（10:29 build，无 D40 工具条）](docs/shell-v2-tab-menu.png)

![Phase 9：中文终端右键菜单（复制当前行/复制屏幕内容/选择屏幕/D40 工具条）](docs/shell-v2-terminal-menu.png)

![主壳 v2：View 菜单（10:29 build，无 D40 工具条）](docs/shell-v2-view-menu.png)

![主壳 v2：Help > About gTerm（10:29 build，无 D40 工具条）](docs/shell-v2-about.png)

![主壳 v2 + D40 工具条：Settings v1（General）](docs/shell-v2-settings.png)

![Settings 七分区：MCP](docs/shell-v2-settings-mcp.png)

![Settings 七分区：Advanced（scrollback 步进）](docs/shell-v2-settings-advanced.png)

![Saved Sessions：文件夹右键菜单](docs/shell-v2-folder-menu.png)

![Saved Sessions：已保存会话右键菜单](docs/shell-v2-session-menu.png)

![删除文件夹确认（红色破坏性按钮）](docs/shell-v2-delete-confirm.png)

![Saved Sessions：单行会话 + New Folder 提示框（在 Saved Sessions 根下创建）](docs/shell-v2-new-folder.png)

![Saved Sessions：单行会话与根级新文件夹](docs/shell-v2-sessions-oneline.png)

![主壳 v2 + D40 工具条：SFTP 面板空态与 active 图标](docs/shell-v2-tool-stripe-sftp.png)

![Auth：Host Key first-trust](docs/shell-v2-auth-hostkey.png)

![Auth：密码提示（遮蔽输入）](docs/shell-v2-auth-password.png)

![Auth：Host Key changed（MITM 警告 / Replace and Trust）](docs/shell-v2-auth-hostkey-changed.png)

![Auth：主密码解锁错误态](docs/shell-v2-auth-master.png)

![Auth 多方法提示：Password / Public key 分段、错误横幅、只读 Remember](docs/shell-v2-auth-prompt.png)

![Auth 多方法提示：键入密码（遮蔽）](docs/shell-v2-auth-prompt-typed.png)

![Session Editor：New Session（v1）](docs/shell-v2-editor-new.png)

![Session Editor：编辑已保存会话（Private key / legacy key）](docs/shell-v2-editor-edit.png)

![Session Editor：Discard Changes 确认](docs/shell-v2-editor-discard.png)

![Session Editor v1：Password 字段（遮蔽输入）](docs/shell-v2-editor-password.png)

![Session Editor v1：字段录入态](docs/shell-v2-editor-typed.png)

![Find in Terminal：打开态（Ctrl+F）](docs/shell-v2-find.png)

![Find in Terminal：搜索 gpui → 3 matches · 1/3](docs/shell-v2-find-result.png)

![Session Logging：Start/Stop 对话框](docs/shell-v2-logging.png)

![i18n v1：中文 File 菜单 + 面板标题](docs/shell-v2-i18n-file.png)

![i18n v1：中文 View 菜单与 hint](docs/shell-v2-i18n-view.png)

![i18n：中文 Settings（七分区）](docs/shell-v2-i18n-settings.png)

![i18n：中文 Session Editor（New Session）](docs/shell-v2-i18n-editor.png)

![i18n：中文 Logging 对话框](docs/shell-v2-i18n-logging.png)

![Phase 10：标签右键重命名菜单（重命名… 已启用）](docs/shell-v2-tab-rename-menu.png)

![Phase 10：重命名标签页提示框](docs/shell-v2-tab-rename-prompt.png)

![Phase 10：重命名生效（Host rename_tab，标签标题变为 final）](docs/shell-v2-tab-renamed.png)

![Phase 10：面板右键菜单（移到左侧/右侧/底部/各槽位/折叠/隐藏）](docs/shell-v2-panel-menu.png)

![Phase 10：Tunnels 移到左侧（六槽位按 Host stripe_buttons 渲染）](docs/shell-v2-panel-moved-left.png)

![Phase 10：Tunnels 移到底部 dock](docs/shell-v2-panel-moved-bottom.png)

![Phase 10：Host+GPUI 重启后会话面板仍在右侧（布局持久化）](docs/shell-v2-panel-persisted.png)

![Phase 11：标签条只占中间 workspace 列（左右 Dock 通高，不再侵入 PANE）](docs/shell-v2-main.png)

![Phase 11：Session Editor 高级分区 — 隧道列表与继承栏](docs/shell-v2-editor-tunnels.png)

![Phase 11：Session Editor 高级分区 — 添加隧道子对话框（本地/远程/动态）](docs/shell-v2-editor-tunnel-dialog.png)

![Phase 11：Session Editor 高级分区 — 登录脚本步骤](docs/shell-v2-editor-login.png)

![Phase 11：Session Editor 高级分区 — 代理（继承/自定义、无代理）](docs/shell-v2-editor-proxy.png)

![Phase 11：Session Editor 高级分区 — 外观（配色/字体/字号三态）](docs/shell-v2-editor-appearance.png)

![Phase 11：Settings MCP — 可编辑端口（1–65535，Enter/应用落盘）](docs/shell-v2-settings-mcp.png)

![Phase 11：Settings MCP — API key 掩码编辑（草稿仅显示圆点，已存 key 不回显）](docs/shell-v2-settings-mcp-key.png)

![Phase 11：Settings Advanced — 真实调试日志目录（只读）](docs/shell-v2-settings-advanced.png)

![Phase 12：SFTP dock — 真实 Go SSH+SFTP 夹具，真实远端 `/` 列表（data/downloads/upload/中文目录/delete-me.txt/welcome.txt）+ 真实本地栏](docs/shell-v2-sftp-panel.png)

![Phase 12：Transfers dock — 真实传输行（completed/failed + 错误文字 + 行操作图标），清除已完成后保留 failed](docs/shell-v2-transfers-panel.png)

![Phase 12：Auth — 忘记密码 → 重置主密码确认（Enter 不确认；红色警告与红色重置按钮）](docs/shell-v2-auth-master-reset.png)

![Phase 12：Folder Editor — 外观/终端/日志三态默认值模态（继承/显式/重置）](docs/shell-v2-folder-editor.png)

![Phase 12：Folder Editor 重开 — 字号显式 18，其余仍继承](docs/shell-v2-folder-editor-saved.png)

![Phase 12：真实 SFTP 下载与选中 — localdir 新增 notes.txt/readme.txt，与远端 SHA-256 一致](docs/shell-v2-sftp-downloaded.png)

![Phase 12：真实 SFTP 冲突对话框 — 取消/跳过/重命名/覆盖；二次上传 notes.txt 触发](docs/shell-v2-sftp-conflict.png)

![Phase 12：真实 SFTP 属性只读卡 — /upload/notes.txt 52 B、666、复改时间](docs/shell-v2-sftp-properties.png)

![Phase 12：真实 SFTP 复改权限对话框 — 666 → 输入 660 → 应用，server log SETSTAT perm=0660](docs/shell-v2-sftp-chmod.png)

> 截图版本说明：Phase 4–10 的旧截图展示的是旧标签条布局（整窗横贯）；Phase 11 起以中央标签条为准，`shell-v2-main.png`、`file-menu.png`、`settings-mcp.png`、`settings-advanced.png` 为 Phase 11 新构建。Phase 12 用真实 SFTP 夹具截图替换了 `sftp-panel.png`/`transfers-panel.png`（原“无 SFTP 子系统/空态”图），并新增 7 张。旧图保留作能力/历史证据，不冒充当前布局或当前 SFTP 能力。

（更早的基线截图仍保留：`docs/shell-terminal.png`、`docs/shell-quick-connect.png`、`docs/shell-tunnels.png`、`docs/shell-theme-accent.png`；所有截图均已裁掉 `PrintWindow` 的不可见窗口外框，不再带黑边。旧文档已移至仓库根 `docs-old/`，仅作历史归档；新文档见 `docs/README.md`。）

## 主壳 v2（Phase 3 第一批，2026-12-19 10:20–10:35）

用户评价 Phase 2 的 MVP“功能缺失、设计不足，且截图有黑边”后开始的主壳完整化第一批：

- **黑边修复**：确认黑边来自 `PrintWindow` 截到不可见 resize 边框（窗口矩形 1296×839，可见窗口 1280×831）；运行窗口的实际屏幕抓取无黑边。全部文档截图改为裁到可见窗口（1280×831），包括旧图。
- **设计基础**：`assets.rs`（`AssetSource` 内嵌 34 个 `ui/icons/svg` 图标）、`view/icons.rs`（`icon`/`icon_button`）、Theme v2（Zinc/石墨中性层级、独立 `menu_bg/menu_border/menu_hover_bg/selection_bg/text_disabled/focus_ring` token、复正 accent 派生与对比度）；`application().with_assets(assets::Assets)` 已接线。
- **顶部菜单栏**：File / Edit / Session / View / Tools / Help，带打开态高亮、分隔线、勾选/禁用态、点击外部或 Esc 关闭、打开时点击其它一级菜单切换。
  - 已可用：Quick Connect、Save Active Session、Copy、Paste、Paste as Bracketed、Select All、Clear Terminal、Clear Scrollback、Connect（选中会话）、Disconnect/Reconnect、Duplicate Tab、Sessions/Tunnels 面板切换、Full Screen、Focus Mode、Quit、About gTerm。
  - 依赖尚未迁移的对话框/管理器（New Session、Sessions…、Edit Session、Find、SFTP/Transfers、Split、Tools 各管理器）保持可见但禁用；`Settings...` 已在 Phase 4 启用；原因记录在菜单模型的 `hint` 字段，popup 底部会显示当前选中/悬停项的 hint；不会发假 Host 调用。
- **标签右键菜单**：Close / Close Others / Close Tabs to the Left / Close Tabs to the Right / Close All / Close Disconnected Tabs / Reconnect / Disconnect / Duplicate Tab；Split/多窗/重命名暂禁用。右键同时调用 Host `prepare_tab_context_menu([tab_id])` 同步 sticky 目标；启用态按当前 tabs 计算，Close 系走现有确认模态。
- **终端右键菜单**：Copy、Paste、Paste as Bracketed、Select All、Clear Terminal、Clear Scrollback（后两者按 Host 启用态）；Find/Transfer Files 暂禁用。
- **Sessions 面板工具栏**：Refresh / Expand all / Collapse all（`refresh_saved_sessions`、`expand_all_saved_folders`、`collapse_all_saved_folders`）。
- **状态栏 chips**：`SYNC n`（`input_sync_active` + target count）与 `● REC`（`logging_active`）按 Host 投影显示；终端尺寸/编码/backend 保留。
- **About gTerm**：本地模态，版本取 Host `app_version_text`；Esc/遮罩/Close 关闭，模态期间键盘不泄漏。
- **验证**（真实 Host + SSH 夹具 74×37，`target\debug\gterm-ui-gpui.exe` 2026-12-19 10:29:03）：File→Quick Connect 打开真实 QC；View→Sessions 隐藏/恢复且终端 resize 到 100×37/回 74×37；终端右键 Select All→Copy 写入剪贴板（223 字符，原剪贴板已恢复）；标签右键菜单打开/禁用态正确；Help→About 正常；菜单间切换与 Esc 关闭正常；gpui stderr 为空、无 panic。证据截图 `docs/shell-v2-*.png` 与 `%TEMP%\yshell-gpui-e2e\out\v2-*.png`。
- **独立验证（verifier-3，2026-12-19 10:45–11:13）**：第一轮在 10:41:51 build（sha `31161287B20E4B33`）确认 6 菜单/禁用态/切换/外部点击/Esc、File→QC、View→Sessions/Tunnels/Focus、About（Esc/Close/×/遮罩、菜单栏与右键优先级、普通 keydown 不泄漏）、Session Duplicate/Disconnect/Reconnect、标签右键（`prepare_tab_context_menu` 后 Host 字段正确、非活动 tab 的 Duplicate/Disconnect/Close、确认框 Enter 不确认/Esc 取消/红色 Close 关的是右键的非活动 tab）、终端右键（无选区 Copy 禁用、Select All 223 字符、Copy 写剪贴板、Paste、Clear Terminal）、Edit Select All→Copy、Sessions 三按钮、Save Active Session、普通键入+Enter 恰好一次 command、10 张文档截图 1280×831 无黑边、`docs-old`/新 docs/`AGENTS.md` 链接与权威检查通过。  
  第一轮发现并已复 2 个 bug：**BUG-1** popup/About 打开时 `WM_CHAR`/IME commit/平台 paste 会写进终端（`terminal_content_accepts_keyboard` 缺 `popup`/`about_visible`）→ 门禁加两参，打开菜单/右键/About 时 `ime.set_accepts_text(false)` 清 preedit；**BUG-2** QC 打开时点菜单栏只高亮不弹 popup（`set_state` 在 QC 可见时每 ~192ms 投影都清 popup）→ 只在 QC 从不可见→可见的跃迁（或 modal）清 popup。  
  **第二轮（11:09:02 build，sha `C5D166116B9C706A`）全部通过**：File 菜单/About 下 `WM_CHAR x/y` 不进终端（快照 frame 7 不变），普通 `WM_KEYDOWN z`+Enter 恰好一次；QC 上 File popup 500ms/1600ms 仍在且盖住 QC、popup 吞 `w`、Esc 只关 popup（QC 仍 visible）、再 Esc 关 QC、QC 输入 `abc` 正常、点击外部只关 popup；菜单切换/外部点击/标签右键/终端右键 Select All→Copy 回归通过；stderr 0 行、无残留、剪贴板恢复。报告 `%TEMP%\verifier-3\report.md` 与 `report-r2.md`。
- 仍未做（下一批）：菜单快捷键部分已接线（见 Phase 4：Ctrl+O/S/,/B、F5、F11）；Ctrl+N 等未迁移项不显示 shortcut；未迁移对话框仍禁用；见 `docs/migration/gpui-migration-plan.md`。

## Phase 4（2026-12-19 11:30–12:25）：Settings v1、认证弹窗、D40 工具条、快捷键与菜单键盘导航

> 设计史核对：git 提交历史里最后的视觉方向是 WinUI 3/Fluent 2 原型（无 GPUI/Zed/D41–D44 提交）；用户在本轮明确“放弃旧 UI（包括 WinUI3 设计）、直接用 GPUI 官方效果、不用 Longbridge kit”，因此视觉保留中性 GPUI v2；但历史 IA 仍继承——D40 六槽位工具条/五面板、独立工具窗、中文主语言、七分区 Settings、Auth 四场景等。详见 `docs/design/design-history.md`。

- **D40 工具条**：body 最左/最右 36px Tool Stripe；左 Sessions(top)/SFTP(bottom)，右 Tunnels(top)/Quick Commands/Transfers(bottom)；点击 `TogglePanel` → Host `toggle_panel_visible`；active 由 resolved layout 决定；Focus 模式隐藏；底部 dock（SFTP/Transfers）可渲染占位空态（not available yet）；**移除了 tab-bar 的 Sessions/Docks/Focus 重复开关**（Focus 仍在 View 菜单）。仍是首版：无 LeftBottom、无拖拽换槽/Move to、无比例拖拽/持久化；SFTP/Transfers/Quick Commands 仍是占位空态（不是假数据）；SFTP 打开会触发 Host 真实 SFTP 连接，当前 SSH 夹具不支持时 Host 会把**整个 runtime session** 置 disconnected（`sftp.rs:1556-1574`），关闭 SFTP 后双击重连可恢复（不是 GPUI 崩溃）。
- **Settings v1**（`view/settings_dialog.rs`）：File→Settings 或 `Ctrl+,`；整窗 scrim + 760×600 卡片；**7 tabs** General / Appearance / Terminal / Security / MCP / Advanced / SFTP（Phase 5 补齐）。General 三个开关立即落盘；Appearance mode/accent/font size 预览，Save → `save_settings_all`（Host 关 appearance → 本地 sync 关闭）；Close/Esc/遮罩 → `close_settings_appearance`（丢弃草稿/回滚主题）；Terminal auto-copy/分段/Reset defaults；SFTP show hidden/conflict/editor；Security 只读。E2E：Appearance 切 Light 预览 → Save → 配置 `appearance_mode="light"` 落盘、dialog 关闭、状态栏提示 Saved；测试后已恢复 temp config 为 system。
- **Auth 弹窗**（`view/auth_dialogs.rs`）：密码提示（遮蔽输入、Connect 空输入禁用、Enter 提交 `submit_password`、Esc/遮罩/Cancel → `cancel_password_prompt`）；Host Key first-trust（Trust Once / Trust and Save / Cancel Connection / Copy Details）与 changed（隐藏 Trust Once；MITM 警告；Expected/Presented；Replace and Trust；Enter 不信任；Esc 取消）；主密码解锁（错误文案映射、每次输入发 `update_master_password_unlock_password`、Unlock/Quit、Esc dismiss；Forgot password 按钮暂隐藏，reset 子对话框待迁）。三模态整窗 scrim、occlude、stop_propagation、键盘全消费；auth 可见纳入文本 gate（WM_CHAR/IME/paste 不落终端）。
- **菜单快捷键与键盘导航**：已接线并显示在菜单列：Ctrl+O Quick Connect、Ctrl+S Save Active Session、Ctrl+, Settings、Ctrl+B Sessions toggle、F5 Reconnect（仅未连接且有活动会话）、F11 Full Screen。未接线项不显示 shortcut。↑/↓ 循环选择（跳过分隔/禁用）、Enter 激活、Esc 关闭；鼠标 hover 更新选择；popup 底部显示选中项 `hint`（含禁用原因）；popup/About/Settings/Auth 打开时 WM_CHAR/IME/paste 均被 gate 拒绝。
- **测试**：`yshell-gpui` **191 passed / 0 failed / 1 ignored**（新增 settings 16、auth 20、menu shortcut 1 等；原 154 → 191）；`yshell-gpui-wire` **20 passed**（+1 新契约，含 auth/settings 55 字段）；`yshell-gpui-host` 15 passed。最终构建 `target\debug\gterm-ui-gpui.exe` **2026-12-19 12:13:39**，sha256 `5C378BC81143C50E...`（完整值见 verifier 报告）。`cargo fmt --check` 通过。
- **本机 E2E（12:04–12:15 build）**：File→Settings 打开/切 Appearance/Light 预览/Save 落盘关闭；File 菜单快捷键列 + hint footer；↓/Enter 选中 Save Active Session 成功；工具条 SFTP 打开 bottom dock（66×23）、active 高亮；auth-4 真实 E2E：Host Key first-trust → 密码 hunter2 → connected；Host Key changed（Enter 不信任、Copy Details、Replace and Trust 更新 known_hosts）；主密码 unlock 错误/正确、Esc dismiss、Quit 退出。证据 `%TEMP%\auth-4-e2e\shots`、`%TEMP%\yshell-gpui-e2e\out\p4-*`。**独立 verifier-4 复测已通过（历史记录）**。
- **仍未做**：i18n（当前英文硬编码，历史中文主语言待补）；独立固定 OS 工具窗（当前 in-shell modal 过渡）；Settings MCP/Advanced 分区、字体族/滚动缓冲/自定义编辑器路径编辑；Auth 多方法/Key-only/Challenge-only（`auth_prompt_*`）与 reset 子对话框；菜单未实现项仍显示 disabled（历史最新提交倾向隐藏占位）；D40 拖拽/LeftBottom/持久化；Session Editor、Sessions Manager、SFTP/Transfers/Quick Commands 真实内容、Find、Logging、Split、多窗等。

## Phase 4.6（2026-12-19 12:40–12:50）：Saved Sessions 单行行 + New Folder（根下创建）

- **Saved Sessions 行改为单行**：会话行由原来的两行（标题 + 下一行 host）改为一行——`标题` 左对齐 + `user@host:port` 以 muted 小字内联在右侧（`max_w 110` 截断）；行距约 32px（选中带约 29px；旧两行 pitch 56px），信息密度明显提高。文件夹行保持单行。
- **New Folder**：Sessions 面板 `SAVED SESSIONS` 工具栏下方新增 `New Folder` 按钮；点击打开本地模态提示框（整窗 scrim + 380px 卡片，输入框明文、过滤控制字符、最长 120 字符；Enter/Create 提交，Esc/Cancel/×/遮罩取消；空输入 Create 禁用）。提交走 Host `create_root_saved_folder([name])` → **在 Saved Sessions 根下创建文件夹**（不是嵌套在某个已选文件夹/会话下）；Host 返回 `status_text: Created folder ... in the session tree root and persisted it under sessions/.`，session_tree 投影刷新后出现根级文件夹（如 `testf folder` count 0）。不乐观伪造行。
- 键盘门禁：New Folder 提示框打开时 `terminal_content_accepts_keyboard` 纳入 `folder_prompt_open`；WM_CHAR/IME/paste 不落终端；Esc/Enter/Ctrl+V/Backspace/空格/可打印字符由提示框消费。
- **历史注记（2026-12-25）**：本节的 `New Folder` 本地文本提示入口已改为 Folder Editor 新建模式（见 §12.2 新建文件夹条）；旧 `TextPromptKind::NewFolder` 代码保留但不再由 New Folder / New Folder Here 使用。
- E2E（12:44:17 build，真实 Host+SSH 夹具）：Saved Sessions 单行显示（`gpui-smoke  gpui-test@127.0...`）；点击 New Folder → 提示框（截图 `shell-v2-new-folder.png`）；键入 `testf folder` + Enter → 状态 ``Created folder `testf folder` in the session tree root and persisted it under sessions/.`，树根新增文件夹 `testf folder`（count 0，截图 `shell-v2-sessions-oneline.png`）；`shell-v2-main.png` 更新为单行行版本。
- 测试：`yshell-gpui` **191 passed / 0 failed / 1 ignored**；wire 20；host 15；最终构建 **12:44:17**（sha256 `E57BAA250086C325EE961291C2C8C15A49A987AC90FAD185B0D6B7ABB8B64226`）。**verifier-4 r2 独立复测通过**：单行行（选中带 29px / pitch 32px，旧两行 56px）、单击/双击行为正常；New Folder 空输入 Create 禁用、Esc/Cancel/×/遮罩取消、`verify-folder` Enter 与 Ctrl+V + Create 均在 Saved Sessions 根下创建（depth 0/count 0、磁盘 `.folder.toml`、状态精确）；WM_CHAR 只进入输入框不落终端；菜单/快捷键/终端右键 Copy 回归通过；14 张截图无黑边；docs 同步。未复现 1 次菜单关闭瞬间 z 未入终端（之后 3 次同序列正常），列为待观察。

## 这一阶段做了什么

后端、Host、协议、SSH/SFTP、终端解析与 CPU 字节光栅化全部复用；**UI 层按 GPUI 0.3.0 的范式重建**，没有逐行照搬 Slint 组件树/回调，也没有使用长桥的 `gpui-kit`。视觉不使用旧的 WinUI3/Fluent/Mica 设计：没有自绘标题栏，使用 GPUI 默认的系统原生标题栏；界面是官方示例范式的扁平中性色 + 单一 accent（GPUI 本身不带控件库/设计系统，`view/theme.rs` 是示例风格的适配）。

当前 GPUI 主窗包括：

- 系统原生标题栏（`gTerm`）、标签条（活动态、连接图标、关闭、`+`）；D40 左右 Tool Stripe（Sessions/SFTP；Tunnels/Quick Commands/Transfers）与 Bottom dock（Phase 4 取代旧 tab-bar 的 `Sessions / Docks / Focus` 开关；Focus 仍在 View 菜单）；
- Sessions 面板：Host 投影的真实 `session_tree_rows`（文件夹/会话缩进、selected）；无数据时真实空态；
- Tunnels 面板：Host 投影的真实 `tunnel_rows`（名称、endpoint 摘要、状态、Idle/Active/Error 色），空态按 `tunnels_summary_kind_text` 区分“没有活动会话”与“活动会话未配置隧道”；`start_tunnel`/`stop_tunnel` action 已映射，但当前 Host 尚未 provision 转发，所以真实行 `can_start/can_stop=false`、不显示启停按钮；`Add tunnel` → `add_tunnel_from_dock_panel` 保留；
- 终端区域：Host 真实终端快照 → 现有 `yshell-terminal::TerminalRenderer` → GPUI `RenderImage`；按自然逻辑尺寸 1:1 显示（不拉伸），余量用 Host 渲染器返回的表面底色（支持 OSC 11 等动态背景）；RGBA→BGRA 转换沿用 PoC；
- 终端鼠标：左键拖选（begin/update/finish，拖出终端/窗口也按 clamp 处理）、双击选词（不自动复制，对齐 Slint 的 suppress 语义）、单击清除、三击普通 begin/end、释放后 `auto_copy_terminal_selection` 受 Host 配置控制；不响应 QC/New/空态；
- 状态栏：Host 连接态/目标、一般状态文字、Host 报告的网格尺寸、SYNC/REC chips；旧 `Sessions / Docks / Focus` 开关已移除（Focus 在 View 菜单）。
- Quick Connect：显示 Host 投影的 `visible / input / error / history_enabled / rows`；打开时拦截键盘输入（字符、空格、Backspace、Enter、Esc、Ctrl+V；Ctrl+Q 透传全局 Quit），并阻止旧终端图透出；行点击提交已可用；Enter/Connect 的 P0 重入 panic 已复（见下）；
- 关闭确认：已连接标签点 ×（或 Host 发出批量关闭）时，按投影 `close_tabs_confirm_visible` 在整窗上叠 scrim + 模态卡片；标题/正文按 Slint `TextFormats` 从 `single/name_text/count/active_count` 组合（单标签 `Close Session` / 批量 `Close Tabs`），Host `details` 作为项目符号、`note_text` 作为补充说明；`Don't ask again` 勾选、`Cancel` 与 destructive `Close` 按钮；Esc / 遮罩 / 标题 × / Cancel 都走 `cancel_close_tabs`，Close 走 `confirm_close_tabs_with([dont_ask: bool])`（JSON bool）；Enter 不确认、模态期间键盘不进入终端/Quick Connect，鼠标事件 `stop_propagation`；弹窗只由 Host 投影关闭（P1-2 已复，见下）；
- 键盘输入：键盘 → `map_key` → Host `send_active_terminal_key_fast` / `send_active_terminal_input`；Ctrl+Shift+C / Ctrl+C（有选区时）/ Ctrl+V / Shift+Insert 剪贴板语义；滚轮每次事件通过纯逻辑 `WheelScroll::take_lines` 汇总为整行（`Lines` 直接用系统行数、`Pixels` 按终端逻辑行高换算，保留不足一行余量），立即一次调用 Host `scroll_active_terminal_fast`，不再有 16 ms 逐行平滑队列；
- IME / 文本输入（commit-only，task-13）：`ShellView` 实现 GPUI `EntityInputHandler`，在 workspace canvas paint 里注册 `window.handle_input(&focus, ElementInputHandler::new(bounds, entity), cx)`。IME commit（`replace_text_in_range`）→ `ImeCommitAdapter` → `send_active_terminal_input`（raw UTF-8）；composition（`replace_and_mark_text_in_range`）只记 preedit、**永不发送也不绘制**（沿用 Slint 无 preedit）；`unmark_text` 丢弃不提交。平台 `paste` 覆写为 `paste_text_into_terminal`（非文本忽略、不回落 Host buffer；Ctrl+V 仍是 keydown → `TerminalInputAction::Paste`）。`accepts_text_input` 仅当终端拥有输入：Terminal 内容、非 QC、非关闭确认 modal、key handler 已设、shell focus 在本窗；每个文本回调都重设 adapter gate，切到 QC/modal/非终端时丢弃 preedit。`text_for_range`/`marked_text_range`/`character_index_for_point` → None，`selected_text_range` → 0..0，`bounds_for_range` → workspace 底部附近的小 caret 矩形（视图不跟踪 Host 光标，仅作 IME 候选窗放置提示）。`main.rs` keydown 在 `map_key` 前 `if claims_keydown(&input, &key) { cx.stop_propagation(); }`，Windows 不再把已处理 keydown 经 `TranslateMessage` 变成 `WM_CHAR` 二次提交；Ctrl+Q/剪贴板/滚轮/鼠标/QC/modal 优先级保持。**Quick Connect 死键修复**：`prefer_character_input` 且非 AltGr（Ctrl+Alt）的键即使 `key_char` 带死 accent（`^`、`'`、`` ` ``、`´`）也只消费不追加；AltGr 保留；QC 响应 `cx.stop_propagation()`；
- 尺寸/DPI：`terminal_size_from_viewport`（floor、min 20×4，与 Host 侧一致）+ `sync_window_terminal_size`；`Window::scale_factor()` 变化会重新渲染缓存快照并重报尺寸；Host 不必 dirty；
- 主题：`Theme::from_app_theme` 跟随 Host 的 `settings_appearance_mode_index`（0 跟随系统 / 1 light / 2 dark）与 `active_accent_light/dark`，OS 明暗来自 `Window::appearance()` 并用 `observe_window_appearance` 监听；hover=向白 12%、soft=向 window_bg 16%、accent 文字按 WCAG 亮度 >0.45 取黑否则白（对齐 `yshell-ui/src/appearance.rs`）；终端字节颜色仍完全由 Host 渲染器决定；
- Host IPC：现有 `host-bridge.json` NDJSON 协议不变；所有 socket I/O 在专用线程（16ms tick、dirty 刷新、心跳、OpenWindow 限制上报、优雅 teardown）。Host 重启后按 `AttachedHost(generation, host_pid)` 变化重跑 `prepare_* → register_window(0) → focus_window(0)` 并重新发布 `window_count=1`；同进程重连只 refresh（Slint parity）；每次 redial 使用独立 attachment identity，避免旧连接的 `Detach{pid}` 拆掉新 attach；`shutdown` 有界幂等（1s grace + 最多 2.6s force，中断阻塞 socket），正常关窗实测约 2.1–2.2s；
- **（历史）`Docks` 开关**：Phase 2 曾有 tab-bar 的 `Sessions / Docks / Focus` 开关；Phase 4 已由 D40 工具条与 View 菜单取代并移除该组按钮。旧的 `ToggleRightDock` 本地行为/回退仍保留在 state 中供兼容，但当前主壳不再显示该按钮。

## 设计基础（v2）：AssetSource / 图标 / Theme tokens

Phase 3 主壳 v2 的设计层：`src/assets.rs`（`AssetSource`，内嵌 `ui/icons/svg/*.svg`）、`src/view/icons.rs`（icon helper）、`src/view/theme.rs`（Theme v2）。接线已由 lead 完成：`main.rs` 的 `mod assets;` 与 `application().with_assets(assets::Assets).run(...)`，`view/mod.rs` 的 `pub mod icons;`。**终端字节颜色仍完全由 Host 渲染器决定**，以下只覆盖 shell chrome、菜单/弹层与图标。

### 方向

- 官方 GPUI 示例（`a11y.rs` / `focus_visible.rs` / `popover.rs`）+ Zed 式中性、紧凑、层级清晰：石墨/zinc 中性面 + 单一克制蓝 accent（浅 `#2563eb` / 深 `#89b4fa`），状态色只做 success/caution/critical；不用 Longbridge `gpui-kit`，不沿用 WinUI3/Fluent/Mica token，无自绘标题栏。
- 三层明度：window gutter（`window_bg`）→ chrome（`surface_bg`）→ floating（`menu_bg` / `overlay_bg`）。深色浮层比 chrome 抬一级（`#28282f` on `#202024`）；浅色菜单/弹窗与 chrome 同为白，靠更强 hairline（`menu_border`）+ GPUI `shadow_md`/`shadow_lg` 分层。
- 对比度目标（由测试锁定，见下）：primary 在 gutter/chrome/overlay/menu/menu-hover 面 ≥ 7:1（实际 ≥ 10.3:1，gutter/chrome/menu 上 ≥ 11.5:1）；secondary 在所有面 ≥ 4.5:1（实际 ≥ 6.3:1，gutter/chrome/overlay/menu 上 ≥ 7:1）；muted 在 gutter/chrome/overlay/menu/menu-hover 上 ≥ 4.5:1；`accent_soft`/`selection_bg` 上 primary ≥ 7:1，`accent_soft` 上 secondary ≥ 4.5:1（选中行建议用 `text_primary` 标签；深色亮 accent 下 `selection_bg` 上的 secondary 可低至约 4.48:1）；`accent`/`focus_ring`/`success`/`caution`/`critical` 在 window/surface/menu 上 ≥ 4.5:1（比 WCAG 1.4.11 的 3:1 更严，因为这些 token 也染图标和 11.5px 状态文字）；tooltip 文字 ≥ 12:1；`text_disabled` 是唯一刻意低于 4.5:1 的文字层级（明显比 muted 暗，但仍 ≥ 2.5:1 可读）。

### 图标资产

- `assets::Assets` 实现 `gpui::AssetSource`。49 个 SVG 全部 `include_bytes!` 嵌入（路径相对 `src/assets.rs` 到 `../../../ui/icons/svg/*.svg`），可执行文件离开仓库也能渲染；测试逐字节对比 `ui/icons/svg/*.svg` 磁盘文件，防止 embed 过期或漏图标。资产逻辑路径为 `icons/<name>.svg`；`load` 兼容 `/icons/...`、`./icons/...`，未知路径返回 `Ok(None)`（不干扰字体等可选探测）；`list("icons")` / `list("icons/")` / `list("")` 返回全部 `icons/<name>.svg` 完整路径，其它目录空列表。查询辅助：`icon_names()`、`icon_asset_path(name)`、`icon_bytes(name)`、`ICON_DIR`、`FALLBACK_ICON`。
- 49 个图标：`blank check chevron-down chevron-left chevron-right clear close code connect copy download edit eye file folder globe home link minus more paste pause play plus refresh search session-backup session-bastion session-cloud session-container session-database session-firewall session-mail session-monitor session-network session-proxy session-server session-storage session-vpn session-web session-workstation settings shield sync terminal trash up upload warning`。其中 15 个 `session-*` 为内置会话图标（默认项沿用 `terminal`）；覆盖主壳 v2 清单：terminal, folder, close, plus, refresh, settings, search, more, chevron-down/right, play, pause, connect, copy, paste, edit, trash, warning, sync, check, clear, minus。
- 图标均为 20×20 monochrome line art（单色白描边 `stroke="#ffffff" fill="none"`，或单白填充如 `more`/`play`），无 `<text>`。GPUI 0.3.0 把 `<svg>` 栅格化为 **alpha mask** 再用元素 `text_color` 给 monochrome sprite 上色（`vendor/gpui/src/svg_renderer.rs::render_alpha_mask` + `window.rs::paint_animated_svg` → `MonochromeSprite`），因此**白色源色不限制主题色**，`icons::icon(name, size, theme.hover_bg)` 即可任意 token 染色，无需按主题分文件。新增图标保持单墨色、`fill="none"` 描边、无 `<text>`、20×20 viewBox，并在 `assets.rs` 的 `ICONS` 表加一项。
- `view::icons` helper：
  - `icon(name, size, color) -> gpui::Svg` = `svg().path("icons/<name>.svg").size(px(size)).text_color(color)`。未知 name 在 debug 构建 `debug_assert!`，release 回退 `icons/blank.svg`（留空但不崩 UI）。
  - `known_icon_name(name, fallback) -> &'static str`：把 Host 投影的 icon_name（空值/旧值/未知值）收敛到已嵌入资产，树/Manager/Tab 渲染用它回退 `terminal`。
  - `ICON_SM = 14`（tab 关闭、状态栏 chips、菜单尾部提示）、`ICON_MD = 16`（菜单栏按钮/工具栏/右键菜单行）、`ICON_LG = 18`（空态/overlay 标题）。
  - `icon_button(id, name, icon_size, color, hover_bg, on_click)`：`icon_size + 8` 方形热区（14→22、16→24）、4px 圆角、`cursor_pointer`、hover 背景、`on_click`。**嵌套在可点击 tab 内的关闭按钮**不要直接用它：沿用 `ShellView::ghost_icon_button` 的模式，在 `on_mouse_down` 里 `cx.stop_propagation()`，并带 `role(Role::Button)`/`aria_label`（GPUI 鼠标按下先于 click，父级 tab 的 on_mouse_down 可能先触发）。
  - helper 只设 path/size/color；作为 flex 子项可 `.flex_none()`。模块级 `#![allow(dead_code)]`，尚未接线的 helper 不产生 warning。

### Theme v2

旧字段/方法全部保留：`light()/dark()/from_dark()/from_app_theme()/Default`，旧字段名与类型不变（不重命名、不删除）。新 token 追加在 `Theme` 末尾，当前 `shell.rs` 已用到的 `text_disabled` 已补齐。

| 新 token | 浅色 | 深色 | 语义 / 建议用法 |
|---|---|---|---|
| `menu_bg` | `#ffffff` | `#28282f` | 菜单栏下拉、tab/终端右键菜单、子菜单底 |
| `menu_border` | `#dcdce2` | `#3d3d47` | 浮层 1px 描边（比 `border` 略强） |
| `menu_hover_bg` | `#f2f2f5` | `#303038` | 菜单/列表行 hover（中性，不与 accent 抢层级） |
| `selection_bg` | `#cfddfb` | `#3b4458` | 当前/选中行、打开的子菜单项、多选行（强于 hover、区别于 `accent_soft`） |
| `tooltip_bg` / `tooltip_text` | `#18181b` / `#fafafa` | `#f4f4f5` / `#18181b` | 反色 neutral tooltip |
| `focus_ring` | `#2563eb` | `#89b4fa` | 键盘焦点环/输入框 focus 边（1px 或 1.5px；不可为键盘用户移除） |
| `text_disabled` | `#9898a3` | `#74747f` | 禁用文字/图标（面板禁用项、不可用菜单项；不配 hover） |

旧 token 的主要变化（完整值见 `theme.rs` 的 `light()` / `dark()`）：

| token | 浅 v1 → v2 | 深 v1 → v2 |
|---|---|---|
| `window_bg` | `#f3f4f6` → `#f4f4f5` | `#181825` → `#18181b` |
| `surface_bg` | `#ffffff`（不变） | `#1e1e2e` → `#202024` |
| `overlay_bg` | `#ffffff`（不变） | `#1e1e2e` → `#28282f`（深色浮层抬一级） |
| `border` | `#e5e7eb` → `#e4e4e7` | `#313244` → `#303038` |
| `hover_bg` | rgba(ink, 5%) → rgba(`#18181b`, 6%) | rgba(`#cdd6f4`, 8%) → rgba(white, 6%) |
| `control_bg` / `control_hover_bg` | `#f3f4f6`/`#e5e7eb` → `#f0f0f2`/`#e4e4e7` | `#585b70`/`#6c7086` → `#2c2c33`/`#383840` |
| `input_bg` / `input_border` | `#ffffff`/`#d1d5db` → `#ffffff`/`#d4d4d8` | `#181825`/`#585b70` → `#18181b`/`#3f3f49` |
| `text_primary` / `text_secondary` / `text_muted` | `#111827`/`#374151`/`#6b7280` → `#18181b`/`#3f3f46`/`#666672` | `#cdd6f4`/`#a6adc8`/`#7f849c` → `#e4e4e7`/`#b4b4bd`/`#9999a5` |
| `accent` | `#2563eb`（不变） | `#89b4fa`（不变） |
| `accent_hover` | `#1d4ed8` → `#2157cf` | `#9fc1fb` → `#97bdfb` |
| `accent_text` | `#ffffff`（不变） | `#1e1e2e` → `#000000` |
| `accent_soft` / `tab_active_bg` | `#dbeafe` → `#e0e9fc` | rgba(`#89b4fa`, 18%) → `#353e4f` |
| `success` / `caution` / `critical` | `#15803d` / `#b45309` / `#dc2626` → `#15803d` / `#b45309` / `#c81e1e` | `#a6e3a1` / `#f9e2af` / `#f38ba8` → `#4ade80` / `#fbbf24` / `#f87171` |
| `scrim` | rgba(`#111827`, 35%) → rgba(`#09090b`, 40%) | rgba(black, 50%) → rgba(black, 60%) |
| `terminal_bg` / `terminal_fg` / `terminal_muted` | 不变 | 不变 |

`from_app_theme` 的 accent 派生（v2 取代 v1 的 hover/soft/阈值规则；零 accent 仍回退内置 accent，结果与 `light()`/`dark()` 逐值一致，有测试）：

- `accent_hover`：accent 朝 **`accent_text` 的反方向**混 12%——深 accent + 白字变暗，亮 accent + 黑字变亮。标签在 hover 上对比只升不降（10 个采样 accent × 浅/深都 ≥ 4.5:1 且 hover ≥ rest）。v1 一律向白混，会让浅色下 `#005fb8`+白字从 6.3:1 掉到 3.7:1，也会让深色绿/橙 + 白字 hover 变差。
- `accent_text`：按线性相对亮度 **> 0.179 取纯黑，否则纯白**——0.179 是黑/白字对比相等的 WCAG 交点。v1 用 0.45，会在 `#89b4fa` 上选白字（仅 2.1:1），而深色 base 自己用深色字；v2 下 `#89b4fa` → 黑字（9.97:1），`#005fb8` → 白字（6.31:1），与原测试期望一致。
- `accent_soft` 与 `tab_active_bg`：**柔和 accent wash** = `surface_bg` 混入 14%（浅）/ 20%（深）accent。v1 的 `mix(accent, window_bg, 0.16)` 实为 84% accent 的饱和填充，自定义 accent 下活动 tab / 选中行会变成大色块且标签对比不足；v2 对 10 个采样 accent 均满足 wash 与 surface 对比 1.05–1.8、primary 文字 ≥ 7:1、secondary ≥ 4.5:1。
- `selection_bg`：`menu_bg` 混入 22%（浅）/ 20%（深）accent，比 `accent_soft` 更强一档、与 `menu_hover_bg` 明显不同；选中行文字 primary ≥ 7:1。
- 这一改动是**有意不再镜像** `crates/yshell-ui/src/appearance.rs` 的 hover/soft/0.45 阈值（API 不变，可读性优先）；Host 终端颜色完全不受影响（有测试）。

排版/间距建议（完整表在 `theme.rs` 模块文档，实现时统一套用）：

- 高度：菜单栏 30（指南 32）；tab 条 34（tab 28 + 上下 4 内缩）；状态栏 24；Dock 标题 32；Dock/会话行 26；弹层菜单项最小 28。
- 间距：菜单面 pad 4；菜单项 `4 8`、图标列 16、图标–标签 gap 8、快捷键右对齐且与标签 gap ≥ 24；菜单宽 224–380；tab `0 10`、间距 3；状态栏 `0 10`、chip `0 6`（高 18）、chip gap 6；分隔线 1px `border`，菜单内 margin `4 8`。
- 圆角：4（chip、菜单行、icon button）、6（tab、菜单面、按钮）、8（卡片/overlay）；6px 状态点为 `rounded_full`。
- 字号：正文/菜单项 13；菜单栏标签 12.5 medium；Dock 标题 12 semibold `text_secondary`；详情 12 `text_muted`；状态栏 11.5；tooltip 12；快捷键 11.5 `text_muted`（等宽可用于对齐键位）；正常大小写，不用全大写标题；行高正文约 1.35、单行 chrome 约 1.2。
- 状态分三层：hover `menu_hover_bg`（或 chrome 的 `hover_bg`）→ 打开/选中 `selection_bg` / `accent_soft` → 焦点 `focus_ring`；危险项用 `critical` 文字/图标，hover 仍用 `menu_hover_bg`；禁用用 `text_disabled` 且不给 hover。浮层始终 = `menu_bg` + 1px `menu_border` + shadow，不只换底色。
- 图标尺寸：tab 关闭/状态栏 chips/菜单尾部 14；菜单栏按钮/菜单行/工具栏 16；空态/overlay 18（见 `view::icons`）。

### 测试

`cargo test --offline --manifest-path crates\yshell-gpui\Cargo.toml --target-dir target`

- `view::theme::tests`：14 passed（6 条原有测试原样保留 + 8 条 v2 测试：base 与派生逐值一致、新 token 分层、文字 WCAG、accent/focus/status 非文字对比、任意 accent 的 hover/标签对比、wash 柔和度与可读性、`text_disabled` 层级、零 accent 确定性）。
- `assets::tests`：5 passed（34 个清单/唯一性、与磁盘 SVG 逐字节及 viewBox/无 `<text>` 校验、`load` 路径与未知项、`list` 语义、查询 helper）。
- `view::icons::tests`：2 passed（全部内嵌图标映射 `icons/<name>.svg`、尺寸/热区契约）。
- 全量实测（Phase 6 完成后的最终构建）：**258 passed, 0 failed, 1 ignored**（259 tests；含 lead 并行新增的 menu/state 测试；ignored 为手动真实 Host 重启测试）；`cargo check` 通过，`assets.rs` / `view/icons.rs` / `view/theme.rs` 无 warning；`rustfmt --check` 通过（仅格式化本次三个文件）。
- 运行方式、`cargo xtask` 等仍见下节；本次不涉及 `host_worker` / `terminal_*` / wire / host 的改动。

## 已验证（本机 Windows，2026-12-18/19）

1. **单元/契约测试**
- `yshell-gpui`：**258 passed, 0 failed, 1 ignored**（`cargo test --offline --manifest-path crates/yshell-gpui/Cargo.toml --target-dir target`；ignored 是手动真实 Host 重启测试 `host_worker::tests::real_host_restart_recover_with_the_real_worker`；含 v2 的 menu 6 条、theme 14 条、assets 5 条、icons 2 条）
   - `yshell-gpui-host`：**15 passed, 0 failed**（5 unit + 8 `local_socket` + 1 `reattach_race` + 1 doctest）
- `yshell-gpui-wire`：**22 passed, 0 failed**（17 projection contract + 5 terminal contract）
   - 覆盖包括：键映射/AltGr/死键/剪贴板/滚轮；**Quick Connect 死键 `quick_connect_prefer_text`**（死 accent 不追加、AltGr 保留、非 prefer 走普通路径）与 **IME 文本输入归属门禁 `terminal_content_accepts_keyboard`**（QC/关闭确认 modal/New/无 key handler 均 false）；IME commit adapter/claims_keydown/paste 纯逻辑（ime-2 原有测试）；快照重绘/去重/appearance/空快照清屏/DPI/宽字符；`terminal_pointer` 坐标与手势状态机 15 条；ShellView 的 action 改写（QC Enter/Connect、Docks）；关闭确认的 wire 字段（idle/单标签/批量/details+note/旧 Host 缺字段默认）、state 映射与文案（`Close Session`/`Close Tabs`、单复数、两空格连接）、`dont_ask_again` 仅在可见期间保留/新弹窗重置、`ConfirmCloseTabs`/`CancelCloseTabs` → Host 调用映射、main 的 `host_call_for_action` 把 bool 编成 JSON `Value::Bool`（非字符串）等；state/theme/tunnels 映射；Host worker 启动/重连/Host 重启 bootstrap/AutoCopySelection/有界 shutdown；`reattach_race`；wire 真实形状与错配。
2. **真实端到端（外部临时夹具，仅测试用，不在仓库里）**
   - 夹具：`D:\SDK\go`（`golang.org/x/crypto/ssh`）写的仅监听 `127.0.0.1` 的**真实 SSH 协议测试服务**（确定性交互壳，支持 PTY/window-change，输出含 ANSI 与中文；**不是**产品后端/OS PTY）；`ssh-keygen` 新建临时 RSA 客户端密钥 + ECDSA host key，fingerprint 预置进临时 `known_hosts.toml`；保存会话在 `sessions/GPUI E2E/gpui-smoke.toml`（临时配置里另加了两条 tunnel forward 用于 UI 验证）。
   - 用**当前分支构建的真实 `target/debug/gterm.exe --host`** + `target\debug\gterm-ui-gpui.exe --config-dir <临时目录>`（当前统一构建到仓库根 `target/`；早期记录里的 `crates\yshell-gpui\target\debug\gterm-ui-gpui.exe` 是旧构建路径，已过时）；第二个零窗口 helper Shell 通过现有协议 `activate_saved_session_tree_node(saved-gpui-e2e)`。
   - 测到：`auth_ok (ssh-rsa)`、`handshake (libssh2_1.11.1_DEV)`、`pty_req 102x39`、`shell_start/shell_ready`、`window_change 102x39`；Host 投影 `connected`；snapshot **102×39 = 3978 cells**，文本含中文/ANSI；`send_active_terminal_input("hello\r")` 后快照与画面出现 `hello from yshell GPUI e2e SSH fixture`。
   - **鼠标（verifier 用窗口消息/快照/剪贴板，独立复测）**：拖选 `hello` → 选区高亮 + 剪贴板写入；`terminal_auto_copy=false` 时高亮但剪贴板保持哨兵值；双击选词 `from` 不自动复制；单击清选区；三击清选区；拖到左 Dock/窗口外释放 clamp 正确并自动复制；窗口 1296→1000（72×39）后选词 `yshell` 正确，恢复 102×39 后再选 `hello`；QC 覆盖时拖拽不启选区、Esc 关闭并回到终端；选区后普通键入仍到达 PTY。上述完整矩阵在 23:14 build 验证；**verifier 在 01:21:17 build（含 modal/IME 改动）上又补跑拖选 `hello`（高亮/剪贴板写入正确）并随后 keydown `rows`+Enter 成功、无 `rowsrows`，确认鼠标拖选/键盘共存正常**。
   - **Quick Connect P0**：Enter 与 Connect 两条路径均不再 panic/abort；Host 收到 `handle_quick_connect` 并转到 connecting（修复快照见下“问题/缺口”）。
   - **Quick Connect 快速输入（P1-1 已复）**：本机新构建用 PostMessage 以 40ms/字符向 QC 输入 `a,b,c,d,e,f,g,h,i,j`，Host 投影 `quick_connect_input_text` 为完整 `abcdefghij`（不再丢 `f`）；随后 Enter 后 `status_text = "Connecting to user@abcdefghij:22 ..."`、`active_tab_mode_text = terminal`、QC 隐藏，壳无 panic/abort。
   - **关闭确认（P1-2 已复，本机 E2E，2026-12-19 00:49–00:56）**：真实 Host + 真实 SSH 夹具（74×39）+ `target\debug\gterm-ui-gpui.exe`（00:46:45 构建）。`call.exe request_close_tab tab-70338589` 触发 Host `close_tabs_confirm_visible=true`（`single=true, name_text="gpui-smoke", count=1, active_count=1`，`details` 3 行 + `note_text`）；窗口用 `PrintWindow` 截图确认模态：标题 `Close Session`、红色正文 ``Close `gpui-smoke`? Its active connection will be disconnected.``、3 条 bullets、note、`Don't ask again`、`Cancel`/红色 `Close`，整窗 scrim（截图在 `%TEMP%\yshell-gpui-e2e\out\task12\confirm-visible.png`）。用窗口消息实测：① 模态期间发 `x` + **Enter** → 投影仍 `close_tabs_confirm_visible=true`（Enter 不确认），随后 **Esc** → Host `status_text="Canceled the tab close confirmation."`、`close_tabs_confirm_visible=false`、tab 仍 connected；终端快照/画面没有出现 `x`（键盘未泄漏）；② 点 **scrim** → cancel；③ 点 scrim 后面标签条的 **`+`**（client 142,15）→ 只 cancel、未打开 QC/新标签（`tab_count=1, active_tab_mode_text=terminal`，证明鼠标 stop_propagation）；④ 点标题 **×** → cancel；⑤ 勾选 **Don't ask again** → 截图变蓝勾选；点 **Cancel** → cancel 且 `settings_confirm_close_session` 仍 true；重新触发时复选框恢复未勾选；⑥ 点 **Close**（未勾选）→ Host `confirm_close_tabs_with([false])`，``status_text="Closed tab `gpui-smoke`."``、`tab_count=0`、`tabs=[]`，壳显示 `No tabs open` 且进程存活、stderr 无 panic；⑦ 重开连接后勾选 **Don't ask again** 再点 **Close** → `settings_confirm_close_session=false` 且 `config.toml` 持久化为 `confirm_close_session = false`、tab 关闭（随后已用 `set_confirm_close_session [true]` 恢复 true 并重新激活连接，供 verifier 复测）。
   - **关闭确认 verifier-2 独立复测（2026-12-19 01:0x，00:46:45 build / sha D8B493473A07，隔离 config/端口 56231，截图 `%TEMP%\verifier-2\e2e\flows\`）**：**单标签 + 批量 + QC 同屏全部通过，未发现 task-12 bug**。单标签：真实点 gpui-smoke × → 投影/模态/键盘/鼠标/checkbox/Cancel/Close 全部与上述一致（`11-close-confirm-single.png`、`14`/`15` checkbox 状态）；未勾 Close → ``Closed tab `gpui-smoke`.``、tab_count 2→1、setting/config 仍 true；勾选+Close → tab_count 0、`settings_confirm=false`、config `confirm_close_session=false`，随后恢复 true。**批量**（2 标签：connected gpui-smoke + QC New Tab active）：`call request_close_tabs all` → `single=false, count=2, active_count=1`、details 3 行 + note；模态 `Close Tabs` + `Close 2 tabs  1 of them has an active connection and will be disconnected.`（`19-batch-confirm.png`）；Cancel → 仍 2 标签、QC 仍在；再触发点 Close → `Closed 2 tab(s).`、`tab_count=1`（Host 按 all 重开 New Tab，`active_tab_mode=new, qc_visible=true`）、setting/config 仍 true、壳存活、stderr 空（`22-after-batch-close.png`）。**QC+confirm 同屏**：批量模态叠在 QC 上正常；`x`+Enter → `qc_input` 仍 `""`、`close_confirm=true`（键盘被模态吞、不泄漏 QC）；Esc 只取消模态、`qc_visible=true` 保留；再 Esc 才关 QC 回 terminal connected。关窗：WM_CLOSE 2063ms 内 GPUI+Host 退出、bridge 删除、stderr 0 字节。P0 Enter/Connect 与 task-14 快速输入也在该 build 复测通过（40ms `abcdefghij` 完整；Enter `user@abcdefghij:22`；`hello`+Connect → `user@hello:22`；无 panic）。
   - **IME commit-only 接线 / 防双打（task-13，本机 + verifier E2E，2026-12-19 01:21–01:45）**：新构建 `target\debug\gterm-ui-gpui.exe`（01:21:17）+ 真实 Host/SSH 夹具（74×39）。① PostMessage **仅 WM_KEYDOWN** 输入 `hello`+Enter → 快照 `gpui-test@中文终端:~$ hello` 只出现一次、fixture 输出一次（`claims_keydown` → `cx.stop_propagation()` 生效；若未 claim，Windows 消息泵的 `TranslateMessage` 会生成 `WM_CHAR` 再经 `replace_text_in_range` 二次发送）；Backspace 正常。② 直接 PostMessageW **WM_CHAR** `Z`、`中` + keydown `x` + Enter → 快照 `gpui-test@中文终端:~$ Z中x`：`WM_CHAR` 经 `EntityInputHandler::replace_text_in_range` → `send_active_terminal_input`（raw UTF-8，中文正常）只发一次，keydown 字符也只发一次；壳无 panic/stderr（复现工具发非 ASCII `WM_CHAR` 必须用 `PostMessageW`，`PostMessageA` 会按 ANSI 截断中文；这是 Win32 A/W 差异，不是 GPUI bug）。③ `call.exe open_quick_connect` 打开 QC，keydown `a,b,c` → 投影 `quick_connect_input_text="abc"`；Esc 关闭 QC 回 terminal，终端快照无 `abc`（QC 键盘不泄漏，`stop_propagation` 生效）。④ 关闭确认 modal 下 WM_CHAR `Q` + Enter → 仍 `close_tabs_confirm_visible=true`、tab 仍 connected；Esc → cancel（IME handler 不影响 modal 吞键）。verifier 独立复测通过（`flows\01–19`），E2E 结束 WM_CLOSE 退出、stderr 0 字节、进程已清理。**未实机验证：真实微软拼音/日文 IME 的组合/提交/取消、候选窗定位（`bounds_for_range` 只是占位 caret，未跟踪 Host 光标）、`unmark_text`（Windows 后端不调用）、QC 字段自身的 IME commit、真实 AltGr/死键键盘布局（仅纯逻辑单测）。**
   - **Host 重启**：杀掉自启 Host + session worker 后立刻启动 Host B；壳存活（仅一条瞬时 tick 连接拒绝 error），投影切到新 Host 的 1 个 New Tab（QC 可见、vp 0）；helper 重新激活后恢复 terminal `connected`、102×39，fixture 出现新 `auth_ok/pty_req/command hello`。
   - **Tunnels / Theme / Docks**（本机 lead 复测）：真实投影两行 `Local :18080` / `Dynamic :11080`（Idle，endpoint 摘要），显示在 Tunnels 面板（见首图）；默认 system 模式下 OS 为深色时解析为深色主题；调用 Host `update_settings_appearance_mode [1]` + `update_settings_appearance_accent [5]` 后窗口变为浅色 + 橙色 accent（第二图），终端颜色不变；在**全新无右面板配置**下点 `Docks` 一次，Host 打开 Tunnels，PTY 只发生一次 102→74 列 resize（无 74↔102 回弹），Tunnels 显示真实行。
   - 进程稳定性：上述期间 `gterm-ui-gpui`/Host 均响应，stderr 无 panic；WM_CLOSE 后两者退出、bridge 文件删除。**真实微软拼音/日文 IME、Ctrl/Shift/Alt 组合键、DPI≠1、多窗口/OpenWindow 真实 Host 尚未 E2E**（见下）。

说明：本机使用 GNU 工具链 + Windows SDK 的 `fxc.exe`（`D:\SDK\win-sdk-fxc`）构建 GPUI；正式采用应按 GPUI Windows 文档使用 MSVC 工具链与 Windows SDK。当前 `cargo build` 仍有若干 unused warning（保留给后续接线的 API/仅测试使用），尚未做 clippy `-D warnings` 门禁。

## 代码边界

| 路径 | 作用 |
|---|---|
| `crates/yshell-gpui/` | GPUI Shell `gterm-ui-gpui`；根 workspace 成员（Stage C）。`main.rs`（窗口/pump/动作/指针/输入接线）、`host_worker.rs`（Host I/O、bootstrap、重连、有界 shutdown、AutoCopySelection）、`terminal_frame.rs`（Host 快照→渲染器→GPUI 图像、尺寸、投影→`ShellState`）、`terminal_input.rs`（纯键映射/IME 适配/滚轮）、`terminal_pointer.rs`（纯指针几何与手势）、`view/`（`ShellView`、`state.rs`、`theme.rs`） |
| `crates/yshell-gpui-host/` | 现有 Host Shell IPC 的阻塞式客户端（协议不变），不依赖 Slint/GPUI；`AttachedHost`、connection identity、可中断 shutdown、`tests/reattach_race.rs`、`examples/host_restart_probe.rs`；根 workspace 成员（Stage C） |
| `crates/yshell-gpui-wire/` | Host 投影/终端快照的 serde 只读切片：tabs、session tree、Quick Connect、Tunnels rows、AppTheme、terminal viewport/selection 等；根 workspace 成员（Stage C） |
| `spikes/gpui-poc/` | 更早的静态帧 PoC，仅作历史记录 |

数据流：Host（权威）→ `get_projection` → `ShellProjection` → `state_from_projection` → `ShellView`；
`get_terminal_snapshot` → `TerminalPainter`（`yshell-terminal` 渲染）→ `TerminalSlot::Image`（逻辑尺寸 + 背景 + cell metrics + BGRA 纹理）；
鼠标 → `TerminalPointer` → Host `*_selection_at_fast` / `select_word_in_active_terminal_at_fast` / `finish_active_terminal_selection_fast` + `AutoCopySelection`；
键盘/IME → keydown `map_key`（`claims_keydown` 防 WM_CHAR 双打）与 `EntityInputHandler`（IME commit → `send_active_terminal_input`；平台粘贴 → `paste_text_into_terminal`）→ worker → Host；
用户意图 → `ShellAction::suggested_host_call()` / `ShellView::dispatch` 的显式改写（QC Submit 携带 input；空右面板 Docks 改 `toggle_panel_visible(["tunnels"])`）→ `main.rs::host_call_for_action`（`ConfirmCloseTabs` 特判为 JSON `Value::Bool` 的 `confirm_close_tabs_with([dont_ask])`，`CancelCloseTabs` → `cancel_close_tabs`）→ worker → Host；每次 UiCall 后强制重新读取投影，UI 不直接改 Host 状态。

Host、`yshell-app`、协议代码在本阶段**没有改动**。

## 构建与运行

当前机器的便携 SDK 布局：Cargo 在 `D:\SDK\rustup`，Go 在 `D:\SDK\go`，`fxc.exe` 在 `D:\SDK\win-sdk-fxc`。GPUI 构建需要 `GPUI_FXC_PATH` 指向 `fxc.exe`，并让 MSYS2 的 `ld` 在 PATH 中：

```powershell
$env:CARGO_HOME='D:\SDK\cargo-home'
$env:RUSTUP_HOME='D:\SDK\rustup'
$env:GPUI_FXC_PATH='D:\SDK\win-sdk-fxc\fxc.exe'
$env:PATH='D:\SDK\rustup\toolchains\stable-x86_64-pc-windows-gnu\bin;D:\SDK\msys64\ucrt64\bin;D:\SDK\msys64\usr\bin;D:\SDK\win-sdk-fxc;' + $env:PATH

cargo test --offline --manifest-path crates/yshell-gpui/Cargo.toml --target-dir target
cargo build --offline --manifest-path crates/yshell-gpui/Cargo.toml --target-dir target
cargo test --offline --manifest-path crates/yshell-gpui-host/Cargo.toml
cargo test --offline --manifest-path crates/yshell-gpui-wire/Cargo.toml
```

运行（先用现有入口起 Host，再用 GPUI 壳附着；**不要**同时启动默认 `gterm` 让它再拉起 Slint 壳）：

```powershell
# 1) 已构建的现有 Host-only 入口
target\debug\gterm.exe --host --config-dir <config-dir>
# 2) GPUI Shell（按上面的 --target-dir target 构建后的新壳）
target\debug\gterm-ui-gpui.exe --config-dir <config-dir>
```

`crates/yshell-gpui/Cargo.toml` 使用 `gpui = "=0.3.0"` / `gpui_platform = "=0.3.0"`，并用 `[patch.crates-io]` 指向 `vendor/gpui` 与 `vendor/gpui-macros`。`vendor/gpui` 与 crates.io 0.3.0 内容一致；`vendor/gpui-macros` 只把 `str::trim_prefix`（在当前 GNU stable 1.100.1 上不稳定）换成等价的 `strip_prefix`。如果改用满足条件的 MSVC 工具链，应优先去掉 patch 并锁定官方发布版本。

## 尚未完成 / 已知缺口

- **还不是默认 UI / 未接入发布**：没有根 workspace 成员、`xtask` 构建、打包或 Host 启动路径；`gterm` 仍 spawn Slint `gterm-ui`。Windows-only 验证，其他平台未测。
- **P1-1（已复，verifier 独立复测通过）Quick Connect 快速输入丢字符**：此前约 40ms/字符或慢 Host 时，Host 最终拿到更短 target（`hello`→`helo`，`a..j`→`abcdeghij`）。现已引入本地 pending input：旧前缀 echo 不回退本地、匹配 echo 清除 pending、无 pending 时接受 Host 清空/缩短/替换，提交/关闭/切换标签时清 pending；`terminal_frame.rs` 与 `state.rs` 有对应竞态/边界单测，本机 40ms 连打 `abcdefghij` + Enter 复测通过（见上）；verifier-2 在 00:46:45 build 独立复测 40ms `abcdefghij` 完整、Enter/Connect 无 panic（见上）。
- **P1-2（已复，verifier-2 独立复测通过：单标签/批量/QC 同屏）已连接标签的关闭确认**：`yshell-gpui-wire` 补齐 `close_tabs_confirm_*`（含 `details`/`note_text`）；`terminal_frame.rs` 映射进 `CloseTabsConfirmState`；`view/shell.rs` 在 `close_tabs_confirm_visible` 时渲染整窗 scrim + 模态卡片（标题/正文按 Slint TextFormats，Host details/note 原样，`Don't ask again` 勾选、Cancel/Close、标题 ×；Esc / 遮罩 / Cancel / × 都 `cancel_close_tabs`，Enter 不确认，键盘不泄漏到终端/QC，鼠标 stop_propagation，模态期间滚轮/终端鼠标失效）；`main.rs::host_call_for_action` 把 `ConfirmCloseTabs { dont_ask }` 编成 `confirm_close_tabs_with([Value::Bool])`（不是字符串）。本机真实 Host + 窗口消息 E2E 通过，verifier-2 独立复测单标签、批量（2 tabs，Cancel 保持、Close 后 Host 重开 New Tab）、QC+confirm 同屏全部通过（见上）。已知边界：① 全局 `Ctrl+Q` 是 App 级 key binding，模态期间仍会触发 Quit（Slint 是禁用主窗所以不会；未在本次拦截，非终端泄漏）；② 模态期间底层元素 hover 仍可能命中（点击已由 scrim/stop_propagation 拦住并实测；未加 `.occlude()`）；③ 复选框 `dont_ask_again` 是 view-local（新弹窗重置，Host 投影无字段），符合 Slint 当前行为；④ 弹窗保持到 Host 投影清除（不乐观隐藏）。`task-12` 完成并由 verifier-2 独立复测通过。
- **P2-2（中低）Saved 行点击要求认证，但无认证弹窗**：Quick Connect 的 Saved 行点击会 `handle_quick_connect(target)`，Host 对该类 target 会要求输入凭据；GPUI 尚无认证/密码/host-key 弹窗，所以新标签会变 failed。**Sessions 树激活**（带保存的 auth）可用；从 Saved 行重新连接要等认证弹窗迁移。
- **IME/键盘（task-13 已接线，commit-only）**：`ShellView` 已实现 `EntityInputHandler` 并在 workspace canvas paint 注册 `window.handle_input`；`main.rs` keydown 已调用 `claims_keydown` → `stop_propagation` 防 WM_CHAR 双打；平台 paste 走 `paste_text_into_terminal`；QC 死键已复（非 AltGr prefer 键只消费不追加），QC 响应 `stop_propagation`。本机 PostMessage E2E 已验证：仅 WM_KEYDOWN 的 `hello` 只发送一次；WM_CHAR `Z`/`中` 经 commit 路径只发一次（中文正常）；QC keydown 输入不泄漏；modal 下 WM_CHAR/Enter 被吞、Esc 取消（见上）。**仍未实机验证**：真实微软拼音/日文 IME 的组合/提交/取消、候选窗定位（`bounds_for_range` 只是 workspace 底部占位 caret，未跟踪 Host 光标）、`unmark_text`（Windows 后端不调用）、QC 字段自身的 IME commit（QC 只有 keydown 路径，无独立 IME handler）、真实 AltGr/死键键盘布局、Ctrl/Shift/Alt 组合键、Ctrl+C/Ctrl+V/Ctrl+Shift+C/Ctrl+Q/Shift+Insert/滚轮 的真实输入 E2E；不实现内联 preedit 视觉（沿用 Slint 无 preedit，是否要 preedit/候选框定位仍需产品确认）。
- **主壳/终端交互仍缺（Phase 4 之后）**：已实现顶部菜单栏、标签右键、终端右键常用项、Sessions 工具栏、状态栏 chips、About、Settings v1（7 分区）、Auth（password/host-key/master unlock）、D40 工具条（5 按钮）、6 个菜单快捷键、↑/↓/Enter 导航与 hint footer。仍缺：终端右键的 Copy Current Line/Copy Screen/Select Screen/Logging/Sync/Transfer、三击选整行、滚动条/查找栏/超链接/平滑滚动、完整快捷键/Alt 助记符、独立 OS 工具窗（当前 in-shell modal）、i18n（当前英文硬编码）、Settings MCP Port/API key 文本输入与自由文本编辑、Auth 多方法/Key-only/Challenge-only、D40 拖拽/LeftBottom/持久化、标签重命名、分屏、多窗/迁窗、窗口级关闭确认、Session Editor、Sessions Manager、SFTP/Transfers/Quick Commands 真实内容、Find、Logging 等。详见 `docs/design/design-history.md`、`docs/design/main-shell.md` §15 与 `docs/migration/gpui-migration-plan.md`。
- **分屏未迁移**：只画活动 pane 的 `get_terminal_snapshot(window, false)`；副 pane 位图/分屏拖拽/Host secondary snapshot 未接（Slint 副 pane 位图也是既有限制）。
- **主题**：已接 Host app theme mode/accent + OS 深色/浅色（`Window::appearance()`）；浅/深色 chrome 的色值仍是 GPUI 示例风格适配，需用户确认视觉方向。Host 终端自身颜色/字体由快照 appearance 驱动；自定义字体路径、缩放/主题管理页未迁移。
- **其余 UI 域仍未迁移**：Settings、Session/Folder Editor、SFTP 双栏/传输/冲突/属性、Quick Commands、私钥/代理/主题/Host Keys/日志、认证与主机密钥弹窗、完整上下文菜单项、拖放、AccessKit/无障碍、快捷键表、i18n 文案库、Reduce motion 等仍只在 Slint UI。右侧 Docks 目前只渲染 Sessions/Tunnels；SFTP/Transfers/QuickCommands 仍是真实空态/未迁。
- **单窗口**：只拥有 Host window `0`。Host 收到第二窗口请求时，worker 只上报限制并维持 `window_count = 1`；没有多窗、标签迁窗、窗口关闭确认（标签级关闭确认 P1-2 已复；窗口级确认仍未迁）。
- **Host 断连边界**：3 次连续 tick 失败仍按 Slint 语义退出且不自动重启 Host；Host 长时间停机需外层 ensure；重连瞬间旧 attachment 条目未清时 Host `tick.window_count` 可能瞬时为 2（worker 忽略；已记 `host-ipc-2` 报告）。Slint Shell 自身仍有“重启不重跑 bootstrap / 同 pid stale Detach”缺陷（不在写范围）。
- **Host/SSH 快速连续输入的间歇失败（P2，先于 task-13 存在，非 GPUI 改动）**：verifier 在 01:21:17 build 与 task-13 之前的旧 build（23:57:13）都偶发复现：快速连打 + Enter 后活动 SSH 会话报 `The active live shell failed: Io: failed while reading SSH stdout: transport read ([Session(-43)] transport read)`，fixture 记 `channel_close`，tab 变 failed、壳存活，helper 重连可恢复；同一序列重试或分步输入可成功。疑似 Host/session-worker 的 `yshell-ssh`/libssh2 读写并发或测试夹具的间歇问题；GPUI 两版都只发送相同的 `send_active_terminal_key_fast` UiCall，`claims_keydown`/IME 与此无关。建议单开 Host 侧任务调查；不影响 GPUI 侧接线结论。
- **P3**：运行时终端解码用 `yshell-gpui-host::wire::WireTerminalSnapshot`，`yshell-gpui-wire::terminal` 仅合同测试/未接运行时，两个类型可能漂移；后续统一。
- **测试夹具没有提交**：真实 SSH 服务、helper、临时密钥只在 `%TEMP%` 用于本轮验证；仓库里没有可复现的 E2E 脚本。
- **编译 warning**：约 10 条未使用 API/变体（保留给后续接线或仅测试使用）；尚未做 clippy `-D warnings`。

## 需要产品 / 用户确认的点

1. **视觉方向**：现在跟随 Host app theme（system/light/dark）+ accent，OS 深色会解析成深色；中性 surface 色值仍是官方示例风格适配，不是官方设计系统。请确认是否接受这一视觉基线。
2. **标题栏**：当前用系统原生标题栏；是否要改成 GPUI 自绘标题栏/自定义窗口按钮。
3. **IME**：commit-only 已接线（沿用现有 Slint 无 preedit，composition 只跟踪不发送/不绘制；`bounds_for_range` 用 workspace 底部占位 caret，未跟踪 Host 光标）。是否足够，还是需要内联 preedit / 按真实终端光标定位候选窗？
4. **右键菜单的后续项**：v2 第一批已做终端/标签右键的常用项；是否补 Copy Current Line / Copy Screen / Select Screen / Logging / Sync / 三击选行等，按 Slint 行为与优先级确认。
5. **迁移顺序与默认切换**：P1 修复之后先迁哪块（多窗 / Settings / SFTP / Tunnels 启停 / 会话编辑…），何时让 GPUI 取代 Slint 成为默认 `gterm-ui`（涉及 workspace、打包、Host spawn 和回退策略）。
6. **快捷键/焦点细节**：`Ctrl+Q` 等全局快捷键、QC 与终端焦点切换、对话框 Esc/遮罩规则需逐项对照 Slint 确认。

## Phase 5（2026-12-19 12:55–13:15）：Saved Sessions 右键操作 + Settings 七分区

### 5.1 Saved Sessions 右键菜单 / 重命名 / 删除 / 复制

- **根/空白区右键**：New Folder...（根下）、New Session...（禁用，Session Editor 未迁）、Refresh、Expand All、Collapse All。
- **文件夹行右键**：New Session Here...（禁用）、**New Folder Here...**（`create_saved_folder_in_parent([parent_id, name])`，创建子文件夹）、Rename...（本地文本提示框 → `rename_saved_folder([id, name])`）、Delete...（本地破坏性确认 → `delete_saved_folder([id])`）、Expand/Collapse All。
- **已保存会话行右键**：Connect（`activate_saved_session_tree_node`）、Open in New Tab（先 `select_saved_session_by_id` 再 `open_selected_saved_session_in_new_tab`）、Rename...（`rename_saved_session([id, name])`）、Duplicate（先选中再 `duplicate_selected_saved_session`）、Update from Active Session（先选中再 `update_selected_saved_session_from_active`，需 has_active_session）、Delete...（先选中再 `delete_selected_saved_session`，带确认）、Edit...（禁用）。
- 本地文本提示框（380px）：New Folder / New Folder Here / Rename Folder / Rename Session 共用；输入明文、过滤控制字符、最长 120；Enter/Create/Rename 提交；Esc/Cancel/×/遮罩取消；空输入禁用；Ctrl+V 粘贴；不乐观伪造行。破坏性确认（440px）：Esc/Cancel/×/遮罩取消，Enter 不确认，红色 Delete 按钮才提交。**2026-12-25 起 New Folder / New Folder Here 改走 Folder Editor 新建模式（见 §12.2）；Rename Folder / Rename Session 仍用文本提示。**
- E2E（13:07:38 build，真实 Host + SSH 夹具）：文件夹右键菜单；New Folder Here → `child` 创建在 `GPUI E2E` 下（状态 `Created folder ... under GPUI E2E.`）；Rename Folder `testf folder`→`renamed`；Delete Folder `renamed`；Rename Session → `smoke2`；Duplicate → `Duplicated saved session ... as saved-session-84454154.`。Delete Session / Update from Active / Open in New Tab 已由 verifier-4 r3 独立验证（selection 链正确、Enter 不确认、Host 关闭被删 profile 的 tab 属预期）。
- 修复：文本提示框提交按钮曾漏挂标签（空蓝色方块）；已补 `.child(submit_label)` 并重拍 New Folder 截图（Create 可见）。

### 5.2 Settings 七分区（General / Appearance / Terminal / Security / MCP / Advanced / SFTP）

- **MCP**：Enable MCP（`set_mcp_enabled`）、Listen Local/LAN（`set_mcp_listen_lan`）、View/Control user connections、Auto-approve control（对应 Host setter，全部立即落盘）；Port 只读（`settings_mcp_port_text`，注明 config.toml）；API key 只显示 "Configured (hidden)/Not set"（不渲染明文），Generate key（`generate_mcp_api_key`）/Copy key（从投影写剪贴板，仅 enabled 且已配置）；`status_text` kind 映射可读状态 + `boundaries_text`；`host_config_text` 只读 mono 块；页脚注明 MCP 立即持久化、Save 仍保存其他分区。
- **Advanced**：Scrollback lines（100..=1,000,000，步长 1000）/ Max scrollback cells（100,000..=100,000,000，步长 100,000）用 −/+ 步进；非法/越界/空值按钮禁用且不覆盖 Host；发送 `update_settings_scrollback_lines`/`update_settings_scrollback_max_cells`（String 草稿，随 Save 落盘）；Reset terminal defaults；Debug logging / Language 只读；Debug log dir 因 wire 缺 `settings_debug_log_dir_text` 暂以脚注说明，未显示绝对路径。
- 测试：`yshell-gpui` **196 passed / 0 failed / 1 ignored**（settings 20 条、menu 8 条等；原 191 → 196）；wire 20；host 15；最终构建 **13:11:14**（sha256 `44490F22C9035BA0...`）。
- **verifier-4 r3 独立复测通过**：根/文件夹右键菜单、Open in New Tab/Update from Active/Delete Session（selection 链正确、Enter 不确认）、MCP Enable/Listen/View/Control/Auto-approve 立即落盘与 View↔Control 联动、Generate/Copy key（剪贴板 20 字符、不泄明文）、Enable off、Advanced 步进 Save/Close/Reset defaults、19 张截图无黑边、docs 同步。**未验证**：MCP 启动成功/端口占用文案。verifier-4 r3 时 `gterm-mcp-daemon.exe` 为 2026-11-27 旧构建，Enable 报 `Failed: MCP daemon exited unexpectedly`（失败态 UI 正常）；lead 已用 `cargo build --offline --bin gterm-mcp-daemon` 重建（13:29:21），再开 Enable 能启动 `gterm-mcp-daemon` 进程，但快速检查 >10s 状态仍为 `MCP enabled. Starting local endpoint…`（未确认 ready；未测端口占用）；右键菜单 ↑/↓/Enter；120 字符/控制字符过滤实测；步进边界；QC 打开时 Ctrl+, 被 QC 吞（既有设计，Esc 后或 File→Settings 可用）。

## Phase 6（2026-12-19 14:45–15:15）：Auth 多方法提示四场景 + Session Editor v1

### 6.1 Auth 多方法提示（`auth_prompt_*`）

- `AuthView` 新增 24 个真实 `auth_prompt_*` 字段（wire 22 tests）；`AuthModal::AuthPrompt` 优先级 **master > host-key > password prompt > auth prompt**；保留旧三模态。
- 四场景：**password-only / multi-method（Password | Public key | Keyboard interactive）/ key-only+ssh-agent / keyboard-interactive 多问题多轮**。
- Password：本地遮蔽 buffer；每键/提交前发完整值 `update_auth_prompt_password`；Enter/Connect 先 sync 再 `submit_auth_prompt`；本地非空决定 enabled（Host `password_text` 恒空、flag 落后 IPC）；Remember 只读（Host 无 toggle ui_call）。
- Public key：`auth_prompt_key_options` 列表（label/detail/selected；点击 `select_auth_prompt_key([i])`）、`selected_key_label`、ssh-agent 开关（`toggle_auth_prompt_use_agent([bool])`，开启时 key/passphrase 禁用）、passphrase 遮蔽本地 buffer（`update_auth_prompt_passphrase`）；Submit 用 `auth_prompt_publickey_submit_enabled`；`submit_auth_prompt`。
- Keyboard-interactive：`challenge_name`/`instruction`、每 prompt 文本 + 答案（echo=false 遮蔽 / true 明文）、焦点 Tab/Shift+Tab/↑↓、轮次 N/M + Final round、`update_auth_prompt_keyboard_answer([index, full])`；**非末轮 Continue 与末轮 Connect 都走 `submit_auth_prompt_keyboard_round`**（Host `submit_auth_prompt` 对 keyboard 会拒绝）；`auth_prompt_keyboard_submit_enabled`；`has_usable_method=false` 显示 problem 且无提交。
- 真实 E2E（auth-5，15:00:24 build 已含）：真实 SSH 夹具 password 认证失败 → Host `auth_prompt_visible=true`（multi-method，problem 横幅）；PostMessage 输入 `hunter2` → 7 圆点、Host `submit_enabled=true`；Enter → `auth_ok detail=password`、connected、prompt 关闭；再次触发 + Esc → `cancel_auth_prompt`。截图 `shell-v2-auth-prompt*.png`。**verifier-4 r4 补充实机**：multi-method password 错误重试成功、Public key 段/ssh-agent 开关/方法切换、Esc；**未实机**：password-only、key-only（key 选择/passphrase）、keyboard-interactive 多轮、Remember（只读）、×/遮罩、auth_prompt 下 WM_CHAR/IME/paste 门禁；无 Browse。
- 测试：auth_dialogs **45 passed**（原 20 + 25）；全量 **258 passed / 0 failed / 1 ignored**。

### 6.2 Session Editor v1（新建/编辑已保存会话）

- 新文件 `view/session_editor.rs`（3304 行）：整窗 scrim + 720×640 卡片；标题 New/Edit Session；Folder 只读；General（Name*/Host*/Port*；Username 于 2026-12-25 移到 Authentication，见 §11.3）；Auth method 4 段（Password / Private key / SSH agent / Keyboard-interactive，点击 `set_editor_auth_method_*`）；Password 遮蔽（`has_stored_password` 时 Stored password + Leave blank to keep；键盘交互复用 Password 作为 saved response）；Private key 托管 key 列表（`select_editor_key([i])`）+ legacy key path + passphrase 遮蔽；SSH agent 说明；v1 脚注（proxy/tunnels/login script/terminal style/icon/notes 未做）。
- 保存：本地校验（name/host 非空、port 1..=65535、password/key 条件、selected_key_missing 阻断）→ 依次发 `update_editor_name/host/port/username/password/passphrase` 全量 + `save_editor_to_saved_session`；pending 防重复；只在投影 `editor_modal_visible=false` 关闭；失败/6s 超时保持打开并显示错误，可重试；编辑/切方法/选 key 清错。
- 关闭：Esc/×/遮罩/Cancel → `request_close_session_editor_modal`；dirty 时 Host `editor_discard_dialog_visible=true` → 第二层 scrim + 420px "Discard Changes?"；Cancel→`cancel_discard_session_editor`，红色 Discard→`confirm_discard_session_editor`；**Enter 不确认破坏性**；Esc/遮罩 → Cancel（安全）；pending 时 Esc 无效。
- 键盘：所有键消费；可打印/Backspace/Space/Tab/Shift+Tab/↑↓/Ctrl+V/AltGr/死键；密码/口令不渲染明文、aria masked、State Debug 脱敏、关闭清空；不泄漏终端/QC。
- 菜单/右键接入：File→New Session 启用（`NewSession` → `start_new_saved_session_editor`）；文件夹右键 New Session Here（`NewSessionHere` → `start_new_saved_session_editor_in_folder([folder_id])`）；会话右键 Edit…（`EditSavedSession`：先 `select_saved_session_by_id` 再 `load_selected_saved_session_into_editor`）；Session 菜单 Edit Session（`EditSelectedSavedSession`，has_saved_selection）。
- E2E（editor-5 + lead，15:00/15:07 build）：New Session 卡片/空字段 Save 禁用；键入 edtest/localhost/tester → 投影更新、dirty、Save 启用；Esc → Discard Changes?、Enter 不确认、Esc 回编辑；主编辑器 Enter → 保存 `saved-session-86430916`、树新增 edtest、磁盘 `sessions/Saved Sessions/edtest.toml`；Edit legacy-key 会话预填 + Private key 空态/legacy path/passphrase；Password 分段 → 输入 hunter2 → 7 圆点 → Save 落盘（toml 仅 secret_key 无明文）；重开 stored password → 留空 Save 保留 secret_key；Cancel/红色 Discard 丢弃草稿；lead 验证 File→New Session 打开、会话右键 Edit… 预填并关闭。截图 `shell-v2-editor-*.png`。
- **未做/未验证**：托管 key 列表真实 E2E（夹具无 managed key）、Save 被 Host 拒绝真实路径、Keyboard-interactive 保存、Agent 真实连接、多 key/小窗口滚动、Save & Connect/Auth Test、proxy/tunnels/login script/terminal style/icon/notes/folder 选择器；字段无光标移动/Home/End/Delete；key 列表无键盘导航。

### 6.3 测试/构建

- `yshell-gpui` **258 passed / 0 failed / 1 ignored**（196 → 258：auth +25、session_editor +37）；`yshell-gpui-wire` **22 passed**（20 → 22）；`yshell-gpui-host` 15 passed；fmt 通过。
- 最终构建 `target\debug\gterm-ui-gpui.exe` **2026-12-19 15:07:01**，sha256 `34C459757250BBDB49C0860EBFC44E2C18F0348F2B1DD78A7EC6CD864DBCE538`。
- 文档截图 26 张 `shell-v2-*.png`（新增 auth-prompt*、editor-*），全部 1280×831 无黑边。

## Phase 7（2026-12-19 15:30–15:50）：Find 对话框 + Logging 对话框

### 7.1 Find in Terminal

- 新文件 `view/find_dialog.rs`（约 1990 行，31 tests）；**Ctrl+F / Edit→Find… / 终端右键 Find…** 打开本地 in-shell modal（560px 卡片 + 整窗 scrim；across 模式 500px 高、列表可滚动）。
- 本地查询 buffer（明文、占位符随 regex 变、AltGr/死键规则同 QC、Ctrl+V 去控制字符、Backspace 按 Unicode scalar）；Enter/Search → `find_in_active_terminal([query])`（空串也发=Host 清匹配）；F3 / Shift+F3 下一个/上一个（`select_next_terminal_match` / `select_previous_terminal_match`）；Next/Previous 按钮仅在 Host 有匹配、无 error、本地 query==Host query 且无 pending 时启用。
- 4 开关：Case sensitive（`set_terminal_search_case_sensitive`）、Whole word（`set_terminal_search_whole_word`）、Regular expression（`set_terminal_search_regex`）、Search all tabs（`set_terminal_search_across`）；切换时若本地 query 未提交先 `find_in_active_terminal(local)` 再 set_*，并置 pending 防旧 echo 回退。
- 状态：`3 matches · 2/3`（单数 `1 match · 1/1`；across `3 tabs with matches · 2/3`）、空查询/无匹配提示、`error_text` 红色 + warning 图标替换摘要；across 行列表 title / match count / mono snippet、selected 高亮、点击 `activate_terminal_find_across_match([index])`（0-based）。
- Esc/遮罩/×/Close 仅本地 `open=false`（Host 无 close find 方法）；键盘全消费（除 Ctrl+V），不泄漏终端/QC；打开时 query 从 `terminal_search_query_text` seed，关闭后重开重新 seed。
- **真实 E2E（lead，15:41:14 build；find-6 复核截图）**：系统 Ctrl+F 打开 Find（截图 `shell-v2-find.png`）；键入 `gpui` + Enter → Host 状态 `Found 3 match(es) for gpui in the visible terminal. Showing 1/3.`、UI `3 matches · 1/3`、Next/Previous 启用（`shell-v2-find-result.png`）；F3 → `Showing 2/3`；Esc 关闭；gpui stderr 空。
- **未 E2E**：across 开关与列表（滚动/选中/行点击）、regex error、Case sensitive/Whole word 切换、Ctrl+V、Close/Esc/遮罩/×（Esc 已测关闭）、键盘不泄漏终端/QC、跨 tab 激活后 across 退出。v1 未做：独立 modeless Xshell 风格工具窗、输入即搜/防抖（Enter/Search 提交）、查询光标移动、across 自动滚动、搜索历史、regex 帮助、IME preedit。

### 7.2 Session Logging

- 新文件 `view/logging_dialog.rs`（约 50 tests）：整窗 scrim + 居中 600px 卡片（body 可滚动）；Session、Directory*、File name*（本地 buffer，可打印/Backspace/Ctrl+V；同步 `update_logging_dialog_directory/file_name`）；`file_name_error_text`/`path_error_text` 红色；`file_exists` → 提示 + Overwrite 开关；Format Sanitized/Raw 互斥；Timestamp；Record local input + 警告/确认（include_input=false 时 input_confirmed=false）。
- 开关变化 → `set_logging_dialog_options([raw, timestamps, include_input, input_confirmed, overwrite_confirmed])`（5 Bool 顺序已核对）；**Start Logging** 序列 = directory → file_name → options → `start_logging_from_dialog`（file_name 更新会清 overwrite_confirmed，所以 options 在后）；本地校验 + Host enabled；**Stop Logging** → `stop_logging_from_dialog`；active 时显示 path/mode；Cancel/Close/Esc/遮罩/× → `close_logging_dialog`；Start pending 时禁关闭/Esc；键盘全消费、不泄漏终端/QC。
- 入口：Tools→Logging…（`OpenLogging` → Host `open_logging_dialog`）；终端右键 **Start Logging** / **Stop Logging**（`terminal_logging_start`/`terminal_logging_stop`，按 `ShellFlags.terminal_logging_start_enabled`/`stop_enabled` 启用）；未接 Open File/Open Folder（Host 无 ui_call，保持只读/禁用）。
- **真实 E2E（lead，15:41:14 build）**：`call.exe open_logging_dialog` → Logging 卡片显示（Session smoke2、Directory、File name、Sanitized/Raw、Timestamp、Record input、Cancel/Start Logging；`shell-v2-logging.png`）；Enter → Host 状态 `Logging terminal output to ...logs/smoke2-...log (sanitized).`、`logging=true`、卡片关闭；`call.exe terminal_logging_stop` → `Stopped manual logging...`、`logging=false`。日志文件已生成在 config/logs。
- **未 E2E**：Tools 菜单/终端右键 Start/Stop 点击、file_exists 覆盖确认、非法文件名/path error、Raw、Record input 警告/确认、Cancel/Esc/遮罩、active 视图 Stop 按钮、Open File/Folder（未接）、大文件/滚动。v1 为 in-shell modal（非独立工具窗）。

### 7.3 测试/构建

- `yshell-gpui` **321 passed / 0 failed / 1 ignored**（258 → 321：find +31、logging +32）；`yshell-gpui-wire` **24 passed**（22 → 24）；`yshell-gpui-host` 15；fmt 通过。
- 最终构建 `target\debug\gterm-ui-gpui.exe` **2026-12-19 15:46:34**，sha256 `97C7A8417F89D8395DF8E5211E10CAE0F94DCD2E78D2B2E2DFDCAE0867F48923`。
- 文档截图 **29** 张 `shell-v2-*.png`（新增 find、find-result、logging；全部 1280×831 无黑边）。

---

## Phase 7 独立验证补充（2026-12-19 17:15–17:35；verifier-4 r5 + verifier-5 接续，均 QUOTA 中断，无最终报告）

- 说明：独立 verifier 配额耗尽；以下为两位 verifier 留下的**独立证据**（`%TEMP%\verifier-4\r5-*.json`、`shots-r5\`、`%TEMP%\verifier-5\p-*.json`、`shots\`），未形成最终报告；lead 已复核这些 JSON/截图并清理其残留进程。Phase 7 后续复改（终端菜单 Start/Stop、i18n）由 lead 自测，非独立复测。
- **Find r5 已独立验证**：Ctrl+F 打开/输入 `gpui`+Enter→Host `Found 3 match(es)...1/3`；F3/Shift+F3 2/3↔1/3；Next/Previous 按钮；Case sensitive→2 命中；Whole word→3；regex `[`→`invalid` + Host 错误文案；Search all tabs 开启→`across=true`、`match_count=1`、rows=1（Host `status_text` 仍写 “Found 0 match(es)…Showing 1/0”，属 Host status 文案与 across 计数不一致；UI 按 across 显示 `1 tabs with matches · 1/1`）；点击 across 行→回到该 tab（across 退出、3 matches 1/3）；Esc/×/Close/遮罩关闭；Find 打开时键入 x 只进查询框、终端 frame 不变；关闭后 x 未泄漏（frame 仍 7）。
- **Logging r5+verifier-5 已独立验证**：Tools 菜单与终端右键打开/Start/Stop（`p-09-ctx-start` 后 dialog 打开）；`call open_logging_dialog`；Enter Start→`logging_active=true`、日志文件生成、对话框关闭、hello 被写入；`terminal_logging_stop`→logging=false、`Stopped manual logging. Log file: ...`；重新打开→Stop 视图（`logging_dialog_visible=true & logging_active=true`，file name、mode/path）；Esc/×/Cancel/遮罩关闭；Raw+Timestamp+Record input 开关持久化到投影；Record on 但未确认时 Start 被本地门禁禁用（p-10/p-11 log 仍 false）；确认后 Start 成功（p-12/p-13→log=true）；非法文件名 `[bad/name.log]`→红色错误/Start 禁用（logging-6 E2E）；Tab 切字段/追加/Backspace（logging-6 E2E）。
- **仍未 E2E**：Find Ctrl+V/IME/跨 tab across 激活后自动退出；Logging `file_exists` 覆盖确认（真实已存在文件覆盖写）、`path_error_text` 打开失败、Stop 失败/超时内联、Open File/Folder（未接）、浅色主题/小窗滚动。两者 v1 仍为 in-shell modal（非独立 Xshell/OS 工具窗）。

## Phase 8（2026-12-19 17:35–17:50，v1 部分）：i18n 基础设施 + 主壳/菜单中文

- 新文件 `view/i18n.rs`：从 `translations/zh-CN/LC_MESSAGES/yshell-app.po` 生成 **1229 条** msgid→msgstr 静态表（按 key ordinal 排序、binary search；`t(en: &'static str) -> &'static str`；未知回退英文）；另加 `EXTRA` 线性表存 GPUI-only 菜单标签/hint/空态/按钮等（约 130 条：New Session…/Discard Changes?/Search all tabs/Save Logging 等）；3 个单测（已知翻译、未知回退、表严格排序/非空）；`gpui` 总测试 **324 passed / 0 failed / 1 ignored**。
- 已接中文（17:45:21 build E2E 截图 `shell-v2-i18n-file.png`、`shell-v2-i18n-view.png`）：菜单栏 **文件/编辑/会话/视图/工具/帮助**；所有顶部菜单与右键菜单的 label、hint、禁用原因（经 `popup_layer` `t()`；菜单模型/测试仍英文不变）；按钮辅助 `primary_button/critical_button/secondary_button` 的 label/aria（Cancel/Save/Delete/New Folder 等；历史记录当时还包括 `dynamic_secondary_button`，该 helper 已删除）；dock 面板标题（会话/隧道/SFTP/传输/快捷命令）；`Saved Sessions` 工具栏标题、New Folder/Refresh/Expand/Collapse 的显示/aria（历史：该工具栏 2026-12-24 晚已移除）；dock 空态（未配置隧道/无活动会话/暂无快捷命令/SFTP 暂不可用/传输暂不可用）；Quick Connect 标题/aria；About gTerm 标题；菜单 File 全项中文（新建会话…/会话管理器…/快速连接/保存活动会话/设置…/退出 + 中文 hint）；View 菜单（文件传输（SFTP）/传输/向右分屏/向下分屏/全屏/专注模式 + 中文 hint）。
- **尚未完成（诚实范围）**：Settings / Auth / Session Editor / Find / Logging 的**卡片正文**仍英文硬编码（仅菜单/入口已中文）；shell 的状态栏 `connected`/`Idle`、Host 动态 `status_text`、部分 aria/tooltip 仍英文；`settings_language_text` 只读且未接语言切换（当前固定 zh-CN，无 en-US 切换）；无独立工具窗。i18n **未全量完成**，下一轮继续把各模态正文接入 `i18n::t` 并补 EXTRA 缺失翻译。
- 最终构建（含 i18n v1）：`target\debug\gterm-ui-gpui.exe` **2026-12-19 17:45:21**，sha256 `E30277A443CB113EE08A494D85B9563591CFFEB6D44A23F4C203EC73C50F1B68`；截图 **31** 张（新增 i18n-file、i18n-view）。
- 子代理配额：本轮后所有 teammate 已 inactive（running=0），verifier-4/5 均 QUOTA 中断；lead 不再新增 subagent，后续由 lead 直接实现并自测（独立验证缺口如实记录）。已完成 teammate 列表无删除 API，无法从 runtime 移除；已确认不占并发、不再运行，并清理了其残留进程/临时日志（不涉及仓库文件）。

---

## Phase 9（2026-12-19 18:00–18:35，并行 workmate 统一验收）：i18n 静态 UI 完成 + 终端右键补 Copy Current Line/Copy Screen/Select Screen

- **并行分工**：lead（i18n 基础设施/Find+Logging/菜单复制项/集成/验收）、i18n-settings-6（Settings 七分区 99 条本地 tr + 57 catalog）、i18n-auth-editor-6（Auth 四场景 17 条 + Session Editor 28 条本地 tr）、i18n-shell-6（Shell 28 条本地 tr + 状态栏/关闭确认/QC/About/提示框模板）。各改互不重叠文件，最后 lead 统一 fmt/test/build/E2E。
- **i18n 静态 UI 完成**：
  - Find：标题 在终端中查找 / 查找内容 / 选项（区分大小写、全字匹配、正则表达式、搜索所有标签页）/ Search→搜索、Previous→上一个、Next→下一个、Close→关闭 / 汇总（如 `3 个匹配 · 1/3`）/ across（`N 个标签页有匹配`、`N 个标签页有匹配 · 1/N`）/ 空态与错误 / aria。
  - Logging：会话日志 / 目标位置 / 目录 / 文件名 / 选项 / 格式（净化文本（纯文本）| 原始（含 ANSI 转义））/ 时间戳 开/关 / 记录输入 关/开+确认 / 覆盖确认 / 取消 / 开始记录 / 停止记录日志 / 启动/停止 pending / 门禁与超时错误 / hint 与警告 / 停止视图 / aria。
  - Settings：7 tabs（通用/外观/终端/安全/MCP/高级/SFTP）、页头/副标题/分组/所有开关与选项（系统/浅色/深色、本地/LAN、询问/阻止等）、只读字段/脚注/按钮（保存/关闭/重置为默认值/生成密钥/复制密钥）/ stepper/`{value} (invalid)`/`{value} 行`/`{value} 单元格` 等中文模板；99 条本地 + 57 catalog；Host 动态 status/detail/字体名/路径/端口原样。
  - Auth：password prompt / host-key first-trust+changed / master unlock（错误 id→中文、Quit/Unlock）/ auth_prompt 四场景（登录到 {host}、Password→密码 / Public key→公钥 / Keyboard interactive→键盘交互、无可用方式、key 列表、未选择密钥、SSH agent、Remember 只读、`第 N 轮，共 M 轮 · 最后一轮`、Continue→继续 / Connect→连接、Cancel/Quit）；17 条本地模板。
  - Session Editor：新建/编辑会话、文件夹：…、Name→名称 / Host→主机 / Port→端口 / Username→用户名 / Password→密码 / Passphrase→口令 / Auth method→认证方式（密码/私钥/SSH 代理/键盘交互）、Stored password→已存密码、legacy key 提示、校验错误/正在保存…/无法保存会话：{Host detail}/Discard Changes?→放弃更改？/放弃/取消/保存/脚注；28 条本地模板。
  - Shell：状态栏 已连接/连接中/等待中/失败/已断开（未知 Host 自定义 connection_text 原样）、SYNC→同步、● REC→● 录制；QC（连接/清除/最近连接/输入目标/历史关闭）、空态、关闭确认（单/批量中文模板；Host details/note 原样）、文本/确认提示（新建文件夹/重命名/删除确认）、About、工具条/按钮 aria。
  - **保留英文（按设计）**：Host 动态 status_text/错误 detail、folder/session/tunnel/key 行的 Host label/detail、file path、版本/品牌/技术标识（gTerm/SFTP/SSH/MCP）、按键名/元素 id；`settings_language_text` 只读，当前固定 zh-CN，**无 en-US 切换**；Host 动态状态句子未翻译（Host 未提供本地化 kind）。
- **终端右键新增**（menu.rs；Host 方法真实存在）：`Copy Current Line`（`copy_active_terminal_current_line`）、`Copy Screen`（`copy_active_terminal_visible_text`）、`Select Screen`（`select_screen_active_terminal`）；enabled 按 has_active_session；菜单 label/hint 已中文（复制当前行/复制屏幕/选择屏幕）。真实右键点击/剪贴板/选择 E2E 已由 verifier-7/8 验收（见修复节）。
- **统一验收（lead，18:25:24 build）**：gpui **328 passed / 0 failed / 1 ignored**（324→328：settings +1、shell +3；auth/editor 测试保持 45/37）；wire **24**；host **15**；fmt 通过。构建 `gterm-ui-gpui.exe` **2026-12-19 18:25:24**，sha256 `56A34E614DB101268229D7F663D232C000F6AAB8AA5E2E39A70F6D5E7AF28D3D`。
- **E2E 截图**：中文 File/View 菜单 + 会话/隧道/已保存会话/新建文件夹/添加隧道 + 已连接状态（`shell-v2-i18n-file.png`、`i18n-view.png`）；中文 Settings 通用页七 tabs 与 关闭/保存（`shell-v2-i18n-settings.png`）；中文 New Session（`shell-v2-i18n-editor.png`）；中文 Session Logging（`shell-v2-i18n-logging.png`，目录/文件名/格式/时间戳/记录输入/取消/开始记录）；截图共 **34** 张 1280×831。Find 中文截图后续已取得并**覆盖旧英文图**（`shell-v2-find.png`：在终端中查找/搜索终端文本/区分大小写/全字匹配/正则表达式/搜索所有标签页/关闭/上一个/下一个/搜索；`shell-v2-find-result.png`：gpui → `3 个匹配 · 1/3`；34 张总数不变）。
- **已由 verifier-7/8 统一验收（见 Phase 9 修复节）**：i18n 中文覆盖/残留英文/不破坏逻辑；终端右键 Copy Current Line/Copy Screen/Select Screen 的真实点击/剪贴板/选择；回归菜单、终端键入恰好一次、D40、Settings 保存/关闭、Auth/Editor/Find/Logging 入口与无泄漏。
### Phase 9 独立验收与 BUG-7-1 修复（2026-12-19 19:00–19:30）

- **verifier-7 统一独立验收（18:25:24 build）**：报告 `%TEMP%\verifier-7\report.md`（63 张证据）。i18n 通过（菜单/状态栏/QC/About/Settings 七分区/Editor/Logging/Find/关闭确认/提示框等中文无乱码/截断/溢出）；Select Screen 通过（`Selected 223 characters...`、选区高亮、旧 Copy 可复制整屏）；回归通过（终端键入恰好一次、Settings 保存落盘、D40、Saved Sessions、Auth 旧 password prompt、Editor/Logging/Find/关闭确认/新建文件夹 Esc、无残留/stderr 0）。
- **BUG-7-1（P1，已复）**：Copy Current Line / Copy Screen 原先走 `ShellAction::HostUiCall`，只更新 Host `terminal_clipboard` 并回报 `Copied N`，**OS 剪贴板不变（假成功）**。修复：
  - `host_worker.rs`：新增 `HostCommand::CopyCurrentLine` / `CopyVisibleText`；`copy_selection_with(client, events, method)` = 调 Host copy 方法 → `terminal_clipboard_text` 读回 mirror → 非空发 `HostEvent::Clipboard`（空则不动 OS 剪贴板）；`CopySelection` 复用同 helper；失败按方法前缀报告。
  - `main.rs`：拦截 `ShellAction::HostUiCall { method: "copy_active_terminal_current_line" | "copy_active_terminal_visible_text", .. }` → 发新 HostCommand（不再走普通 UiCall refresh）。
  - lead 在 19:18:42 build 实测：右键「复制当前行」→ OS 剪贴板 17 字符 `gpui-test@中文终端:~$`、状态 `Copied 17 characters from the current line.`；「复制屏幕内容」→ OS 剪贴板 259 字符（Host mirror 223 + CRLF）、状态 `Copied 223 characters from the visible terminal view into the app clipboard.`；Select Screen 仍可用；剪贴板已恢复。截图 `shell-v2-terminal-menu.png`（中文终端右键菜单：复制/粘贴/复制当前行/复制屏幕内容/括号粘贴/全选/选择屏幕/清空终端/清除回滚缓冲/查找…/开始记录/停止记录日志/传输文件）。
- **i18n 残留收口**：Settings 外观 footer（`Changes apply to terminals opened after saving...`）→「更改将应用于保存后打开的终端；已打开的终端保留其主题。」；SFTP footer（`Defaults apply to new SFTP tabs.`）→「默认值将应用于新的 SFTP 标签页。」；Security 主密码值 `Not set/Set` → 未设置/已设置；`settings_status_display` 保留未知 Host 错误原文。中文右键菜单实际 label：**复制屏幕内容**（Host `copy_active_terminal_visible_text`）、**选择屏幕**（`select_screen_active_terminal`）；文档旧写「复制屏幕」统一为「复制屏幕内容」。
- **最终构建（含 BUG-7-1 修复 + 残留中文）**：`target\debug\gterm-ui-gpui.exe` **2026-12-19 19:25:40**，sha256 `5F3EAB0E4E34347469A300DFC399378F5FDB1D56FCDF0066D01F7AC9A4663F30`；gpui **328 passed / 0 failed / 1 ignored**；wire 24；host 15；fmt 通过；截图 **34** 张（+`shell-v2-terminal-menu.png`）。**verifier-8 复验通过**（修复后构建、OS 剪贴板 17/259 逐字一致、Settings 中文、回归通过；报告 `%TEMP%\verifier-8\report.md`）。
- **仍保留英文（设计）**：Host 动态 status（`Connected to…` / `Copied N…` / `Found N match(es)…` / `Saved settings…` / `Canceled…` / `Session editor cleared…` 等）、错误 detail、Host 行 label/detail、文件路径、品牌/技术标识；无 en-US 切换；关闭确认的 Host details/note 原样。Find 中文已实机验证：verifier-7 实测 Ctrl+F 打开/`4 个匹配 · 1/4`/F3 2/4/不泄漏/Esc；lead 用 chord2 重拍中文 Find 截图覆盖旧英文图（`shell-v2-find.png`/`find-result.png`：`3 个匹配 · 1/3`）。

---

## Phase 10（2026-12-19 20:40–21:14，workmate tab-panel-7 + lead 集成/文档 + verifier-9 独立验收）：Tab rename + D40 六槽位面板移动/持久化（菜单式）

- **Tab rename**（Host `rename_tab([tab_id,title])`）：tab 右键「重命名…」启用 → 复用共享 380px 文本提示框（`TextPromptKind::RenameTab{id}`；标题 重命名标签页 / 副标题 重命名此标签页。/ placeholder 标签页标题 / 初值=当前标题；Enter→重命名 提交、Esc/Cancel/×/遮罩取消、≤120/控制字符过滤/Ctrl+V）；提交 `rename_tab([id, trimmed])`；**不乐观改标题**，以 Host 投影为准；终端/QC 不泄漏。E2E：右键 tab→重命名…→提示框（smoke2）→清空输入 renamed→Enter→tab 标题 `renamed`、状态 `Renamed tab to renamed.`、Host `tab-...:renamed`；最终 build 再验 smoke2→final。**verifier-9 独立复核通过**（报告 `%TEMP%\verifier-9\report.md`）：补测 Esc/Cancel/×/遮罩、清空/空白 Enter、控制字符、Ctrl+V（CJK/✅）、≤120 截断、CJK 标题提交、Enter 前不乐观；仅真实 IME 标题未测。
- **D40 六槽位真实渲染 + 面板菜单移动/持久化**（Host `panel_action([panel_id, action])`；`panel_slots`/`active_slots` 落盘）：
  - `terminal_frame.rs` 映射 `projection.layout.stripe_buttons[]`（panel_id/slot/active）→ `ShellState.panel_slots`；`DockLayout::for_state` 按 Host 六槽位渲染左/右/底 dock，tool stripe 图标按槽位归属左右条 + active 取 Host；无 stripe_buttons 时回退旧固定槽位（旧单测全绿）。
  - `PopupMenu::Panel` + `build_panel_context_menu(panel,state)`：Move to Left/Right/Bottom；Move to Left Top / Left Bottom / Bottom Left / Right Top / Right Bottom / Bottom Right；Collapse/Expand（Host `collapse-toggle`，label 依 Host active）；Hide（已隐藏时禁用+hint）；全部 `HostUiCall panel_action([panel.host_id(), action])`；**工具条按钮右键**与**面板标题栏右键**打开；左键 TogglePanel 保持；不乐观改布局。
  - E2E（20:32:35 build；`%TEMP%\tab-panel-7\report.md`，31 张截图）：右键 Tunnels stripe→移到左侧（左侧 dock、Sessions 隐藏、左侧 stripe 出现 Tunnels active、terminal 94×37、config `active_slots.left_top=tunnels`）→移到右侧→移到底部（bottom dock、左底角 Tunnels active、SFTP 上方、terminal 120×23、`active_slots.bottom_left=tunnels`）→移到右上；Sessions 折叠/展开/移右；**重启 Host+GPUI 后 Sessions 仍在右侧 dock（持久化）**；再移到左上恢复；Tunnels 隐藏/展开，Sessions 折叠/展开；面板标题栏右键/Esc；左键 TogglePanel；SFTP 左键在 bottom dock 渲染空态；最后恢复默认布局，config.toml 与备份**逐字节相同**。
  - 未 E2E：Move to Left Bottom / Bottom Right / Right Bottom、SFTP/Transfers/Quick Commands 菜单移动（单测 action/args + Host dispatch 已核对）；Panel popup ↑↓/Enter/外部点击（复用 popup 机制；Esc+鼠标行已测）；SFTP/Transfers 真实内容仍占位；Collapse 为单一 state-dependent 行（Host `collapse-toggle`），未单独暴露 set collapsed true/false。**真实拖拽（drag drop）仍未实现**，本批为菜单式移动/持久化。
- **测试/构建**：gpui **340 passed / 0 failed / 1 ignored**（328→340：menu +4、state +5、shell +2、terminal_frame +1）；wire 24；host 15；fmt 通过。最终构建 `target\debug\gterm-ui-gpui.exe` **2026-12-19 20:32:35**，sha256 `AF037C5C40CA851798D30D16A393945EB966E3B4FD411E72EB4EC5E9F219B8B8`。
- **截图**：41 张 `shell-v2-*.png`（新增 tab-rename-menu/tab-rename-prompt/tab-renamed/panel-menu/panel-moved-left/panel-moved-bottom/panel-persisted；全部 1280×831 无黑边）。i18n EXTRA 新增 Rename Tab/槽位/移动 hint 等；移除旧 “Inline tab rename is not migrated…” 条目。
- **verifier-9 独立验收（20:32:35 build，报告 `%TEMP%\verifier-9\report.md`，PASS）**：Tab rename 真实右键/提示框/取消/Ctrl+V/CJK/≤120/控制字符/不乐观；D40 面板菜单（stripe + 标题栏）、Tunnels 左/右/底/右上/左顶、Sessions 右/重启仍右/左、展开/折叠/隐藏/左键 TogglePanel、重启持久化、config 逐字节恢复、SFTP bottom dock 空态；回归终端键入恰好一次、Copy Current Line/Copy Screen、Settings 保存/关闭、Saved Sessions/New Folder、Find/Editor/Logging/close-confirm 入口；stderr 0、无残留、剪贴板恢复。未测：真实拖拽、一个低风险 slot 路径（单测覆盖）、真实 IME。

### 用户纠正：标签条只占 workspace 列（2026-12-19 22:40，Phase 11）

- 问题：原 `tab_strip` 作为 root 子节点渲染在 `body` 之前，整窗横贯并压在左右 Dock 之上（“tab 栏做错位置了，入侵到 PANE 的地方了”）。
- 复正：`shell.rs::render` 不再在 root 上追加 `tab_strip`；`center`（`workspace-column`）先追加 `tab_strip` 再追加 `workspace`。菜单栏保持全宽；左右 Dock 从菜单栏下方通高；底部 Dock 仍在 workspace 之下。
- `docs/design/main-shell.md` §1/§16.15 与 `gpui-design-language.md` 已更新；新构建、真实命中与截图待 Phase 11 统一验收。

## Phase 11（2026-12-19 22:35–2026-12-20 01:15，lead + wire-9 + editor-9 + sftp-9 + settings-9 并行，verifier-10/11 独立验收 + verifier-11 定向复验）：标签条归位、Settings 文本输入、Session Editor 高级分区、SFTP/Transfers 真实面板

### 11.1 标签条位置修复（用户报告）

- 用户：“tab 栏做错位置了，入侵到 PANE 的地方了”。根因：`tab_strip` 放在 root 子节点、`body` 之前，整窗横贯并压在左右 Dock 上。
- 修复：菜单栏保持全宽；`tab_strip` 移入中间 `workspace-column`，在 `workspace` 之前；左右 Dock 从菜单栏下方通高；底部 Dock 仍夹在 workspace 下方。与历史 IA（Workspace = TabBar + active content；分屏每叶自有 TabBar）一致。
- lead 真实 Host+SSH 夹具 E2E（Phase 11 build）：首屏 Quick Connect 与连接后主界面截图均为中央标签条；左/右 Dock 标题与工具条正常；终端 66×37、状态栏正常。截图 `shell-v2-main.png`（覆盖旧布局图）、`shell-v2-file-menu.png`。

### 11.2 Settings：MCP 端口/API key 可编辑 + 高级调试目录（settings-9）

- 仅改 `view/settings_dialog.rs`（+13 tests，模块 34）。**MCP Port**：本地草稿，仅 ASCII 数字最长 5 位；1..=65535 校验，空/0/越界/非数字内联中文错误且不发 Host；Enter 或「应用」→ `update_mcp_port([text])`（前导零规范化），等待 Host 投影回显；pending 期间编辑保留草稿，超时 6s 报错，Host 错误从 status 文案映射。
- **API key**：显式「编辑密钥/设置密钥」空 buffer 流程；草稿仅渲染 `•`，aria/State Debug 脱敏，不读取/显示已存 key；非空保存 → `update_mcp_api_key([text])`；「清除密钥」→ `update_mcp_api_key([""])`；Generate/Copy 保持。密钥/待保存值不写日志、不出现在截图。
- **Advanced**：显示 `settings_debug_log_dir_text` 真实只读路径，移除“wire 暂缺”脚注。
- 键盘：点击聚焦；MCP 下 Tab/Shift+Tab 在 Port/API key 间循环；字段聚焦时字符键/方向键不切分区、不泄漏终端/QC；无焦点时 ←/→/↑/↓ 切分区；Esc/Close/遮罩仍按 Settings 语义（关闭丢弃外观草稿）；Save 不提交未 Apply 的端口/key 草稿（footer 已说明）。限制：文本录入仍为末尾追加/Backspace（无光标/选区/Home/End/IME preedit overlay）；Host 瞬时错误若被下一次投影覆盖则 6s 超时兜底。
- lead E2E：MCP 标签可编辑端口，`57402` Enter 后 `config.toml mcp_port = 57402` 落盘；API key 走“设置密钥”→ 输入草稿仅显示 6 个圆点 → Enter 后 config `mcp_api_key = "abc123"`、界面“已配置（隐藏）”+ 编辑/清除按钮（不显示明文）；Advanced 显示真实 `...\config\logs` 只读路径（旧脚注消失）；`settings-mcp.png`、`settings-mcp-key.png`、`settings-advanced.png`。**verifier-10 独立验收 PASS**：字母/控制字符过滤（前后截图逐像素相同）、空/0/70000 Enter 与 0 Apply 内联红字且投影/config 不变、57422 Enter 与 57423 Apply 落盘（操作前仍旧值，不乐观）、Ctrl+V `57a422`→`57422`、API key masked 16 圆点/空校验/取消/保存/清除、启用后 Generate（新 len20）/Copy（OS 剪贴板==config key）、Save 不提交 MCP 草稿、Close/Esc 丢弃、重开回原值、Advanced 真实只读目录、无明文日志/无泄漏。未构造：6s 超时/Host error 注入（单测覆盖）。

### 11.3 Session Editor 高级分区（editor-9；仅 `view/session_editor.rs`，+55 tests，模块 92）

- **六分区**：通用 / 认证 / 登录脚本 / 代理 / 隧道 / 外观；点击 → Host `select_session_editor_*`；激活区来自 `editor_section_text`（`terminal-style` 映射为外观）。
- **Username 分区（2026-12-25）**：Username 从 General 移到 Authentication（字段绑定/`update_editor_username` 等调用不变）；General 只保留 Folder（只读，Host 有时）/Name/Host/Port；Authentication 为 继承条 → Username → Auth method 分段 → 方法字段（Password / Passphrase 等）；焦点顺序同步（General：Name → Host → Port；Authentication 从 Username 开始）。
- **继承**：5 个作用域（认证/登录脚本/代理/隧道/终端样式）`set_editor_inherit_*([bool])`，来源 `editor_inherit_sources` 与 `editor_parent_*` 摘要；无父级时中文说明；auth 继承时跳过本地认证字段同步，避免 Host 隐式解除继承。
- **代理**：Host 选项标签（`no-proxy` → `set_editor_proxy_mode_none`；index n → `select_editor_proxy([n-1])`）、detail/legacy/missing 状态与保存门禁。
- **隧道**：列表选中/Add/Edit/Duplicate/Delete/Clear；Host 投影子对话框（Name、Local/Remote/Dynamic、绑定主机/端口、目标主机/端口、连接时启用）；本地校验镜像 Host；`save_editor_tunnel_dialog` / `cancel_editor_tunnel_dialog`；Esc 只取消子对话框。
- **登录脚本**：列表；Add Keys / Add Wait、编辑、复制、上移/下移、删除；Host 投影步骤子对话框（名称、Keys / tokens 开关、Wait millis），`save_editor_login_step` / `cancel_editor_login_step`；编辑模式可删除选中步骤。
- **外观**：`editor_appearance_fields` / `editor_terminal_fields` 三态行（继承↔自定义：`editor_theme_field_action([key, "inherit"|"explicit"])`；录入：`update_editor_theme_field([key, value])`）；配色方案 `select_editor_scheme_index([index])`、字体 `select_editor_font_index([index])`；图标预设 `update_editor_icon_index` + 自定义路径 `update_editor_icon_custom` + `reset_editor_icon`；Notes `update_editor_notes`；Reset all → `reset_all_editor_theme`。**图标 Browse 禁用以中文 hint 说明**（Host 仅置 pending flag，需 Slint rfd poller）；自定义图标走文本路径。
- **测试连接/保存并连接**：`test_editor_auth` 的 kind/host/backend/startup/error 投影横幅；`save_editor_and_connect` 复用 Save 全量同步与 pending/错误前缀；原 dirty-discard（Enter 不确认）保留。
- **键盘**：`editor_key_intent` 纯路由；优先级 Discard > pending save > 登录子对话框 > 隧道子对话框 > 主编辑器；Tab/Shift+Tab、↑↓、Space、F2、Alt+↑↓、Ctrl+V（仅文本焦点）、Backspace；所有键消费；密码/passphrase/Login Keys 不渲染明文、Debug 脱敏；子对话框 Esc 只关自身。
- Host bridge：`crates/yshell-app/src/host/dialog_dispatch.rs` 新增 `editor_theme_field_action`、`update_editor_theme_field`、`select_editor_font_index`、`reset_all_editor_theme`、`update_editor_icon_custom` 五个 UI-call 转发（调用既有 runtime 方法，`cargo check -p yshell-app` 通过）。
- lead E2E：File→新建会话打开六分区；代理/隧道/登录脚本/外观与添隧道子对话框真实渲染（`shell-v2-editor-*.png`）；Esc 关闭子对话框、二次 Esc 进入“放弃更改?”确认（Enter 不确认语义沿用），红色放弃关闭；另一隔离 config 中新建 `lead-p11` 保存成功（磁盘 `sessions\Saved Sessions\lead-p11.toml`，tree 自动出现）；编辑该会话添加 Local tunnel `127.0.0.1:18081 -> 127.0.0.1:57441`，Enter/保存子对话框（`Added local tunnel.`）→ Save → `[[tunnel.forwards]]` 写入 TOML。**verifier-10 UI PASS**：两条入口 + 六分区切换、继承栏/父摘要/自动解除、隧道 local/remote/dynamic + 填值/编辑/复制/删除/清空、登录脚本 keys/wait 添加/编辑/复制/上下移/删除、三态/方案/字族/字号/回滚行/图标预设+自定义+reset/Notes、Auth Test 横幅/无伪造、Save & Connect 实连（smoke2 66×37 body 223）、dirty-discard Enter 不确认/Cancel/Esc/红色放弃不写盘、子对话框 Esc 只关自身、无泄漏。**verifier-11 持久化 PASS**：新 `p11-verify`（密码 hunter2 masked + TOML 仅 `secret_key`）、3 隧道（local/remote edited/dynamic）、Keys+Wait 登录脚本、托管代理 `Verify SOCKS` 重载、Tokyo Night/Consolas 17/noto backup font、icon `server`、notes 全落盘；重开预填；Auth Test success 真 `auth_ok(password)`；Save & Connect 真连接（74×35、主题/字体生效、登录脚本发 `hello`、tunnels 3 行）；dirty-discard TOML 字节不变。非默认代理仅持久化/重载实测（未跑 SOCKS 服务）；smoke2 旧密钥会话的 Auth Test 返回 failed 而 Save & Connect 成功，按 Host auth-test/夹具边界记录（p11-verify 新密码会话 success）。

### 11.4 SFTP + Transfers 真实 dock 面板（sftp-9；新增 `view/sftp_panel.rs`、`view/transfers_panel.rs`，+31 tests）

- **wire**（wire-9，task-1）：`yshell-gpui-wire/src/projection.rs` 新增 145 字段/8 行结构（Session Editor 高级、SFTP/local、Transfers、conflict/properties/chmod、clipboard、`settings_debug_log_dir_text`）；`shell_projection` 仍宽容默认；wire tests 28。`lib.rs` re-export 新结构。
- **SFTP dock（D40 BottomLeft）**：真实本地/远程双栏（Wide/Compact/Stacked 随面板宽），路径/面包屑/行/选中/计数/空态/错误/加载/会话状态全部来自 Host；排序、刷新、Home/父级、隐藏文件、本地折叠；单击选中（Ctrl/Shift 透传）、双击目录/进入、Enter/→、Backspace/←、Home、F5、Tab 切栏；上传所选/下载所选 → `upload_local_selection_to_remote(["ask"])` / `download_sftp_selection_to([local_path,"ask"])`；真实启用条件来自 `sftp_available`/选择计数；Host 冲突对话框 → `resolve_sftp_conflict(["overwrite"|"rename"|"skip"])` / `cancel_sftp_conflict`；只读属性 `open/close_sftp_properties`；Chmod 对话框（单/多选）`update_sftp_chmod_mode` + `apply_sftp_chmod_dialog` / `cancel_sftp_chmod_dialog`。旧 “SFTP not available yet” 占位已移除。
- **Transfers dock（BottomRight）**：真实 `transfer_rows` + 计数；方向/文件名/状态/进度条/错误/失败态；按 `can_pause/can_resume/can_retry/can_cancel/can_remove` 启用 Pause/Resume/Retry/Cancel/Remove（`*_sftp_transfer([id])`）；全部暂停/全部恢复/清除已完成（`pause_all_sftp_transfers`、`resume_all_sftp_transfers`、`clear_completed_sftp_transfers`）；真实空态“暂无传输任务”。
- **键盘/焦点**：新增 `ShellView::dock_focus`；点击/打开 SFTP/Transfers 获取键盘归属并关闭终端 IME；点击终端/workspace 或非 Host 动作释放；↑↓/Enter 等由 dock 处理，不泄漏终端；SFTP 子对话框整窗 scrim + 最后绘制；滚轮仅在 workspace 边界内滚终端。
- **菜单**：View → File Transfer (SFTP) / Transfers 启用为可勾选 `TogglePanel`；Ctrl+Shift+S 切 SFTP；终端右键 Transfer Files 按 Host `active_tab_can_switch_to_sftp || sftp visible` 启用/勾选。
- **边界**：现有 SSH 夹具不支持 SFTP 子系统；真实远端列表/上传/下载/冲突/属性/chmod/传输进度**未对真实 SFTP 服务器 E2E**，只有单测/映射/启用条件与真实 Host 本地栏 + 远程断开态实测。lead E2E：打开 SFTP bottom dock 显示真实本地 `Downloads` 列表（4 项、0 文件夹、列排序/滚动/禁用上传下载与中文原因），远程状态“SFTP 会话已断开…”（Host 因夹具断开会话，既有行为）；打开 Transfers 分栏显示真实空态；`shell-v2-sftp-panel.png`、`shell-v2-transfers-panel.png`。**verifier-11 独立验收 PASS**：本地 Downloads 行与磁盘一致（4 项）、父级 34 项/Users crumb、Home、隐藏切换 34↔54、排序升/降、滚轮、点击+Down 选择、折叠/展开；远程真实 `session-sftp-transport-closed`/`sync-disconnected`/`sftp_rows=[]`/`sftp_available=false`；禁用按钮点击 no-op、无伪行/伪成功（transfer_total=0）；关闭 66×37 + config 恢复；双击 saved 重连同 tab；无键盘/鼠标泄漏。Transfers 真实空投影/计数 0/空态“暂无传输任务”/全部禁用 no-op/关闭恢复。Host `transfer_drawer_expanded` 为 show-only（关闭 Transfers 后保持 true，GPUI 不渲染）；本地隐藏按 dot-prefix（`desktop.ini` 两态均列出）。

### 11.5 测试/构建/截图

- Phase 11 验收构建（历史，已被 Phase 12 新构建取代）：`target\debug\gterm-ui-gpui.exe` **2026-12-19 23:44:10**，582,774,381 bytes，sha256 `1665EE424442C5E611E85B7B62EAF148F2DCA81531DBEC9F9E292253D6C2E732`；Host `target\debug\gterm.exe` **2026-12-20 01:02:03**，1,200,846,891 bytes，sha256 `A6F17FB503535EFE2149DB89BC9F2756B526E5F8AC4D3EFA02FB80D6708C9E2F`（含 BUG-11-1/2 修复）；`gterm-mcp-daemon.exe` 当时 01:02:03 / sha256 `55BE944DC8C014509DDC29FE3E37C721A9B4D48CD4EDDA09AEADAB932DAABA2A`。当前构建见 Phase 12 §12.4/12.5。
- `yshell-gpui` **439 passed / 0 failed / 1 ignored**（340→439：settings +13、session_editor +55、sftp/transfers/state/menu/shell/terminal_frame +31）；`yshell-gpui-wire` **28 passed**（23 projection + 5 terminal，`lib`/doctest 0）；`yshell-gpui-host` **15 passed**（多组测试合计 5+8+1+1）；fmt 三 crate 通过；`cargo check -p yshell-app` 通过。Host 定向：`runtime::ssh_config::tests` 2 passed；`runtime::editor` 10 passed / 1 与本轮无关既有失败 `login_keys_expand_control_and_alt_modifiers`（Shift+Tab 期望 tab vs 实际 backtab，未触碰该逻辑）。GPUI 仍有既有 dead-code/unused warnings（16 条，未做 clippy -D warnings）。两名 verifier 未重跑 cargo（时间盒/只读约束），仅核对构建身份与 lead 记录。
- 截图 **49** 张 `shell-v2-*.png`（全部 1280×831 无黑边）：新增 8 张（editor-tunnels/tunnel-dialog/login/proxy/appearance、sftp-panel、transfers-panel、settings-mcp-key），替换 4 张（main、file-menu、settings-mcp、settings-advanced 为 Phase 11 新布局/新功能）；旧 Phase 4–10 图仍为旧标签条布局，README 已标注。
- **独立验收**：verifier-10（task-5）与 verifier-11（task-6）均 **PASS-with-notes**，无阻断 BUG；报告 `%TEMP%\verifier-10\report.md`（123 张 1280×831 截图）/ `%TEMP%\verifier-11\report.md`（`shots\00–76`、`out\` 100 JSON/TOML）。两处低风险发现修复并定向复验（`%TEMP%\verifier-11\report-fixes.md`，**PASS**）：
  - **BUG-11-1（已复）**：Auth Test 成功横幅/状态显示 Host startup snippet 的原始 ANSI（`[1;36m…`）。Host `runtime/ssh_config.rs` 新增 `strip_terminal_escapes`（CSI/OSC/简单两字节转义/控制字符；+2 tests），在 `run_editor_auth_test` 截取 startup snippet 前剥离；定向复验 `editor_auth_test_startup_text` 91 字符洁净夹具横幅，startup/status 无 ESC、`[1;36m`、`[0m`、control chars（`f01-auth-test-fixed.png`、`out\f03`），真实 `auth_ok(password)→…→shell_ready`。
  - **BUG-11-2（已复）**：未显式 tri-state 字段保存-重开变 explicit（`scrollback_max_cells` inherit→explicit）。Host `runtime/theme.rs` `ThemeDraft::from_resolved` 将 own 值 == resolved 父值视为 inherit；`runtime/editor.rs` `SessionThemeDraft::new` 的 `scrollback_lines`/`scrollback_max_cells` explicit 仅当 own != parent。定向复验：保存前 `scrollback_lines` explicit 20000、`scrollback_max_cells` inherit 2000000、`color_scheme` explicit tokyo-night、`font_size` explicit 17、`font_family`/`backup_font` inherit；TOML materializes values；重开后 `scrollback_lines` explicit 20000、`scrollback_max_cells` **inherit** 2000000、scheme/size explicit、font/backup inherit（`f06-reopened-appearance-up.png`、`out\f06/f09`）；Save & Connect 回归 PASS（66×35、login script `hello` 执行、fixture command 一次、无 stderr/panic）。
  - **验收/清理**：两份报告均确认全 49 张 `shell-v2-*.png` 1280×831、build 身份一致、终端键入恰好一次、无残留进程/stderr 0、clippy/严格门禁未做；仓库未由 verifier 复改。`%TEMP%\verifier-9\report.md` 为 Phase 10 报告。

## Phase 12（2026-12-20 01:20–03:20，lead + wire-10 + auth-reset-10 + folder-editor-10 + sftp-fixture-10；verifier-10/11 独立验收 + 定向复验 PASS；Phase 12 验收构建为历史，当前 Phase 13 见 §13）：Auth Forgot→Reset + Folder Editor + 真实 SFTP 夹具 E2E

### 12.1 Auth：忘记密码 → 主密码重置确认（auth-reset-10；仅 `view/auth_dialogs.rs`）

- **入口**：master unlock 卡片 footer 新增 `忘记密码？`（id `auth-master-unlock-forgot`，aria `重置主密码`）→ `ShellAction::HostUiCall { method: "forgot_master_password", args: [] }`；不乐观显示，等 Host 投影。
- **投影**：`AuthView` 映射 5 个新 wire 字段 `settings_master_password_dialog_visible/kind_text/error_text/current_visible/new_visible`；仅 `visible && kind_text` ASCII 大小写不敏感等于 `"reset"` 时激活 Reset；set/change/remove/空/未知 kind 只读忽略（不渲染、不消费键、不提交；Settings Security 的 set/change/remove 仍待做）。auth 优先级 `MasterReset > MasterUnlock > HostKey > Password > AuthPrompt`；`AuthView::any_visible()` 含 reset，因此 shell 既有 auth 门禁（键盘/IME/paste/滚动/覆盖层）无需改 shell。
- **确认卡**：最高优先级 auth 卡替换 unlock 卡（Host 保留 unlock 可见在下层）：标题 `重置主密码？`，critical 警告 **`重置将清除所有已保存的机密（如密码和口令），并移除主密码；会话、密钥条目和设置仍保留。此操作无法撤销。`**，红色 `重置`（aria `重置主密码并清除所有已保存的机密`）+ 次要 `取消`；无输入框、无 secret 渲染；`正在重置…` pending 标签。**警告文案原为“清除所有已保存的机密、会话和密钥”，verifier-10 指出 Host 实际只清 keychain 机密而不删会话/密钥定义，故复正为当前准确文案。**
- **动作**：确认 → 精确 `submit_master_password_dialog([])`；取消/×/Esc/遮罩 → `cancel_auth_modal_action` → `close_master_password_dialog([])`，绝不 `dismiss_master_password_unlock`/`submit_*`/`update_master_password_unlock_password`；取消后 unlock 卡片回来。Enter/Return/Space/字符/Ctrl+V/Tab/方向键/命名键**全部消费且不确认**（`enter_actions(MasterReset, …)` 为空；`handle_master_reset_key` 返回 true，不触碰 auth 文本/clipboard/unlock buffer）。
- **pending/错误**：`reset_confirm_actions` pending + 6s 超时锚；pending 时重复确认/Esc/×/Cancel/遮罩 inert；成功（dialog/unlock 隐藏）清理 pending 与 master_input；新非空 Host error id、worker `submit_master_password_dialog: …`（显示 `重置失败：<detail>`）、或 6s `重置未完成，请重试。` 解析。错误 id `wrong-current/not-set/too-short/mismatch/current-required` 映中文，未知透传；Host error 优先于本地超时/worker error。
- **测试**：模块 **59 passed**（45→59；+14）：投影 5 字段、reset 激活/非 reset 忽略、优先级、forgot payload/不乐观、确认 payload/pending 防重入、无字段/不碰 unlock buffer/无 secret、Enter 永不确认（逐键）、Esc 仅取消/guarded backdrop、pending 禁取消直到超时、中文标签/警告、error id 映射/透传/本地化/优先级、Host error/6s 超时不伪造成功、worker 状态解析/旧锚忽略、cancel 回 unlock vs 成功清空。
- **lead 真实 E2E**（`%TEMP%\auth-4-e2e\config` 副本，master password `unlock-me`，`master-password.json` 存在）：启动显示 unlock + `忘记密码？`；点击→reset 确认卡（新文案截图 `shell-v2-auth-master-reset.png`，已重拍）；Enter 后截图逐字节不变（sha 相同，不确认）；Esc 回 unlock 卡（sha 与初始 unlock 相同）；再 Forgot→红色 `重置` → 约 1.5s 后：`master-password.json` 不存在、unlock/reset 卡关闭、QC 恢复、状态 `Saved the master password setting.`；gpui/host stderr 无 panic/ERROR。**verifier-10 独立验收 PASS-with-notes**（`report-phase12.md`）：Enter 后截图逐像素不变；字母/WM_CHAR/Ctrl+V/方向键无泄漏；Esc、取消(772,479)、×(843,381)、遮罩(1100,300) 都只关 reset，unlock 仍在、master sha 不变；红重置(828,478)→ `master-password.json` 删除、reset/unlock 关、`set=false/locked=false`、status `Saved the master password setting.` kind master-password-reset，`config.toml`/`known_hosts.toml`/2 个 session 文件哈希不变（saved_count=2），重启不再解锁；独立副本错误密码→红框 `主密码不正确，请重试。`/`wrong-current`，正确密码按钮/Enter 均解锁。原警告文案问题→已复，verifier-10 定向复验 PASS（report-fixes-phase12.md）。

### 12.2 Folder Editor（folder-editor-10；新 `view/folder_editor.rs` + state/terminal_frame/menu/shell）

- **新模块** `folder_editor.rs`（~3.7k 行含 ~1.15k 测试）：`FolderEditorView` 映射全部 10 字段 + `FolderTriStateField`；`FolderEditorState`/`FolderEditorView` 从 wire slices 构造，空/缺省容忍；`view/mod.rs` 导出。
- **入口/接线**：`ShellState.folder_editor`；`ShellAction::EditFolderDefaults { folder_id }` → `open_folder_editor([folder_id])`；`menu.rs` 文件夹行右键新增启用 `Edit Folder Defaults…`（中文 `编辑文件夹默认值…`）→ Host 打开；Root/Session target 不显示（Host 拒绝 `saved-sessions` 非 folder id）；保留 New Session Here/New Folder Here/Rename/Delete/Expand/Collapse 全部项。
- **新建文件夹**（2026-12-25）：`New Folder…` / `New Folder Here…`（`ShellAction::NewFolder` / `NewFolderIn`）→ Host `open_new_folder_editor([] / [parent_id])`，不再走本地名字 TextPrompt；投影 `folder_editor_is_new=true`，Folder Editor 顶部显示 `新建文件夹` + 文件夹名称输入（第一焦点，`update_new_folder_editor_name([full_name])`），下方沿用 Appearance/Terminal/Logging 三组 tri-state（默认全部继承，无 IP/端口/认证）；footer 为 取消/创建（Reset All 在新模式下隐藏）；`Create`/Enter → `save_new_folder_editor`（Host 校验名字非空/合法/不重名与字段后创建文件夹并只写显式覆盖），取消/Esc/×/遮罩 → `close_folder_editor` 不创建。保存失败保持编辑器打开并内联报错。
- **UI**：760×640 模态（Role::Dialog；**历史 in-shell 尺寸**，当前为原生 Folder Editor 工具窗、内容 full-bleed 且按内容适配，见上方 2026-12-25 新建文件夹条与 Stage D 记录），header `编辑文件夹` + folder name/path + ×，可滚动 body 三组 **外观（Appearance）/终端（Terminal）/日志（Logging）**（heading + Host hint + 三态行）；footer 内联 status/save error + `全部重置`/`关闭`/`保存`。每行：label + `继承/显式/重置` segmented + 来源行（此文件夹覆盖/内置默认值/来自全局设置/来自文件夹/来自配色方案…）+ 色板 swatches + 继承时只读解析值 / 显式 choice chevrons / 显式 toggle pill / 显式文本/数字 focus-ring 输入 + localized hint；空/未知字段按 Host fallback。
- **Host 调用**：`apply_folder_editor_field_action([key,"inherit"|"explicit"|"reset"])`；**choice 行 Inherit→Explicit 走 `folder_editor_field_selected([key, selected])`**（避免把 inheritance 显示名当成 scheme id 持久化失败）；toggle/text 行走通用 `"explicit"`；chevrons 总是按投影 index 选择；`update_folder_editor_field([key, full_value])`、`folder_editor_field_toggled([key])`、`reset_all_folder_editor`、`save_folder_editor`、`close_folder_editor`。
- **Save/错误**：pending 防重入（控件/关闭/Esc/键禁用）；仅 Host 投影 `folder_editor_visible=false` 才关闭；Host 校验错误来自变化后的 status 并本地化；worker `save_folder_editor: <detail>` 捕获；6s 超时 `保存未完成。请检查字段后重试。` 且模态保持；本地文本草稿在聚焦显式行保留防 late echo 回滚，切状态/重置/关闭/行不再显式时丢弃；不乐观改字段/关闭。
- **键盘/优先级**：`Auth > Folder Editor > Session Editor > Find > Logging > SFTP sub-dialogs > close-tabs > Settings > prompts > About > popup > Quick Connect > docks > terminal`；Folder Editor 可见时所有 keydown 都被消费（含 Ctrl+Q/未知键）；Tab/Shift+Tab 行→Reset All→Close→Save 循环；←→/↑↓ cycle choice；Space 切换/翻转 logging/文本空格/激活按钮；Enter 从行 Save、Close 按钮关闭、Reset All 焦点忽略；Esc 关闭（pending 除外）；Ctrl+V 仅聚焦显式文本；可打印/Backspace 仅显式文本；死键吞掉；单行过滤、数字 digits-only ≤9。Paint 在 Session Editor/Find/Logging/SFTP 子对话框之后、Auth 之下；`set_state` 在 folder editor 打开时清 popups/prompts/About/Find；terminal IME/paste/scroll/popup/on_key_down 安装均纳入 `folder_editor_visible`。
- **限制**：焦点行不自动滚动跟随（Tab 可到折叠下，鼠标滚轮滚 body）；append/Backspace-at-end 文本模型（无 caret/selection/IME preedit）；choice 用 chevrons 非下拉；Root/Session 无入口；未独立 OS 工具窗（**历史；Stage D 起已为独立原生工具窗**）。Host nuance：单字段 explicit 对 font 只翻 flag 不重写 stale text，UI 显示 Host 投影 value（Reset All 重写正确）；lead E2E 未见问题。
- **测试**：模块 **16** + menu **1** + terminal_frame **1** = **18**；全 crate **471 passed / 0 failed / 1 ignored**；`cargo check` 非测试通过；rustfmt owned files 通过。
- **lead 真实 E2E**（`%TEMP%\phase12-lead\config`，真实 Host+SSH 夹具）：QC Esc 关闭→右键 `GPUI E2E` 文件夹行→菜单显示 `编辑文件夹默认值...`→打开模态（`shell-v2-folder-editor.png`）→字号行点「显式」→清空输入 `18`→点 `保存`（约 1.5s）→模态关闭、状态 `Saved folder defaults for `GPUI E2E`.`；`.folder.toml` 写入 `[terminal] font_size = 18`（其他值 materialized）；右键重开→字号显示「显式 18」、配色方案/字体族仍「继承」（`shell-v2-folder-editor-saved.png`）。**verifier-10 独立验收 PASS-with-notes**：右键 GPUI E2E→菜单含编辑文件夹默认值…(180,323)→模态三组/10 字段全 inherit；字号 显式(921,553)→18→保存(974,722)→`folder-defaults-saved`、status/落盘 `.folder.toml`（scrollback 10000/2000000、color_scheme=yshell-default、font_size=18）；重开 font_size explicit 18、配色/字族/备用字体仍 inherit；配色显式→右 chevron→`explicit=afterglow(sel=0)`→保存落盘 `afterglow`；logging enabled pill on、format chevron→raw(sel=0)、directory 粘贴 `C:/logs/p12`→落盘 `[logging] enabled=true directory="C:/logs/p12" format="raw"` 且重开全 explicit；全部重置(850,722)→10 字段 inherit→保存→`.folder.toml` 回仅 id；关闭(918,722)/Esc/×(986,153)/遮罩(1100,400) 均不保存（TOML 哈希不变）；Session 行无 Folder Defaults（`Saved Sessions` 本身是 folder 行故仍有入口）；终端 z+Enter 恰好一次、无泄漏。**组语义（非 bug）**：保存字号后同组 `terminal.scrollback_lines/max_cells` materialize 为 explicit 10000/2000000，appearance 字段仍 inherit；文档不得写成“所有其他字段 inherit”。未测：pending/6s 超时/Host 错误注入、OS keychain 条目、Folder 键盘全表、保存错误。

### 12.3 真实 Go SSH+SFTP 夹具（sftp-fixture-10，task-9；仅 `%TEMP%\sftp-fixture-10`，未入库）

- 临时 Go 1.26 服务器：`golang.org/x/crypto/ssh` + `github.com/pkg/sftp` v1.13.13 `NewRequestServer`，root 目录 + 真实文件操作（listdir/read/write/stat/open/mkdir/rename/chmod/remove/rmdir），同时提供 SSH shell/PTY 最小夹具（prompt `gpui-test@中文终端:~$ `、echo/hello/rows/cols/unknown/exit），密码 `gpui-test`/`hunter2` + 测试公钥；监听 `127.0.0.1:57501`；host key 指纹 `SHA256:HwKtzq78MLi+9cFo8PGPuqlZlxIMOrUmIS+4GVzRqVA`；`logs\server.log` JSONL；脚本 `start-server.ps1`/`reset-fixture.ps1`/`start-e2e.ps1`；`report.md`。
- **verifier-11 新构建（02:11:09）独立复测 PASS**（`report-phase12.md`；fixture 副本端口 57511）：`smoke2` pubkey 连接 66×37；SFTP 打开 ready 不断连，`/` 6 行与磁盘/`sftp_listdir /` 一致；`/data` 4 行、`/upload` 空、root crumb；下载 notes/readme SHA 一致 + `sftp_open read`；上传 local notes v2 52B → `/upload/notes.txt` 52B SHA 一致 + write/creat/trunc；冲突 **跳过**无写入但旧实现生成 `sftp-transfer-5 completed 0 B`（BUG-12-1，已复）；**重命名**写 `notes (1).txt` 52B，原文件保留，server `sftp_open /upload/notes (1).txt`（旧行目标显示原路径，BUG-12-3，已复）；local v3 60B **覆盖** → notes.txt 60B SHA 一致、renamed sibling 保留、transfer completed 100%；属性 60B/666/2026-12-19 18:30、Esc；Chmod 666→660 → `sftp_setstat /upload/notes.txt perm=0660`（Windows os.Chmod 仅映射只读位，列表仍 666）；关闭/重开 SFTP 保持 connected 并重载 `/upload` 2 行；关闭 Transfers→66×23，关闭 SFTP→66×37；无 terminal 泄漏。
- 截图（Phase 12 已复制入 docs）：`shell-v2-sftp-panel.png`（`04-sftp-open.png`）、`shell-v2-sftp-downloaded.png`（08）、`shell-v2-sftp-conflict.png`（12）、`shell-v2-transfers-panel.png`（14，由 02:11:09 verifier-11 真实 Transfers 行替换）、`shell-v2-sftp-properties.png`（16）、`shell-v2-sftp-chmod.png`（17），均 1280×831。所有原图/日志在 `%TEMP%\sftp-fixture-10\shots\`、`out\`、`logs\server.log`；verifier-11 副本 `%TEMP%\verifier-11\shots12\`、`out12\server-log-r3.log`。
- **Transfers 真实队列（verifier-11，02:11:09 build）**：真实 9 行（6 completed 含 skip-zero、3 failed 带 conflict 错误）、计数 9/active0/completed6/failed3/retryable3、进度 100%；逐行 remove completed `transfer-9`→`transfer-removed` total 9→8；批量清除已完成→`Cleared 5 completed transfer(s).` total→3（保留 1 cancelled + 2 failed）；remove cancelled→total 2 failed；在 retry-stuck 行上 pause→paused→resume→running→cancel→cancelled 的 UI→Host 状态机响应正确。**BUG-12-2（中）**：失败行 Retry 旧实现仅 `transfer_queue.retry()+start_next()`，从未提交 worker spec→卡 running 0 B 永久；**BUG-12-1（低）**：跳过冲突被 `queue_task_state_for_report` 当 Completed 0B；**BUG-12-3（低）**：重命名行目标仍原路径。三者均由 lead 在 Host 修复（见 12.5），verifier-11 定向复验 PASS（report-fixes-phase12.md）。**未驱动/边界**：远端 mkdir/delete/rename/edit、冲突取消、真正 in-flight 传输 pause/resume/cancel 与批量 on active、8 MiB 大传输；verifier-11 在 `report-phase12.md` 中逐项列明。

### 12.4 Wire（wire-10，task-8）与测试/构建

- `yshell-gpui-wire/src/projection.rs`：+5 master password dialog 字段、+10 folder_editor 字段（复用 TriStateFieldData）；contract tests +3 → **31 passed**（26 projection + 5 terminal）；fmt 通过；README 新节；未动 app/GPUI/docs。
- Phase 12 验收构建（历史，已被 Phase 13 新构建取代，见 §13）：GPUI `target\debug\gterm-ui-gpui.exe` **2026-12-20 03:00:54**，585,133,460 bytes，sha256 `69D9AB15474057FD76D6D3D90A20E5D5A06F41ADB691807BE5AD1BC662C2C2C6`（警告文案/tests 复正后重建）；Host **2026-12-20 03:02:36**，1,200,808,995 bytes，sha256 `41A2B5047207BDECF72F77BDD19B71F7525F0A989840BC44C0711D079448727E`（含 BUG-12-1/2/3 Host 修复，Phase 13 沿用）；mcp daemon **03:02:37** sha256 `E50E0D0BE85BA7D75F651BE763320594D074F5F0F41293D94FF37EEFA641B11B`。
- `yshell-gpui` **471 passed / 0 failed / 1 ignored**（439→471：auth_dialogs +14、folder_editor +16、menu +1、terminal_frame +1；auth 59 tests）；wire **31**；gpui-host **15**；Host 定向 `runtime::transfer` **9 passed**（+retry_without.../skip/actual destination）、`runtime::sftp_ops` **3 passed**、`runtime::ssh_config::tests` 2、`cargo check -p yshell-sftp --tests` 通过；fmt 3 crates / 复改 Host 文件 rustfmt clean；GPUI warnings 仍 16 条既有，无新 warning。
- 截图 **56** 张 `shell-v2-*.png`（全部 1280×831 无黑边）：+7（auth-master-reset、folder-editor、folder-editor-saved、sftp-downloaded、sftp-conflict、sftp-properties、sftp-chmod）；替换 2（sftp-panel/transfers-panel 为真实夹具版）。
- **独立验收**：Phase 11 verifier-10/11 PASS-with-notes + 定向复验 PASS（`report.md`/`report-fixes.md`）；**Phase 12 verifier-10（task-12）PASS-with-notes**（`%TEMP%\verifier-10\report-phase12.md`：Auth Reset/Folder Editor/回归/文档；警告文案问题已复，定向复验 PASS）；**verifier-11（task-13）PASS-with-notes + BUG-12-1/2/3**（`%TEMP%\verifier-11\report-phase12.md`：真实 SFTP/Transfers 核心通过；BUG 已复，定向复验 `report-fixes-phase12.md` 中）。

### 12.5 BUG-12 修复与定向复验（Host；lead）

- **BUG-12-2（中）失败行 Retry 不真正重试**：`crates/yshell-app/src/runtime/transfer.rs` `retry_sftp_transfer` 现在先要求 worker handle 保留的 `SftpJobSpec`（`sftp_ops.rs` 对 Failed 结果不 `forget`，保留 spec；成功/取消才 forget）；`transfer_queue.retry` 后把 spec 以同一 id `handle.submit` 给 worker，并用 `update_sftp_transfer_progress(...,0,None)` 精确把该任务标 Running（不误标其他 queued 行）；无 spec → `transfer-retry-unavailable` 且保持 failed；worker 不可用 → 重新 fail + `transfer-retry-failed`。`runtime::transfer` 新增 `retry_without_a_retained_spec_refuses_and_keeps_the_row_failed`，并扩展现有测试断言 retry 真实产生第 2 个 worker job 且 spec 相同。
- **BUG-12-1（低）跳过冲突被记 completed 0B**：`queue_task_state_for_report` 新增 `completed==0 && failed.is_empty() && skipped>0 → (Cancelled,None)`；跳过重跑不再计 completed、不被 clear-completed 清除；`tree_reports_map_to_queue_state` 新增 skipped-only 断言。
- **BUG-12-3（低）重命名冲突行目标显示原路径**：`yshell-sftp::TreeTransferReport` 新增 `actual_destination: Option<String>`（tree finish None）；`sftp_jobs.rs` 单文件上传/下载在 `OverwritePolicy::Rename` 实际路径不同于请求路径时写入 Some(actual)；`transfer.rs::apply_sftp_tree_report` 回写 `task.destination_path`；`sftp_ops.rs` Completed 摘要/状态使用 actual destination；测试断言 rename 行目标变为 `/srv/tree (1).txt`。
- **Auth 警告文案**：`auth_dialogs.rs` `MASTER_RESET_WARNING` 改为「重置将清除所有已保存的机密（如密码和口令），并移除主密码；会话、密钥条目和设置仍保留。此操作无法撤销。」；英文/中文映射与测试同步（auth 59 pass）；截图 `shell-v2-auth-master-reset.png` 重拍。
- 修复后重建（Phase 12 验收构建，历史）：GPUI 03:00:54 / `69D9AB15…`；Host 03:02:36 / `41A2B504…`；mcp 03:02:37 / `E50E0D0B…`。verifier-11 真实 SFTP 夹具定向复验 BUG-12-1/2/3 **PASS**（`%TEMP%\verifier-11\report-fixes-phase12.md`）；verifier-10 定向复验 Auth 新文案与文档 **PASS**（`%TEMP%\verifier-10\report-fixes-phase12.md`）。当前 Phase 13 构建见 §13。


## Phase 13（2026-12-20 03:20–04:10，lead + wire-11 + security-11 + known-hosts-11；verifier-10/11 独立验收 PASS（report-phase13.md）；Phase 13 验收构建为历史，当前 Phase 14 见 §14）：Known Hosts 管理器 + Settings Security 主密码 Set/Change/Remove/Reset

### 13.1 Known Hosts 管理器（known-hosts-11；新 `view/host_keys_dialog.rs` + mod/state/terminal_frame/menu/shell）

- **Wire（wire-11，仅 wire 三文件）**：`crates/yshell-gpui-wire/src/projection.rs` 新增 27 个 `#[serde(default)]` 字段（`host_keys_modal_visible`、`host_keys_groups`、`host_keys_selected_group/entry`、`host_keys_key_count`、6 个详情字段、`host_keys_path_text`、status 4 字段、`host_keys_import_visible/text`、`hosts_add_visible/text/error_text/edit_mode`、`hosts_import_path_text/error_text`、`hosts_export_visible/path_text/error_text`）与 `HostKeyEntryData{algorithm,fingerprint,key_line}`、`HostKeyGroupData{host,port:u16,entries}`（`yshell_gpui_wire::projection`，未新增 lib 根 re-export）。Host 无 `hosts_import_visible`：Import 对话框可见性复用 `host_keys_import_visible`（Host 注释也如此）。测试 +1：`known_hosts_manager_fields_decode_real_shapes`（缺省、真实 3 组/3 条目、选中(1,0)/空 -1、Add new、Edit 预填、Import/Export 错误、u16 边界 0/65535、round-trip）+ 34 个 wrong-type payload 覆盖所有新字段；wire **32 passed**（27 projection + 5 terminal），fmt clean。README 新节。
- **State/渲染**：`KnownHostsView`（`view/host_keys_dialog.rs`）镜像全部投影字段（组/条目、select、详情/路径/状态/计数、Add/Edit、Import/Export 标志/文本/错误），`terminal_frame.rs` 从投影同步；`ShellState.known_hosts: KnownHostsView`；严格 `host_keys_modal_visible` 门禁；隐藏时行/字段复位。`KnownHostsState` 保存本地确认/焦点/pending/echo 缓冲。
- **入口**：`menu.rs` Tools → `已知主机...`（i18n；`open_known_hosts_manager`），其余 Tools（私钥/代理/终端样式）保持禁用。
- **模态**：880×640 `已知主机`；header 标题 + shield + `host_keys_path_text` + ×；工具栏 `添加…`（accent）/`编辑…`/`移除…`/`清除全部…`（danger）/`导入…`/`导出…` + `N 个主机 · M 个密钥` + `关闭`；左侧 368px 可滚动列表：每个 `host:port` 组头 + key 数，条目算法 + 指纹，Host selected 高亮；右侧 `密钥详情`：主机/端口/算法/指纹/密钥文件/已保存密钥 + `details_text` fallback；footer 本地化 Host status 或 worker/超时错误；空投影不显示伪选中。组点击 → `select_host_key([g,0])`，条目点击 → `select_host_key([g,e])`（JSON int，Host 顺序）；Edit → `open_host_keys_edit_dialog([g,e])`；Add/Import/Export → open 方法；Close/Esc/×/遮罩 → `close_host_keys_manager`。
- **子对话框**（Host 投影优先 `hosts_add_visible` → `host_keys_import_visible` → `hosts_export_visible`）：Add/Edit 560×400（标题添加/编辑、Host 文本/错误/预填、保存=`submit_host_keys_add_dialog`、取消=`cancel_host_keys_add_dialog`）；Import（`hosts_import_path_text`/`error_text`、`host_keys_import_text` 镜像；`update_host_keys_import_path([text])`/`import_host_keys_from_dialog`/`close_host_keys_import_dialog`）；Export（`hosts_export_path_text/error_text`；`update_host_keys_export_path([text])`/`export_host_keys_to_path`/`close_host_keys_export_dialog`）。每次编辑发完整文本并带 pending-echo 防回滚；Enter 仅在非空提交；Cancel/×/遮罩/Esc 仅关对应子对话框（calls cancel/close）；仅 Host 投影清 visible 才关闭；本地不伪造成功；Host error/worker `method: detail`/6s 超时解析，pending 防重入。
- **Remove/Clear**：本地 `AlertDialog`（`移除已保存的主机密钥` / `清除全部已知主机`）：红色警告，移除提示会删除整个 host:port 组而非仅选中密钥；**Enter/Space/Tab 不确认**；Esc/×/取消/遮罩零 Host 调用；仅红色 `移除`/`清除全部` 鼠标 click → `remove_selected_host_key`/`clear_all_host_keys`；pending/响应解析同上；无选中/计数为 0 时按钮禁用。
- **键盘/门禁/优先级**：Tab/Shift+Tab 列表 + 7 按钮；Up/Down 跨组移动 Host 选中（wrap，经 `select_host_key`）；Enter/Space 激活焦点按钮（Remove/Clear 仅开确认）；Esc 关闭；子对话框：打字/Space/Backspace/Ctrl+V（过滤换行/控制字符，Unicode 保留）、Enter submit、Esc cancel；死键通过 `quick_connect_prefer_text` 吞掉；所有键在可见时消费。优先级 **Auth > Known Hosts（confirm/子对话框 > manager）> Folder Editor > Session Editor > Find > Logging > SFTP 子对话框 > close-tabs > Settings > prompts > About > popup > Quick Connect > docks > terminal**；overlay 在 Settings/Folder Editor 之上、Auth 之下；`terminal_content_owns_keyboard`/`on_scroll` 在 manager 或子对话框可见时为 false；清除 popup/text/confirm 等提示、关闭 about/find。
- **测试**：host_keys_dialog **23 passed**；terminal_frame `known_hosts_projection_maps_groups_entries_subdialogs_and_hidden_rows` +1；全 crate **510 passed / 0 failed / 1 ignored**。
- **lead 真实 Host E2E**（`%TEMP%\phase13-lead\e2e\config`，`known_hosts.toml` 2 组/2 密钥）：Tools→`已知主机...`（菜单启用）→模态 880×640：组 `127.0.0.1:57471`（ecdsa-sha2-nistp256，指纹 `SHA256:HwKtzq78…4GVzRqVA`）、`example.test:2222`（ssh-ed25519，arbitrary SHA256…）；右侧详情与 `2 个主机 · 2 个密钥` 一致；点击第二组→Host 选中高亮、详情切为 host `example.test`/port `2222`/算法/指纹/key file、status `Selected host key example.test:2222 (ssh-ed25519).`；点 `添加…`→添加已知主机 560×400；Ctrl+V 粘贴 `add.example:2222 ssh-rsa AAAA…`（verifier-9 的 `gpui_e2e_access.pub`）+ Enter→1.2s 后 Add 关闭、列表 3 组/3 密钥、新组选中 add.example、status 已添加、`known_hosts.toml` 出现 `[entries."add.example:2222"]`；点 `移除…`→确认窗；Enter 前后截图 sha 相同（`5EA7F49F0FF14E7F…`，未确认）；点击红色 `移除`→known_hosts 无 add.example、列表更新；gpui/host stderr 空。截图：`shell-v2-known-hosts.png`、`shell-v2-known-hosts-add.png`、`shell-v2-known-hosts-remove.png`。
- **限制**：无列表/空处右键菜单（`prepare_host_keys_context_menu` 未用）；无 rfd Browse，Import/Export 仅路径文本；legacy `host_keys_import_text` 仅镜像不展示；文本末尾编辑（append/Backspace/Ctrl+V 过滤），无光标/选区/Delete；无 IME preedit；未知 status/嵌套错误 detail 保留英文 fallback；Add 同一错误文案重试需等 6s 超时；Host `open_host_keys_export_dialog` 不复位上次 error 时旧错误可能先显示；wire `i32` 缺省为 0，真实 Host 发 -1，helpers 验证索引。

### 13.2 Settings Security 主密码 Set/Change/Remove/Reset（security-11；仅 `auth_dialogs.rs` + `settings_dialog.rs`）

- **auth_dialogs.rs**：`MasterDialogKind{Set,Change,Remove,Reset}`（trim/case 容忍；未知 kind 仍 inert）+ `MasterDialogField{Current,New,Confirm}`；`active_auth_modal` 对所有识别 kind 以既有最高优先级消费（原 Forgot→unlock→reset 保留）。卡片：Set（New+Confirm 掩码、≥8 字符 hint、不可恢复警告、取消 + accent `设置`）；Change（Current+New+Confirm、helper、取消 + accent `更改`）；Remove（Current、红色警告“保留文件但不再受主密码保护/备用密钥/无法撤销”、取消 + red `移除`）；Reset（0 输入、原准确红色警告、取消 + red `重置`）。本地缓冲只掩码、不从投影回填明文；隐藏/换 kind/成功清零；`Debug` 脱敏全部缓冲；aria/render 仅圆点。
- **校验/协议**：本地镜像 Host `MasterPasswordVerifier::MIN_LEN=8`（字符计数、不 trim）：空 Current→`current-required`；New<8→`too-short`；New≠Confirm→`mismatch`，本地错误不发 Host。每次编辑同步 `update_master_password_field([current|new|confirm,value])`；提交前按 Host 顺序重同步所有可见字段再单次 `submit_master_password_dialog`（Set: new,confirm；Change: current,new,confirm；Remove: current；Reset: 无）。Host 错误 id（wrong-current→`密码不正确。`、not-set 等）映射中文、未知透传、Host 优先于本地超时/worker；worker `submit_master_password_dialog: …` 前缀 `重置失败`/对应 kind；6s 超时按 kind 文案；pending 冻结编辑/提交/Enter/Esc/Cancel/×/遮罩、不乐观成功、保留输入供改正。**Enter**：Set/Change 提交；Remove/Reset 空动作列表，永不确认。取消/×/Esc/遮罩→`close_master_password_dialog`（只关子对话框；下层 Settings/unlock 保留）。键盘：Tab/Shift+Tab/Up/Down 焦点 wrap，键入/Space/Backspace/Ctrl+V 单行过滤，IME/所有 chord 消费无泄漏。通用取消/× id 现为 `auth-master-dialog-cancel` / `auth-master-dialog-close`；Reset 卡/遮罩/按钮 id 保留 `auth-master-reset-*`（confirm 仍 `auth-master-reset-confirm`）。
- **settings_dialog.rs**：Security 页 `未设置`→`设置主密码…`；`已设置/已设置·已锁定`→`更改主密码…`/`移除主密码…`/`重置主密码…`（Reset 右对齐 danger）；`open_master_password_dialog([kind])` 经 `SettingsEdit::OpenMasterPasswordDialog` + `apply_settings_edit` 发 `HostUiCall`，不缓存/伪造主密码；Host status、经理计数、说明文案（移除保留文件+fallback key；重置删受保护数据）；锁定会话仍启用按钮，Host SecurityState 的 Current 校验是真正门禁；移除旧“master-password actions not available”脚注；经理行仍只读（提示“管理器操作在此版本仅显示计数。”）。
- **测试**：auth_dialogs **72 passed**（59→72；2 个旧 non-reset 忽略测试更新为新契约，reset helpers/tests 保留）；settings_dialog **36 passed**（34→36）；全 crate **510 passed / 0 failed / 1 ignored**；fmt clean。
- **lead 真实 Host E2E**（`%TEMP%\phase13-security\config`，无 master-password.json；Host 03:02:36 + GPUI 03:58:51）：Settings→安全：`主密码 未设置` + `设置主密码…` + 经理计数只读；点击 → Set 对话框置顶（New/Confirm 掩码、≥8 hint、警告、取消/设置），输入 12 字符两次（12 圆点×2）、Tab、Enter→约 1.6s：`master-password.json` 创建（fingerprint `3385de65116ef891`）、Settings 仍开、状态 `已设置` + `更改/移除/重置` 三按钮、状态栏 `Saved the master password setting.`；点击 `更改主密码…`→三行掩码对话框，输入 current=`testpass-123`、new/confirm=`newpass-456`、Enter→约 1.6s：对话框关闭、Settings 保留、fingerprint 轮换 `c38e7cf6aa34ba1a`、无明文/无 stderr。截图：`shell-v2-security-unset.png`、`shell-v2-security-set.png`、`shell-v2-security-settings.png`、`shell-v2-security-change.png`。
- **独立复测（verifier-10 PASS；`%TEMP%\verifier-10\report-phase13.md`）**：弱 5 字符→`请至少使用 8 个字符。`、不一致 14/13→`两次输入的密码不一致。`（均无 Host 调用/无投影 error）；错误 current+合法新→Host `wrong-current`/`密码不正确。`/指纹不变；正确 current→指纹轮换且旧口令重启失败、新口令解锁；Remove 红警告/Enter 不确认/错误口令/取消四路径；“设置→重置”红确认 Enter 不确认/Esc/遮罩只关卡→红重置删 master+secret-fallback、6 session/config/known_hosts 保留/重启无解锁；fallback `secret-fallback.json` 74B（移除后生成、set again 删除）；全部口令仅圆点、日志 6 口令 0 命中、无 panic。**仍未测**：pending/6s/Host error 注入、OS keychain 条目值、四类对话框的 Shift+Tab/Ctrl+V、Reset 的取消/× 单点、Known Hosts 管理器功能（verifier-11 范围）。

### 13.3 构建/测试/截图

- Phase 13 验收构建（历史，已被 Phase 14 新构建取代，见 §14）：GPUI `target\debug\gterm-ui-gpui.exe` **2026-12-20 03:58:51**，588,065,092 bytes，sha256 `D8772D58CE805AADFB86FF018D57030F73FDE208C236AA6F64786E7368DB27DF`。
- Host `target\debug\gterm.exe` **2026-12-20 03:02:36**，1,200,808,995 bytes，sha256 `41A2B5047207BDECF72F77BDD19B71F7525F0A989840BC44C0711D079448727E`（Phase 13 未改 Host）；`gterm-mcp-daemon.exe` 03:02:37 / sha256 `E50E0D0BE85BA7D75F651BE763320594D074F5F0F41293D94FF37EEFA641B11B`。
- `yshell-gpui` **510 passed / 0 failed / 1 ignored**；`yshell-gpui-wire` **32 passed**（27 projection + 5 terminal）；`yshell-gpui-host` **15 passed**；fmt 3 crates clean；GPUI 仍 16 条既有 warning。
- 截图 **63** 张 `shell-v2-*.png`（全部 1280×831 无黑边）：Phase 13 +7：[known-hosts](docs/shell-v2-known-hosts.png)、[known-hosts-add](docs/shell-v2-known-hosts-add.png)、[known-hosts-remove](docs/shell-v2-known-hosts-remove.png)、[security-unset](docs/shell-v2-security-unset.png)、[security-set](docs/shell-v2-security-set.png)、[security-settings](docs/shell-v2-security-settings.png)、[security-change](docs/shell-v2-security-change.png)；README refs 63/63 无缺失。
- **独立验收**：Phase 11/12 verifier-10/11 PASS-with-notes + 定向复验 PASS；**Phase 13 verifier-10（task-19：Security 四类主密码 + 生命周期 + 回归/文档）PASS**（`%TEMP%\verifier-10\report-phase13.md`：四类生命周期/错误/取消/重启/fallback/无明文无泄漏）与 **verifier-11（task-20：Known Hosts 管理器 + 回归/文档）PASS**（`%TEMP%\verifier-11\report-phase13.md`：打开/选择/Add/Edit/Remove/Clear/Import/Export/确认 Enter-Space 不确认/真实连接/无泄漏）；文档旧句已由 lead 复正。**残余未测**：pending/6s/Host error 注入、OS keychain 条目值、Known Hosts 右键菜单/Tab 焦点逐项、rfd Browse；其余 Tools 管理器（Private Keys/Proxies/Terminal Styles）未迁；无 commit。
## Phase 14（历史，2026-12-20 04:35–06:35，lead + wire-12 + proxies-12 + theme-12；verifier-10/11 独立验收 + 修复定向复验 PASS）：Proxies 管理器 + Terminal Styles 管理器（Phase 14 验收构建；当前 Phase 15 见 §15）

### 14.1 Wire（wire-12；仅 wire 三文件）

- `crates/yshell-gpui-wire/src/projection.rs`：新增 48 个 `#[serde(default)]` 字段（**27 proxies**：`proxies_modal_visible/editor_visible/editor_error_text/editor_session_seq/rows/selected_index/summary_text/status_text/status_kind_text/status_param_1_text/status_param_2_text/test_result_text/remove_confirm_visible/remove_blocked/referencing_text/editor_is_new/editor_id_text/editor_name_text/editor_protocol_index/editor_host_text/editor_port_text/editor_username_text/editor_password_text/editor_dns_by_proxy/editor_password_stored/editor_save_enabled/test_in_flight`；**12 theme_manager**：`theme_manager_visible/rows/selected_index/default_name_text/selected_is_default/builtin_count/user_count/preview/preview_background/remove_confirm_visible/remove_name_text/remove_reference_count`；**9 theme_editor**：`theme_editor_open/builtin/id/name/foreground/background/cursor/selection/ansi`）与 `ProxyRowData{id,name,protocol,address,username,password_stored,dns_by_proxy,used_by,selected}`、`ThemeManagerRowData{id,name,swatches:Vec<[u8;3]>,builtin,selected,current}`、`ThemePreviewFrame{width,height,cell_width,cell_height,rgba}`（Host `TerminalFrame` 的 `surface_background` 忽略；wire 不依赖 yshell-terminal）。无 lib 根 re-export；`proxies_editor_password_text` Host 始终为空；`-1` 空选中约定；`-1` 缺省值注意（wire 缺字段 default 0，消费方按 index>=0 判空/归一化）。字段 names/types 与 Host `projection.rs` 1:1（27+12+9=48 全部）；预览完整 746×118 RGBA 帧可解码。+3 tests（30 projection + 5 terminal = **35 passed**）+ 82 wrong-type payloads（共 236）；fmt clean；README 新节。
- **ThemePreviewFrame 偏差**：Host `TerminalFrame` 有 `surface_background`；wire 忽略它（surface 颜色通过 `theme_manager_preview_background` 传递），Host JSON 可正常解码，round-trip 后不包含该 key。

### 14.2 Proxies 管理器（proxies-12；新 `view/proxies_dialog.rs` ~5.5k 行含 34 tests + mod/state/terminal_frame/menu/shell）

- 状态/渲染：`ProxiesView` 镜像全部 27 字段（rows → `ProxyRow`，密码文本包 `RedactedText`），`ShellState.proxies`，`terminal_frame` 同步；hidden 重置本地状态；layers 仅来自 Host flags：blocked > confirm > editor > manager；`!visible ⇒ Hidden`。`ShellView.proxies: ProxiesState` 保存草稿/焦点/echo/pending。
- Tools→`代理...` 启用 → `open_proxies_manager`；Known Hosts 不变；Private Keys/Terminal Styles 当时仍禁用（Terminal Styles 由 §14.3 启用）。管理器 960×640：header `代理` + summary + ×；真实行表：名称、协议、地址、用户名、已保存密码徽标（已保存/—）、DNS 经代理（开/关）、被引用会话/未引用、Host `row.selected` 高亮；空态“还没有托管代理。新建一个即可在会话中使用。”；footer 本地错误/本地化 Host status/测试结果（失败 critical）；工具栏 `新建…`（accent）/`编辑…`/`复制`/`测试`（`test_in_flight` → “测试中…” disabled）/`移除…`/`关闭`，按 Host rows/selection/test flag + 本地 pending 启用；行点击 → `select_proxy([i32])`。
- 编辑器（640×440 **显式高度**，`proxies-editor-card`）：标题 新建/编辑代理 + 草稿说明；名称；协议四 chips SOCKS4/SOCKS4a/SOCKS5/HTTP CONNECT（点击或 ←→ → `select_proxy_editor_protocol([index i32])`）；主机（127.0.0.1 是占位符，不是值；空主机 Host `save_enabled=false`）；端口 digits-only；用户名；密码仅圆点/无 aria value/写只本地缓冲（每次编辑 `update_proxy_editor_password([full])`；离开/切换 `editor_session_seq` 清零；`password_stored` 徽标/留空保留提示）；DNS 经代理 toggle → `toggle_proxy_editor_dns`；Host `proxies_editor_error_text`（本地化前缀 + Host detail；port>0 已映射中文，未知 detail 保留原文；feedback 外置在滚动区外/footer 分割线上方完整显示）；`editor_save_enabled` 控制 Save/Enter；取消/×/Esc/遮罩 → `cancel_proxy_editor`；保存 → `save_proxy_editor`（Enter 在字段且 save_enabled 时也提交）；Host 测试 in-flight/result 只读展示（编辑器内无独立测试按钮，同 Slint）。每次编辑 full value + echo guard；pending 冻结全部键/关闭，保存只从 Host 投影（editor 关闭/新 error）、worker 状态 `save_proxy_editor: …` 或 6s 超时解决；无乐观关闭。
- **复制/移除**：Host dispatch 未暴露 `duplicate_selected_proxy` / `request_proxy_remove` 直接入口 → 采用真实行右键菜单两调用 `prepare_proxy_context_menu([selected_index])` → `duplicate_proxy_from_menu()` / `remove_proxy_from_menu()`，同一 pending 守卫；先以真实 Host rows 断言 selected index；`ProxiesPending::Duplicate` / 新增 `RemoveRequest`，防重入、6s 超时、worker 错误 `prepare_proxy_context_menu:`/`duplicate_proxy_from_menu:`/`remove_proxy_from_menu:` 解析；不乐观。若未来 Host 增加直接 dispatch，替换 `duplicate_proxy_context_actions` / `request_proxy_remove_context_actions` 即可。
- 移除确认由 Host 投影：`proxies_remove_confirm_visible` → 红警告“移除代理配置`<name>`？此操作无法撤销。”+ `取消`/red `移除`；**Enter/Space/Tab/字符/Ctrl+V 不确认**；仅红 `移除` 鼠标 click → `confirm_proxy_remove`（pending）；取消/×/Esc/遮罩/backdrop → `cancel_proxy_remove`。被引用：`proxies_remove_blocked` → 阻止卡（`proxies_referencing_text` + `将引用会话改为不使用代理` → `set_referencing_sessions_to_no_proxy`；×/取消/Esc/遮罩 → `dismiss_proxy_remove_warning`）；无红确认按钮；Host 成功后只清 blocked，不直接置 confirm，需再次点 `移除…`（无伪造确认）；不乐观删除，confirm 保持到 Host 清 flags。
- 键盘：manager Tab/Shift+Tab 列表+6 按钮、↑↓ 环绕 Host 选中 → `select_proxy`、Enter/Space 激活、Esc 关闭；editor Tab Name→Protocol→Host→Port→Username→Password→DNS→Save→Cancel，typing/Space/Backspace/Ctrl+V、端口 digits、←→/Enter/Space 协议 chips、DNS Enter/Space、Save/Cancel、字段 Enter 保存（save_enabled）、Esc 取消 editor、死键/AltGr 处理；所有键消费。优先级 **Auth > Known Hosts > Proxies（blocked/confirm > editor > manager）> Folder Editor > Session Editor > Find > Logging > SFTP 子对话框 > close-tabs > Settings > prompts > About > popup > QC > docks > terminal**；overlay 绘在 Known Hosts 下方/Folder Editor 上方；IME/paste/on_scroll 门禁；popup/text/confirm prompt 清理 + about/find 关闭。
- **Lead 发现并复的 BUG（最终构建已含）**：
  - **BUG-14-1（中）Duplicate/Remove 永不派发**：初版按钮 `Duplicate` 先 `begin_duplicate` 设 pending，再 `proxies_emit_pair` 开头 `if pending.is_some() return` → 两条 Host 调用都没发；Remove 路径未设 pending 也不能防重入。lead E2E 初见 6s “复制未完成，请重试。”。修复：`proxies_button_actions` 纯 planner 同时设 pending+返回精确动作序列，`proxies_emit_sequence` 不再 pending 否决；新增 `RemoveRequest` pending、`begin_remove_request`、状态/错误/超时解决；+6 tests（27→33）。lead 复测：复制 → 2 行/`p14a copy.toml`/selected copy/`proxies-duplicated`；移除 Enter 截图不变 → 红移除 → copy 文件/行删除/`proxies-deleted`。
  - **BUG-14-2（中）编辑器 footer 按钮鼠标点击不命中**：自动高度卡片（`flex_col` 无 h + flex_1 body）下 footer Save/Cancel 经 PostMessage 鼠标点击无效（键盘 Enter 保存可用；系统点击可保存，说明 hit-box 异常）；lead 加显式 `.h(px(440.0))` 后点击 footer（y≈613）保存成功。最终构建含此复正。**教训**：GPUI 含 flex_1 body 的自动高度 modal 应给显式高度以保证 footer 命中。
- **verifier-10 发现并已复（最终构建含）**：**BUG-14-B（低-中）** 编辑器错误行被 footer 裁切（port 0/70000 只露上半行）→新增滚动区外 `proxies_editor_feedback`（`flex_none`，body 后、divider/footer 前），错误/测试 hint/结果始终完整；`port must be greater than zero` 映射 `端口必须大于 0`；+1 test（33→34）。**BUG-14-A（Host 中等持久化）** `set_referencing_sessions_to_no_proxy` 只 save_proxy_config、不写 session → 清引用后文件仍含 `proxy_profile_id`、移除后悬空、重启 summary/used_by 不一致；修复 `runtime/proxies.rs` 收集引用 profile 快照→清内存→逐 session `session_tree().update_session` 落盘→save proxies（失败报错不显示成功）；`runtime::tests::proxies` 加 reload/磁盘断言（5 passed）。lead 复测新 Host：blocked→清引用后 `smoke2.toml` 无 proxy_profile_id、summary 0/used_by 空、重启 summary `1 profile · 0 referenced`。**lead 复测 BUG-14-B**：port 0 完整显示“⚠ 无法保存代理配置：端口必须大于 0”。**verifier-10 其余 Proxies 功能全部 PASS**（打开/空态/新建/编辑改名协议端口 DNS/取消/复制/测试/移除确认 Enter-Space 不确认/四取消路径/blocked 取消/掩码/无泄漏/回归）；定向复验 PASS（report-fixes-phase14.md）。
- lead 真实 E2E（`%TEMP%\phase14-lead2`）：Tools→代理（空态 summary 0）→新建（填名 p14a、实际输入主机 127.0.0.1、端口默认 1080；协议默认 SOCKS5/DNS 开）→鼠标点击保存→ `proxies/p14a.toml`：`id="proxy-…"; name="p14a"; protocol="socks5"; host="127.0.0.1"; port=1080; resolve_dns_by_proxy=true`、1 行 selected、status `已保存新代理配置。`；复制→2 行、`p14a copy.toml`、`p14a copy` selected、status `proxies-duplicated`；移除→Host 投影红确认、Enter 前后 screenshot sha 相同、红移除→文件/行删除、rows=1 selected=0、status proxies-deleted；测试→`proxies-test-failed`、真实 `Test failed: TcpConnect: cannot connect to proxy 127.0.0.1:1080 … os error 10061 (stage: proxy-negotiation)`；无 stderr。截图：[`shell-v2-proxies.png`](docs/shell-v2-proxies.png)（2 行/复制选中）、[`shell-v2-proxies-editor.png`](docs/shell-v2-proxies-editor.png)（新建编辑器实填）、[`shell-v2-proxies-remove.png`](docs/shell-v2-proxies-remove.png)（Host 投影红确认）、[`shell-v2-proxies-test.png`](docs/shell-v2-proxies-test.png)（真实测试失败）。
- 修复后 lead 真实 E2E（最终 Host 08:51:00 + GPUI 08:53:08，`%TEMP%\phase14-fix`）：配置预置 `proxies/p14fix.toml` 且 `sessions/GPUI E2E/smoke2.toml` 根 `proxy_profile_id="proxy-p14fix"` → manager `used_by=smoke2`/summary `1 profile(s) · 1 referenced` → 移除 → blocked card（`blocked=true/confirm=false/refs=smoke2`）→ 点击 `将引用会话改为不使用代理` → session 文件无 `proxy_profile_id`、`used_by=""`、summary `0 referenced`、status `proxies-cleared-from-sessions` → 重启 Host 后 summary `1 profile(s) · 0 referenced`、used_by 空；随后新建填名/主机/端口清 0 → Enter → editor 留开、投影 `Cannot save proxy profile: port must be greater than zero`，截图完整红行“⚠ 无法保存代理配置：端口必须大于 0”。\n- 测试：proxies_dialog **34 passed**（27→34：pending+emit 两调用、selected index、RemoveRequest resolution、按钮计划/禁用/下层、编辑器 feedback 内容/槽位顺序）；terminal_frame `proxies_projection_maps_rows_editor_remove_flags_and_hidden_resets` +1；Host `runtime::tests::proxies` **5 passed**；全 crate **574**。\n- 限制：summary 为真实 rows 计数的中文合成（`proxies_summary_text` 镜像/测试但不原样绘制）；无行右键菜单；复制/移除两调用 transport；编辑改名/协议/错误/密码存储/取消等 verifier-10 已 PASS；pending/6s/worker 注入、完整键盘全表、IME、复制带密码 profile 的 secret、SOCKS4 stale secret、OS keychain 未测；错误行显示时 DNS helper 底部可能需滚动；管理器打开时 `proxies_editor_*` Host 投影仍保留最后草稿（按 visible gate，不渲染）；无独立 OS 窗口/替身后端。

### 14.3 Terminal Styles（主题）管理器（theme-12；新 `view/theme_manager_dialog.rs` ~5.4k 行含 28 tests + mod/state/terminal_frame/menu/shell）

- 状态/渲染：`ThemeManagerView` 镜像全部 `theme_manager_*`/`theme_editor_*` 字段（rows/swatches/default/counts/preview/remove confirm/editor 字段）；`terminal_frame` 映射；`ShellState.theme_manager`；隐藏/空投影复位；`ThemeManagerState` 本地焦点、逐字段 editor echo 草稿、pending/timeout/inline 错误、无乐观状态。空 rows 时 selected 归一 -1。
- Tools→`终端样式...` 启用 → `open_theme_manager`；菜单测试更新（仅 Private Keys 仍禁用）；管理器 960×680：header `终端样式` + counts `内置 N · 自定义 M` + ×；左侧 372px 可滚动列表：名称、内置/自定义、当前默认徽标、前 4 角色 + ≤8 强调色色块（Host swatches）、选中高亮；右侧真实预览：Host RGBA→BGRA `RenderImage` 贴合 500×150 框，背景 `theme_manager_preview_background`；缺/坏帧显示本地化说明不伪造终端文本；默认名/内置/自定义计数、角色色 4 + 强调色 chips、只读/可编辑提示。工具栏 `应用为默认`（`apply_theme_manager_selection`；selected_is_default/current 时禁用）/`编辑…`（`open_theme_editor([selected_id])`；builtin 禁用）/`复制为自定义`（`clone_selected_color_theme` 或 `clone_color_theme([id])`）/`删除…`（`request_delete_color_theme([id])` / `request_delete_selected_color_theme`；builtin 禁用）/`关闭`（`close_theme_manager`）；行点击 → `select_theme_manager_row([i32])`。所有按钮 pending 防重入、6s 超时、worker 错误 `method: detail`/fail_status；无乐观状态。
- 编辑器（760×680，显式高度）：（2026-12-25 追加：顶部固定 `预览` 条显示 Host `theme_manager_preview` 500×150 实时预览帧，表单可滚动；in-shell/native 均生效，无帧回退文案）`编辑终端样式` + 自定义/内置徽标 + 样式 ID；名称（`update_theme_editor_name`）；角色颜色 4 行（前景/背景/光标/选区，Host role ids `foreground/background/cursor/selection` → `update_theme_editor_role_color([role,hex])`）；ANSI 16 色两列（index i32 → `update_theme_editor_ansi_color([index,hex])`）+ 当前草稿 chips；每次编辑 full value + 逐字段 echo guard；footer **仅 `取消` + accent `保存`**：保存 → `save_theme_editor`（Enter 在字段/保存按钮；保存+关闭，不切换全局默认主题）；取消/×/Esc/遮罩 → `close_theme_editor`；builtin 只读（仅关闭）；Host 校验错误/worker 前缀/6s 超时 inline 中文；不乐观。**“保存并应用”按钮已移除**（verifier-11 BUG-14-A：Host `save_theme_editor_with_appearance` 只保存主题+appearance defaults、不调用 `apply_theme_manager_selection`；默认切换只走管理器 `应用为默认`）。**空主题名校验（verifier-11 BUG-14-B）**：Host `save_theme_editor` 增加 trim 后非空校验 `theme name must not be empty`，失败时 editor 留开、原主题不覆盖；`runtime::tests::theme` +1（33）。**编辑器为顶层覆盖卡**（编辑器打开时取代管理器卡，非叠在后面；关闭后预览回到管理器）。
- 删除确认：Host `theme_manager_remove_confirm_visible` → 红警告“删除终端样式”+ 名称/引用数（“有 N 个已保存的会话、文件夹或配置正在引用它，删除后这些引用将改为默认样式。”）+（历史：当时还有“按 Enter 或空格不会确认删除；请点击红色‘删除’按钮。”教学句，2026-12-24 晚已删；Enter/Space 不确认的行为不变）+ `取消`/red `删除`；**Enter/Space/Tab/字符永不确认**（路由器无 confirm intent）；仅红 `删除` 鼠标 left click → `confirm_delete_color_theme`（pending）；Esc/×/取消/遮罩/backdrop → `cancel_delete_color_theme`；仅选中/名称匹配的自定义主题可删，内置永不可删。
- 键盘：manager Tab/Shift+Tab 列表+5 按钮、↑↓ Host selection、Enter/Space 激活、Esc/×/backdrop 关闭；editor Tab 字段/按钮、typing/Backspace/Ctrl+V 单行、Enter 保存、Esc 取消 editor、关闭；所有键消费；IME/paste/on_scroll/popup 门禁。优先级 **Auth > Known Hosts > Proxies > Theme Manager（delete confirm > editor > manager）> Folder Editor > Session Editor > Find > Logging > SFTP 子对话框 > close-tabs > Settings > prompts > About > popup > QC > docks > terminal**；overlay 绘于 Known Hosts/Proxies 之上、Auth 之下。
- 测试：theme_manager_dialog **28 passed**；terminal_frame `theme_manager_projection_maps_rows_preview_editor_and_hidden_resets` +1；全 crate **574**。
- lead 真实 E2E（`%TEMP%\phase14-lead`）：Tools→终端样式：28 内置/0 自定义，列表 Afterglow/ANSI Colors…/gTerm Default 默认、右侧真实 RGBA 终端预览文本/语法着色、角色色/强调色 chips、默认 gTerm Default、内置不可编辑提示；复制为自定义 → 新 `themes/user-1797716046600-0.toml` + 编辑器（旧构建；名称 gTerm Default Copy 预填、4 角色/16 ANSI hex 与色块、旧 footer 含保存并应用/保存/取消——修复后仅取消/保存，见上）；鼠标点击保存 → editor 关闭、user=1、rows=29、列表计数 `内置 28 · 自定义 1`、右侧自定义/应用为默认启用；应用为默认 → default name `gTerm Default Copy`、`selected_is_default=true`、`config.toml color_scheme="user-1797716046600-0"`；删除… → Host 红确认（名称/1 个引用/Enter-Space 提示）；Enter 前后截图 sha 相同；红删除 → 主题文件删除、rows=28/user=0/default `gTerm Default`、`color_scheme="yshell-default"`。截图：[`shell-v2-terminal-styles.png`](docs/shell-v2-terminal-styles.png)（内置列表+真实预览）、[`shell-v2-terminal-styles-editor.png`](docs/shell-v2-terminal-styles-editor.png)（克隆编辑器）、[`shell-v2-terminal-styles-saved.png`](docs/shell-v2-terminal-styles-saved.png)（自定义 1/应用启用）、[`shell-v2-terminal-styles-delete.png`](docs/shell-v2-terminal-styles-delete.png)（红确认+Enter 提示）。
- **verifier-11 独立验收（report-phase14.md）**：PASS-with-notes + 2 非阻断 BUG（均已复）。PASS：28 内置/0 自定义、真实 740×114 RGBA 预览与背景一致、选 Afterglow 应用→`color_scheme="afterglow"`、恢复 gTerm Default→config 字节回原样；内置 Edit/Delete 无效；克隆→user 主题→取消不写盘、改名称/前景/背景/ANSI1 保存写盘+行/预览更新、重开预填；无效 hex→编辑器留开“保存样式失败：theme has invalid color values”/文件不变；应用自定义后真实终端空白像素=编辑背景；泄漏测试无；删除确认 Enter/Space 不改、Esc/取消/遮罩取消、红删除删文件并回退 `yshell-default`；回归通过。修复后 lead 复测：编辑器 footer 仅取消/保存（截图已重拍）；Host 空名单元测试通过。**限制/边界**：列表不自动滚到当前选中/默认行（初始打开默认 gTerm Default index 27 也在折叠下；克隆保存/应用用户行同样；右预览/默认名正确）；仅名称/hex 文本编辑（无 color picker/预设、无 rfd Browse）；仅 Tools 入口，**Settings→Appearance 管理入口 Phase 15 已接（见 §15）**；编辑器打开时替代管理器卡；未知状态/嵌套错误 detail 英文 fallback；同一 plain 失败文案重试可能等 6s 超时；无独立 OS 窗口。**verifier-11 定向复验 PASS（report-fixes-phase14.md）**。

### 14.4 构建/测试/截图与验收

- GPUI `target\debug\gterm-ui-gpui.exe` **2026-12-20 06:23:13**，593,522,920 bytes，sha256 `4121F0745207495898690BC0B19FEF481897FEDFAEE2518C2FB871C9630119D9`；Host `target\debug\gterm.exe` **2026-12-20 06:18:23**，1,200,808,297 bytes，sha256 `73EEB890187931A76E1F97CF212262F611D28A0E71808812239FA84CC146793A`（含 BUG-14-A 清引用落盘 + 主题空名校验）；`gterm-mcp-daemon.exe` 06:18:23 / sha256 `2F8C1AD6AFF9DC54DF9FB30061F6F5A7F8FA634AA1DB0BD5D52F835BF0847177`。
- `yshell-gpui` **574 passed / 0 failed / 1 ignored**（proxies 34、theme_manager 28、terminal_frame +2、auth 72、settings 36、host_keys 23 等）；`yshell-gpui-wire` **35 passed**（30 projection + 5 terminal）；`yshell-gpui-host` **15 passed**；Host `runtime::tests::proxies` **5** / `runtime::tests::theme` **33** passed；fmt 3 crates clean；GPUI 20 条非阻断 dead-code/unused warning。
- 截图 **72** 张 `shell-v2-*.png`（全部 1280×831 无黑边）：Phase 14 +9：[proxies](docs/shell-v2-proxies.png)、[proxies-editor](docs/shell-v2-proxies-editor.png)、[proxies-remove](docs/shell-v2-proxies-remove.png)、[proxies-test](docs/shell-v2-proxies-test.png)、[proxies-error](docs/shell-v2-proxies-error.png)、[terminal-styles](docs/shell-v2-terminal-styles.png)、[terminal-styles-editor](docs/shell-v2-terminal-styles-editor.png)（修复后仅取消/保存）、[terminal-styles-saved](docs/shell-v2-terminal-styles-saved.png)、[terminal-styles-delete](docs/shell-v2-terminal-styles-delete.png)；README refs 72/72 无缺失。
- **验收**：Phase 11–13 verifier-10/11 PASS + 定向复验 PASS；**Phase 14 verifier-10（task-25：Proxies）报告 2 项已复 BUG（BUG-14-A Host 清引用不落盘、BUG-14-B 错误行裁切）**（lead E2E + 单元测试见 §14.2）；**verifier-11（task-26：Terminal Styles）PASS-with-notes + 2 项非阻断 BUG（保存并应用不切默认→按钮移除；空主题名可保存→Host 校验）→ 已复**。报告 `%TEMP%\verifier-10\report-phase14.md` / `%TEMP%\verifier-11\report-phase14.md`。**定向复验（verifier-10/11）PASS**（`%TEMP%\verifier-10\report-fixes-phase14.md` / `%TEMP%\verifier-11\report-fixes-phase14.md`）；无 commit。

## Phase 15（2026-12-20 06:45–09:08，lead + wire-13 + private-keys-15 + theme-12；verifier-10 核心 PASS-with-notes；verifier-11 最终复验 FAIL/未签收：BUG-15-C/D/E 源码已复，随 Stage A 整包重建验收）：Private Keys 管理器 + Settings→Appearance 管理终端样式入口

### 15.1 Wire（wire-13；仅 wire 三文件）

- `crates/yshell-gpui-wire/src/projection.rs`：新增 **48 个 Host 字段**（`private_keys_*` 24：modal_visible/rows/selected_index/summary_text/details_text/public_key_text/test_result_text/status_text/status_kind_text/status_param_1_text/status_param_2_text/remove_confirm_visible/deploy_confirm_visible/deploy_command_text/deploy_summary_text/remove_warning_text/import_label_text/import_path_text/import_passphrase_text/remember_import_passphrase/import_enabled/passphrase_text/passphrase_stored/passphrase_manage_enabled；`keys_generate_*` 12：visible/result_visible/algorithm_index/algorithm_options/label_text/comment_text/passphrase_text/confirm_text/error_text/public_key_text/fingerprint_text/result_label_text；`keys_import_*` 4：visible/tab/paste_text/error_text；`keys_export_*` 4：visible/path_text/public_key_text/error_text；`keys_deploy_*` 4：target_options/target_index/key_label_text/error_text）+ `PrivateKeyRowData{id,label,algorithm,fingerprint,passphrase_stored,material_present,used_by,selected}`。全部 `#[serde(default)]`；Host-vs-wire 字段 diff 为 0；`keys_import_tab` 0 文件/1 粘贴；算法 options `["ED25519","RSA"]`；口令/导入粘贴/材料等秘密字段 Host 投影恒空；`private_keys_selected_index` -1 空选中约定；无 lib 根 re-export。+3 tests（33 projection + 5 terminal = **38 passed**）+62 wrong-type payload（总计 603）；fmt clean；README 新节。
- **无新 wire 字段用于 Settings Appearance 入口**：按钮走既有 `HostUiCall open_theme_manager`。

### 15.2 Private Keys 管理器（private-keys-15；新 `view/private_keys_dialog.rs` ~9.4k 行含 34 tests + mod/state/terminal_frame/menu/shell）

- 状态/渲染：`PrivateKeysView` 镜像全部 48 字段命名 1:1 + Vec<PrivateKeyRowData>；`ShellState.private_keys`；`terminal_frame` 映射/隐藏复位测试；`PrivateKeysState` 焦点/层、pending/timeouts/inline error、echo-guarded drafts、`RedactedText` 只写秘密缓冲、copy feedback；`ShellView.private_keys`；隐藏/关闭清秘密与浮层；不伪造 Host 行/flag/错误/成功。
- **Tools→`私钥...` 启用** → `open_private_keys_manager`；全部 Tools 条目（Known Hosts/Proxies/Terminal Styles/Private Keys/Logging）无禁用；menu 测试更新为无禁用项。
- **管理器 960×680**：`私钥` header + Host summary (`0 key(s) · 0 passphrase saved · 0 referenced…`) + ×；左侧列表真实行：label、algorithm、fingerprint、口令未保存/已保存徽标、材料存在、used_by 引用显示、Host selected 高亮；空态；右侧详情：`details_text` fallback（Host 英文 Label/Algorithm/Fingerprint/Secret ref/Material/Passphrase/Used by 等长文本）、公钥等宽块 + `复制公钥`/已复制反馈（本地 clipboard 写自投影 `private_keys_public_key_text`）、`测试结果`、status kind/params 本地化、inline errors；口令管理：只写 masked input→`update_private_keys_passphrase_input([full])`、`passphrase_stored` 徽标、`保存口令`→`save_selected_private_key_passphrase`/`忘记口令`→`forget_selected_private_key_passphrase`（`passphrase_manage_enabled`）；仅圆点/无 aria 明文/Debug 脱敏；选择变更/隐藏清空。工具栏：`生成…`(accent)/`导入…`/`重命名…`/`测试`/`导出…`/`部署…`/`移除…`/`关闭`，空态/无选中/无材料按真实 rows/selection/material 启用；行点击/↑↓→`select_private_key([index])`。
- **两调用 transport**：Test/Export/Deploy/Remove 走真实 `prepare_private_key_context_menu([selected_index])` → `test/export/deploy/remove_private_key_from_menu()`（同一 pending，先对真实 selected index 断言；重复 Test 处理 prepare 中间 `private-key-selected` 投影）；Export 打开复用 prepare→export_from_menu；Remove 请求同样 prepare→remove_from_menu（Host 置 remove_confirm_visible）。Host dispatch 无直接 `request_private_key_remove/deploy` 等入口；未改 app（除 lead 的 remember 一项）。
- **Generate 580×460**：算法 ED25519/RSA chips（`select_private_keys_generate_algorithm([i])`）；标签/注释/口令/确认输入（`update_private_keys_generate_label/comment/passphrase/confirm` 全量、口令/确认 masked 只写）；错误 inline（`keys_generate_error_text`）；生成→`generate_private_key_from_form`（pending、按钮“生成中…”，结果投影/错误/6s 超时解决）；取消/×/Esc/遮罩→`close_private_keys_generate_dialog`。**结果页 580×340**：`Generated key` 标题、标签/指纹/公钥等宽块+复制、`finish_private_keys_generate_dialog`（完成/关闭结果，密钥保留）/×/关闭；生成约 3-4s（真实 Host）；无假设即时。秘密缓冲在成功/关闭清空。
- **Import 620×580**：tabs 文件/粘贴（`keys_import_tab`；`select_private_keys_import_tab([i])`）；文件页 label/path/passphrase（`update_private_keys_import_label/path/passphrase`；口令 masked 只写）、**记住口令为真实可交互 chip**（Host 投影 `private_keys_remember_import_passphrase`；点击/Enter/Space→`toggle_private_keys_remember_import_passphrase([HostArg::Bool(!flag)])`；Host dispatch 由 lead 新加；不本地改值）；`private_keys_import_enabled` 控文件提交；粘贴页 masked 多行只写区（无 aria value；Enter 插入换行；Ctrl+V 规范化 CRLF/去控制字符；本地非空 gating）；错误 `keys_import_error_text` inline；导入→`import_private_key_from_dialog`（成功关闭并清 buffers）/取消→`close_private_keys_import_dialog`。
- **Export 540×360**：公钥只读+复制；路径→`update_private_keys_export_path([text])`、错误 `keys_export_error_text` inline、导出→`export_private_key_to_path`、取消→`close_private_keys_export_dialog`；pending/6s/worker 前缀；不乐观关闭。
- **Deploy 600×500**：目标 options/index→`select_private_key_deploy_target([i])`；key label、`private_keys_deploy_summary_text`、`private_keys_deploy_command_text` 只读命令预览、`keys_deploy_error_text` inline；部署→`confirm_private_key_deploy`（Host 可能真连接/追加并耗时；pending 显示“部署中…”/禁用、无假成功）；取消/×/Esc/遮罩→`close_private_keys_deploy_dialog`；结果只来自 Host 投影/status。
- **Rename 520×260**：本地 prompt 预填当前 label；trim 空/与当前同名禁用（不发 Host）；有效提交→`rename_selected_private_key([label])` pending，只从 Host 投影更新；Esc/×/取消不写。
- **Remove 520×250**：Host `private_keys_remove_confirm_visible` + `private_keys_remove_warning_text` 红警告、key label、used-by；`移除私钥` 红色标题；提示“焦点移到红色‘移除’按钮也不会确认；只有鼠标点击才会移除。”；**Enter/Space/Tab/字符/Ctrl+V 永不确认**；仅红 `移除` 鼠标 click→`confirm_private_key_remove`（pending 防重入/失败留卡+inline 错误）；取消/×/Esc/遮罩→`cancel_private_key_remove`；不乐观关闭。
- **键盘/modal/门禁**：manager Tab/Shift+Tab、↑↓ Host selection、Enter/Space 激活、Esc 关闭；import/generate 等焦点表（Tab/Shift+Tab、←→/↑↓ chips、Enter 在文本字段仅在允许时提交、Ctrl+V、Backspace、Esc 取消当前层）；所有键在可见时消费；死键/AltGr 处理；IME/platform paste/on_scroll gates 包含 `private_keys_visible()`；popup/text/confirm 提示清空、About/Find 关闭。优先级 **Auth > Known Hosts > Proxies > Theme Manager > Private Keys（Remove > Deploy > Export > Import > GenerateResult > Generate > local Rename > Manager）> Folder Editor … > terminal**；overlay 在 Theme Manager 之上、Auth 之下。
- **Lead 发现并复的 BUG（最终构建含）**：初版所有 Private Keys 子对话框沿用 auto-height `private_keys_dialog_shell`（仅 `.w(px)`）→ footer 按钮（生成/完成/红移除等）鼠标点击不命中（Enter 可生成；lead 复现）。修复：所有卡片显式高度（manager 960×680、rename 520×260、generate 580×460、result 580×340、import 620×580、export 540×360、deploy 600×500、remove 520×250）；shell 增加 `height` 参数 `.h(px(height))`，body `flex_1/min_h_0/overflow_y_scroll`、header/divider/footer `flex_none`、footer 最后子元素；remove card 显式高度+可滚 body；新增 structural test `subdialog_cards_pin_explicit_heights_and_footer_is_last_child`（高度常量范围、shell `.h(px(height))`、body 滚动、footer last-child、各调用 sites 高度常量、manager 960×680）；module 33→**34**。
- **Host dispatch 补齐（lead）**：`crates/yshell-app/src/host/dialog_dispatch.rs` 新增 `toggle_private_keys_remember_import_passphrase` → `arg_bool(args,0)` → `runtime.toggle_private_keys_remember_import_passphrase(a0)`；Host 7:22 build 含；`runtime::tests::*` 不改。
- **lead 真实 Host E2E（最终构建 `%TEMP%\phase15-lead2`）**：Tools→私钥空管理器（0 keys/0 passphrase/0 referenced；按钮灰）；生成…→填标签 `p15mouse`→鼠标点击 `生成` (881,633) → 约 3-4s（按钮“生成中…”）→结果页：标签 p15mouse、指纹 `SHA256:9XvoMgoLZz5MfvppT3vi+WybYDTpQo0jmy/RX3rWrxk`、公钥 `ssh-ed25519 AAAA…`，`config/keys/p15mouse.toml` 259B；结果页“完成”鼠标点击 lead 一次未在 1.5s 内观察到关闭（后由 Host probe 完成 finish；可能异步时序/需 verifier 复核点击命中）；manager 行 p15mouse（未保存口令/材料存在/指纹/未被引用）；移除…（prepare→remove 两调用约 >1.2s 后出确认）→Host 红确认 `移除私钥` + `Removing \`p15mouse\` deletes its private key material and passphrase from the secret store. Used by: no saved session.` + Enter 提示→Enter 前后截图 sha 相同→红移除(851,531) → 约 3-5s 后 remove_confirm=false/rows=0/key 文件删除/status `private-key-removed`；无 stderr。截图：[`shell-v2-private-keys.png`](docs/shell-v2-private-keys.png)、[`shell-v2-private-keys-generate.png`](docs/shell-v2-private-keys-generate.png)、[`shell-v2-private-keys-result.png`](docs/shell-v2-private-keys-result.png)、[`shell-v2-private-keys-remove.png`](docs/shell-v2-private-keys-remove.png)。
- **限制/未测**：无行右键菜单（工具栏/键盘暴露同样 Host 两调用）；同一字节级失败投影重试可能落到 6s 超时（既有模式）；粘贴页 masked 多行只写区（无明文/aria）；复制公钥为本地 clipboard（投影文本，无 Host round-trip）；部署确认 Host 可能耗时；Host details_text/`Generated key` 标题等部分英文来自 Host/本地键；Rename/口令保存-忘记/Test/完成鼠标/Import/Export/Deploy 已由 verifier-10 核心与 verifier-11 最终复验覆盖；无独立 OS 窗口。

### 15.3 Settings→Appearance `管理终端样式…`（theme-12；仅 settings_dialog.rs）

- 新增 Appearance-only `终端样式` 组（位于强调色与字体/字号之间）：左标题+说明“打开宿主的‘终端样式’管理器，预览、编辑并选择默认终端配色。此处的更改由宿主保存。”；右 secondary 按钮 `管理终端样式…`（id `settings-appearance-terminal-styles`，aria 同 label）。
- `SettingsEdit::ManageTerminalStyles` → `ShellAction::HostUiCall { method: "open_theme_manager", args: [] }`（经既有 settings dispatch；不写 Settings 值/不缓存主题状态）；Host `open_settings_terminal_styles_manager` 与 `open_theme_manager` 等价，使用 canonical `open_theme_manager`。
- 启用：仅 Appearance；`save_pending` 时禁用/不可聚焦；apply_settings_edit pending guard；离开 tab/关闭/保存完成清 focus。键盘：Appearance Tab 聚焦按钮（focus-ring），Enter/Return/Space → 同一 edit，Shift+Tab blur，方向键切 tab 清焦点；其他 tabs Tab 仍 inert；MCP Tab/Enter/Paste、Esc close 既有不变。
- settings_dialog tests 36→**37**（`appearance_terminal_styles_entry_is_only_on_appearance_and_opens_host_theme_manager` + exact payload mapping）：tab-only、payload、Tab/Enter/Return/Space/Shift+Tab/Esc/tab 切换清焦点/pending 阻断、其他 tabs inert、close/reopen 清焦点。
- **Shell 只读核对 + lead E2E**：Theme Manager 键处理器在 Settings 前（`handle_theme_manager_key` 总返回 true）、overlay 在 Settings 后绘制。lead 最终构建实测：Settings（Ctrl+,）→外观：新组位于强调色下、字号上；鼠标点击 `管理终端样式…`(929,418) → `theme_manager_visible=true`、Theme Manager 盖住 Settings；**单次 Esc** → theme_manager_visible=false、Settings Appearance 仍在（截图 `%TEMP%\phase15-lead2\after-esc1.png`）；Tab 聚焦按钮（focus ring）+ Enter 打开 → theme_manager_visible=true → 单次 Esc → theme_manager_visible=false 且 Settings Appearance 保留 focus ring（`after-kbd-esc.png`）；再 Esc/关闭才关 Settings。截图：[`shell-v2-settings-appearance-manage.png`](docs/shell-v2-settings-appearance-manage.png)、[`shell-v2-settings-theme-manager.png`](docs/shell-v2-settings-theme-manager.png)。

### 15.4 构建/测试/截图与验收

- GPUI `target\debug\gterm-ui-gpui.exe` **2026-12-20 08:53:08**，597,978,433 bytes，sha256 `A59AC2A5EEF1EDDC4249878F9A3D77CA191A0FF899ACFC1D0A05F194F279D15F`；Host `target\debug\gterm.exe` **2026-12-20 08:51:00**，1,201,338,421 bytes，sha256 `EF20520B77C8B25C7CE08E8C003F5194BC7F3C5186BF257FC8F09FDF708B9D5C`（含 remember dispatch）；`gterm-mcp-daemon.exe` **08:51:00**，1,201,132,926 bytes，sha256 `FDC612508DBAD50A3C54DACE13C338E0F56942973D79061834E112A1949E0ABF`。
- `yshell-gpui` **612 passed / 0 failed / 1 ignored**（private_keys_dialog **34**、settings_dialog **38**、proxies_dialog 34、theme_manager_dialog 28、auth_dialogs 72、host_keys_dialog 23 等；terminal_frame +2、shell +1）；`yshell-gpui-wire` **39 passed**（34 projection + 5 terminal；含 Phase 16 Sync Input wires 6 字段）；`yshell-gpui-host` **15 passed**；Host 定向 `runtime::tests::proxies` 5 / `runtime::tests::theme` 33 / `runtime::transfer` 9 / `runtime::sftp_ops` 3；fmt 3 crates clean；GPUI 31 条非阻断 dead-code/unused warning。
- 截图 **78** 张 `shell-v2-*.png`（全部 1280×831 无黑边）：Phase 15 +6：[private-keys](docs/shell-v2-private-keys.png)、[private-keys-generate](docs/shell-v2-private-keys-generate.png)、[private-keys-result](docs/shell-v2-private-keys-result.png)、[private-keys-remove](docs/shell-v2-private-keys-remove.png)、[settings-appearance-manage](docs/shell-v2-settings-appearance-manage.png)、[settings-theme-manager](docs/shell-v2-settings-theme-manager.png)；README refs 78/78 无缺失。
- **独立验收**：Phase 11–14 verifier-10/11 PASS + 定向复验 PASS。**Phase 15**：verifier-10（task-32：核心 Generate/Rename/Remove）**PASS-with-notes**（`report-phase15.md`）；verifier-11 首轮（task-33）FAIL/INCOMPLETE + 最终复验（`report-phase15-final.md`）**FAIL/未签收**：BUG-15-C RSA `unknown algorithm`、BUG-15-D Import remember OFF 仍存口令、低 BUG-15-E deploy 目标标签重复端口/重复项；源码修复已入工作树，随 Stage A 整包重建/唯一验收；Phase 15 不宣称 PASS。**注意**：§15.4 的 GPUI 08:53:08 / Host 08:51:00 / mcp 08:51:00 构建是 C/D/E 源码修复前的快照；Stage A 冻结后更新最终身份。无 commit。


### 15.5 Phase 15 最终复验与收尾（verifier-11，2026-12-20 09:08；`report-phase15-final.md`）

- **结论：FAIL / NOT SIGNED OFF**（单验收者单栈 f15；无 bridge loss；清理完成；GPUI 08:53:08/A59AC2A5…、Host 08:51:00/EF20520B…、mcp 08:51:00/FDC61250… 复核一致）。
- **PASS**：ED25519 加密 Generate（`p15f-ed-enc`/pass1234）点击生成→**1.11s** 出结果、fp `SHA256:/N7dYZ…`、`passphrase_stored=true`、keys 文件 304B 含 `passphrase_secret_ref`、Host 全程响应、鼠标 完成(886,574) 回管理器；**BUG-15-B** 键盘 Tab+Enter/Tab+Space→等待 overlay 渲染→单 Esc→Settings Appearance 保留（focus ring 清空）→Tab+Space 重开→单 Esc→关闭 Settings 正常，鼠标路径同样 PASS；有效 Import（remember ON→`passphrase_stored=true`；unencrypted→false；空 label fallback `p15-import-unencrypted`；paste 无效错误留窗无明文；paste 有效 unencrypted 导入关闭）；Export 仅公钥（104B 一行 `ssh-ed25519` 无 PRIVATE KEY；无效路径 inline 错误；Esc 只关导出）；Deploy 确认/目标切换/取消与错误无假成功；回归（终端 66×37 body 223→296、`z`+Enter 恰一次 fixture command；无泄漏/无 panic；Tools 开关正常）。
- **BUG-15-C（高，阻断）**：RSA chip→index=1，填 `p15f-rsa-enc`/pass1234→点击生成：响应但 `keys_generate_result_visible=false` 65s，`keys_generate_error_text='Key generation failed: key generation failed: unknown algorithm'`、`private-key-generate-failed`、无 RSA 文件/row；根因 `generate_private_key_material` 用 `Algorithm::Rsa { hash: None }`（`PrivateKey::random` 拒绝）。**lead 源码修复**：`Rsa { hash: Some(HashAlg::Sha256) }`（临时 helper 验证 RSA4096 可生成，release 1.3-2.4s，`ssh-rsa` 3357 chars）；待 Stage A 重建验证。
- **BUG-15-D（高，阻断）**：remember OFF（Host flag=false 已确认）导入加密 OpenSSH key 仍 `passphrase_stored=true`、summary 2→3 saved、文件含 `passphrase_secret_ref`；根因 `import_private_key_from_dialog` 调 `import_private_key(..., true)` 硬编码。**lead 源码修复**：传 `self.private_keys_remember_import_passphrase`；成功与关闭对话框复位 false；待 Stage A 重建验证。minor：paste tab 有效文本后 `private_keys_import_enabled` 仍 false 但点击可导入（本地 gating 观察）。
- **BUG-15-E（低显示）**：deploy target options 为 3 个相同 `gpui-test@127.0.0.1:57431:57431`（`host_label()` 已含 port 又拼一次 + live 别名重复）。**lead 源码修复**：标签 `user@host_label`，按标签去重保留首项；待 Stage A 重建验证。Deploy 实际在鉴权阶段失败（`private-key-deploy-target-failed`，`Authentication: native 'agent' authentication failed…`），无假成功；未达 exec（fixture 无 exec），成功路径未验。
- **文档**：本文件 §15.4 构建身份记为 C/D/E 源码修复前快照；Stage A 五条实现线（SFTP 远端操作、Sync Input、Sessions Manager+Connect All、Quick Commands、Auth 实机+Icon Browse）并行开发中，整包完成冻结后由唯一验收者 verifier-11 做 Stage A 验收；不再单独给 Phase 15 补丁开验收轮。

## Phase 16 / Stage A（2026-12-20 09:15–10:40，lead + sftp-9 + sync-16 + sessions-16 + quick-16 + auth-browse-16 + edge-16；verifier-11 首轮 FAIL → 修复 → 终审 **PASS-with-notes / 已签收**（task-45））：剩余交互功能整包

### 16.1 冻结身份与测试（验收快照 `%TEMP%\verifier-11\stage-a\bin\`）

- GPUI `target\debug\gterm-ui-gpui.exe` **2026-12-20 12:11:17**，604,321,418 bytes，sha256 `F7483CE6654678729B7D8D94C4A8692027A0D0499F12B9673461F7E90A46F308`；Host `gterm.exe` **2026-12-20 12:14:33**，1,212,772,650 bytes，sha256 `3B1A4E950CA3E1F195EEA2E87194C40F030828FAD5D94BC8A058559FB9499804`；mcp `gterm-mcp-daemon.exe` **12:14:33**，1,212,558,963 bytes，sha256 `DD91B7BBCDBE42CEE1F8939BB0CCC6F60173B638BBD696A7AD00B6A2DD9F9BE2`。
- `yshell-gpui` **661 passed / 0 failed / 1 ignored**；`yshell-gpui-wire` **41 passed**（36 projection + 5 terminal）；`yshell-gpui-host` **15 passed**；`yshell-sftp` 19 lib + 13 tree；`yshell-config` 78；GPUI/wire fmt clean；GPUI 36 条非阻断 warning。Host 定向全绿：sftp_jobs 11、runtime::transfer 10、quick_commands 5(+inline1)、sessions_manager 10、sessions 13、auth RSA+remember 2、真实 OS keychain 2（含 RSA4096 plain+passphrase 真 keychain）；yshell-secret 16 lib + 1 real Windows keychain integration。Host 全量 lib **541 passed / 10 failed**：既有 HEAD 测试失配（editor login_keys/login_script、local_pane selection、mcp disconnect-last-tab、sftp lifecycle、tabs 5 close/open + quick-connect），非 Stage A 回归（详见 `docs/product/yshell-current-status.md` §2.1）。Phase 15 的最终 FAIL 报告及 C/D/E 修复见 §15.5；修复已含本构建，待 Stage A 整包验收。截图：docs **91** 张（Phase 15 前 78 张 + Stage A 验收新选 13 张 `shell-v2-stage-a-*.png`，全部 1280×831；见 §16.5）。
- **验收单元**：`task-43` 首轮 `report-stage-a.md` 结论 **FAIL / NOT SIGNED OFF**（已由 §16.5 终审关闭）（PASS：SFTP mkdir/rename/delete/conflict cancel + remote-edit start/pre-save cancel/save-effect、Sync Input 全链路、Quick Commands 全链路、Sessions Manager 搜索/激活/状态行/Connect All 执行、Auth Remember/key-only/kbdint 已保存多轮、Icon Browse、edge 21/21、回归；FAIL：**BUG-A1** RSA-4096 材料超过 Windows Credential Manager 2560 字符（real OS keychain，ED25519 加密 PASS；keychain-17 分块存储源码已复定向复验 PASS（BUG-E1 CLOSED））；**BUG-A3** 第二次 remote-edit save 后“正在保存…”/Cancel 禁用（Host refresh 覆盖 saved 状态；lead 已复 status 保留+transfer-id 文本+GPUI 确认守卫，待重建复验）；**BUG-D1** Connect All summary 0 failed 与真实失败/断开行不符（sessions-16 summary 对账源码已复定向复验 PASS（BUG-E1 CLOSED））；**BUG-A2** deploy target chips 已干净但 summary 重复端口/不跟选中（lead 已复 active_deploy_target 跟随去重选中项））；修复需重建+verifier 定向复验，未签收不宣称 PASS；无 commit。

### 16.2 新模块/文件

- **SFTP 远端操作**（`view/sftp_panel.rs`）：次级工具栏 新建文件夹/重命名/删除/编辑远端文件；四字段 `set_sftp_operation_inputs([local_path, remote_target, secondary_target, permissions])` → `create_sftp_directory`/`rename_sftp_path`/`start_sftp_remote_edit`/`delete_sftp_selected`（单文件）或 `delete_sftp_selection`（目录/多选）；本地 prompt/红色删除确认/远端编辑 loading+active 条（保存编辑/取消编辑）/冲突 ×+Esc+遮罩→`cancel_sftp_conflict`；`sftp_subdialog_visible`/键盘/IME/scroll 门禁；sftp_panel 27 tests（+10）。边界：删除确认仅鼠标（Enter/Space/Tab/Esc/字符不确认）；prompt 初始空（不预填旧名）；错误回 status 后重开；无 IME 组合输入（Ctrl+V 可）。
- **Sync Input**：wire-14 +6 字段（`input_sync_source_name_text`/`notice_kind`/`notice_param`、`terminal_sync_all/visible/stop_enabled`；Host↔wire 9=9；36 projection tests）。新 `view/sync_input.rs`（view + 文本/action builders + chip/40px banner/tab badge；8 tests）；`menu.rs` Session 顶菜单/终端右键 toggle/Pause/Resume/Stop 与 tab 右键 Sync Input for This Tab（Host `start_input_sync_mode([toggle|pause|resume])`、`stop_input_sync_command()`、`toggle_tab_receives_key_input([tab_id])`）；`shell.rs` banner（tab strip 下、workspace 上）+ 可点击 SYNC chip + tab badge；`state.rs`/`terminal_frame.rs` 映射；`i18n.rs` ~26 键；12 new tests。边界：split leaves 已映射但未逐叶 banner；非模态不抢 IME/文本。
- **Sessions Manager + Connect All**：Host 新 `runtime/sessions_manager.rs`（`connect_all_saved_sessions`、`connect_saved_folder_sessions`、`SavedSessionStatusRow`、`saved_session_status_rows`、`connect_all_summary_text`、`connect_all_sequence`；真实 open_saved_session_in_new_tab 批量，已打开跳过、逐会话失败诚实汇总、交互 prompt 失败列出并清理，无假成功）；dispatch 2 新方法；wire 4 字段+`SavedSessionStatusRow`；GPUI 新 `view/sessions_manager.rs`（960×680 搜索/树行/状态点/错误行/Refresh/Expand/Collapse/New/Connect/Connect All；键盘/门禁/6s pending/sequence 解除；16 tests）；菜单 File→Sessions…、Session→Sessions Manager…/Connect All、folder Connect All；Host 6 + sessions 13 tests。边界：不重复 Edit/Duplicate/Delete/SFTP 按钮；Host summary/错误原因英文；started 为提交时计数，最终看 live rows/status；真实夹具批量 E2E 由 verifier 做。
- **Quick Commands**：config `QuickCommandProfile{id,label,command}` + `[[quick_commands]]`（空省略，load sanitize/复 id，label≤80/command≤4096 单行）；Host 新 `runtime/quick_commands.rs`（editor/delete 状态；open/edit/update field/cancel/save(+rollback)/request/cancel/confirm delete/move(±1)/run；run 仅 connected focused terminal 经 `send_active_terminal_input` 发 `command+"\n"`，否则诚 status）；dispatch 10 方法；Host/wire 11 字段+`QuickCommandRow`；GPUI 新 `view/quick_commands.rs`（真实行/空态/计数/Run/Edit/Delete/↑↓；inline editor、红删仅鼠标、Esc cancel；键消费+门禁；8 tests）；Host 6+inline + config 78。边界：无菜单新入口（面板按钮/既有 stripe）；单行字段视觉截断；无分组/复制/拖拽/剪贴板；旧 compose/broadcast/Send Key Input To 未做；持久化失败回滚未故障注入。
- **Auth Remember + Icon Browse**：dispatch 新 `toggle_auth_prompt_remember_password([checked])`；`auth_dialogs.rs` Remember 行真实可交互（click/Space/Enter、Tab focus、Host 投影无 optimistic；hint“连接时保存。”）；实机证据（`%TEMP%\auth-browse-16`，旧 08:51 Host/09:38 GPUI）：password-only 错密码→prompt→Remember→连接→断开重开无 prompt；mixed chooser；key-only 保存 RSA 无 prompt；keyboard-interactive 多轮（2 rounds×2 prompts）`submit_password` 经 `SingleSecretPrompter` 成功连接。**边界**：live per-round 交互式 kbdint prompts 未接（`begin_keyboard_round` 仅测试/`challenge_prompts=[]`，需 prompter 跨 worker/IPC 桥）；`set_auth_prompt_key_path` dispatch 仍缺；Remember 写真实 OS keychain（测试用 fresh key/cleanup 仅自己的）。`session_editor.rs` 新 `icon_picker` 模块（Win32 `GetOpenFileNameW`，Cargo windows-sys 0.61 target dep features `Win32_Foundation`+`Win32_UI_Controls_Dialogs`）；Browse 仅 custom image && !pending，`cx.spawn_in`+`background_executor().spawn(pick)`→foreground `session_editor_icon_pick_finished`→填 `icon_custom`+focus→既有 Host `update_editor_icon_custom(path)`；取消/关闭不改路径；初版同步调用 PANIC（RefCell borrowed）→异步修复；实机 picked png→Host 路径→Save 落盘 `icon = '...\picked.png'`、取消不改路径、无 panic；dialog 顶层无 owner，后台线程阻塞不影响 GPUI。
- **真实 in-flight 传输 / 稳健性**：新 `crates/yshell-sftp/src/transfer_gate.rs`（Condvar pause/resume/cancel、`checkpoint()`、thread-local active gate、byte sink）；`real.rs` 64KiB chunk 前后 gate+progress；`tree.rs` per-file cancel→cancelled+清 partial、不记 failure；`sftp_jobs.rs` job gate/handle pause-resume-cancel-wake-forget、worker 取号前后查 gate、单文件 Progress、单文件/RemoteCopyFile cancel 清目标返 Cancelled；`runtime/transfer.rs` pause/resume/pause_all/resume_all/cancel 到 gates、remove active 先 cancel；真实 Host E2E **21/21**（throttled fixture 2MiB/s，8MiB）：上传 pause/resume 冻结/完成 SHA、下载 pause/resume 冻结/完成 SHA、cancel 中飞 partial 删除、两并发 active 批量 pause/resume、真实 Ask conflict cancel；OS keychain 真条目测试（unique service、envelope 非明文、fresh 读、decrypt、copy 新 ref/entry、cleanup→NotFound）；pending GPUI 73 passed。边界：pause/cancel 只 chunk/tree-item 边界（不断 connect/handshake/scan/mkdir/stat/rename/delete）；paused worker 占线程（16 池>16 可能满）；tree 进度 item 边界；RemoteMove/Delete 无 pause；cancel 后迟到 Failed 稀有覆盖；overwrite 截断不可恢复；既有 `secret-*.yshell` 条目保留。
- **Phase 15 BUG-15-C/D/E 修复（lead）**：RSA 生成改为 `Algorithm::Rsa{hash:Some(HashAlg::Sha256)}` 且 root `ssh-key` features 加 `rsa`；root dev profile 增 num-bigint-dig/num-integer/num-iter/num-traits/rand/rand_chacha/rand_core opt-level=3（RSA+口令测试 52.2s→**10.53s**；ED25519 加密 ~1.1s）；`import_private_key_from_dialog` 使用 `self.private_keys_remember_import_passphrase` 且成功/关闭复位 false；deploy target 标签 `user@host_label` 并按标签去重（不重复端口/重复别名）。Host 回归测试 `generate_rsa_with_passphrase_produces_a_usable_managed_key`、`import_dialog_honours_remember_flag_and_resets_it` 通过；待 verifier-11 Stage A 整包复验，Phase 15 不单独重开验收、不宣称 PASS。

### 16.3 验收/边界

- Stage A 首轮 `report-stage-a.md` FAIL → 修复 → 终审 `report-stage-a-final.md` **PASS-with-notes / 已签收**（task-45）。Phase 15 最终 FAIL 的 C/D/E 修复已入本构建，同样随 Stage A 复验。
- Stage B 已实现、终审 PASS-with-notes / 已签收（task-55；首轮仅 BUG-B4-1，修复后两次冷重启实测 PASS）：真实分屏、原生多窗口/独立 Settings 窗、窗口关闭确认、D40 仅显隐按钮拖拽+同尺寸蓝框、字体族/字号/Reduce motion、语言/48 primary status、tooltip/Alt/Ctrl+Tab/AccessKit（§17）；Stage C 发布接入终审 **PASS-with-notes / 已签收**（verifier-11，`report-stage-c.md`；§18）。

### 16.4 verifier-11 Stage A 首轮验收结果（FAIL / NOT SIGNED OFF，11:47；已由 §16.5 终审 PASS-with-notes 关闭；`%TEMP%\verifier-11\report-stage-a.md`）

- **PASS**：SFTP 新建 `stagea-new`/重命名 `stagea-renamed`/红删确认 Enter/Space 前后 sha 相同+Esc/Cancel/红删真实移除/冲突 Esc+×+backdrop cancel + failed row 保留/remote edit start ~0.94s 与保存前 cancel；**Sync Input** 全链路（menu/terminal context/tab context `为此标签同步输入`、40px banner、SYNC chip+targets、tab badges、1→2 members、广播 active+peer 不含 non-member、Pause 阻断/Resume 恢复/Stop 清空）；**Quick Commands** 全链路（Add Hi/hello、空 label inline error、Rows/Echo、Edit Hi→Hi2、↓ 排序落盘、Run 发送一次、红删确认 Enter/Space 不确认+Esc cancel+红删、跨 Host+GPUI 重启持久化、run_enabled idle=false/connected=true）；**Sessions Manager** 960×680、count6、真树/状态行、搜索 `sftp` 筛到 4 行、选中、双击激活 tab 3→4、Connect All/folder Connect All 执行；**Auth/Icon**：password-only 错密码→AuthPrompt→Remember→connected→reopen 无 prompt；pubkey 保存 RSA `auth_ok ssh-rsa`；kbdint 保存 2 轮 `auth_ok rounds=2`（live per-round 边界 `challenge_prompts=[]`、`keyboard_submit_enabled=false` 已核对）；GPUI live Remember 鼠标/Space 切换、输入 hunter2 连接、断开→F5 重连无 prompt；Icon Browse 原生 Win32 对话框选择 picked.png→Host path→Save 落盘 `icon='…picked.png'`、取消不改路径、无 panic；**edge 21/21**（8MiB 上传 pause 冻结 1,441,792B→resume SHA `BD24C573…64E9D4`、conflict cancel、mid-flight cancel partial 删除、bulk pause 两上传冻结 983,040/393,216→resume SHA 一致、8MiB 下载 pause local 570,000 冻结→resume SHA 一致）；回归 z+Enter 恰一次/Tools 开关/Settings/无泄漏/无 panic；清理完成。**Phase 15 修复再验**：remember OFF→passphrase_stored=false/无 ref；ON→true/有 ref/flag 复位 PASS；Export 公钥 PASS；Settings Appearance 键盘+鼠标单 Esc PASS；BUG-15-E chips clean（`…57431/57501/57599`）但 summary residual。
- **BUG-A1（HIGH，阻断 RSA）**：ED25519 加密 Generate PASS（1.11s/fp `SHA256:8smRq…`/结果页/鼠标完成/`sa-ed-enc.toml` 302B）；RSA 4096 带/不带口令均在 ~5.8-7.6s 后失败 `Key generation failed: secret backend error: store secret: Attribute 'password encoded as UTF-16' is longer than platform limit of 2560 chars`，result=false、无文件/row、错误留窗、Host 响应。根因：RSA 材料+envelope > Windows Credential Manager generic credential 2560 字符；此前 fake-keychain 单测漏掉。**已复（keychain-17）**：`yshell-secret` OsKeychain 长 secret 分块存储（manifest+chunk entries、legacy 兼容、delete/overwrite/corruption、真实 Windows keychain 4-8KB 与 RSA 4096 真 keychain 测试）。
- **BUG-A3（MED-HIGH）**：首次保存成功并清 pending；复改 temp 再保存→远端文件更新为完全相同内容（sha `5E41E50A…`）但 footer 一直“正在保存…”，取消编辑 disabled 不可点 >1min，status 回 `sftp-ready`；隐藏 SFTP 再 View→文件传输重开才清。根因：Host 保存后队列 listing 完成把 `sftp-remote-edit-saved` 刷卡回 `sftp-ready`；GPUI pending 仅认 !active/timeout/status≠baseline（重复保存 baseline 已 saved）。**lead 修复**：`save_sftp_remote_edit` 状态含 transfer id（重复保存文本仍变）；`record_sftp_refresh_status` 在 remote edit 仍 active 且 status_kind=sftp-remote-edit-saved 时保留 saved 确认；GPUI `sync_remote_edit_at` 识别 `Saved remote edit`/`SFTP remote edit upload error` 即清 pending；新测试 `repeated_remote_edit_save_confirmation_and_upload_error_clear_pending`。
- **BUG-D1（MED-LOW）**：Connect All summary `3 started, 3 already open, 0 failed of 6`，settled rows 有 gpui-smoke failed + bad1 TCP 57599 refused + smoke2 Copy disconnected + 57431 Auth prompt，3s 后 summary 仍 0 failed；folder summary `0 started, 3 already open, 0 failed of 3` 而 bad1 failed。行诚实/执行有效；summary 需按最终状态汇总，不把 failed/disconnected 算 already open。**已复（sessions-16）**：summary 按 live status rows 对账；Host sessions_manager 10 passed。
- **BUG-A2（LOW）**：chips clean（去重/不重复端口）；summary 仍 `gpui-test@127.0.0.1:57501:57501` 且不跟随选择的 target（index0 时仍 57501）。**lead 修复**：`projection.rs active_deploy_target()` 改为跟随 `private_key_deploy_targets()` 去重标签及 `keys_deploy_target_index` 选中项（fallback 首项）；`confirm_private_key_deploy` target 也改 `user@host_label`。
- 以上 4 项均已修复（A1 keychain 分块、A3 Host saved 状态保留+transfer-id+GPUI 确认守卫、D1 summary 按 live rows 对账、A2 active_deploy_target 跟随去重选中 chip），经唯一验收者 verifier-11 于 task-45 终审定向复验 **PASS-with-notes / 已签收**（§16.5）；Stage A 新 UI 截图已选 13 张入 docs（共 **91 张**）。

### 16.5 verifier-11 Stage A 终审 / 签收（task-45，`report-stage-a-final.md`，12:32；PASS-with-notes / SIGNED OFF）

- **快照**：GPUI **12:11:17 / 604,321,418 B / sha `F7483CE6654678729B7D8D94C4A8692027A0D0499F12B9673461F7E90A46F308`**；Host **12:14:33 / 1,212,772,650 B / sha `3B1A4E950CA3E1F195EEA2E87194C40F030828FAD5D94BC8A058559FB9499804`**；mcp **12:14:33 / 1,212,558,963 B / sha `DD91B7BBCDBE42CEE1F8939BB0CCC6F60173B638BBD696A7AD00B6A2DD9F9BE2`**。单 UI stack fa1→fa2（fresh reload）；25 shots/80 out；清理完成、target 哈希未变；无新 FAIL/BUG。
- **BUG-A1（RSA 真实 OS keychain）— PASS**：`yshell-secret::OsKeychain` 长 secret 透明分块（真实 limit 1280 UTF-16 units；chunk 1000 units；base `yshell-secret-chunked:v1:<count>:<total_utf16>:<total_bytes>:<fnv1a64>` + `<ref>#chunk-i`；get 重组/校验；overwrite/delete 清理；legacy raw 兼容）。E2E：RSA 4096 **带口令** `sa-f-rsa-enc` → **7.45s** result=true、fp `SHA256:Y+JGpIM3v2dpN4cXbhUqiIEeYl0nPdJmb5puUmZjew8`、result 页/鼠标 完成(886,574)、row `ssh-rsa/material_present=true/passphrase_stored=true`、metadata 945B `secret_ref=secret-86052146` + `passphrase_secret_ref=secret-68888776`；cmdkey 实测 base manifest + `secret-86052146#chunk-0..4` 5 chunks + passphrase raw。**无口令** `sa-f-rsa-plain` → **5.39s**、fp `SHA256:DRHqiICrwSIKJDXYOsN48nD5Agij7aFtT7nB0cPxMc0`、`passphrase_stored=false`、905B 无 passphrase ref、chunks 存在、完成→rows2。ED 加密回归 `sa-f-ed-enc` **1.12s**（passphrase_stored=true、304B）。**fresh reload fa2**：3 keys 全 material_present；RSA-ENC 测试 `ssh-rsa · SHA256:Y+JG… · encrypted (unlocked) · passphrase stored`、`private-key-test-passed`；RSA-PLAIN 测试 `not encrypted · passphrase not-required` passed。逐个红删 3→2→1→0、keys dir empty、summary 0/0/0；cmdkey 中 verifier 的 base/chunks/passphrase refs 全部消失；其他 24 个 shipped/foreign secret 未动。**已进一步加测**：`yshell-secret` 16 lib + `real_windows_keychain` integration（6.4KB/8.2KB/Unicode 分块往返/overwrite/delete）；`real_os_keychain_generates_and_reloads_rsa_4096_keys`（runtime 真 keychain plain+passphrase、fresh reload、delete）。边界：多 entry 写入非原子（崩溃可能留 manifest/chunks 不匹配→显式 corruption，put/delete 可复）；损坏 manifest 覆盖可能留 orphan chunks（不再读取）；FNV-1a64 仅查意外损坏，不代替 envelope AES-GCM 认证。
- **BUG-A3（remote-edit save pending）— PASS**：start active ≤0.25s；改 temp 141B sha `7C65312A…` save #1 → ~1.16s `sftp-remote-edit-saved` 文本含 `(sftp-transfer-3)`、active=true、远端 hash==local、footer 保存编辑/取消编辑正常；再改 161B sha `BDC57480…` save #2 → ~1.15s、新 `(sftp-transfer-4)`、远端含两标记一致、footer 正常（无“正在保存…”/无禁用 Cancel、无需 hide/reopen）；直接点 取消编辑(926,795) → `active=false`、`sftp-remote-edit-canceled`、temp removed、remote 保留已保存 161B。修复：Host saved 文本带 transfer id、refresh 不覆盖 active remote edit 的 saved 确认、GPUI 认 Saved/upload-error 文本清 pending；+1 test。
- **BUG-D1（Connect All summary）— PASS**：全量 Connect All 异步先 `3 connected, 2 connecting, 1 failed` → settled **`Connect All (all saved sessions): 4 connected, 0 connecting, 2 failed, 0 needs authentication, 0 disconnected, 0 not connected of 6 saved session(s). Failed: gpui-smoke (connection failed); bad1 (TcpConnect: …127.0.0.1:57599 … os error 10061 …).`**；rows 一致 4 connected/2 failed、无 already open/0 failed；Auth prompt 出现 57431、Esc 取消后 rows/summary 不变；folder `Connect All (saved sessions in folder `StageA SFTP`): 2 connected, 0 connecting, 1 failed … of 3 … Failed: bad1 (…10061…)`；GPUI pending 清除。**非阻断 note N1**：auth prompt 可见时 summary `0 needs authentication`（rows gpui-smoke=failed，summary/rows 一致；类别/UX 后续可细化）。修复：summary 每投影由 live `saved_session_status_rows` 对账（新格式 connected/connecting/failed/needs_auth/disconnected/not_connected + Failed 名字/原因；无 already-open；+4 tests；sessions_manager 10 passed；sessions 13）。
- **BUG-A2（deploy summary）— PASS**：options `['gpui-test@127.0.0.1:57431','gpui-test@127.0.0.1:57501','gpui-test@127.0.0.1:57599']`；初始 index0 summary+status `…57431`；依次点 chip index1/2/0 → summary/status `…57501/…57599/…57431` 同步、无 `57501:57501`；command 含 ssh-rsa public key；Esc 只关确认、manager 保留选择。修复：`projection.rs active_deploy_target()` 跟随 `private_key_deploy_targets()` 去重标签+`keys_deploy_target_index` 选中项；`confirm_private_key_deploy` target 用 `user@host_label`。
- **回归/清理 PASS**：ED 加密 1.12s；Settings 键盘 Tab+Enter→Theme Manager→单 Esc→theme false/Settings 保留/关闭正常；terminal z+Enter 一次 `unknown command: z`（fixture 一次 shell_command cols66 rows23）；QC 空/无泄漏；fa1/fa2 stderr 全 0、无 panic；config/known_hosts 复原、keys/remote-edit/bridge 清理、自己的 cmdkey refs/chunks 清理、clipboard 原值、目标哈希未变。**Stage A 终审 PASS-with-notes / 已签收；首轮 BUG-A1/A2/A3/D1 全部关闭；Stage A 完成。**
- **Stage A 新选入 docs 截图（13 张，全部 1280×831；总 91 张）**：[sftp 新建文件夹](docs/shell-v2-stage-a-sftp-new-folder.png)、[SFTP 冲突](docs/shell-v2-stage-a-sftp-conflict.png)、[Sync Input 双标签](docs/shell-v2-stage-a-sync-two-tabs.png)、[Sync Input 暂停](docs/shell-v2-stage-a-sync-paused.png)、[Quick Commands 面板](docs/shell-v2-stage-a-quick-commands.png)、[Quick Commands 编辑](docs/shell-v2-stage-a-quick-editor.png)、[Sessions Manager](docs/shell-v2-stage-a-sessions-manager.png)、[Auth Remember](docs/shell-v2-stage-a-auth-remember.png)、[Icon Browse 选图](docs/shell-v2-stage-a-icon-browse-picked.png)、[RSA 加密结果页](docs/shell-v2-stage-a-rsa-enc-result.png)、[Remote edit 已保存](docs/shell-v2-stage-a-remote-edit-saved.png)、[Connect All 结算](docs/shell-v2-stage-a-connect-all-settled.png)、[Deploy summary](docs/shell-v2-stage-a-deploy-summary.png)。完整 verifier 证据：`%TEMP%\verifier-11\stage-a-final\`（25 shots/80 out）、`stage-a\`（121 shots）；首轮报告 `report-stage-a.md`，终审 `report-stage-a-final.md`。**Stage B 已实现；task-54 首轮 FAIL（仅 BUG-B4-1），终审 PASS-with-notes / 已签收（task-55；首轮仅 BUG-B4-1，修复后两次冷重启实测 PASS）（§17）**；无 commit。

## Phase 17 / Stage B（2026-12-20 21:00–22:50，lead + split-17 + desktop-17 + drag-17 + font-17 + i18n-17 + a11y-17；verifier-11 终审 PASS-with-notes / 已签收（task-55；首轮仅 BUG-B4-1，修复后两次冷重启实测 PASS））：窗口/布局/平台整包

### 17.1 冻结身份与测试

- GPUI `target\debug\gterm-ui-gpui.exe` **2026-12-20 22:39:38**，621,445,639 bytes，sha256 `B1B85717D9553361C5990ABFDB3A441165D32AE50B7A4C20257F2DDE009F19C6`；Host **23:45:59**，1,212,854,287 bytes，sha256 `50580BB53BEBC95D326925A5407BEFA5106911281041CEF86D3F38BFE2286DB4`；mcp **23:45:59**，1,212,640,600 bytes，sha256 `A6D3B327926AA97E387AA5A5AE2B39B5133C606B8A3357A5BDF24C835FC2A3E1`。快照 `%TEMP%\verifier-11\stage-b-final\bin\`。
- `yshell-gpui` **730 passed / 0 failed / 1 ignored**；`yshell-gpui-wire` **45**（40 projection + 5 terminal）；`yshell-gpui-host` **15**；Host full lib **548 passed / 10 failed**（同既有 HEAD 基线）；yshell-secret 17；yshell-sftp 19+13；fmt GPUI/wire/Host clean；GPUI 50 条非阻断 warning。截图 109 张（Stage B 新 UI 已选入 18 张）。**Stage B：首轮 FAIL（仅 BUG-B4-1）→ Host 修复 → 终审 PASS-with-notes / 已签收（task-55，`report-stage-b-final.md`；两次冷重启实测 PASS）。**
- 交付范围与边界见 `docs/product/yshell-current-status.md` §2.2、`docs/design/main-shell.md` §16.23。B1 分屏（split-17；Host APIs/每叶 tabs/主副终帧/比例/关闭/Move to Pane）；B2 原生多窗口+独立原生 Settings 工具窗+窗口关闭/退出确认（desktop-17；真实 E2E 完成；仅 Settings 独立窗）；B3 D40 按用户修正 task-53（**仅 28×28 显隐按钮拖、PANE 不可拖、目标同尺寸 28×28 蓝框含空槽占位、旧位置/比例/大蓝框规则移除、width resize UI 移除、panel_action move-<slot> 持久化**；真实 E2E 完成）；B4 字体族/字号 zoom/Reduce motion（font-17；Host recapture 已开终端，theme/settings 窄改）；B5 语言 zh/en/system+48 primary status（i18n-17）；B6 tooltip/Alt/Ctrl+Tab/AccessKit（a11y-17）。
- **已知边界**：>2 分屏叶共用副快照；sync banner 不逐叶；SFTP 叶仅 honest notice；splitter drag Esc 不取消；无 tab drag-to-split；只 Settings 为独立 OS 窗（Logging/Find/各管理器仍 in-shell）；无 dont-ask-again；Ctrl+Q 立即退出；混合 DPI/second launch OpenWindow 未实机；zoom=终端逻辑字号，无自定义字体 browse，Backup 只读；en-US 动态中文残留 transfers/find/logging 及未知 Host 英文；AccessKit 未 UIA 交互验证，无 aria-disabled/长菜单字母受限/无完整 Tab 遍历；Alt 按放后再字母不 arm；F10 未绑。Stage C 发布接入/默认切换未开始。无 commit。

### 17.2 新增/主要文件

- 新 `src/view/split_workspace.rs`、`window_manager.rs`、`tool_window.rs`、`panel_drag.rs`（task-53 重写为按钮目标模型）、`language.rs`、`accessibility.rs`；`main.rs` 多窗口 registry + 原生 close hook；`host_worker.rs` per-window projection/snapshot/secondary + window commands；`shell.rs`/`state.rs`/`terminal_frame.rs`/`menu.rs`/`i18n.rs`/`settings_dialog.rs` 窄-中量集成；wire 增 `splitters`/leaf tabs、`SplitHandle`/`PanelDragIndicator`/layout fields、`settings_reduce_motion`、语言/状态/拖拽字段/测试；Host `runtime/theme.rs` recapture + `runtime/settings.rs` 调用、`runtime/projection.rs` reduce motion、`runtime/tests/language.rs` 等。
- 验收：task-54 首轮整包 verifier-11 **FAIL**（仅 BUG-B4-1 冷重启首开字体草稿；B1–B6 核心 PASS，B3 用户修正逐项 PASS）；Host 构造已改从 config 加载 `settings_appearance` + 回归测试通过，Host/mcp 重建 23:45:59（`50580BB5…`/`A6D3B327…`，Host full 548/10）；已由 task-55 定向复验 PASS，终审已签收。Stage C 终审 PASS-with-notes / 已签收（verifier-11，report-stage-c.md）（§18）。

### 17.3 Stage B 选入 docs 截图（18 张；总 109 = 91 Stage A + 15 Stage B 主窗 1280×831 + 3 原生 Settings 980×751）

- 主窗 1280×831：[分屏 上下](docs/shell-v2-stage-b-split-vertical.png)、[分屏 左右](docs/shell-v2-stage-b-split-horizontal.png)、[splitter 比例拖拽](docs/shell-v2-stage-b-split-ratio.png)、[Close Current Pane](docs/shell-v2-stage-b-split-close-pane.png)、[第二原生窗口](docs/shell-v2-stage-b-second-window.png)、[标签迁到新窗口](docs/shell-v2-stage-b-moved-tab-window.png)、[窗口关闭确认](docs/shell-v2-stage-b-window-close-confirm.png)、[最后窗口退出确认](docs/shell-v2-stage-b-quit-confirm.png)、[D40 按钮拖拽 28×28 蓝框](docs/shell-v2-stage-b-d40-button-drag-28.png)、[D40 空槽占位目标](docs/shell-v2-stage-b-d40-empty-slot-target.png)、[D40 drop 后](docs/shell-v2-stage-b-d40-after-drop.png)、[English 主窗](docs/shell-v2-stage-b-language-en.png)、[Consolas 18px 终端](docs/shell-v2-stage-b-font-consolas-18.png)、[Alt 助记符 chips](docs/shell-v2-stage-b-alt-mnemonics.png)、[菜单标题 tooltip](docs/shell-v2-stage-b-tooltip-file.png)。
- 原生 Settings 980×751（不混入 1280×831 计数）：[原生 Settings 窗口](docs/shell-v2-stage-b-settings-native.png)、[BUG-B4-1 修复后首次打开 Appearance（Consolas/18/减少动画 ON）](docs/shell-v2-stage-b-settings-first-open-bugfix.png)、[English Settings](docs/shell-v2-stage-b-settings-en.png)。
- 完整 verifier 证据：`%TEMP%\verifier-11\stage-b\`（首轮 65 shots：53×1280×831 + 12×980×751；67 out）、`stage-b-final\`（终审 8 shots：主窗 1280×831 + native Settings 980×751；out 01–09；logs f1/f2）；报告 `report-stage-b.md`（首轮 FAIL）、`report-stage-b-final.md`（终审 PASS-with-notes / SIGNED OFF）。`zz-*`/旧缺陷图 54 未选。README 引用 109/109 全部存在，尺寸 106×1280×831 + 3×980×751。

## Phase 18 / Stage C（2026-12-21，lead + release-stagec；verifier-11 终审 **PASS-with-notes / 已签收**，`report-stage-c.md`）：发布接入与最终总验收

### 18.1 实现冻结

- **根 workspace**：根 `Cargo.toml` members/default-members 16 项，含 `yshell-gpui`/`yshell-gpui-host`/`yshell-gpui-wire`；三者嵌套 `[workspace]` 删除；根 `[patch.crates-io]` 指向 `crates/yshell-gpui/vendor/{gpui,gpui-macros}`；根 `Cargo.lock` 离线统一（含 gpui 0.3.0 path packages）。vendor `gpui/Cargo.toml` 把 `icu_segmenter` 要求放宽到 `2.2.0`，以与 Slint 的 ICU 2.2 依赖图共存；GPUI 只用到 `LineSegmenter::new_for_non_complex_scripts(...).segment_str(...)`，该 API 在 2.2.0 不变（非显然 manifest 偏差，换 MSVC/升级 ICU 需重验）。
- **Host 默认启动 + 回退（`host/ensure.rs`、`host/service.rs`、`host/roles.rs`）**：`ShellKind{Gpui,Slint}`、`ShellLaunchCandidate`、`shell_launch_candidates_for`、`spawn_shell_candidate`；候选顺序为同目录真实存在的 `gterm-ui-gpui.exe` primary，然后 `gterm-ui.exe` fallback（保留旧 role_exe 的 sibling→current→bare 解析；拒绝以 Host 自身作 Shell）。两者以 `--config-dir <dir> --attach` 启动；GPUI 缺失跳过，spawn 失败立即下一候选，GPUI 在附着前退出时 `poll_children` + `shell_exit_outcome`→TryFallback 启动 Slint；所有候选耗尽才 `shell_spawn_failed`；已附着后退出仍关 Host；`--host` 不 spawn GUI；`YSHELL_TEST_INPROCESS_HOST` 调试路径仍 Slint。5 个 host::ensure 单测通过。
- **xtask / dist / 安装器**：`ROLE_BINARY_NAMES = ["gterm-ui","gterm-ui-gpui","gterm-session-worker","gterm-mcp-daemon"]`（+gterm=5 exe）；`cargo xtask dist` 构建 `-p yshell-app -p yshell-gpui`；`--version` smoke 跳过唯一无 metadata CLI 的 `gterm-ui-gpui`，其他 4 个仍 smoke；Windows `gterm.wxs` 新 `GTermUiGpuiExecutable` component+feature；Linux spec/deb assets、macOS staging、`PORTABLE.txt` 同步 GPUI primary+Slint fallback；xtask 25 tests。
- **lint/质量**：`yshell-gpui` 设 `unsafe_code=deny`（两处已文档化 Win32 FFI 局部 allow）、`dead_code=allow` + 21 个命名 clippy 风格 allow（无 `allow(warnings)`）；wire/host 小修；`cargo clippy -p yshell-gpui -p yshell-gpui-wire -p yshell-gpui-host --all-targets --all-features -- -D warnings` 通过；GPUI 行为测试 730/0/1 不变。

### 18.2 冻结身份与测试（debug；`%TEMP%\verifier-11\stage-c\bin\` 为官方文件名快照）

- GPUI `gterm-ui-gpui.exe`：**2026-12-21 01:37:47 / 614,157,221 B / sha256 `6F7098D08A83299D8535F860966ADC4BB484311C286AA0319523744C9D493488`**
- Host `gterm.exe`：**00:50:33 / 1,212,858,952 B / sha256 `8BC91C6C5C1178E4E21DB96E651C4EF7C36C6681FD05EFA746DFCC722F941736`**
- mcp `gterm-mcp-daemon.exe`：**00:50:33 / 1,212,646,801 B / sha256 `718D0D24A66BA476A8DD10421DA738E5C4F210D816E301FCC30F340879AE0E1D`**
- Slint 回退 `gterm-ui.exe`：2026-12-20 21:38:42 / 1,212,638,974 B / sha256 `76BE4A0A251D83E8CC3877F87FD13715C0F1122BB7214436BF19F3B74B709700`（Stage C 未改）
- SessionWorker `gterm-session-worker.exe`：2026-12-20 21:38:42 / 1,212,639,104 B / sha256 `F0050C75AC5334A382BBA765EF62A74D1CD5116FAA5D9121D63F0645CDB9BA9E`（Stage C 未改）
- 测试：`yshell-gpui` **730 passed / 0 failed / 1 ignored**（731 run）；`yshell-gpui-wire` **45**（40 projection + 5 terminal）；`yshell-gpui-host` **15**（5 lib + 8 local_socket + 1 reattach_race + 1 doctest）；`xtask` **25**；Host `host::ensure::tests` **5**；Host full lib **553 passed / 10 failed**（既有 HEAD 10 项失败：editor login_keys/login_script、local_pane selection、mcp last-tab、sftp lifecycle、tabs×5 + quick_connect）；`cargo metadata --offline --no-deps --locked` 16 members。Stage B 历史快照（B1B85717/50580BB5/730 等）见 §17 保留。

### 18.3 Stage C 验收范围（`report-stage-c.md`：**PASS-with-notes / SIGNED OFF**）

- 默认 `gterm`（无 `--host`）应确认真实 spawn `gterm-ui-gpui.exe` primary、真实 Host 附着、真实 SSH 夹具 smoke（终端 z+Enter 一次）；移除 GPUI sibling 的副本目录应回退启动 `gterm-ui.exe` 且可用；`--host` headless；真/假 GPUI 缺失和附着前退出路径已有单测。
- 最终 GPUI 上再次验证 Settings 首开 Appearance（Persisted Consolas/18+reduce ON、立即 Save 不覆盖）、native Settings 单实例/open-close 生命周期（`open_tool_window` 发送 Host `open_settings_appearance`）、D40 修正/终端输入一次/无 panic。
- verifier-11 终审 **PASS-with-notes / SIGNED OFF**（`%TEMP%\verifier-11\report-stage-c.md`，54 shots/106 out/45 logs）：默认 `gterm`→Host spawn GPUI primary（真实 SSH connected cols94/rows32、z+Enter 恰一次）；缺失 GPUI→Slint 可用；delayed-exit fake GPUI→Slint fallback；`--host` headless；Settings 首开/Save/D40/split/多窗/退出回归 PASS（完整矩阵在初冻结 019ADAF6，最终 6F/BE92 复测 About+launch+connect+input+quit）；portable zip `515D376B…` 解包默认启动 embedded release GPUI `BE92A533…` PASS；docs audit 19 files / 0 corruption / 269 links / 115 shots / 0 missing-unreferenced。**BUG-C1（LOW）About stale Slint-default 文案已修+复测关闭，无其他未关闭产品 BUG。**

### 18.4 Stage C 终审结果（PASS-with-notes / SIGNED OFF）

- **verdict**：PASS-with-notes — SIGNED OFF（verifier-11，`%TEMP%\verifier-11\report-stage-c.md`，2026-12-21 01:47；报告 27,342 B，sha256 `B30CB2753DDAE41D07794C0632A0861A4ECEA25D1F0C2312432C65278161096F`）。证据：`%TEMP%\verifier-11\stage-c\` 54 shots / 106 out / 45 logs；最终 debug 5 exe 身份与 portable zip 于 §18.2/§18.5 对齐。**BUG-C1（LOW）**：初始 release 的 Help→About 仍写 Slint 默认 → 修改 `src/view/shell.rs` 两处文案并同步文档 → 最终 debug `6F7098D0…` 与 release `BE92A533…` 的 About 截图复测正确、closed。无其他未关闭产品 BUG。范围 note：完整 D40/Settings/split/multi-window 矩阵在初冻结 `019ADAF6…`（及中间 `2E795579…`）上完成，最终 6F/BE92 对变更相关 About/默认启动/真实连接/输入一次/退出与 zip 复测；Stage A/B 旧矩阵未重跑，沿用既有签收。

### 18.5 Stage C 选入 docs 截图（6 张，全部 1280×831；总 115 = 112×1280×831 + 3×980×751）

- [Stage C 默认 gTerm（真实 `gterm` 默认启动由 Host spawn GPUI primary，快速连接界面）](docs/shell-v2-stage-c-primary-default.png)
- [默认 GPUI 栈真实连接 + 终端 z+Enter 恰好一次](docs/shell-v2-stage-c-input-once.png)
- [D40 28×28 蓝框（Sessions 按钮 → 右 top Tunnels 目标，mid-drag；无大框/无填充）](docs/shell-v2-stage-c-d40-mid-28.png)
- [Stage C 分屏 smoke（View→向下分屏，两叶真实终端）](docs/shell-v2-stage-c-split-down.png)
- [Stage C 原生第二窗口（File→New Window）](docs/shell-v2-stage-c-second-window.png)
- [Stage C 末窗退出确认（2 个连接/2 tabs/4 forwards，鼠标确认退出）](docs/shell-v2-stage-c-quit-confirm.png)

- 未选入 docs 的补充证据仍在 `%TEMP%\verifier-11\stage-c\shots\`：原生 Settings 980×751（首开 Appearance 与 Stage B 截图相同 sha `5403C6DC…`）、fallback Slint 窗口 1440×892（`25-fallback-slint-window.png`，非 1280×831，不计入上表）、early-exit fallback 等。



## Phase 19 / Stage D（2026-12-21 11:00–12:42；lead + desktop-18 + auth-19 + i18n-19 + a11y-19 + theme-19 + parity-19 + tests-19；verifier-11 **产品终审 PASS-with-notes**（task-64，`report-stage-d.md`，无产品 BUG；首轮整包 FAIL 仅文档字符损坏（已修复）；docs-only 终审 PASS-with-notes / 已签收（task-66，report-stage-d-final.md）））：发布后剩余缺口整包

### 19.1 冻结身份与门禁

- GPUI `target\debug\gterm-ui-gpui.exe` **2026-12-21 12:40:57 / 619,617,963 B / sha256 `C8A22A4EB89DC44E8A53571F12F71EE6FBAD51FA91A2ED248495C4D8093D0519`**；Host **12:42:04 / 1,214,732,732 B / sha256 `63B111427BBE5B502590585FC1D6E68EC98DD8E716D72FBD535CAA8E7D03E090`**；mcp **12:42:04 / 1,214,514,949 B / sha256 `D8646F698CAB560B0146F19661AC5E58CD822FD3D8F200A47971C854CF1A86C4`**；Slint fallback `gterm-ui.exe` **12:09:53 / 1,214,504,267 / `FFF2A66C3316BD5B3AFBD228DD55B692A4214AD7E042EE1A6B6546648AFEFD81`**；快照 `%TEMP%\verifier-11\stage-d\bin\`。
- **GPUI 774 passed / 0 failed / 1 ignored**；wire **45**（40 projection+5 terminal）；gpui-host 15；**Host full lib 574 passed / 0 failed / 0 ignored（GREEN；原 553/10 为 stale test-only 修复）**；yshell-secret 17；yshell-sftp 19+13；**`cargo xtask check` PASS**（fmt --all --check + clippy --workspace --all-targets --all-features --locked -D warnings）；`cargo fmt --all --check` clean。`cargo xtask test`（workspace --all-features --locked offline）**PASS**（xtask 25/25、Host lib 574/0、status_kind_templates 3/0、ui_token_discipline 3/0、doc-tests；lead 补 `ui/text_formats.slint` 14 个缺失 status-message 分支 + `ui/theme.slint` 15 个 AI-glow token）；CI workflow 无 test job 为边界。
- **Stage D 产品终审 PASS-with-notes（task-64，report-stage-d.md，无产品 BUG）；首轮 FAIL 仅文档字符损坏，docs 修复后 docs-only 终审 PASS-with-notes / 已签收（task-66）**；报告 `%TEMP%\verifier-11\report-stage-d.md`（产品终审）与 `report-stage-d-final.md`（docs-only 终审）。Stage C/B/A 保持已签收历史身份（§18/§17/§16）；Stage D 不替换旧记录。截图 **132 张（**121×1280×831** + **3 张 980×751 native Settings** + **8 张 varied native Stage D**：Known Hosts 980×771、Logging 760×711、Find 720×651、Sessions Manager/Terminal Styles/Session Delete Confirm 3×1040×791、Session Editor 800×751、Auth 760×671；Stage D 新选 17 张=9 主窗+8 原生）**；Stage D 新选 17 张（9 主窗+8 原生），见 §19.4。

### 19.2 落地范围（细节见 status §2.4、main-shell §16.24）

- **S1 desktop-18**：11 个独立原生 D47 工具窗（Settings/Logging/Find/Sessions Manager/Known Hosts/Proxies/Terminal Styles/Private Keys/Session Editor/Folder Editor/Auth）；`view/tool_window.rs`、`main.rs`、`host_worker.rs`、`window_manager.rs`、`shell.rs/state.rs` 窄改。Host-projected 8 自动开/关、close methods/可取消/等待 projection；Find/Sessions local route；主窗 hosted 时无重复 overlay/key；不关闭/破坏 dirty-discard。窗口关闭 `不再询问` checkbox→`confirm_close_window([id,true])`→`confirm_close_session=false`；Ctrl+Q per-window `App::intercept_keystrokes` guard（GPUI keybinding 早于 on_key_down）仅 modal/prompt/tool windows；QC/dock/main no-modal 正常。原生 E2E `%TEMP%\desktop18-s1-e2e`。仍 in-shell 边界见 status §3。
- **S2 auth-19**：live kbdint bridge（yshell-ssh `connect_with_interactive_keyboard`+prompter auth path；connect_jobs `KeyboardRelay/KeyboardChallenge/BridgeKeyboardPrompter/answer_keyboard`；session_ipc `KeyboardChallenge/KeyboardAnswer`+Connect{interactive_keyboard}+worker reader+Host relay；runtime `PendingAuthPrompt` live fields/`begin_live_keyboard_round`/`apply_keyboard_challenge`/submit by challenge id/cancel/watchdog）。**task-64 实测（frozen snapshot）**：Host-only live 2 轮 connected + cancel PASS；GPUI 真实 typed rounds fast → round1/round2 → connected（fixture auth_ok rounds=2+handshake+pty_req rows37+shell_ready）；slow 40s 延迟 gap 43.6s 仍 connected（旧 30s OtherMethodRequired 未出现）；AuthPrompt key-path Browse 真 Win32 `Choose a private key file`→pick→Host full path/publickey_submit_enabled=true→Cancel keeps path→真实连接按钮→key-only ssh-rsa connected、Auth 窗关闭；此前失败为 harness 错窗/坐标。in-process prompter 单测；边界 final_round=false 仍 Continue。

- **S3 i18n-19**：en-US 动态清理 transfers/find/logging/SFTP/Host Keys/Private Keys/Proxies；status templates **48→107**+param；模块测试见 status §2.4；旧硬编码中文 settings MCP/appearance-SFTP + theme delete-confirm/fallback/role aria 为边界。
- **S4 a11y-19**：F6/Shift+F6 ChromeStop/ChromeRegion roving 环；F10、纯 Alt tap-release arm、plain access-letter 菜单、chords 不 arm；Tab/arrows/Home/End/Enter/Space/Esc；tooltip 尾；AccessKit ids；**vendor `vendor/gpui/src/elements/div.rs` `aria_disabled`→popup rows 真 UIA `IsEnabled=false`**；UIA live `%TEMP%\a11y-19\REPORT-a11y-19.md`+`runs\uia01`。边界：terminal plain Tab/IME 保持；环仅菜单标题+打开 tabs+`+`+5 stripes（不含 status chips/面板行/split leaf strips/dialog 内/popups）；UIA ExpandCollapse on title 不开 popup；aria_disabled 仅 popup rows。
- **S5 theme-19**：Theme Manager auto-scroll selected/default；role/ANSI chips→Win32 `ChooseColorW` 后台 executor→现有 Host 更新 actions；主+Backup 字体原生 `GetOpenFileNameW` `.ttf/.otf` Browse/Clear→现有 Host font draft actions；长 custom chip 文件名截断；Backup 可编辑。Host theme 37/0（custom+backup 持久/已开终端 PrimaryFont::File+fallback）；GPUI 9 tests；E2E `%TEMP%\theme19-s5-e2e`（autoscroll、颜色 #12abff 持久/ANSI cancel、Browse 选择自定义字体 option；Save/reopen 与 Backup Browse 未完成 live 仅 Host test/待复核）；边界非 Windows/ttf-otf/Fonts dir 保护/ownerless dialog。
- **S6 parity-19**：Sessions Manager Edit/Duplicate/Delete红确认/Open SFTP（既有 Host calls、selected session-only、pending/timeout/stale cancel、原生窗复用）；Quick Commands Host `duplicate_quick_command`+Copy command clipboard+View 菜单 checkable Quick Commands→TogglePanel；Tunnels 真实转发未 provision，tests 证明 no socket/fake/无 Start Stop/honest statuses（`runtime/tests/tunnels.rs`）；groups 扁平模型边界；Host quick 8/0、tunnels 2/0、sessions 10/0；GPUI 774/0/1；owner 未实跑 E2E（recipe 在 status §2.4）。
- **S7 tests-19**：Host full 553/10→574/0/0 全部 stale test/fixture 更新（editor CSI Z、local_pane Ctrl anchor、login-script reconnect、mcp fixture、sftp sync-disconnected、tabs×5 Close All New Tab/QC/background poll-error/QC in-place reuse、quick_commands clippy init）；cfg(test) env var →`YSHELL_TEST_GPUI_REAL_HOST_EXE`（host README 更新；env guard 过）；lead 修 ssh_config.rs 2 loop clippy；gate `xtask check` 与 `xtask test` 均 PASS（offline workspace --all-features --locked；lead 补 Slint 14 个缺失 status 分支 + 15 个 AI-glow Theme token；Host lib 574/0、status_kind_templates 3/0、ui_token_discipline 3/0）；CI 无 test job 边界未改 .github。

### 19.3 验收与后续（产品终审 PASS-with-notes；docs 修复后 docs-only 终审 PASS-with-notes / 已签收（task-66））

- 唯一验收者 verifier-11 整包验收：11 工具窗/native titlebar/单实例/关闭路由/主窗不重复；不再询问+Ctrl+Q guard；live kbdint（Host-only + GPUI fast + slow >35s 修复；Auth key-path Browse 点击/选择/取消）；en-US 动态示例+切回 zh-CN；F6/F10/Alt tap/UIA disabled/no leak；主题 auto-scroll/颜色 picker/自定义+Backup 字体；Sessions parity/Quick duplicate/copy/View；Tunnels 无假转发；默认启动/真实 SSH smoke/Settings 首开回归；无 panic/stderr；截图候选。
- Stage D 新 UI 截图已选入 17 张（§19.4），计数/引用/尺寸表更新为 132。Stage C dist zip 未随 Stage D 重打包，发布前需重建；Stage E 未定义。无 commit。

### 19.4 Stage D 选入 docs 截图（17 张；总 132）

- 主窗 1280×831（9 张）：[窗口关闭确认 + 不再询问 checkbox](docs/shell-v2-stage-d-window-close-dontask.png)、[不再询问勾选后](docs/shell-v2-stage-d-window-close-dontask-checked.png)、[Logging 原生窗托管时主窗可输入](docs/shell-v2-stage-d-main-logging-native.png)、[en-US SFTP pane](docs/shell-v2-stage-d-sftp-en.png)、[en-US Quick Commands toggle](docs/shell-v2-stage-d-quick-commands-en.png)、[F6 菜单栏焦点环](docs/shell-v2-stage-d-f6-menubar.png)、[F10 菜单助记符 chips](docs/shell-v2-stage-d-f10-menu-chips.png)、[Auth key-path Browse 选 key 后 connected](docs/shell-v2-stage-d-auth-key-browse-connected.png)、[en-US 终端 z 恰一次](docs/shell-v2-stage-d-terminal-z-once-en.png)。
- 原生工具窗 varied 尺寸（8 张，不混入 1280×831 计数）：[Native Known Hosts 980×771](docs/shell-v2-stage-d-native-known-hosts.png)、[Native Logging 760×711](docs/shell-v2-stage-d-native-logging.png)、[Native Find en-US 720×651](docs/shell-v2-stage-d-native-find-en.png)、[Native Sessions Manager 1040×791](docs/shell-v2-stage-d-native-sessions-manager.png)、[Native Sessions 删除确认 1040×791](docs/shell-v2-stage-d-native-session-delete-confirm.png)、[Native Session Editor 800×751](docs/shell-v2-stage-d-native-session-editor.png)、[Native Terminal Styles en-US 1040×791](docs/shell-v2-stage-d-native-terminal-styles-en.png)、[Native Auth key path picked 760×671](docs/shell-v2-stage-d-native-auth-key-picked.png)。
- 总 132 = **121×1280×831**（原 112 + 9） + **3×980×751 native Settings**（Stage B/C） + **8 varied native Stage D**。完整证据 `%TEMP%\verifier-11\stage-d\`（44 PNG/58 out/logs/helpers）与 `report-stage-d.md`（产品终审 PASS-with-notes；首轮 FAIL 仅文档字符损坏）。`zz-*`/失败坐标 auth 图未选。


## Phase 20 / Stage E（2026-12-21 17:00–2026-12-22 15:24；lead + tunnel-20/sftp-20/i18n-20/a11y-20/desktop-20/parity-20/tests-20/hostfix-20/theme-20/input-20/term-20/fields-21/motion-21；verifier-11 task-91 终审 PASS-with-notes / 已签收，report-stage-e.md；BUG-E1 修复后定向复验 PASS）：所有剩余缺口全量整包 + 用户 D49 原生对话框/交互返工

### 20.1 冻结身份与门禁

- GPUI `target\debug\gterm-ui-gpui.exe` **2026-12-22 15:24:24 / 640,622,024 B / sha256 `714FD3A572DB2196548434D98B33371F421B7D55F56BD378476B0DF0272E3486`**；Host **14:13:05 / 1,216,325,754 / `981F027B8DF232C6EBBC7D62F5330DAE186E9A65D0585A943E8F0A91DB8AF68C`**；Slint fallback **14:13:05 / 1,216,097,747 / `0B59033585DF1BA104009F4217AEBAE81A14CE5D4DF610E4A2F86C1C6278A259`**；worker **14:13:05 / 1,216,096,853 / `1CE5236FD63C5B1ACD0AFBD33F73CCAC6C25875CDDB607902A3687F211CEB416`**；mcp **14:13:05 / 1,216,101,933 / `58ADC2580FDEC58E8E17B599802CD394AB859A3E24C8AF595329D02F123F674D`**。快照 `D:\NewSpace\yshell\tmp\verifier-11\stage-e\bin\`。
- **GPUI 881 passed / 0 failed / 1 ignored**；Host full lib **594/0/0**；wire **42 projection + 5 terminal**；gpui-host **15**；xtask **30**；**cargo xtask test / ci：1978 passed / 0 failed / 2 ignored**；`cargo xtask check`（fmt --all + clippy workspace all-targets/all-features --locked -D warnings）PASS；`cargo fmt --all -- --check` exit 0；`cargo xtask fixture --selftest` PASS；0 non-resource warnings。日志 `tmp\stage-e-gates\`。**Stage E dist zip 已重建 + verify PASS**（`BB037870…`；旧 Stage C zip 被替换）；Stage E 新选入 docs **20** 张（总 **152**；§20.4）。
- **验收已签收：PASS-with-notes / SIGNED OFF（verifier-11 task-91，report-stage-e.md；BUG-E1 修复后定向复验 PASS，无剩余产品 BUG）**；报告 `tmp\verifier-11\report-stage-e.md`（task-91 终审 PASS-with-notes / 已签收；§8 BUG-E1 定向复验 PASS）。Stage D/B/A/C 历史身份保留（§19/§18/§17/§16）；不覆盖旧记录。

### 20.2 范围（全部详见 status §2.5 / main-shell §16.25）

- **E1 Tunnels 真转发**：`crates/yshell-ssh/src/tunnel.rs` real TunnelManager（local direct-tcpip/remote tcpip-forward+forwarded-tcpip/dynamic SOCKS5 no-auth）；SessionWorker IPC TunnelStart/Stop/Status + thread/WorkerTunnelHandle；Host `runtime/tunnels.rs` lifecycle/cleanup；GPUI real Start/Stop/detail_text；tests yshell-ssh 9/1 ignored real fixture PASS、Host 6、wire 1、GPUI 10；real E2E local/dynamic/remote echo+stop release+disconnect/reconnect/tab-close。边界 in-process honest unavailable、SOCKS no-auth、manual Start。
- **E2 SFTP/Transfer**：`transfer_gate` non-blocking；16KiB chunks；staged `.yshell-part`/backup rollback resume；Parked releases worker thread+limiter slot；RemoteMove/Delete/Copy/Tree gate-aware；late Failed/Parked terminal guard；tests sftp 19+13, Host sftp 61, transfer 14; E2E 30/30 + tree 5/5；边界 finalize/connect/scan/stat/mkdir not interruptible；tree parked-cancel/RemoteCopyFile/Tree pause-resume not live；cleanup best-effort。
- **E3 i18n**：STATUS_TEMPLATES 424 + 13 special; settings/theme/auth/proxies/private_keys/host_keys/logging/tunnel/quick labels; tests language 11; boundaries unknown/raw, inline validation raw, 11 Slint @tr not extracted (GPUI tables covered; Slint fallback may English), native picker captions.
- **E4 a11y**：F6 ring includes split leaves/status SYNC/dock Sessions+Tunnels rows/Quick Commands panel/groups/actions; vendor Action::Click UIA Invoke; menu on_a11y_action Expand/Collapse live; ListItem SelectionItem; aria_disabled shared button/tooltips; live UIA evidence; GPUI full 881, accessibility 28; boundaries NVDA voice unavailable, dialog interiors own Tab loops, some long tail/hover representative, Quick Hide unit, live en-US only.
- **E5 desktop/D49 UX**：19 native D47 kinds; owner-bound; real second-process `gterm` new window; orphan owned close window fixed; DPI pure tests; tool IME ElementInputHandler; **D49** full-bleed native titlebar only/no scrim/card/inner title or ×; Auth content-fit 580×320 (outer 586×349), unlock 340, master 420, hostkey 460, multi 540 scroll; fixed-size modal WindowKind::Dialog + vendor WM_SYSCOMMAND guard; modal = all aux except Find/SessionsManager/QuickCommands modeless; owner main IsWindowEnabled=False; full-bleed top+nested; concise copy (“Used for this connection only.”); context icons; SessionEditor nested sublayers now full-bleed pages (BUG-E1 fixed; targeted recheck), Quick Connect/docks non-OS by design, SFTP Host/local/Quick final-build click verifier, mixed-DPI/second display real unavailable.
- **E6 Quick Groups/local terminal/Sessions**：`[[quick_command_groups]]`+`group_id` legacy lossless; Host group CRUD/reorder/move/rollback; wire; grouped GPUI UI (collapse/Add/Rename/Up-Down/Delete/editor/confirm/move picker); tests config 9/Host quick 11/local_terminal8/dispatch1; local terminal Ctrl+Shift+T real Host PTY; Sessions F2 inline rename/blank clear; boundaries collapse local, delete keeps commands→Ungrouped, move in-panel, inline validation English, owner real GUI E2E via verifier.
- **E8 Host P2**：rapid -43 root cause `channel.flush()` removed (both write_input; libssh2 channel_flush discards unread echo/underflows window); static guard + live stress; Saved-row canonical target→recent profile→open_saved_session real auth/keychain/policy/tunnels; tests quick_connect19; real key-auth Saved-row E2E twice; boundaries W5 retry no recent, password Saved-row UI Host tests only.
- **E9 theme/font**：custom/backup validation (ttf/otf, regular file, reject Windows Fonts/per-user/traversal); real Browse long path→Save→reopen→restart live; Backup Browse→filename→Clear→Save; all-20 swatches save→cold reload→apply Host test; autoscroll/ChooseColorW/palette in-process/Clone; boundaries color OK final-build live not rerun (Stage D #12abff/ANSI cancel), editor Save/reopen/apply partial, non-Windows unit, ownerless palette.
- **E10 input/text_edit/context menu**：vendored `gpui_platform_windows` 0.3.0 patch (only events.rs dead-key keydown ToUnicode flag0, keyup 0x4; PATCHES.md; Cargo.toml patch+Cargo.lock); live MS Pinyin `你好` once/cancel `ceshi` Esc→z once; US-Intl dead `'`+`e`→é; German AltGr @/€; Ctrl+V; tool WM_IME_CHAR/dead-key; `view/text_edit.rs` caret/selection/insert/backspace/delete/Home/End/word/Shift/A/C/X/V/IME + line_with_caret across Settings MCP/Find/Logging/Sessions/Theme/Quick/Folder/SFTP/Auth/KnownHosts/Proxies/PrivateKeys/SessionEditor all single-line; `view/text_context_menu.rs` Cut/Copy/Paste/Select All with Role Menu/MenuItem aria_disabled/shortcuts, pointer anchored/Esc/outside/arrows/Enter, masked Cut/Copy disabled, 140ms popup motion; wired 14+ targets; tests full GPUI 881; boundaries PrivateKeys multiline paste old; Japanese IME unavailable; tool-window real MS Pinyin composition not live; masked no copy/cut; some manager fields single-line.
- **E11 terminal**：triple-click whole visual row/4th word; middle/right per settings; scrollbar overlay single pane + Host scroll line; smooth wheel 16ms ±3/reduce immediate; URL http(s) Ctrl/Cmd+click + Open Link menu; tests terminal selection 11/Host terminal 14/wire; E2E 12/12; boundaries OSC8 not parsed, scrollbar single pane, visual row not wrapped logical, no hover cursor/keyboard open, Open Link hint English fallback, Find native.
- **E7 quality/CI**：CI test matrix (win blocking/ubuntu+macos prepared nonblocking) + fixture job; `tools/tests/ssh-sftp-fixture` Go source/vendor/test keys; `cargo xtask fixture` selftest/serve/no-build; legacy `YSHELL_TEST_INPROCESS_HOST` removed (ensure6+guard); `tools/dist/verify-portable.ps1`; gates above; boundaries hosted CI/MSVC/Linux/macOS/`xtask test --live`/installers/Stage E dist rebuilt + verify PASS; metadata accesskit_macos offline cache; 11 Slint @tr not extracted.
- **D49 + D48 用户 UX 规则**：见 `docs/design/gpui-design-language.md` Stage E / `main-shell.md` §16.25: full-bleed native dialogs, fixed-size no min/max/resize, legacy modality (modeless Find/SessionsManager/QuickCommands; other aux modal owner-blocked), text context menus, motion 160/140ms with reduce_motion immediate, concise human copy; native chrome/OS close immediate not animated, hover/press transitions not supported by GPUI Div; Stage E `tmp` temp rule/SDK D:\SDK/UI copy rule recorded in AGENTS.

### 20.3 验收与后续

- **Stage E portable dist（2026-12-22 16:01:58，after BUG-E1 fix；rebuilt + verify PASS）**：`dist\gterm-0.0.0-dev.c3cc6a8-windows-x86_64-portable.zip` **35,705,006 B / sha256 `BB0378702A34C8C32FBFFC7FA4BB8573EF2456840CCCFB290D2C20AB5250FD1A`**；`SHA256SUMS.txt` 已生成；`tools\dist\verify-portable.ps1` PASS（45 entries、5 exes byte-match release、4 个 CLI --version smoke、BUILD/README/PORTABLE 文档；GPUI smoke 故意跳过）；release exe sha256：`gterm.exe 3BE9DF1B…A6FB`、`gterm-ui-gpui.exe 36FE9043…4267`、`gterm-ui.exe 95358826…9B`、`gterm-session-worker.exe 419A244A…5222`、`gterm-mcp-daemon.exe 9E54BEF7…84EF`；日志 `tmp\stage-e-dist\dist-build-fix1.log`、`verify-portable.log`、`checksums.log`。旧 Stage C zip `515D376B…` 已被同名新 zip 替换（历史证据保留）。


- verifier-11 task-91 整包验收（snapshot `tmp\verifier-11\stage-e\bin`（验收后大二进制副本已清理）；报告 `tmp\verifier-11\report-stage-e.md`）：**首轮 2026-12-22 15:22 FAIL 仅 BUG-E1 → 修复后 2026-12-24 09:35 定向复验 PASS / 终审 PASS-with-notes / SIGNED OFF；无剩余产品 BUG**。Stage E 新选入 docs **20** 张（§20.4），总 **152** = 132 既有 + 20 Stage E。Stage E dist 已重建 + verify PASS（`BB037870…`，35,705,006 B；旧 Stage C zip 被替换）。无 commit。


### 20.4 Stage E 新选入截图（20 张；docs 总 152 = 132 既有 + 20）

> 来源：verifier-11 `tmp\verifier-11\stage-e\shots`（12 张）与 owner evidence（8 张）；均为真实 Host/GPUI 运行截图，非合成。dims 为文件实际像素。132 既有基线（Stage A–D）保持 §19.4；本表新增 20。

| 文件（`crates/yshell-gpui/docs/`） | 内容 | 像素 | 来源 |
|---|---|---|---|
| [`shell-v2-stage-e-auth-fullbleed-menu.png`](docs/shell-v2-stage-e-auth-fullbleed-menu.png) | Auth 原生 password 窗口 full-bleed + 文本右键菜单（Cut/Copy 禁用、Paste/Select All） | 586×349 | verifier-11 `03-auth-context-menu-ux.png` |
| [`shell-v2-stage-e-settings-modal.png`](docs/shell-v2-stage-e-settings-modal.png) | Settings 原生 modal full-page（980×720 client；native titlebar only，无 card/scrim） | 986×749 | verifier-11 `08-settings-modal-fullbleed.png` |
| [`shell-v2-stage-e-find-modeless.png`](docs/shell-v2-stage-e-find-modeless.png) | Find 原生无模式窗（main 可操作） | 720×651 | verifier-11 `11-find-modeless.png` |
| [`shell-v2-stage-e-close-tabs-confirm.png`](docs/shell-v2-stage-e-close-tabs-confirm.png) | CloseTabsConfirm 原生 modal full-bleed（Enter 不确认；Esc 取消） | 506×389 | verifier-11 `15-close-tabs-confirm-fullbleed.png` |
| [`shell-v2-stage-e-editor-discard-fullbleed.png`](docs/shell-v2-stage-e-editor-discard-fullbleed.png) | SessionEditor dirty-discard full-bleed page（BUG-E1 修复；native titlebar only） | 806×749 | verifier-11 `fix1-discard-fullbleed.png` |
| [`shell-v2-stage-e-editor-login-step-fullbleed.png`](docs/shell-v2-stage-e-editor-login-step-fullbleed.png) | SessionEditor login-step full-bleed page（BUG-E1 修复） | 806×749 | verifier-11 `fix1-login-step-fullbleed.png` |
| [`shell-v2-stage-e-editor-tunnel-fullbleed.png`](docs/shell-v2-stage-e-editor-tunnel-fullbleed.png) | SessionEditor tunnel sub-dialog full-bleed page（BUG-E1 修复） | 806×749 | verifier-11 `fix1-tunnel-dialog-fullbleed.png` |
| [`shell-v2-stage-e-main-help-after-auth.png`](docs/shell-v2-stage-e-main-help-after-auth.png) | Auth 关闭（Esc）后 main 恢复可操作，真实 Help 打开菜单 | 1280×831 | verifier-11 `06-main-help-after-auth-closed.png` |
| [`shell-v2-stage-e-main-blocked-settings.png`](docs/shell-v2-stage-e-main-blocked-settings.png) | Settings modal 期间 owner main disabled（真实点击 no-op） | 1280×831 | verifier-11 `09-main-disabled-settings.png` |
| [`shell-v2-stage-e-main-find-modeless-help.png`](docs/shell-v2-stage-e-main-find-modeless-help.png) | Find 无模式打开时 main 仍可操作（Help 菜单） | 1280×831 | verifier-11 `12-main-help-open-with-find.png` |
| [`shell-v2-stage-e-main-auth-connected.png`](docs/shell-v2-stage-e-main-auth-connected.png) | Auth 真实输入 hunter2+Enter 后连接成功，Auth 关闭、main enabled | 1280×831 | verifier-11 `14-main-auth-password-connected.png` |
| [`shell-v2-stage-e-main-blocked-close-tabs.png`](docs/shell-v2-stage-e-main-blocked-close-tabs.png) | CloseTabsConfirm modal 期间 main 被阻止 | 1280×831 | verifier-11 `16-main-blocked-close-tabs-confirm.png` |
| [`shell-v2-stage-e-tunnels-active.png`](docs/shell-v2-stage-e-tunnels-active.png) | Tunnels Local 运行中（真实转发/Start-Stop/详情） | 1280×831 | tunnel-20 `gpui-tunnel-02/out/gpui-active.png` |
| [`shell-v2-stage-e-terminal-connected.png`](docs/shell-v2-stage-e-terminal-connected.png) | 真实 SSH fixture 连接终端 | 1280×831 | term-20 `shots/01-connected.png` |
| [`shell-v2-stage-e-terminal-scrolled-wheel.png`](docs/shell-v2-stage-e-terminal-scrolled-wheel.png) | 终端滚动/平滑滚轮后视图 | 1280×831 | term-20 `shots/02-scrolled-wheel.png` |
| [`shell-v2-stage-e-settings-fonts-restart.png`](docs/shell-v2-stage-e-settings-fonts-restart.png) | Settings Appearance 自定义主+Backup 字体，重启后仍持久 | 980×751 | theme-20 `shots/05-restart-appearance.png` |
| [`shell-v2-stage-e-theme-manager-editor.png`](docs/shell-v2-stage-e-theme-manager-editor.png) | Terminal Styles 管理器 Clone 编辑器（原生窗） | 1040×791 | theme-20 `shots/08-clone-editor.png` |
| [`shell-v2-stage-e-settings-apikey-menu.png`](docs/shell-v2-stage-e-settings-apikey-menu.png) | Settings MCP masked API key 文本右键菜单（Cut/Copy 禁用） | 974×691 | input-20 `settings-apikey-menu.png` |
| [`shell-v2-stage-e-split-status-sync.png`](docs/shell-v2-stage-e-split-status-sync.png) | 分屏两叶 + F6 焦点在 status SYNC chip（a11y/键盘环） | 1296×839 | a11y-20 `qc03/shots/z4-status-sync-ring-full.png` |
| [`shell-v2-stage-e-quick-groups-panel.png`](docs/shell-v2-stage-e-quick-groups-panel.png) | Quick Commands 分组面板（Ungrouped/Dev/Ops + 行操作，a11y/F6） | 1280×800 | a11y-20 `qc02/shots/k4-add-ungrouped.png` |

---

## 2026-12-30 墨纸主题与统一表单体系（本轮实机证据）

> 规则见 [`docs/design/form-pages.md`](../../docs/design/form-pages.md)、[`docs/design/gpui-design-language.md`](../../docs/design/gpui-design-language.md) §23、[`docs/design/main-shell.md`](../../docs/design/main-shell.md) §28。以下为最终工作树构建、隔离配置目录、Windows 96 DPI 实机 `PrintWindow` 裁切证据；旧图不代表本轮视觉。

| 截图 | 内容 | 尺寸 |
|---|---|---|
| [`form-ink-paper-settings-general-light.png`](docs/form-ink-paper-settings-general-light.png) | 宣纸浅色 · Settings 通用（导航分组、分区卡片、开关/选择/动作行、页脚） | 902×647 |
| [`form-ink-paper-settings-appearance-light.png`](docs/form-ink-paper-settings-appearance-light.png) | 宣纸浅色 · Settings 外观（主题/终端外观、色板与预览） | 902×647 |
| [`form-ink-paper-settings-general-dark.png`](docs/form-ink-paper-settings-general-dark.png) | 墨曜深色 · Settings 通用 | 902×647 |
| [`form-ink-paper-settings-appearance-dark.png`](docs/form-ink-paper-settings-appearance-dark.png) | 墨曜深色 · Settings 外观 | 902×647 |
| [`form-ink-paper-editor-general-light.png`](docs/form-ink-paper-editor-general-light.png) | 宣纸浅色 · Session Editor 通用 | 762×647 |
| [`form-ink-paper-editor-general-dark.png`](docs/form-ink-paper-editor-general-dark.png) | 墨曜深色 · Session Editor 通用 | 762×647 |
| [`form-ink-paper-folder-new-light.png`](docs/form-ink-paper-folder-new-light.png) | 宣纸浅色 · Folder Editor 新建 | 782×647 |
| [`form-ink-paper-logging-light.png`](docs/form-ink-paper-logging-light.png) | 宣纸浅色 · Logging 启动表单（页头/分区卡片/输入/开关/页脚） | 682×567 |
| [`form-ink-paper-proxies-editor-light.png`](docs/form-ink-paper-proxies-editor-light.png) | 宣纸浅色 · Proxies 新建表单（分区卡片、协议胶囊、整行开关） | 962×647 |
| [`form-ink-paper-private-keys-generate-dark.png`](docs/form-ink-paper-private-keys-generate-dark.png) | 墨曜深色 · Private Keys 生成子表单（页头/单一表单卡/共享按钮） | 962×647 |

> 2026-12-31 design-taste 复审将页头从 20px 提到 22px；上表仅 Settings 通用浅/深色随主壳证据一并重拍，其余表单图为该字号微调前一轮（控件、间距与内容不变）。
> 同日后续交互修正：Session Editor 通用浅色图已重拍，显示单层输入焦点框与左对齐空字段光标；其余表单图未受影响。

### 2026-12-31 全应用主壳 chrome 与弹窗视觉（本轮实机证据）

> 规则见 [`docs/design/gpui-design-language.md`](../../docs/design/gpui-design-language.md) §24、[`docs/design/main-shell.md`](../../docs/design/main-shell.md) §29。最终工作树构建（含同日 design-taste 复审修整）、隔离配置目录、Windows 96 DPI 实机 `PrintWindow` 裁切证据。

| 截图 | 内容 | 尺寸 |
|---|---|---|
| [`chrome-ink-paper-main-dark.png`](docs/chrome-ink-paper-main-dark.png) | 墨曜深色 · 主窗口（新菜单栏/连接工具栏/标签条/工具条/Dock/无胶囊状态栏/终端） | 1282×832 |
| [`chrome-ink-paper-main-light.png`](docs/chrome-ink-paper-main-light.png) | 宣纸浅色 · 主窗口 | 1282×832 |
| [`chrome-ink-paper-quick-connect-dark.png`](docs/chrome-ink-paper-quick-connect-dark.png) | 墨曜深色 · Quick Connect 浮层（关键场景保留 link 徽标、22px 标题、协议三等分、32px 字段） | 1282×832 |
| [`chrome-ink-paper-quick-connect-light.png`](docs/chrome-ink-paper-quick-connect-light.png) | 宣纸浅色 · Quick Connect 浮层 | 1282×832 |
| [`chrome-ink-paper-find-dark.png`](docs/chrome-ink-paper-find-dark.png) | 墨曜深色 · Find 窗口（22px 页头、32px 搜索、选项 chips、页脚） | 562×307 |
| [`chrome-ink-paper-shortcuts-dark.png`](docs/chrome-ink-paper-shortcuts-dark.png) | 墨曜深色 · Keyboard Shortcuts（22px 页头、搜索、范围 segmented、等宽快捷键列、页脚） | 882×627 |
| [`chrome-ink-paper-about-dark.png`](docs/chrome-ink-paper-about-dark.png) | 墨曜深色 · About 窗口（22px 页头、纯文字版本信息、Close） | 422×247 |
| [`chrome-ink-paper-auth-master-dark.png`](docs/chrome-ink-paper-auth-master-dark.png) | 墨曜深色 · Master Password 认证窗（卡片化字段、警告、页脚） | 522×367 |
| [`chrome-ink-paper-sessions-manager-dark.png`](docs/chrome-ink-paper-sessions-manager-dark.png) | 墨曜深色 · Sessions Manager（22px 页头/摘要、32px 搜索、10px 列表卡、56px 页脚） | 882×647 |
| [`chrome-ink-paper-sessions-manager-light.png`](docs/chrome-ink-paper-sessions-manager-light.png) | 宣纸浅色 · Sessions Manager | 882×647 |
| [`chrome-ink-paper-quick-command-editor-light.png`](docs/chrome-ink-paper-quick-command-editor-light.png) | 宣纸浅色 · Quick Commands 新建编辑器（22px 标题、共享输入/按钮） | 482×587 |
| [`chrome-ink-paper-ai-control-light.png`](docs/chrome-ink-paper-ai-control-light.png) | 宣纸浅色 · AI 控制中预览（终端蓝紫柔光、顶部退出口 ribbon、受控 Tab 星芒闪光） | 1282×832 |
| [`chrome-ink-paper-ai-control-dark.png`](docs/chrome-ink-paper-ai-control-dark.png) | 墨曜深色 · AI 控制中预览 | 1282×832 |

> 上述图片已用 2026-12-31 墨纸深化后的最终构建重拍（Find/Auth 未受本轮影响，沿用同日早先版本）。规则见 [`gpui-design-language.md`](../../docs/design/gpui-design-language.md) §25 与 [`main-shell.md`](../../docs/design/main-shell.md) §29.4；SFTP 深层对话框与 WindowClose 确认未逐一实机截图（由结构/单元测试与共享组件覆盖）。
> AI 控制两张预览图使用隔离测试配置并显式注入受控视觉状态（`mcp_controlling` / `mcp_controlling_tab_id`），用于核对蓝紫氛围、顶部退出口与受控 Tab 星芒闪光，不代表真实 MCP 授权链路验收。
