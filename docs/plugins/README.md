# yshell 插件开发指南

本文写给想给 yshell（产品名 gTerm，可执行文件 `gterm`）写第三方插件的开发者。当前插件协议是 **v1**：插件是 Host 启动的本机独立进程，通过 loopback TCP 上的 NDJSON 数据协议与 Host 通信，界面由 Host 用原生控件渲染。

三篇文档分工如下：

| 文档 | 内容 |
|---|---|
| 本页 | 架构、安装与目录、从零构建示例、调试、安全边界、常见问题 |
| [protocol.md](protocol.md) | 语言无关的线协议：握手、消息、全部方法、提示与回答结构、错误、超时 |
| [sdk.md](sdk.md) | Rust SDK：`run`、`PluginHandler`、`RequestContext`、错误映射、测试与日志 |

可运行示例在 [`examples/plugin-session-demo`](../../examples/plugin-session-demo/README.md)。

## 当前架构

- **Host 权威。** Host 负责扫描与启动插件、监督进程、拥有会话与设置存储、落盘和清理，并用原生控件渲染插件声明的界面。GPUI 壳只读取 Host 投影并回发 `UiCall`；插件不直接绘制 UI，也不能直接改 Host 状态。
- **一个插件一个本机进程。** Host 每次启动插件时绑定 `127.0.0.1` 上的临时端口，生成一次性 token，把 endpoint、token、安装目录、数据目录作为启动参数传给插件。插件主动连上 Host，先握手 `hello`/`welcome`，之后双方按行收发 JSON 请求与响应。
- **不是动态库。** 不支持 `.dll`/`.so`/`.dylib`/WASM 或同进程加载；目前只有多进程这一种形态。每次启动只有一条 loopback TCP 连接，协议是拉取式的请求/响应，没有事件订阅或流式推送。
- **没有沙箱。** 插件是与 yshell 同用户的普通本机程序，能访问该用户可访问的文件、网络和环境变量。清单里的 `permissions` 目前只是声明与格式校验，Host 不会据此授权或拦截。只安装你信任的插件。
- **能力只有四种。** 清单声明哪种 `*.provider`，Host 才会发起该能力对应的调用：

  | capability（version 均为 1） | Host 的调用 | 对用户的效果 |
  |---|---|---|
  | `session.provider` | `session.choose` → `session.resolve` | 插件卡片上的“连接”按钮；Host 用插件返回的连接参数发起 SSH、Telnet 或串口会话 |
  | `panel.provider` | `panel.describe` → `panel.open` / `panel.action` | “插件”停靠面板里的只读内容窗格；打开或“刷新面板”时重新拉取 |
  | `key.provider` | `key.list` / `key.sign` | SSH 公钥认证；私钥留在插件进程内，目前只支持 `ssh-ed25519`，只返回裸签名 |
  | `proxy.provider` | `proxy.open` / `proxy.close` | Host 的 SSH 连接经插件提供的 SOCKS5 或 HTTP CONNECT 代理出站 |

  例外：`settings.apply` 会发给每个运行中的插件（即使没声明 `settings`，此时参数里是空映射）；`ui.request` 任何运行中的插件都可以用来请求用户输入。
- **插件管理入口。** 打开 **工具 → 插件管理…**（Tools → Plugin Manager…）可管理已安装插件：**安装插件…**（选择本地文件夹，内含 `plugin.json` 和 `entry`）、**重新扫描**、启用/停用、**重试**、**卸载**（需二次确认）、配置设置，以及查看/刷新插件面板。Host 负责校验、安全复制到 `plugins/installed/<id>/`、注册并默认启用；无需重启 yshell。**没有插件市场/在线安装/zip 安装**，同名插件需先卸载再安装。
- **开发工具现状。** 目前只有 `cargo` + Rust SDK（`crates/yshell-plugin-sdk`）+ 示例插件；没有插件专用 CLI，SDK 标注 `publish = false`，没有发布到 crates.io，只能通过本仓库路径依赖。也可以手动把插件放进 `plugins/installed/<id>/`，再在 **工具 → 插件管理…** 点 **重新扫描** 让 Host 发现。

## 目录布局与安装

### 配置目录 `{config_dir}`

默认位置（由 `yshell_config::discover_config_dir` 按平台规则决定）；要覆盖就使用启动参数 `--config-dir <dir>`，产品不读取自定义环境变量来覆盖配置目录：

| 平台 | 默认 `{config_dir}` |
|---|---|
| Windows | `%USERPROFILE%\Documents\gTerm` |
| macOS | `~/Library/Application Support/YShell` |
| Linux | `$XDG_CONFIG_HOME/yshell`，未设置时为 `~/.config/yshell` |

下文路径都相对于 `{config_dir}`：

```text
plugins/
   installed/
     <id>/
       plugin.json        # 清单；目录名必须等于 manifest 的 id
       <entry...>         # manifest.entry 指向的可执行文件及它需要的随包文件
   state.toml             # Host 的启用记录（[plugins.<id>] enabled = ...）
   settings/<id>.toml     # 已保存的插件设置；secret 类型只存密钥引用
   data/<id>/             # 插件专属数据目录（启动参数 --gterm-plugin-data-dir）
 logs/plugins/<id>.log   # 该插件进程的 stderr，追加写入
```

`plugins/installed/` 和 `plugin.json` 的位置由 Host 固定；`state.toml`、`settings/`、`data/`、`logs/plugins/` 由 Host 维护。插件需要读取自己的数据时，应以启动参数给的数据目录为准，不要假设当前目录。

### 安装步骤（图形界面）

1. 构建出插件可执行文件（或编译好的原生程序）。
2. 准备一个本地文件夹，里面放 `plugin.json` 和 `entry` 指向的文件及其依赖。**文件夹本身的名字可以任意**；清单的 `id` 决定安装后的目录名。
3. 打开 **工具 → 插件管理…**，点 **安装插件…**，选择这个文件夹。Host 会校验清单、`id`、`entry` 相对路径与文件是否存在，再把整个文件夹复制到 `{config_dir}/plugins/installed/<id>/`（复制失败不会留下半成品）。
4. 安装成功后插件会写入 `state.toml` 并**默认启用**，Host 立即启动它。卡片会显示状态（`stopped`/`starting`/`running`/`failed`）和错误文字。
5. 如果 `id` 已安装，会提示先卸载再安装；首期不支持覆盖升级。

同一窗口还能：

- **重新扫描**：重新扫描 `plugins/installed/`，发现手动新增的目录、更新清单或移除已不存在的插件。仍在且未变化的插件不会被打断；已启用插件的清单发生变化会重启；已移除插件的进程会被停止并清掉对应卡片。
- **启用/停用开关**：写入 `state.toml` 并启动/停止进程。
- **重试**：插件失败后可手动重启并清零自动重启预算。
- **卸载**：卡片上的“卸载”会先显示确认；确认后停止进程并删除安装目录、`state.toml` 登记、设置、`plugins/data/<id>/` 与日志（此操作不可撤销，请先备份数据）。取消不发请求。
- **展开卡片**：编辑清单声明的设置，点“保存”才会落盘并向运行中的插件下发 `settings.apply`；点“取消”丢弃这次编辑。
- **连接**：`session.provider` 插件从这里发起 `session.choose`，随后 Host 调用 `session.resolve` 并建立会话。不是通过“新建连接/快速连接”的会话列表选择插件。
- **插件面板**：`panel.provider` 的内容显示在名为“插件”的停靠面板，也会列在插件管理窗口里；“刷新面板”会重新调用各运行中插件的 `panel.describe`。

手动安装时仍然可以直接创建 `{config_dir}/plugins/installed/<id>/`（**目录名必须与 `plugin.json` 的 `id` 完全一致**），放好 `plugin.json` 与 `entry` 后在 **工具 → 插件管理…** 点 **重新扫描**。没有在 `state.toml` 中登记过的插件默认是停用状态，需要在卡片上拨动开关启用。修改设置不需要重启插件进程，保存后通过 `settings.apply` 下发。

### `plugin.json` 速查

文件是 UTF-8 JSON，最大 1 MiB。带默认值的字段（`description`、`args`、`permissions`、`settings` 等）可以省略，`manifest_version` 和 `protocol` 省略时默认 1；`id`、`name`、`version`、`entry` 虽可反序列化为空串，但校验会拒绝。

| 字段 | 约束 |
|---|---|
| `manifest_version` | 必须为 `1` |
| `protocol` | 必须为 `1` |
| `id` | 1–64 字节小写 slug：以 ASCII 小写字母或数字开头，其后只能是 `a-z`、`0-9`、`_`、`-`；必须等于安装目录名 |
| `name` | 非空（去掉首尾空白后），≤200 字节 |
| `version` | 1–64 字节，以数字开头，只含 ASCII 字母、数字、`.`、`-`、`+`，不能以 `.` 结尾或包含 `..` |
| `description` | ≤2000 字节，可为空 |
| `entry` | 相对安装目录的文件路径，≤512 字节，不能含控制字符、`..` 段、结尾斜杠，不能是绝对路径或带盘符；`\` 会按 `/` 处理 |
| `args` | 最多 64 个字符串，每个 ≤4096 字节、不含 NUL；这些参数排在 Host 追加的四个 `--gterm-plugin-*` 参数之前 |
| `capabilities` | `{ "id": "...", "version": 1 }` 数组；`id` 只能是四种 `*.provider` 之一，同一 `id` 不能重复 |
| `permissions` | 唯一、非空、≤128 字节、不含空白或控制字符的 token；**目前仅为声明**（见“安全与边界”） |
| `settings` | ≤64 项；每项见下表，`id` 唯一 |

`settings` 每项字段：

| 字段 | 约束 |
|---|---|
| `id` | 1–64 字节；以 ASCII 字母或数字开头，其余只能是字母、数字、`_`、`-`、`.` |
| `label` | 非空（去空白后），≤200 字节 |
| `description` | ≤2000 字节 |
| `kind` | `text`、`secret`、`number`、`toggle`、`choice` 之一 |
| `default` | 可选；长度 ≤8000 字节，且要满足 kind 的值规则（见下） |
| `options` | `kind` 为 `choice` 时必填，1–128 项且 id 不重复；其他 kind 必须为空。每项为 `{ "id", "label", "description" }`，`id` 是安全 id，`label` 非空 ≤200 字节，`description` ≤2000 字节 |

kind 的值规则：`text`/`secret` 只限长度 ≤8000 字节；`number` 是有限 `f64` 的字符串；`toggle` 是字符串 `"true"` 或 `"false"`；`choice` 必须是某个 `options[].id`。设置值保存和下发时都是文本。

一个可用的最小清单（示例见 [`examples/plugin-session-demo/plugin.json`](../../examples/plugin-session-demo/plugin.json)）：

```json
{
  "manifest_version": 1,
  "id": "session-demo",
  "name": "Session Demo",
  "version": "0.1.0",
  "protocol": 1,
  "entry": "gterm-plugin-example-session.exe",
  "capabilities": [
    { "id": "session.provider", "version": 1 },
    { "id": "panel.provider", "version": 1 }
  ],
  "settings": [
    {
      "id": "default_protocol",
      "label": "默认协议",
      "kind": "choice",
      "default": "ssh",
      "options": [
        { "id": "ssh", "label": "SSH", "description": "" },
        { "id": "telnet", "label": "Telnet", "description": "" },
        { "id": "serial", "label": "串口", "description": "" }
      ]
    },
    {
      "id": "default_password",
      "label": "默认密码",
      "kind": "secret"
    }
  ]
}
```

## 从示例插件开始

[`examples/plugin-session-demo`](../../examples/plugin-session-demo/README.md) 同时实现了 `session.provider` 和 `panel.provider`：表单可填 SSH、Telnet 或串口参数；面板展示使用说明；设置可预填默认协议、主机、用户名和密码。示例不内置任何真实服务器凭据。

### 构建

在仓库根目录执行：

```powershell
cargo build --offline -p gterm-plugin-example-session --target-dir target
```

产物是 `target\debug\gterm-plugin-example-session.exe`。本仓库的 Rust 工具链在 `D:\SDK`，完整环境变量（`CARGO_HOME`、`RUSTC`、`RUSTDOC`、`PATH` 等）见 [构建与产物约定](../agents/build-artifacts.md) 的“本机 SDK 工具链”一节。

**Linux / macOS：** 产物没有 `.exe` 后缀。要么把它改名成 `gterm-plugin-example-session.exe` 以匹配现有清单，要么把 `plugin.json` 的 `entry` 改成实际文件名 `gterm-plugin-example-session`，并保留可执行权限。

### 安装并试用

1. 创建一个本地文件夹（名字任意，例如 `session-demo` 构建输出目录），放入构建产物 `gterm-plugin-example-session.exe` 和示例目录的 `plugin.json`。
2. 若用仓库内调试版并想隔离配置，可从仓库根启动 `target\debug\gterm.exe --config-dir <config-dir>`，其中 `<config-dir>` 是隔离的配置目录。
3. 打开 **工具 → 插件管理…**，点 **安装插件…** 选择上一步的文件夹；Host 会把它安装为 `plugins/installed/session-demo/` 并默认启用。等卡片状态变为运行中（`running`）。
4. 如果插件已存在于 `plugins/installed/session-demo/`（手动复制），直接打开 **工具 → 插件管理…** 点 **重新扫描**，再在卡片上启用 `Session Demo`。
5. 点卡片上的 **连接**，在“新建连接”表单里选择协议、填写参数，再点“连接”。SSH 密码留空时会在连接阶段再询问一次；示例只把密码缓存在进程内存里，不写进 `selection`，插件重启后会重新询问。Telnet 和串口使用协议默认项（串口固定 115200 8N1，设备默认预填 `COM3`，可改）。
6. 展开卡片修改默认协议、主机、用户名或密码，点“保存”；再打开“插件”停靠面板可看到“使用说明”面板。

### 从零新建一个插件

1. 建一个独立的 Cargo 可执行项目，依赖本仓库的 SDK：

   ```toml
   [package]
   name = "my-plugin"
   version = "0.1.0"
   edition = "2021"

   [dependencies]
   serde_json = "1"
   yshell-plugin-sdk = { path = "D:/NewSpace/yshell/crates/yshell-plugin-sdk" }
   ```

   `serde_json` 不是 SDK 的必需依赖，只有自己构造 JSON 时才需要。路径请按你的实际检出位置调整。
2. 写 `plugin.json`（见上）和 `src/main.rs`：实现 `PluginHandler` 的相应方法，在 `main` 中调用 `yshell_plugin_sdk::run(MyPlugin)`。最小 `main` 与完整方法签名见 [sdk.md](sdk.md)。
3. `cargo build` 后把清单和可执行文件按上面的“安装步骤”复制到 `plugins/installed/<id>/`。

## 调试日志

- **stderr 是插件的日志出口。** Host 启动插件时把 stderr 追加写入 `{config_dir}/logs/plugins/<id>.log`；每次启动都追加，不做自动轮转，必要时手动清理。用 `eprintln!("session-demo: ...")` 即可（示例在 `settings_apply` 里有一行）。
- **stdout 被丢弃，stdin 为空。** 不要靠 `println!` 输出调试信息，也不要等标准输入；通信只走 loopback TCP，**绝不要在 stderr/stdout 上写协议行**。
- **启动失败与清单错误** 显示在 **工具 → 插件管理…** 的卡片错误文字中（例如目录名与 `id` 不符、`entry` 不存在、`plugin.json` 不合法、握手超时、协议 JSON 错误）。安装失败/扫描失败也会在状态栏提示。
- **运行中报错** 例如插件返回的 `WireError`、Host 调用超时、进程意外退出，会进入卡片错误文字/状态；插件进程内的具体原因要写在 stderr 日志里。
- **连接被 Host 关闭是正常退出路径。** 关闭 yshell、停用或重启插件时，SDK 的 `run` 会返回 `Err(...)`；示例据此打印一行并 `exit(1)`，这不必当作故障。
- **设置下发没有反应** 时先确认插件处于运行中且实现了 `settings_apply`；Host 在插件进入运行中、以及每次保存设置后发送它（超时 15 秒）。保存后 Host 还会把**非密钥**设置的快照写到 `{config_dir}/plugins/data/<id>/settings.json`（best effort）；`secret` 值从不写入该文件，只经 `settings.apply` 明文下发。

## 安全与边界

- **只安装可信插件。** 插件是原生代码，以当前用户权限运行，能读写该用户可访问的文件、发起网络连接、读取环境变量；Host 不做系统级隔离。`permissions` 只是清单里的声明 token，当前没有授予流程，也不参与访问控制；`permission_denied` 只是插件可以选择返回的错误码，不等于存在权限系统。
- **Host 校验数据形状，不校验意图。** Host 会校验清单、`SessionChoice`、`ProvidedConnection`、`UiPrompt` 等结构与取值；插件让 Host 连哪个主机、显示什么内容，由插件决定。`entry` 是插件安装目录内的任意本机可执行文件（Host 只检查相对路径与存在性），因此能写 `plugins/installed/` 的人等于能在该用户权限下执行程序。
- **密钥处理。** `secret` 类型设置由 Host 的密钥存储保管，不落在 `settings/<id>.toml` 的明文里（该文件只存引用）；但运行时 Host 会把明文放进 `settings.apply` 的参数，经 loopback 连接发给插件。插件不要记录它，也不要写进数据目录或日志。示例把 SSH 密码只放在进程内存中，且用不含密码的 `selection` 作为查找键。
- **数据目录是插件的私有持久区，但不是加密区。** `{config_dir}/plugins/data/<id>/` 由 Host 创建并作为 `--gterm-plugin-data-dir` 传入；插件写在这里的内容按普通文件落盘。
- **Host 拥有界面与会话。** 插件通过声明式 `UiPrompt` 请求 Host 显示表单/提示（没有 HTML/CSS/脚本注入），通过返回数据让 Host 去建立会话或代理。插件不能直接调用 GPUI，也不能承诺在没有 Host 的场合独立运行。
- **失败隔离与自动重启。** 插件进程退出、连接断开、JSON 帧非法或握手失败，会把当前运行代数标为 `failed`，在途调用失败。只要插件仍启用，Host 会自动重启，连续失败最多自动重启 3 次，退避 0.5s → 1s → 2s；若失败前已稳定运行至少 60 秒，连续失败预算会清零。预算用完后需点“重试”（手动重试也会清零预算）。禁用插件会终止子进程并取消相关操作和提示。

## 限制与现状

- 协议 v1：只支持本机 loopback TCP 多进程；无动态库、无进程内插件、无事件推送。
- 没有插件市场/在线安装/zip 安装，没有插件专用 CLI；支持 **工具 → 插件管理…** 里从本地文件夹安装、重新扫描、启用/停用、重试、卸载。
- `key.provider` 只支持 `ssh-ed25519` 公钥认证，返回裸 64 字节签名；`proxy.provider` 只支持 `socks5`、`http_connect`；`session.provider` 返回 SSH/Telnet/串口三种连接。
- 验证现状：协议与 SDK 有基于 mock Host（loopback TCP）的单元/集成测试，示例插件可编译；完整的真机 UI 端到端链路尚未实机验收。文档描述的是当前仓库代码的实际行为。

## 常见问题

**装好后在“工具 → 插件管理…”里看不到？**

图形安装时确认所选文件夹里有 `plugin.json` 和 `entry` 指向的文件；手动安装时确认路径是 `{config_dir}/plugins/installed/<id>/plugin.json`、目录名与清单 `id` 一致且是合法 slug（只允许小写字母、数字、`_`、`-`），然后打开 **工具 → 插件管理…** 点 **重新扫描**。目录名不合法时 Host 会直接跳过该目录；清单缺失或不合法时会显示为 `failed` 并带原因。还要确认 yshell 启动时用的 `{config_dir}` 就是你拷贝的那个（默认值见上表，或用 `--config-dir` 指定）。

**卡片显示 failed / 一直起不来？**

先看卡片错误和 `logs/plugins/<id>.log`。常见原因：目录名与 `id` 不同；`entry` 文件名或后缀不对（Windows 上要包含 `.exe`）；清单版本/字段校验失败；连接或握手超时（Host 等待接入最多 15 秒，接入后读取 `hello` 也有 15 秒超时）；握手 token 或 `plugin_id` 不符。修复文件后在 **工具 → 插件管理…** 点 **重新扫描**，再点卡片上的“重试”。等待时留意插件是否在等 stdin 或先做了很慢的初始化。

**为什么保存设置后插件收不到？**

只有清单里声明了的 `settings` 键会下发；非密钥键总是以字符串出现，`secret` 键在未保存过值时**缺席**（不是空字符串）。插件必须正在运行且实现了 `settings.apply`。没有实现该方法的插件返回 `unsupported_method`，Host 会容忍这一种错误；其他错误会显示在卡片上。

**Linux/macOS 上示例启动失败？**

把 `plugin.json` 的 `entry` 改成构建出的实际文件名，或把可执行文件改名为带 `.exe` 的清单值；并确认文件有可执行权限。

**可以用其他语言写插件吗？**

可以。按 [protocol.md](protocol.md) 实现启动参数解析、loopback TCP + NDJSON 握手和消息循环即可；不需要 Rust SDK。

**插件日志最后总有一行 Host closed 的报错？**

Host 正常停止/关闭连接时 SDK 的 `run` 也返回 `Err`，打印后退出是预期行为。只要卡片状态符合预期（停用后为 stopped），不用处理。

**我可以用 `permissions` 要求网络或文件权限吗？**

当前不会生效。`permissions` 只做格式校验；没有沙箱，也没有授权 UI。
