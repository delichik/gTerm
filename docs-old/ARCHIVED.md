# ARCHIVED — 历史归档，不再作为设计或实现权威

本目录（`docs-old/`）是 2026-12-19 由旧 `docs/` **整体原样移动**而来的历史归档，保留供追溯与查旧决策，**不再维护、不再作为设计/实现依据**。

> **不要**依据本目录中的内容实现新 UI、规划功能范围或验收交互。

## 明确失效的内容

- **旧 `prototypes/`（WinUI3 / Fluent 视觉与交互原型）只作历史记录**：其中的 HTML/CSS 原型、Fluent/WinUI3 视觉语言、图标与配色**禁止作为新 UI 的设计依据**。
- 旧的 `agents/prototypes.md`（"UI 设计只改原型"）规则已失效。
- 旧的 `product/ui-winui3-design-language.md`、`ui-sketches/`、`product/archive/**` 中与当前 GPUI 方向冲突的视觉/交互条款均不再适用。
- 旧 `product/yshell-current-status.md` 的产品范围与交付状态已被新版 [`../docs/product/yshell-current-status.md`](../docs/product/yshell-current-status.md) 重写取代。
- 旧 `agents/build-artifacts.md` 中与 GPUI 实际构建方式不一致的内容仅作历史参考。

## 当前权威入口

- 文档地图与权威顺序：[`../docs/README.md`](../docs/README.md)
- 产品范围/状态：[`../docs/product/yshell-current-status.md`](../docs/product/yshell-current-status.md)
- GPUI v2 视觉与交互唯一设计依据：[`../docs/design/gpui-design-language.md`](../docs/design/gpui-design-language.md)、[`../docs/design/main-shell.md`](../docs/design/main-shell.md)
- Agent 专项规则：[`../docs/agents/README.md`](../docs/agents/README.md)
- 迁移路线与功能矩阵：[`../docs/migration/gpui-migration-plan.md`](../docs/migration/gpui-migration-plan.md)

## 冲突处理

新 `docs/`、用户最新决策与 `docs-old/` 冲突时，**一律忽略 `docs-old/`**。从旧文档中恢复任何范围、视觉或交互决策前，必须先经用户确认并写入新 `docs/`。
