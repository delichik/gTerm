# Rust SDK 使用指南（yshell-plugin-sdk）

`yshell-plugin-sdk` 是协议 v1 的 Rust 插件封装：解析 Host 的启动参数、读取并校验 `plugin.json`、完成 `hello`/`welcome` 握手、把 Host 请求分派给 `PluginHandler`，并让处理函数通过 `RequestContext` 发起 `ui.request`。线协议见 [protocol.md](protocol.md)，安装与界面入口见 [README.md](README.md)。

SDK 目前版本 `0.1.0`，在仓库里 `publish = false`，**没有发布到 crates.io**；请用本仓库路径依赖。SDK 重新导出 `yshell-plugin-wire` 为 `yshell_plugin_sdk::wire`；除本仓库的 wire 包外只依赖 `serde`、`serde_json`，没有异步运行时、没有 base64/加密 helper（`key.provider` 的 base64 与 Ed25519 签名由插件自己实现或引入依赖）。

## 1. 依赖与最小 `main`

一个独立插件项目的 `Cargo.toml`（路径按你的检出位置调整）：

```toml
[package]
name = "my-plugin"
version = "0.1.0"
edition = "2021"

[dependencies]
serde_json = "1"
yshell-plugin-sdk = { path = "D:/NewSpace/yshell/crates/yshell-plugin-sdk" }
```

`serde_json` 只在插件自己构造 JSON 时需要（示例用它把连接参数写成 `selection`）。插件入口是普通可执行文件，不需要 `cdylib`。

最小 `main`，让 SDK 一键完成“解析参数 → 读清单 → 连接 → 握手 → 处理请求”：

```rust
use yshell_plugin_sdk::{run, PluginHandler};

struct MyPlugin;

impl PluginHandler for MyPlugin {
    // 按需覆写方法；未覆写的返回 unsupported_method。
}

fn main() {
    if let Err(error) = run(MyPlugin) {
        eprintln!("my-plugin: {error}");
        std::process::exit(1);
    }
}
```

`run<H: PluginHandler>(handler) -> Result<(), String>` 等价于：

```rust
fn main() {
    let args = match yshell_plugin_sdk::LaunchArgs::from_env() {
        Ok(args) => args,
        Err(error) => {
            eprintln!("my-plugin: {error}");
            std::process::exit(1);
        }
    };
    if let Err(error) = yshell_plugin_sdk::run_with_args(&args, MyPlugin) {
        eprintln!("my-plugin: {error}");
        std::process::exit(1);
    }
}
```

`run_with_args(&args, handler)` 供测试或自定义启动流程复用（仍需传入 `LaunchArgs`）。两种入口都会重新校验参数与清单。**连接关闭（包括 Host 正常关闭）时 `run*` 会返回 `Err`**，所以停用/退出时日志里出现一条错误并 `exit(1)` 是预期路径。SDK 自己不会在畸形输入上 panic；但处理函数里的 panic 不会被捕获，会直接终止进程（Host 看到连接断开并可能自动重启）。

## 2. `LaunchArgs`

`LaunchArgs` 的公开字段：`endpoint: SocketAddr`、`token: String`、`plugin_dir: PathBuf`、`data_dir: PathBuf`。

| API | 作用 |
|---|---|
| `LaunchArgs::parse(args)` | 解析不含程序名的参数（如 `std::env::args().skip(1)`）。支持 `--flag value` 与 `--flag=value`，忽略未知参数；重复、缺值、空值、非法 endpoint/token 都返回 `Err(String)` |
| `LaunchArgs::from_env()` | 解析当前进程命令行；非 UTF-8 参数也报错 |
| `args.validate()` | 再校验 endpoint 是 loopback、token 是非空十六进制、两个目录非空 |
| `args.load_manifest()` | 读取 `args.plugin_dir/plugin.json`（≤1 MiB），运行 `yshell_plugin_wire::validate_manifest`，并在目录名可读为 UTF-8 时要求它等于 `manifest.id` |
| `args.plugin_id()` | 读取清单并返回 `id` |

固定选项与常量：

```text
--gterm-plugin-endpoint <host:port>
--gterm-plugin-token <hex>
--gterm-plugin-dir <dir>
--gterm-plugin-data-dir <dir>
```

对应常量 `LaunchArgs::ENDPOINT_FLAG`、`TOKEN_FLAG`、`PLUGIN_DIR_FLAG`、`DATA_DIR_FLAG`、`FLAGS`。注意 Data 目录由 Host 通过参数传入，插件应使用 `args.data_dir`，不要自行拼路径。

## 3. `PluginHandler`

```rust
pub type HandlerResult<T> = Result<T, PluginError>;
```

处理函数接收 `&mut self` 与 `&mut RequestContext`。方法签名（参数与返回值类型就是 SDK 根导出的 wire 类型）：

| 方法 | 签名 | 对应 Host 调用 |
|---|---|---|
| `session_choose` | `fn(&mut self, ctx: &mut RequestContext) -> HandlerResult<SessionChoice>` | `session.choose` |
| `session_resolve` | `fn(&mut self, ctx: &mut RequestContext, request: &ResolveSessionRequest) -> HandlerResult<ProvidedConnection>` | `session.resolve` |
| `key_list` | `fn(&mut self, ctx: &mut RequestContext) -> HandlerResult<Vec<SignerKeyInfo>>` | `key.list` |
| `key_sign` | `fn(&mut self, ctx: &mut RequestContext, request: &SignRequest) -> HandlerResult<SignResponse>` | `key.sign` |
| `proxy_open` | `fn(&mut self, ctx: &mut RequestContext, request: &ProxyOpenRequest) -> HandlerResult<ProxyEndpoint>` | `proxy.open` |
| `proxy_close` | `fn(&mut self, ctx: &mut RequestContext, request: &ProxyCloseRequest) -> HandlerResult<()>` | `proxy.close` |
| `panel_describe` | `fn(&mut self, ctx: &mut RequestContext) -> HandlerResult<Vec<PanelContribution>>` | `panel.describe` |
| `panel_open` | `fn(&mut self, ctx: &mut RequestContext, request: &PanelOpenRequest) -> HandlerResult<UiPrompt>` | `panel.open` |
| `panel_action` | `fn(&mut self, ctx: &mut RequestContext, request: &PanelActionRequest) -> HandlerResult<UiPrompt>` | `panel.action` |
| `settings_apply` | `fn(&mut self, ctx: &mut RequestContext, settings: BTreeMap<String, String>) -> HandlerResult<()>` | `settings.apply`（SDK 已先拆掉外层 `settings`） |

要点：

- 所有方法都有默认实现，返回 `PluginError::unsupported(...)`（码 `unsupported_method`）。只实现你清单能力对应的调用；清单声明了 `session.provider` 通常就要同时实现 `session_choose` 与 `session_resolve`。
- SDK 调用处理函数前会校验已知参数（如 `ResolveSessionRequest::validate_basic`、`SignRequest::validate_basic`，以及 `proxy.close` 的 `request_id`、`panel.open` 的 `panel_id`、`panel.action` 的 `panel_id`/`action` 非空），非法时直接返回 `invalid_params`，不会进入你的函数；函数返回的结果也会被校验（`SessionChoice`、`ProvidedConnection`、`ProxyEndpoint`、`panel` 返回的 `UiPrompt`），不合法时 SDK 以 `internal` 返回错误。字段约束见 [protocol.md](protocol.md)。
- 处理函数由调用 `run`/`run_with_args` 的那一个线程**串行**执行：当前方法返回前，其他 Host 请求排队等待。处理函数里可以阻塞等待 `ctx.ui_request(...)`；SDK 另有一个 reader 线程持续读取 Host 连接，因此等待 UI 回答时仍能收到 Host 的响应与 `cancel` 帧，`cancel` 也能及时唤醒等待。不要在 `ui_request` 等待期间指望另一个处理函数并发执行。
- 需要并行工作时可在插件内部自行开线程，但共享状态要自己同步。
- `settings_apply` 收到的 `secret` 设置是**明文**；不要写进日志或磁盘。其线参数是 `{"settings":{...}}`，SDK 的 `parse_settings_params` 会拆包并校验所有值都是字符串。没有实现该方法的插件返回 `unsupported_method`，Host 对此容忍。

包名与清单 `id` 不是一回事：示例的 Cargo 包是 `gterm-plugin-example-session`，清单 `id` 是 `session-demo`。安装目录名要跟 `id` 一致。

根导出只覆盖常用类型与常量；其余 wire 类型/常量/校验函数（例如 `CapabilityDecl`、`PluginSettingField`、`validate_manifest`、`TELNET_LOCAL_ECHO_*`/`SERIAL_*` 全量常量）可通过 `yshell_plugin_sdk::wire::*`（即 `yshell_plugin_wire`）使用。

## 4. `RequestContext`

每次处理函数调用都会得到一个新的 `RequestContext`，绑定当前 Host 请求。

| API | 说明 |
|---|---|
| `ctx.request_id() -> u64` | 当前 Host 请求的 envelope `id` |
| `ctx.plugin_id() -> &str` | `hello` 中宣告的插件 id |
| `ctx.method() -> &str` | 当前 Host 请求的方法名，如 `"session.choose"` |
| `ctx.is_cancelled() -> bool` | Host 是否已为该请求发来 `cancel`（协作式，随时可能变 `true`） |
| `ctx.is_connected() -> bool` | 到 Host 的连接是否仍打开 |
| `ctx.ui_request(prompt: UiPrompt) -> Result<UiAnswer, PluginError>` | 向 Host 发 `ui.request` 并阻塞等待回答（无超时） |
| `ctx.ui_request_with_timeout(prompt: UiPrompt, timeout: Duration) -> Result<UiAnswer, PluginError>` | 同上，等待 `timeout` 后返回 `timeout` 错误 |

`ui_request` 的流程与返回：

- 发送前先校验 `prompt.validate()`；不合法返回 `PluginError::invalid_params`。请求 id 自动从高位段 `UI_REQUEST_ID_BASE = 1u64 << 63` 分配。
- 正常情况下返回 Host 发来的 `UiAnswer`（含 `action`、`values`、`selected`）；**先检查 `action`**（如与 `ANSWER_ACTION_CONFIRM` 比较），再使用字段值。用户点取消时 Host 仍可能以 `ok:true` 返回 `action:"cancel"`。
- Host 返回 `ok:false` 时，SDK 把 Host 的 `WireError.code`/`message` 原样包装成 `PluginError`。
- 连接关闭、Host 返回的不是合法 `UiAnswer`、或发送失败：`internal`。
- 等待期间 Host 给所属 Host 请求发 `cancel`：立即返回 `cancelled`，清掉等待；之后再尝试 `ui_request` 也会直接得到 `cancelled`。
- `ui_request_with_timeout` 到期：返回 `PluginError::timeout(...)`，错误码是 SDK 扩展常量 `ERROR_CODE_TIMEOUT = "timeout"`（不是 wire 标准码）；之后才到的响应会被忽略。
- 调用 `ui_request` 时若 Host 连接已关闭，则返回 `internal`（连接关闭原因会带上）。

取消是协作式的：对于长时间的自定义计算（例如 `key_sign`），每处理一段工作就检查 `ctx.is_cancelled()`，为真时尽快返回 `PluginError::cancelled(...)`；Host 在发 `cancel` 后可能不再等待该响应。

## 5. `PluginError` 与线错误映射

```rust
pub struct PluginError {
    pub code: String,
    pub message: String,
}
```

构造器（实际存在的 helper，没有别的隐式 helper）：

| 构造器 | `code` |
|---|---|
| `PluginError::new(code, message)` | 自定义 `code` |
| `PluginError::unsupported(message)` | `unsupported_method` |
| `PluginError::invalid_params(message)` | `invalid_params` |
| `PluginError::invalid_request(message)` | `invalid_request` |
| `PluginError::permission_denied(message)` | `permission_denied` |
| `PluginError::cancelled(message)` | `cancelled` |
| `PluginError::timeout(message)` | `timeout`（SDK 扩展） |
| `PluginError::internal(message)` | `internal` |

其他 API：`error.is_cancelled()`（仅判断 `code == "cancelled"`）、`to_wire() -> WireError`、`into_wire() -> WireError`、`Display`（输出 `code: message`，`message` 为空时只输出 `code`）、`std::error::Error`、`From<PluginError> for WireError`。

映射关系：处理函数返回 `Err(error)` 时，SDK 向 Host 发送 `{"type":"response","id":<请求id>,"ok":false,"result":null,"error":{"code":error.code,"message":error.message}}`；返回 `Ok(value)` 时编码成 `{"ok":true,"result":<value>}`。SDK 自己的参数/结果校验失败也走同一路径（`invalid_params` 或 `internal`）。Host 会把插件错误当作 `PluginCallError::Plugin { code, message }`，在界面显示 `message`（为空时显示 `plugin error (code)`）；`unsupported_method`、`cancelled` 等码在 Host 侧有特定处理（例如 `settings.apply` 的错误容忍、会话取消提示）。

示例：

```rust
use yshell_plugin_sdk::{HandlerResult, PluginError, PluginHandler, RequestContext, SessionChoice};

struct Plugin;

impl PluginHandler for Plugin {
    fn session_choose(&mut self, ctx: &mut RequestContext) -> HandlerResult<SessionChoice> {
        let answer = ctx.ui_request(yshell_plugin_sdk::UiPrompt {
            title: "新建连接".to_owned(),
            body: "填写主机地址。".to_owned(),
            fields: vec![yshell_plugin_sdk::UiField {
                id: "host".to_owned(),
                label: "主机".to_owned(),
                kind: yshell_plugin_sdk::FIELD_KIND_TEXT.to_owned(),
                ..Default::default()
            }],
            confirm_label: Some("连接".to_owned()),
            ..Default::default()
        })?;
        if answer.action != yshell_plugin_sdk::ANSWER_ACTION_CONFIRM {
            return Err(PluginError::cancelled("用户取消"));
        }
        let host = answer.values.get("host").cloned().unwrap_or_default();
        if host.trim().is_empty() {
            return Err(PluginError::invalid_params("请填写主机"));
        }
        // 教学片段：还需要实现 session_resolve 才能完成一次会话连接；完整流程见示例插件。
        Ok(SessionChoice {
            protocol: yshell_plugin_sdk::SESSION_PROTOCOL_SSH.to_owned(),
            title: host,
            selection: "demo".to_owned(),
        })
    }
}
```

`UiPrompt`/`UiField`/`UiOption` 的字段与长度限制、`value` 的 kind 校验、`link`/图片约束见 [protocol.md](protocol.md) 第 4 节；SDK 在发送前与接收 `UiAnswer` 后都会调用同名 `validate()`。

## 6. 示例插件结构

完整代码在 [`examples/plugin-session-demo/src/main.rs`](../../examples/plugin-session-demo/src/main.rs)，清单在 [`plugin.json`](../../examples/plugin-session-demo/plugin.json)，说明在 [`examples/plugin-session-demo/README.md`](../../examples/plugin-session-demo/README.md)。它的结构可以直接照搬：

```rust
#[derive(Default)]
struct DemoPlugin {
    settings: BTreeMap<String, String>,
    passwords: HashMap<String, String>,
}

fn main() {
    if let Err(error) = run(DemoPlugin::default()) {
        eprintln!("session-demo: {error}");
        std::process::exit(1);
    }
}
```

- `session_choose`：用 `UiPrompt` 表单（`choice` 选协议、`text` 填主机/端口/用户名/串口、`secret` 填密码）询问参数；用户确认后构造不含密码的 `ProvidedConnection`，序列化成 JSON 当作 `SessionChoice.selection`；SSH 密码只存进进程内 `HashMap`（以 `selection` 为键，空密码会删除缓存）。
- `session_resolve`：校验请求里的 `selection`/`protocol`，反序列化 `ProvidedConnection` 并校验协议一致；SSH 密码缺失时再发一次 `ui_request` 询问并缓存。重启进程后内存缓存丢失，所以会重新询问。
- `settings_apply`：打印一条 stderr 日志并整表替换 `self.settings`；默认协议、主机、用户名、密码用于表单预填。
- `panel_describe` / `panel_open` / `panel_action`：提供一个 `id = "about"` 的“使用说明”面板；`panel.open` 与 `refresh` 动作返回同一份 `UiPrompt`；未知 id/动作返回 `invalid_params`。
- 清单宣告 `session.provider` 与 `panel.provider`，以及 4 个设置（`default_protocol` 为 `choice`，`default_password` 为 `secret`）。

关于设置的补充：Host 在保存后会把**非密钥**设置另存一份 JSON 到 `{data_dir}/settings.json` 供启动时读取（best effort，不是协议保证）；`secret` 值只走 `settings_apply`。`data_dir` 从 `args.data_dir` 获取。

构建与安装：

```powershell
# 仓库根目录；工具链环境见 docs/agents/build-artifacts.md
cargo build --offline -p gterm-plugin-example-session --target-dir target
```

产物为 `target\debug\gterm-plugin-example-session.exe`。把它和 `plugin.json` 复制到 `{config_dir}/plugins/installed/session-demo/`（目录名是清单 `id`），重启 yshell 后在“设置 → 插件”启用。Linux/macOS 的 `entry` 调整与完整安装步骤见 [README.md](README.md)。构建依赖环境（`D:\SDK` 下的 `CARGO_HOME`/`RUSTC`/`RUSTDOC`/PATH）见 [构建与产物约定](../agents/build-artifacts.md)。

## 7. 调试日志

- 插件进程的 **stderr** 由 Host 追加写到 `{config_dir}/logs/plugins/<id>.log`；用 `eprintln!("session-demo: ...")` 或 `tracing` 写 stderr 即可。示例在 `settings_apply` 里打印收到的设置数量，**没有打印设置值**，避免泄密。
- **stdout 被 Host 丢弃**（`Stdio::null()`），stdin 也是空的；不要把日志或协议写到 stdout。协议只走 SDK 管理的 TCP 连接。
- Host 正常关闭连接时 `run` 返回 `Err`，`main` 打印并退出 1 属正常。
- 处理函数 panic 不会被 SDK 捕获：reader 线程随连接关闭，进程退出，Host 标记失败并按自动重启策略处理（最多连续 3 次）；Host 把连接失败写入卡片错误，panic 信息本身在插件日志里。

## 8. 测试

SDK 自带测试，从仓库根目录运行：

```powershell
cargo test --offline -p yshell-plugin-sdk
```

`crates/yshell-plugin-sdk/tests/mock_host.rs` 用一个绑定 `127.0.0.1:0` 的 mock Host（`TcpListener` + 线程里运行 `run_with_args`）驱动 SDK，**不依赖真实 Host 应用或真实服务器**。已覆盖：启动参数解析与校验、清单加载与 id/目录一致性、`hello`/`welcome` 校验与拒绝、请求分派与错误映射、`session.choose` 中 `ui.request` 的往返、`settings.apply` 与 panel 调用、Host 取消唤醒等待中的提示、`ui_request_with_timeout` 超时后丢弃迟到回答、非法 JSON/EOF 返回错误。测试临时目录位于 Cargo 的 `CARGO_TARGET_TMPDIR` 下并在结束时清理。

给自己的插件写测试时，可以复用同样模式：用 `LaunchArgs::parse` 构造带临时 `plugin.json` 的参数；`TcpListener::bind(("127.0.0.1", 0))` 起 mock Host；在独立线程里 `run_with_args(&args, handler)`，主线程 accept 后手动收发 `PluginMessage`；把 `handler` 里需要断言的共享状态放到 `Arc<Mutex<_>>`，并给 `JoinHandle` 加超时等待。处理函数要求 `H: PluginHandler`，线程里运行时需 `H: Send + 'static`。测试结束后关闭连接（`run*` 会返回关闭错误）再 `join`。

示例插件的编译验证命令：

```powershell
cargo build --offline -p gterm-plugin-example-session --target-dir target
```

当前验证边界：以上测试与示例编译覆盖了协议封装和编排，但完整 UI 实机端到端尚未验收；`sdk.md` 中的行为以当前冻结 API 为准。
