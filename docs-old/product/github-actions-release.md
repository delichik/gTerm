# YShell GitHub Actions 与发布流程

本文档说明仓库的 CI、打包和发布流程。实际配置以这些文件为准：

- `.github/workflows/ci.yml`：手动触发的 CI 门禁（`fmt` / `lint` / `deny`）
- `.github/workflows/build-artifacts.yml`：可复用的产物构建流程（仅 `workflow_call`）
- `.github/workflows/release.yml`：`main` 分支 `v*.*.*` tag 自动发布 Release
- `.github/workflows/dev-build.yml`：`dev` 与 `dev/**` 手动触发的 draft 编译与草稿发布
- `.github/actions/setup-build-env/action.yml`：统一的运行器环境准备
- `xtask/`：构建工具（`cargo xtask ...`），本地与 CI 共用同一套逻辑
- `deny.toml`、`packaging/`：依赖检查配置与安装包模板

## 1. 设计原则：逻辑在 xtask，workflow 只做编排

所有构建、检查、打包命令都实现在 `xtask` crate 里，workflow 只负责：

1. 准备运行器环境（Rust、Linux X11/XCB 依赖、Windows 的 Perl/NASM、缓存）；
2. 调用 `cargo xtask <command>`；
3. 上传/发布产物。

因此本地可以完整复现 CI：

```bash
cargo xtask ci        # fmt + clippy + 全量测试
cargo xtask dist      # 与发布完全一致的产物构建
cargo xtask doctor    # 当前机器有哪些工具、能出哪些格式
```

## 2. 产物清单

每个平台产出便携包 + 原生安装包：

| 平台 | 便携包 | 安装包 | 所需工具 |
|---|---|---|---|
| Windows x86_64 | `.zip` | `.msi` | WiX Toolset v3（runner 预装，本地 `choco install wixtoolset`） |
| macOS x86_64 / aarch64 | `.tar.gz` | `.dmg`（内含 `YShell.app`） | `hdiutil`（macOS 自带） |
| Linux x86_64 | `.tar.gz` | `.deb`、`.rpm` | `cargo-deb`、`rpmbuild` |

- 命名：`yshell-<版本>-<平台>[-portable].<扩展名>`，例如
  `yshell-v0.1.0-linux-x86_64.deb`、`yshell-v0.1.0-windows-x86_64-portable.zip`。
- 每个产物都有同名 `.sha256` 校验文件；`checksums` 任务把它们汇总成
  `SHA256SUMS.txt` 一并发布。
- 便携包内含 `yshell`/`yshell.exe`、`yshell-portable.sh`/`.cmd` 启动器、
  `PORTABLE.txt`、`README.md`、`LICENSE`、`BUILD.txt`（版本/目标/rustc/commit）。
- Windows/Linux 安装包默认不做代码签名；macOS 安装包（`gTerm.app`）和便携二进制默认执行 **ad-hoc 签名**（`codesign --sign -`），并将 `fonts/`、`themes/` 放入 `Contents/Resources/`。配置了 Apple Developer ID Secrets 时自动切换为正式签名与公证（见第 7 节）。

## 3. `ci.yml`

触发：**仅手动 `workflow_dispatch`**（不再监听 `push` 或 `pull_request`）。同一引用的新运行会取消旧运行（`concurrency`）。

任务：

| 任务 | 内容 |
|---|---|
| `fmt` | 校验 `Cargo.lock` 是否最新，然后 `cargo fmt --all --check`（跳过系统构建依赖安装与 target 缓存） |
| `lint` | `cargo xtask lint`（clippy `-D warnings`，Linux 需要 X11/XCB 开发包，使用 `shared-key: lint` 缓存） |
| `deny` | `taiki-e/install-action` 安装 cargo-deny，`cargo deny check`（跳过系统构建依赖安装与 target 缓存） |

> 说明：`deny` 目前会因**既有依赖**的许可/公告告警失败（Slint 的
> `GPL-3.0-only OR LicenseRef-Slint-*`、`clipboard-win`/`error-code` 的 BSL-1.0、
> `foldhash` 的 Zlib，以及 `ttf-parser` 的 RUSTSEC-2026-0192 未维护公告）。这些与
> 构建工具重构无关，需要在产品/许可决策后于 `deny.toml` 中显式 `allow`/`ignore`
> 才能让该任务变绿。

## 4. `build-artifacts.yml`（可复用）

仅支持 `workflow_call`（由 `release.yml` 与 `dev-build.yml` 调用）。输入：`retention-days`、`platforms`（目标平台 JSON 数组）、`save-cache`（是否在构建成功后保存新缓存，默认 `true`）、`fast-dev-profile`（是否将 release 配置覆盖为 `thin` LTO + 16 CGU 以加快 dev 构建，默认 `false`）。

矩阵（4 个目标）分别执行：

```bash
cargo xtask dist --target <triple> --platform <slug> --formats <list>
```

`--formats`：Windows `portable,msi`；macOS `portable,dmg`；Linux `portable,deb,rpm`。

每个平台只构建一次，但**便携包与安装包分开上传**为两个 Actions artifact：

| Artifact 名（xtask `$GITHUB_OUTPUT`） | 内容 |
|---|---|
| `portable_package` → `yshell-<版本>-<平台>-portable` | 便携包 + 其 `.sha256` |
| `installer_package` → `yshell-<版本>-<平台>` | 安装包（msi / dmg / deb / rpm）+ 其 `.sha256` |

随后 `checksums` 任务下载所有 artifact，把每个 `.sha256` 汇总为 `SHA256SUMS.txt`
（并校验数量与产物数量一致），单独上传。

### 缓存

`setup-build-env` 固定安装 `1.100.1` 工具链（避免 upstream 自动发版导致全平台缓存同时穿透），
并用 `Swatinem/rust-cache@v2`（通过 `shared-key` 避免与 `github.job` 重复拼接）缓存
`~/.cargo`（registry、git 依赖）和 `target` 里的**第三方依赖**产物。key 由 rustc 版本、
相关构建环境变量（含 `CARGO_PROFILE_RELEASE_*`）以及仓库内所有
`Cargo.toml`/`Cargo.lock`/`.cargo/config.toml` 的哈希等组成，并用前缀回退键恢复旧缓存。

它**不缓存本仓库自己的 crate**（保存前会把非依赖产物删掉）：cargo 用源文件 mtime
判断 workspace crate 是否需要重编，而 `actions/checkout` 给每个文件新的 mtime，所以每次
构建都会重新编译本仓库的 crate（UI、终端等）。

两个限制：GitHub 默认每仓库 10 GB 缓存上限（按最近使用淘汰，超了会触发
cache thrashing）；缓存按分支隔离，只有当前分支和默认分支（`main`）的缓存能被恢复，
因此特性分支的第一次构建必然是冷的。

## 5. `release.yml`

触发：**仅 push `v*.*.*` tag**，且 `verify` 任务会校验该 tag 指向的提交必须位于 `origin/main` 分支上，否则直接失败退出。

- tag 名含 `-`（如 `v0.2.0-rc.1`）时自动标记为 prerelease；
- 保持 `Cargo.toml` 的 `lto = "fat"` + `codegen-units = 1` 正式发布优化，并传入 `save-cache: false`（一次性 tag 缓存不可被其他分支或后续 tag 恢复，避免白占配额）；
- 发布任务会把全平台便携包、安装包和 `SHA256SUMS.txt` 一起附加到 Release。

## 6. `dev-build.yml`

触发：**仅手动 `workflow_dispatch`**，且限定只能在 `dev` 或 `dev/**` 分支运行（其他分支会在 `plan` 阶段直接报错退出）。可选参数 `platform`（`auto` / `all` / `windows` / `macos` / `linux`，默认 `auto` 会根据 `dev/<system>/...` 自动选择对应平台，`dev` 默认全平台）。

任务：

| 任务 | 内容 |
|---|---|
| `plan` | 校验分支为 `dev` 或 `dev/**`，计算目标平台与草稿名称 |
| `build` | 复用 `build-artifacts.yml`，开启 `save-cache: true` 与 `fast-dev-profile: true`（`CARGO_PROFILE_RELEASE_LTO=thin`、`CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16`），构建所选平台产物（`retention-days: 90`） |
| `draft` | 汇总产物后刷新该分支对应的 draft release（`dev` 用 `Dev build (draft)`，`dev/**` 用 `Dev build (<branch>, draft)`），并在最后清理当前分支各已构建平台的旧缓存（每个平台仅保留最新一份） |

行为要点：

- **不发布、不打 tag**：`tag_name` 只是「拟用 tag 名」，GitHub 只有在手动 Publish 该
  draft 时才真正创建这个 tag；
- 每次运行先删掉同分支拟用 tag 的旧 draft（连同其资产）再重建，所以草稿不会随构建累积；
- `draft` 末尾清理旧缓存后，同一分支每个平台只保留最新一条缓存，避免 `Cargo.lock` 变更导致缓存逼近 10 GB 上限；
- 产物同时保留为本次 Actions run 的 artifact，可直接在 Actions 页面下载；
- 想转成正式发布：在 Releases 页面编辑该 draft、确认 tag 名与说明后手动 Publish。

## 7. 本地构建与已知限制

```bash
cargo xtask doctor                                   # 先看工具是否齐全
cargo xtask dist                                     # 仅便携包
cargo xtask dist --formats portable,deb,rpm          # Linux：便携包 + deb + rpm
cargo xtask dist --formats portable,msi              # Windows：便携包 + MSI
cargo xtask dist --formats portable,dmg              # macOS：便携包 + DMG
cargo xtask checksums --dir dist                     # 汇总 SHA256SUMS.txt
```

- 安装包只能在其目标平台（或装有对应工具的平台）上构建：`msi` 需要 WiX、`dmg`
  需要 macOS 的 `hdiutil`、`deb` 需要 `cargo-deb`、`rpm` 需要 `rpmbuild`。
  `--formats` 中请求了当前环境无法构建的格式会直接报错并给出安装提示。
- Windows/Linux 未做代码签名：Windows SmartScreen 首次运行会提示，属于预期行为。
- macOS 默认行为：未配置 Apple Developer ID 证书时，`xtask` 默认对 `gTerm.app`（及 4 个可执行文件）和便携包二进制执行 **ad-hoc 签名**，并在 DMG 内附带 `README-macOS.txt` 指导用户执行 `xattr -dr com.apple.quarantine /Applications/gTerm.app` 移除下载隔离属性后启动。
- macOS 正式签名与公证（可选）：在仓库 Secrets 中配置 `MACOS_CERT_P12_BASE64`、`MACOS_CERT_PASSWORD`、`MACOS_SIGN_IDENTITY`（及公证所需的 `MACOS_API_KEY_P8_BASE64`、`MACOS_API_KEY_ID`、`MACOS_API_ISSUER_ID`）后，`build-artifacts.yml` 会导入临时 keychain 并传递 `YSHELL_MACOS_*` 环境变量，`xtask` 自动切换为 Developer ID + Hardened Runtime 签名并执行 `xcrun notarytool submit` + `stapler`。本地构建同样支持 `YSHELL_MACOS_SIGN_IDENTITY` 与 `YSHELL_MACOS_NOTARY_PROFILE`（或 `YSHELL_MACOS_API_KEY_*` / `YSHELL_MACOS_APPLE_*`）。
- 暂无应用图标（`assets/icons/` 仍是占位目录）：安装包使用系统默认图标；
  `packaging/macos/Info.plist` 已支持 `assets/icons/yshell.icns`，补上图标即可生效。
- AppImage 暂不提供（需要图标与 FUSE），Linux 用 deb/rpm 覆盖。

## 8. 后续计划

- Windows：代码签名（EV 证书）、可选 Inno Setup `setup.exe`。
- macOS：Developer ID 签名与 notarization，让 DMG 免 Gatekeeper 提示。
- Linux：AppImage（依赖应用图标）与仓库托管（PPA/COPR）。
- 所有平台：为 release 产物生成 SBOM 与可复现构建校验。
