# AGENTS

本文件是仓库级 **通用** Agent 规则。前后端、模块专项约定不写在这里，见 [`docs/agents/`](docs/agents/README.md)。  
更新时间：2026-12-24（分支 `spike/gpui-poc`；**Stage F final identity-3 PASS-with-notes**；**D50：当前版本 GPUI-only，Slint 源码暂留磁盘但已移出编译/发布/启动链（无 feature 开关）**；D50 后尚未重建新 final/dist、未 verifier 复验；Stage E / Phase 20 终审 PASS-with-notes / 已签收（唯一验收者 verifier-11，task-91，report-stage-e.md；BUG-E1 修复后定向复验 PASS，无剩余产品 BUG）；Stage D 已签收；Stage C/B/A 已签收；原生对话框/模态/右键/动效/文案规则 D49）。

## 必读顺序

1. [`docs/README.md`](docs/README.md) — 文档地图与权威顺序
2. [`docs/product/yshell-current-status.md`](docs/product/yshell-current-status.md) — **产品范围/状态**真相源（已交付 / 本版不做 / 真缺口 / 已知问题 / 决策）
3. 改 UI 功能 / 布局 / 交互时：
   - [`docs/design/gpui-design-language.md`](docs/design/gpui-design-language.md) — **GPUI v2 视觉/交互唯一设计依据**
   - [`docs/design/main-shell.md`](docs/design/main-shell.md) — 主壳 v2 结构与交互规范 + 验收清单
4. 按任务类型读专项规则：[`docs/agents/`](docs/agents/README.md)（设计 [`design.md`](docs/agents/design.md)、前端 [`frontend.md`](docs/agents/frontend.md)、后端 [`backend.md`](docs/agents/backend.md)、构建 [`build-artifacts.md`](docs/agents/build-artifacts.md)）
5. 架构 / 数据流 / 生命周期：[`docs/architecture/overview.md`](docs/architecture/overview.md)；迁移路线 / 功能矩阵 / 验收：[`docs/migration/gpui-migration-plan.md`](docs/migration/gpui-migration-plan.md)
6. 设计史/“现在应该有什么样的设计”：[`docs/design/design-history.md`](docs/design/design-history.md)（git 历史最后视觉是 WinUI/Fluent；用户本轮 D41/D43 覆盖视觉；D40 工具条/独立工具窗/中文/七分区 Settings 等历史 IA 仍应继承）

### 文档权威（2026-12-19 重置）

冲突时从高到低：**用户最新决策/需求 > 产品范围（status）+ GPUI 设计（`docs/design/*`）> 实现与测试 > `docs-old/`（只读历史，冲突时忽略）**。

| 角色 | 文档 | 用途 |
|---|---|---|
| 产品范围/状态 | [`docs/product/yshell-current-status.md`](docs/product/yshell-current-status.md) | 有没有、做不做、真缺口、已知问题、决策 D1–D50 |
| **GPUI 设计** | [`docs/design/gpui-design-language.md`](docs/design/gpui-design-language.md) + [`docs/design/main-shell.md`](docs/design/main-shell.md) | GPUI v2 长什么样、交互怎么走、启用/禁用、验收清单；**唯一设计依据** |
| 架构/计划 | [`docs/architecture/overview.md`](docs/architecture/overview.md)、[`docs/migration/gpui-migration-plan.md`](docs/migration/gpui-migration-plan.md) | 当前实际架构、迁移阶段、对齐矩阵、验收方式、未验证项 |
| 参考（历史） | [`docs-old/`](docs-old/ARCHIVED.md)（旧 status、旧交互契约、旧原型、旧规则等） | **只读归档**；冲突时忽略；不得作为新 UI 设计/范围/验收依据 |

- 2026-12-19 用户明确要求：旧 `docs/` 整体移动为 `docs-old/` 归档，按 GPUI 迁移重写新文档；**不再使用旧 `docs-old/prototypes/` 的 WinUI3/Fluent 视觉原型**（D42/D43）。
- 旧 `docs-old/agents/prototypes.md`（“UI 设计只改原型”）已失效，由 [`docs/agents/design.md`](docs/agents/design.md) 取代；不新建 HTML 原型，设计先改 `docs/design/*`。
- 不使用 Longbridge `gpui-kit`；不使用 WinUI3/Fluent/Mica 视觉或自绘标题栏。
- 旧文档中的愿景/禁用入口不得直接写成待实现需求；`docs-old/` 的旧 `build-artifacts.md`、旧 `frontend.md` 等仅历史，按新 `docs/agents/` 执行。
- **D50（2026-12-24）**：当前版本 **GPUI-only**。GPUI `gterm-ui-gpui` 是唯一入口与发布 UI（根 workspace/xtask/dist/安装器；发布 4 个 exe：`gterm` + `gterm-ui-gpui` + `gterm-session-worker` + `gterm-mcp-daemon`）。Slint `gterm-ui` 源码/`ui/**` 暂留磁盘，但已移出 `yshell-app` 的依赖、`build.rs`、`lib.rs` 模块树与 `[[bin]]`，**不编译、不发布、不启动、无 fallback（无 feature 开关）**；GPUI 缺失/启动失败/附着前退出 → 明确启动失败。全量删除 Slint 源码可后续单独做。`gterm --host` 仍 headless；不要把未验收/未实现能力写成“已交付”。Stage E 终审 PASS-with-notes / 已签收（verifier-11 task-91，report-stage-e.md；BUG-E1 修复后定向复验 PASS）；旧 Stage E dist zip（5 exe）未重建，不能作为当前发布物，发布前需重建为 4 exe 并 verify。
- **D49 原生对话框（用户 2026-12-21 晚强制要求）**：原生窗 full-bleed，native titlebar 是唯一标题栏（无 scrim/黑底/小卡/内层标题/重复×）；模态对话框按内容定尺寸、固定不可拉伸/最小化/最大化（`WindowKind::Dialog`+vendor WS guard）；modality 按 legacy `dialog_windows.rs`：无模式仅 Find/SessionsManager/QuickCommands（允许主窗操作），其余 aux 全模态（禁 owner main 输入，关闭恢复）；所有单行文本字段共享 `text_edit` + 右键 Cut/Copy/Paste/Select All（masked 禁 copy/cut）；统一 `view/motion.rs` 160/140ms 受 `reduce_motion` 立即控制；UI 文案必须人话、简洁，不多写解释（无多余说明影响界面协调）。

## 通用行为

- **先对齐范围再动手**：以 status 的「已交付 / 本版不做 / 真缺口 / 已知问题」为准；不把 archive/旧原型/契约愿景当待实现需求。
- **UI 设计以 `docs/design/*` 为准**：视觉/交互变更先改设计文档（tokens 同步 `crates/yshell-gpui/src/view/theme.rs`），再改代码；不要按 `docs-old/prototypes` 补 WinUI3/Fluent 视觉。
- **Host 权威**：Host 拥有状态/会话/落盘/清理权；Shell 只读投影/快照、发 `UiCall`；不伪造状态/假行/假成功，不乐观改 Host 状态。
- **小步、可验证**：改动应可 `cargo xtask check` / 相关测试覆盖（GPUI 已入根 workspace：`cargo test --offline -p yshell-gpui --target-dir target`）；避免无关重构与顺手“美化”。
- **文档与代码同向**：范围/决策变更更新 status；设计变更先改 `docs/design/*`；进度/证据/未验证项更新 migration plan；不夸大完成度，不把“已接线”写成“已交付”。
- **本地问题跟踪**：`problems.md` 仅本机用，**不得提交**。
- **密钥与假后端**：不引入 Fake SSH / 系统 `ssh`/`sftp` 作为发布路径；仓库内 `tools/tests/ssh-sftp-fixture`（仅 test-only keys/vendor）是真实协议夹具（`cargo xtask fixture --selftest`），runtime 只写 `target/fixture/`；其它临时 helper/evidence 一律放项目根 `tmp/`（已 gitignore）并及时清理；不得写成产品完成度。
- **2026-12-22 用户工作规则**：所有 SDK 只在 `D:\SDK`（便携版，显式工具链）；所有项目临时文件/脚本/证据放项目根 `tmp/` 并及时清理，不新建 `%TEMP%` 文件；UI 文案先想清楚、说人话、言简意赅；有疑问立即问用户，不胡乱猜测；禁止/避免系统级 SendInput 到非自己焦点窗口（用自己 HWND PostMessage/UIA；CUA 未批准）。
- **提交**：仅在用户明确要求时 commit；不改 git config、不 force push、不跳过 hooks。
- **禁止打字确认破坏操作**：删除 / 清空 / 覆盖等不得要求用户手输确认词（如 `CLEAR`）；用文案 + 明确破坏性按钮（或二次确认窗）。
- **不修改 `docs-old/`**（归档只读）；新文档不引用不存在的文件。

## 专项规则入口

| 文档 | 何时阅读 |
|---|---|
| [`docs/agents/design.md`](docs/agents/design.md) | **任何 UI 设计 / 新页面 / 改布局交互**（设计/前端必经；替代旧 prototypes.md） |
| [`docs/agents/frontend.md`](docs/agents/frontend.md) | 改 `crates/yshell-gpui/**`、GPUI 接线、图标/视觉、真实 E2E、截图 |
| [`docs/agents/backend.md`](docs/agents/backend.md) | 改 `crates/**`、`xtask/**`、协议、runtime、配置、测试（不改 `yshell-app` 生产逻辑除非任务明确） |
| [`docs/agents/build-artifacts.md`](docs/agents/build-artifacts.md) | 构建 / 测试 / 运行 / 打包 / 清理前（`target/` 规范、D:\SDK 工具链、GPUI `--target-dir target`） |

## 构建与检查

构建目录就是仓库内的 `target/`（Cargo 标准布局，已 gitignore）；**不要设置 `CARGO_TARGET_DIR` 指到仓库外**。发布物只由 `cargo xtask dist` 写到 `dist/`；详见 [`docs/agents/build-artifacts.md`](docs/agents/build-artifacts.md)。

```bash
cargo xtask check    # 根 workspace（含 GPUI）：fmt + clippy -D warnings
cargo xtask test
cargo xtask ci
cargo xtask doctor
```

- Stage E 新增：`cargo xtask fixture --selftest`（离线 Go vendor 夹具，真实 SSH/SFTP selftest）、`cargo xtask test/ci` 全绿（1978/0/2），Code/test+fixture CI jobs；**Stage E dist 已重建 + verify PASS**（新 zip BB037870…，旧 Stage C zip 被替换）。

GPUI 已在根 workspace（16 members）。从仓库根、使用 `D:\SDK` 工具链（显式 RUSTC/RUSTDOC 见 [`docs/agents/build-artifacts.md`](docs/agents/build-artifacts.md)）：

```powershell
cargo test --offline -p yshell-gpui --target-dir target                      # Stage E: 881 passed / 0 failed / 1 ignored
cargo test --offline -p yshell-gpui-wire -p yshell-gpui-host --target-dir target
cargo build --offline -p yshell-gpui --target-dir target
cargo xtask fixture --selftest                                               # 仓库真实 Go SSH/SFTP fixture 自检
cargo xtask dist --formats portable                                         # 发布 4 个 exe + resources（D50 后尚未重建；旧 Stage E zip 仍 5 exe）
```

细节见根 [`README.md`](README.md) 与 [`docs/README.md`](docs/README.md)。
