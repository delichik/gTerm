# docs/agents

Agent 专项规则索引。仓库通用规则见根目录 [`AGENTS.md`](../../AGENTS.md)。

> 2026-12-19 文档重置：旧 `docs/agents/*` 已随旧 `docs/` 移入 `docs-old/`（只读历史）。旧的 `prototypes.md`（“UI 设计只改原型”）已失效，由 [`design.md`](./design.md) 取代；旧 `frontend.md` / `backend.md` / `build-artifacts.md` 不再适用。

| 文件 | 何时阅读 | 内容 |
|---|---|---|
| [`design.md`](./design.md) | **任何 UI 设计 / 新页面 / 改布局交互**（设计/前端必经） | GPUI v2 设计依据、设计流程、禁用项/截图/评审规则；不再使用旧原型 |
| [`frontend.md`](./frontend.md) | 改 `crates/yshell-gpui/**`（GPUI 前端）或 GPUI 相关接线时 | Host 权威、不伪造状态、真实 E2E、截图裁边、GPUI 工程约束 |
| [`backend.md`](./backend.md) | 改 `crates/**`、`xtask/**`、协议、runtime、配置、测试时 | Host 权威、不改 `yshell-app` 生产逻辑（除非任务明确）、离线 SDK、测试与边界 |
| [`build-artifacts.md`](./build-artifacts.md) | 构建 / 测试 / 运行 / 打包 / 清理前 | `target/` 规范、GPUI 实际构建命令、D:\SDK 工具链、产物与清理 |

## 文档权威（摘要）

冲突时：**用户最新决策/需求 > [`../product/yshell-current-status.md`](../product/yshell-current-status.md)（范围/状态）+ [`../design/gpui-design-language.md`](../design/gpui-design-language.md)（GPUI v2 视觉/交互唯一设计依据）+ [`../design/main-shell.md`](../design/main-shell.md)（主壳结构与交互）> 实现与测试 > `docs-old/`（只读历史，冲突时忽略）**。

- 范围/“做不做”看 status；视觉/交互看 `docs/design/*`；架构看 [`../architecture/overview.md`](../architecture/overview.md)；排期/验收看 [`../migration/gpui-migration-plan.md`](../migration/gpui-migration-plan.md)。
- **`docs-old/prototypes/**`（WinUI3/Fluent 原型）不再作为新 UI 的设计依据；不使用 Longbridge `gpui-kit`。**
- **D50/D79（2026-12-24/2026-12-30）**：当前版本 **GPUI-only**；官方 UI 二进制为 `gterm-ui`（旧 `gterm-ui-gpui` 已更名并移除），只发布/启动 `gterm-ui`；发布 **4 exe**：`gterm` + `gterm-ui` + `gterm-session-worker` + `gterm-mcp-daemon`。Slint `.slint` 源码、`yshell-app` Slint-only 模块/旧 bin、专属测试/脚本/翻译全部删除；保留 `ui/icons/svg`（GPUI 嵌入图标）与 `crates/yshell-ui`（仅共享 appearance tokens）。`gterm` 只 spawn `gterm-ui`，缺失/启动失败/附着前退出 → 明确失败、无回退。
- 不在新文档中引用不存在的文件；不修改 `docs-old/`；临时 `problems.md` 不提交。
