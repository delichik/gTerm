# GPUI 0.3.0 PoC（隔离验证，不是产品 UI）

分支：`spike/gpui-poc`。本目录是独立的 Cargo workspace，**没有加入仓库根 workspace**，默认 workspace 依赖、Slint 应用和发布流程不受影响。它验证两件事：GPUI 能否在当前 Windows 环境开出原生窗口，以及现有终端 CPU 渲染帧能否直接作为 GPUI 纹理显示。

![GPUI 原生窗口，显示独立的官方风格标题/色块与 yshell-terminal 的终端 RGBA 帧](terminal-probe.png)

截图来自 `PrintWindow` 对本进程窗口的捕获；窗口为 820×420 逻辑像素，终端帧为 616×210。画面包含 GPUI `div`/文字/圆角色块和现有 `TerminalRenderer` 生成的文字、CJK、颜色、光标。**这不是完整的终端控件，也没有接入 PTY 或 SSH。**

## 复现

已验证环境：Windows；`gpui = 0.3.0` / `gpui_platform = 0.3.0`，Rust `stable-x86_64-pc-windows-gnu` 1.100.1，直接使用 MSYS2 `ld` 与 `fxc.exe`。本次不是官方推荐的 MSVC 生产工具链验证，也没安装完整 Visual Studio/Windows SDK。`cargo build` 需要：

- 按 GPUI Windows 文档提供 Windows SDK 的 `fxc.exe`（本次把官方 `Microsoft.Windows.SDK.CPP` 包里的 `fxc.exe` 和同目录 DLL 解压到同一目录，经 `GPUI_FXC_PATH` 指向）；仅有 MSVC C++ 编译工具或仅 `Microsoft.Windows.SDK.BuildTools` 包并未找到 shader 编译器。
- `GPUI_FXC_PATH=<sdk>\fxc.exe`，`cargo` 在 PATH，GNU 工具链的 `ld` 在 PATH。
- 根目录运行环境本次实际使用 `D:\SDK\rustup` 与 `D:\SDK\cargo-home`；不依赖这些绝对路径即可在其他机器按官方文档配置 MSVC。

```powershell
$env:GPUI_FXC_PATH = 'C:\path\to\fxc.exe'
cargo build --manifest-path spikes/gpui-poc/Cargo.toml --target-dir target/gpui-spike
target\gpui-spike\debug\yshell-gpui-poc.exe
```

只读验证时也可给 build 加 `--locked`（`Cargo.lock` 已随 PoC 保存）。`target/` 被根 `.gitignore` 忽略。

## 实测发现

- **真帧可复用**：`yshell-terminal` 自带 `TerminalRenderer` 与 `TerminalFrame { width, height, rgba }`，不用 Slint；PoC 走 `TerminalParser → TerminalGrid → TerminalSnapshot → TerminalRenderer::render`，再用 GPUI 的 `img(Arc<RenderImage>)` 展示。CJK 和 ANSI 颜色正常出现，窗口调整大小后 GPUI 窗口仍响应。
- **有颜色格式转换**：终端输出 **RGBA**；`gpui 0.3.0` 的 `RenderImage` 文档及实测显示它期望 **BGRA**。直接把 RGBA 填进它，青色会变成黄/橙色。PoC 现在在构造 `RenderImage` 前交换每像素 R/B 两字节；截图显示修正后的青色、红色、绿色、蓝色。
- **验证边界**：这是一张一次生成、静态的终端帧；尚未验证高频更新、纹理淘汰/同步、DPI 100%↔150%、键盘/鼠标、IME、选区/复制粘贴、滚动、AccessKit、远程桌面、多窗口、内存/包体。窗口 resize 只检查了存活和布局，没有做 150% DPI 或终端列/行重排验证。截图的少数字缘不宜作为 ClearType/DPI 质量结论。原始 PoC 窗口在最大化/拖动缩放时未做完耐久性测试。
- **工具链门槛**：GPUI Windows 文档要求 Rust、VS C++ Build Tools、Windows SDK；release 构建还依赖 `fxc.exe`。GNU 工具链 + 外部 shader 编译器这次的构建是 **PoC 事实**，不代表官方支持路线；正式采用应按 GPUI Windows 文档装 MSVC 工具链并重新验证。
- **渲染器保留，但 UI 不是只换 `slint::Image`**：现有终端是 CPU swash 光栅化 + GPU 纹理上传，并非整套渲染都已 GPU 化；Slint 外层窗口、控件、菜单、弹窗、布局、焦点、事件、无障碍要重建。现有后端/终端模型/协议与终端像素生成器不用跟 Slint 一起丢。

## 隔离与检查

本目录仅新增 `spikes/gpui-poc/` 未跟踪文件（包括截图与 PoC 的 lockfile），**未修改产品代码、未提交**。不要把它加入默认 members 或让发布物依赖它。

- 独立 PoC：`cargo build --manifest-path spikes/gpui-poc/Cargo.toml --target-dir target/gpui-spike` 成功；本地 `rustfmt --edition 2024 --check spikes/gpui-poc/src/main.rs` 通过。
- 仓库 `cargo xtask check`：补齐 rustfmt/clippy 组件及 MSYS Perl 后，clippy（`--workspace --all-targets --all-features --locked -D warnings`）完成且没有报告失败；但 fmt 在本次未修改的 `crates/yshell-app/src/runtime/panels.rs` 报告 **Incorrect newline style**，所以整条 check 退出码为 1。该基线文件不在本次 diff 中，不能把 PoC 构建通过当成整个仓库通过门禁。
- 此目录没有产品设计/原型变更，不修改 `docs/product/yshell-current-status.md`（产品范围真相源），也不更新 Slint 原型来迁就 PoC。

## 结论（用于是否继续选择）

先不用全量切换。PoC 已证明现有 Linux/Windows 共用的终端像素管线可以挂在 GPUI 上，但 UI 还是要重写；下一步是否继续应看后续业务 UI 重写成本和目标体验是否值得，并先在正式的 MSVC 工具链上做可重复基准与输入/IME/DPI 试验。只为了换主题、WinUI3 外观或少量性能优化，立即押 GPUI 不划算。
