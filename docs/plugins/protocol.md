# 插件协议参考（protocol v1）

本文是语言无关的线协议参考，依据 `crates/yshell-plugin-wire` 与 Host 端 `crates/yshell-app/src/host/plugins` 的当前实现。安装、界面入口与安全边界见 [README.md](README.md)，Rust 用法见 [sdk.md](sdk.md)。

当前只有**多进程**形态：Host 启动一个本机可执行文件作为插件进程，双方通过 **loopback TCP 上的 NDJSON** 通信。不支持动态库（`.dll`/`.so`/`.dylib`）、WASM 或同进程加载。协议只交换数据，不传输 HTML/CSS/脚本；界面是声明式的 `UiPrompt`，由 Host 用原生控件渲染。

## 1. 进程启动与握手

### 1.1 启动参数

Host 按以下顺序组装命令行：先放清单 `args` 里的参数，再追加四个选项：

| 选项 | 含义 |
|---|---|
| `--gterm-plugin-endpoint <host:port>` | Host 为本次启动绑定的 loopback 监听地址，当前固定为 `127.0.0.1:<临时端口>` |
| `--gterm-plugin-token <hex>` | 本次启动的一次性 token；32 个随机字节的小写十六进制（64 个 hex 字符），握手时原样放进 `hello` |
| `--gterm-plugin-dir <dir>` | 插件安装目录（含 `plugin.json`） |
| `--gterm-plugin-data-dir <dir>` | 插件专属数据目录 `{config_dir}/plugins/data/<id>/`，Host 启动前会创建 |

解析约定：`--flag value` 与 `--flag=value` 都可；清单里多出的未知参数应被忽略。Host 还会：

- 把工作目录设为安装目录；
- 把 `entry` 相对安装目录拼成文件路径（清单中的 `\` 按 `/` 处理），该文件不存在就不启动；
- 将 stdin 设为 null、stdout 丢弃，stderr 追加写入 `{config_dir}/logs/plugins/<id>.log`。因此插件不能依赖 stdio 通信或打印调试日志到 stdout，协议帧只走 TCP。

### 1.2 连接与握手顺序

1. Host 监听 loopback 端口并启动插件进程。
2. Host 等待插件接入该端口最多 **15 秒**；接入后读取 `hello` 的读超时也是 15 秒。Rust SDK 自身连接超时为 10 秒、等待 `welcome` 超时为 15 秒。
3. 连接建立后，**插件先发 `hello`**，这是插件发出的第一条消息。
4. Host 检查 `protocol == 1`、`plugin_id` 等于正在启动的插件 id、`token` 等于启动参数里的 token。任何一项不符，Host 发送 `refuse` 并关闭连接。
5. 通过后 Host 发送 `welcome`，之后才进入请求阶段。
6. 插件收到 `welcome` 后同样核对 `protocol` 与 `plugin_id`。握手消息之后任一方再发 `hello`/`welcome` 都是协议错误。

握手成功的最小帧序列（每行一条 JSON）：

```json
{"type":"hello","protocol":1,"plugin_id":"session-demo","token":"0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"}
{"type":"welcome","protocol":1,"plugin_id":"session-demo"}
```

握手失败时 Host 发出的拒绝：

```json
{"type":"refuse","reason":"handshake rejected: invalid plugin id, protocol, or token"}
```

插件或 Host 都可以在握手阶段发送 `refuse`。握手完成后插件再发 `refuse`，Host 会把该次运行标为失败并可能自动重启。

一次完整请求的典型时序（Host 请求 `session.choose`，插件反向发 `ui.request` 问用户）：

```text
Host                                          Plugin
 |--- request id=1 session.choose ------------>|
 |<-- request id=9223372036854775808 ui.request |
 |--- response id=9223372036854775808 ok=true >|   (Host 返回 UiAnswer)
 |<-- response id=1 ok=true (SessionChoice) ---|
 |--- request id=2 session.resolve ----------->|
 |<-- response id=2 ok=true (ProvidedConnection)
```

## 2. NDJSON 帧与消息 envelope

### 2.1 分帧规则

- 连接是 UTF-8 文本的 NDJSON：**每行一个 JSON 对象**，以 `\n` 结束；行尾的 `\r` 会被接受方剥掉。
- 一条 JSON 文本（不含结尾换行）最大 **8 MiB**（`8388608` 字节）。超长、非 JSON 或消息类型不合法都会让 Host 判定该插件连接失败（随后按启用状态自动重启）。
- 每条消息以 `type` 字段区分，取值是 `snake_case`：`hello`、`welcome`、`request`、`response`、`cancel`、`refuse`。不认识的消息类型同样是协议错误。
- 除了合法的帧，不要把任何日志、BOM、空行或调试文本写进这个 TCP 流。

### 2.2 消息类型

**`request` — 任一方向**

```json
{"type":"request","id":1,"method":"session.choose","params":null}
```

| 字段 | 类型 | 说明 |
|---|---|---|
| `id` | JSON 整数（u64） | 请求 id，见 2.3 |
| `method` | 字符串 | 方法名，见第 3 节 |
| `params` | 任意 JSON | 可省略，默认为 `null`；各方法的精确结构见第 3 节 |

**`response` — 任一方回答对方发来的 `request`**

成功：

```json
{"type":"response","id":1,"ok":true,"result":{"protocol":"ssh","title":"alice@example.com","selection":"opaque-token"}}
```

失败：

```json
{"type":"response","id":2,"ok":false,"result":null,"error":{"code":"invalid_params","message":"请填写主机地址"}}
```

| 字段 | 类型 | 说明 |
|---|---|---|
| `id` | u64 | 必须等于所回答请求的 `id` |
| `ok` | 布尔 | `true` 时 `result` 有意义；`false` 时 `error` 有意义，`result` 为 `null` |
| `result` | 任意 JSON | 可省略，默认 `null`；只有 `ok:true` 时被采用 |
| `error` | `WireError`，可省略 | 只有 `ok:false` 时被采用；`{ "code": string, "message": string }` |

**`cancel` — 任一方向**

```json
{"type":"cancel","id":1}
```

表示发送方不再等待 `id` 对应的在途请求。Host 定时器到期、调用被取消或关闭时会向插件发 `cancel`；协议也允许插件向 Host 发 `cancel` 取消一个尚未完成的 Host 请求（Rust SDK 不主动发送这种帧；Host 收到后会结束对应调用）。

**`refuse` — 握手或连接拒绝**

```json
{"type":"refuse","reason":"handshake rejected: invalid plugin id, protocol, or token"}
```

`reason` 是给人看的说明；收到方应停止使用该连接。

### 2.3 请求 id 的约束与实践

- `id` 是无符号 64 位整数（JSON number，不是字符串）。**同一方向内，同时在途的请求 id 必须唯一**；对应 `response`/`cancel` 必须回填该请求的 id。
- Host 发给插件的请求 id 从 `1` 开始递增。Rust SDK 为“插件发给 Host”的 `ui.request` 保留了独立高位段：从 `1 << 63`（`9223372036854775808`）开始递增（常量 `UI_REQUEST_ID_BASE`）。建议所有实现都沿用“每个方向独立分配、插件→Host 使用高位段”的做法，避免两个方向的 id 混淆。
- 用 JavaScript 等只有浮点的 JSON 解析器时要小心：`u64` 可能超过 `2^53`，高位段 id 已超过，需用支持 64 位整数的解析方式。
- 注意区分 `request_id` 字符串：`proxy.open`/`proxy.close` 参数里的 `request_id` 是 Host 生成的**代理关联字符串**，与 envelope 的整数 `id` 无关。
- Rust SDK 的 reader 线程发现 Host 复用了仍在途的请求 id 时，会把它当作连接错误终止。

### 2.4 两个方向的可用方法

| 方向 | 方法 |
|---|---|
| Host → 插件 `request` | `session.choose`、`session.resolve`、`key.list`、`key.sign`、`proxy.open`、`proxy.close`、`panel.describe`、`panel.open`、`panel.action`、`settings.apply` |
| 插件 → Host `request` | 只有 `ui.request`；其他方法 Host 会以 `unsupported_method` 错误响应 |

插件只应对自己清单声明了能力的调用作出有意义的响应；未实现的方法返回 `ok:false` + `unsupported_method` 即可。

## 3. 方法与参数（Host → 插件）

下文的“params 为 `null`”指 JSON 字面量 `null`（Rust SDK 发送 `Value::Null`；字段省略时也解析为 `null`）。除 `settings.apply` 外，方法名都在 `yshell_plugin_wire::protocol` 中定义为常量。

### 3.1 `session.choose`

请求要连接的会话。**params：`null`**。

结果 `SessionChoice`：

```json
{"protocol":"ssh","title":"alice@example.com","selection":"eyJwcm90b2NvbCI6InNzaCJ9"}
```

| 字段 | 约束 |
|---|---|
| `protocol` | 必须是 `ssh`、`telnet` 或 `serial` |
| `title` | 非空（去空白后），用于界面显示 |
| `selection` | 非空、不透明字符串；由插件定义，Host 会把它连同 `protocol` 原样传回 `session.resolve` |

Host 不规定 `selection` 的内部格式。可参考示例：它把不含密码的 `ProvidedConnection` JSON 序列化后作为 `selection`，密码只存在插件进程内存中。Host 随后以 `protocol` 和 `selection` 调用 `session.resolve`。

### 3.2 `session.resolve`

请求把一个已选择的会话解析为真实连接参数。

params：

```json
{"selection":"eyJwcm90b2NvbCI6InNzaCJ9","protocol":"ssh"}
```

结果 `ProvidedConnection`，用 `protocol` 字段做标签（`ssh` / `telnet` / `serial`）。Host 要求返回的 `protocol` 与请求中的 `protocol` 一致，否则报错。

**SSH**

```json
{"protocol":"ssh","host":"example.com","port":2222,"username":"alice","password":"secret"}
```

| 字段 | 默认 | 约束 |
|---|---|---|
| `host` | 必填 | 非空，不能含空白或控制字符 |
| `port` | `22` | 1–65535（`u16` 且非 0） |
| `username` | 必填（缺失时为空串） | 去空白后非空 |
| `password` | `""` | 密码认证用；可为空串 |

**Telnet**

```json
{"protocol":"telnet","host":"router.local","port":23,"local_echo":"auto"}
```

| 字段 | 默认 | 约束 |
|---|---|---|
| `host` | 必填 | 非空，不能含空白或控制字符 |
| `port` | `23` | 1–65535 |
| `local_echo` | `"auto"` | `auto`（跟随协商/远端）、`force_local`、`disabled` |

**串口**

使用与 `yshell_config::SerialProfile` 相同的字段名和取值：

```json
{
  "protocol": "serial",
  "port": "COM3",
  "baud_rate": 115200,
  "data_bits": 8,
  "parity": "none",
  "stop_bits": "one",
  "flow_control": "none",
  "local_echo": false,
  "newline": "cr",
  "dtr": true,
  "rts": true,
  "hex_display": false,
  "hex_send_newline": "cr"
}
```

| 字段 | 默认 | 约束 |
|---|---|---|
| `port` | 必填 | 去空白后非空（如 `COM3`、`/dev/ttyUSB0`） |
| `baud_rate` | `115200` | 整数，大于 0 |
| `data_bits` | `8` | 5、6、7 或 8 |
| `parity` | `"none"` | `none`、`odd`、`even` |
| `stop_bits` | `"one"` | `one`、`two` |
| `flow_control` | `"none"` | `none`、`software`、`hardware` |
| `local_echo` | `false` | 布尔 |
| `newline` | `"cr"` | `cr`、`lf`、`cr_lf` |
| `dtr` | `true` | 布尔 |
| `rts` | `true` | 布尔 |
| `hex_display` | `false` | 布尔 |
| `hex_send_newline` | `"cr"` | `cr`、`lf`、`cr_lf` |

`data_bits == 5` 与 `stop_bits == "two"` 的组合被拒绝。当前 Host 的 SSH 接入用返回的用户名和密码做密码认证。

### 3.3 `key.list`

列出插件提供的签名密钥。**params：`null`**。

结果：`SignerKeyInfo` 数组。

```json
[
  {
    "id": "work",
    "algorithm": "ssh-ed25519",
    "public_key_base64": "AAAAC3NzaC1lZDI1NTE5AAAAI...",
    "label": "Work key"
  }
]
```

| 字段 | 约束 / 含义 |
|---|---|
| `id` | 非空；作为 `key.sign` 的 `key_id`，并用于界面里的插件密钥引用 |
| `algorithm` | 当前只支持 `ssh-ed25519` |
| `public_key_base64` | 标准 base64（Host 解码时接受带或不带 `=` 填充）编码的 **SSH 公钥线格式**：`uint32 len("ssh-ed25519") + "ssh-ed25519" + uint32 len(32) + 32 字节公钥`，即 OpenSSH `.pub` 第二段的内容 |
| `label` | 可选的人类可读标签，空串时界面用 `id` |

Host 至少会检查每项的 `id`、`algorithm` 非空；实际用于 SSH 认证时还要求 `algorithm == "ssh-ed25519"`、公钥 blob 通过格式校验（必须是 `ssh-ed25519` + 32 字节公钥，且无尾随字节）。

### 3.4 `key.sign`

用插件持有的私钥签名 SSH 认证挑战，私钥不应离开插件进程。

params `SignRequest`：

```json
{"key_id":"work","algorithm":"ssh-ed25519","data_base64":"AAAAIGV4YW1wbGUgY2hhbGxlbmdl"}
```

| 字段 | 约束 |
|---|---|
| `key_id` | 非空（去空白后），来自 `key.list` |
| `algorithm` | 只接受 `ssh-ed25519` |
| `data_base64` | 待签名原始字节的标准 base64，必须带正确填充且总长度为 4 的倍数（与 `key.list` 不同，这里不接受无填充形式） |

结果 `SignResponse`：

```json
{"signature_base64":"base64(64字节Ed25519裸签名)"}
```

- `signature_base64` 解码后必须是 **64 字节的裸 Ed25519 签名**，不含 SSH 算法名或长度前缀（SSH 层封装由 Host 完成）。
- 插件应对挑战原始字节签名，而不是对 base64 文本签名。Rust SDK 不附带 base64/ed25519 实现，需插件自备依赖或代码。

### 3.5 `proxy.open`

为一次 SSH 连接申请代理端点。

params `ProxyOpenRequest`：

```json
{"target_host":"example.com","target_port":22,"request_id":"yshell-plugin-proxy-1234-1"}
```

| 字段 | 约束 |
|---|---|
| `target_host` | 非空，不含空白或控制字符 |
| `target_port` | 1–65535 |
| `request_id` | 非空、Host 生成的关联字符串；会在对应的 `proxy.close` 原样回传 |

结果 `ProxyEndpoint`：

```json
{"host":"127.0.0.1","port":1080,"username":"proxy-user","password":"proxy-pass","protocol":"socks5"}
```

| 字段 | 约束 |
|---|---|
| `host` | 非空，不含空白或控制字符；是**从 Host 所在机器可达**的代理主机 |
| `port` | 1–65535 |
| `protocol` | `socks5` 或 `http_connect` |
| `username` / `password` | 可选；没有时省略（或 `null`） |

Host 用返回的端点建立到代理的连接；SOCKS5 模式下目标域名解析也交给代理（`resolve_dns_by_proxy`）。`target_host`/`target_port` 是 Host 想经代理到达的最终目的地。

### 3.6 `proxy.close`

释放此前用同一 `request_id` 打开的代理。

params：

```json
{"request_id":"yshell-plugin-proxy-1234-1"}
```

结果：`null`。`request_id` 不能为空。连接断开、失败或租约释放时 Host 会发送；插件应尽量容忍重复关闭或未知 id。Host 的关闭调用超时较短（5 秒），且发生在后台线程。

### 3.7 `panel.describe`

列出插件提供的 Host 渲染面板。**params：`null`**。

结果：`PanelContribution` 数组。

```json
[
  {"id":"about","title":"使用说明","description":"示例插件的连接步骤。"}
]
```

| 字段 | 含义 |
|---|---|
| `id` | 面板标识，用于 `panel.open`/`panel.action`；空 id 的项会被忽略 |
| `title` | 面板标题；空标题的项会被忽略 |
| `description` | 可选说明；作为面板的初始正文 |

Host 在插件进入运行中时调用一次 `panel.describe`，之后对每个被描述的面板自动调用 `panel.open` 取得内容，并显示在“插件”停靠面板。用户点“刷新面板”会重新触发 `panel.describe` 与后续 `panel.open`。

### 3.8 `panel.open`

取一个面板当前要显示的内容。

params：

```json
{"panel_id":"about"}
```

结果是一个 `UiPrompt`（结构见第 4 节）。`panel_id` 必须非空。Host 校验 `UiPrompt` 后把标题、正文、字段与列表项渲染为**只读文本窗格**（不是弹窗，也不是可填写表单）；插件应把要展示的内容放在 `title`/`body` 里，字段与列表项会被格式化成文本行。

### 3.9 `panel.action`

处理面板上的一个动作并返回更新后的面板内容。

params `PanelActionRequest`：

```json
{"panel_id":"about","action":"refresh","payload":{"source":"user"}}
```

| 字段 | 约束 |
|---|---|
| `panel_id` | 非空，来自 `panel.describe` |
| `action` | 非空，插件自定义的动作名；示例只支持 `refresh` |
| `payload` | 任意 JSON；没有载荷时为 `null`（Host 在载荷文本为空时传 `null`） |

结果：更新后的 `UiPrompt`。未知的 `panel_id` 或 `action` 应返回 `invalid_params`（示例如此）。

### 3.10 `settings.apply`

把 Host 解析出的设置值下发给插件。方法名 **不在** `yshell_plugin_wire` 的协议常量里，由 Rust SDK 在根部定义为 `METHOD_SETTINGS_APPLY = "settings.apply"`，Host 端也使用同一字面量。

params 必须是用 `"settings"` 包裹的字符串映射：

```json
{"settings":{"default_protocol":"ssh","default_host":"example.com","default_password":"secret"}}
```

结果：`null`。

- `settings` 的键来自清单声明的 `settings[].id`。非密钥类型（`text`/`number`/`toggle`/`choice`）总是以字符串出现，可以是空串；`secret` 类型只有在保存过值时才出现，值为**明文字符串**，未保存时该键缺席（不保证空串）。插件应把缺席当作“未配置”。
- Host 在插件进入 `running` 时发送一次（即使插件没有声明设置，此时是 `{"settings":{}}`），用户在设置页保存后再次发送。Host 等待本次调用 15 秒；保存期间卡片显示忙碌。
- 没有实现 `settings.apply` 的插件可以返回 `unsupported_method`；Host 对这一种错误会静默容忍，其他错误显示在卡片上。
- Host 会在保存设置后顺带发送一次 `key.list` 刷新密钥目录（若插件提供 `key.provider`）。
- 兼容提示：SDK 会先校验 `params` 是对象且含 `settings` 字段，再把 `settings` 解析为 `BTreeMap<String, String>`；缺字段、多包一层或值不是字符串都会返回 `invalid_params`。

## 4. `ui.request`（插件 → Host）

插件想向用户要输入或展示提示时，向 Host 发送一个 `request`：

```json
{
  "type": "request",
  "id": 9223372036854775808,
  "method": "ui.request",
  "params": {
    "title": "新建连接",
    "body": "填写 SSH 连接参数。",
    "fields": [
      {"id":"host","label":"主机","kind":"text","placeholder":"example.com"},
      {"id":"username","label":"用户名","kind":"text","placeholder":"alice"},
      {"id":"password","label":"密码","kind":"secret"}
    ],
    "confirm_label": "连接",
    "cancel_label": "取消"
  }
}
```

- `params` 是一个 `UiPrompt`。Host 校验通过后在壳的最上层显示原生提示；**Host 的响应是 `response`，成功时 `result` 是一个 `UiAnswer`**，失败时 `ok:false` + `WireError`（例如 `UiPrompt` 不合法时是 `invalid_params`）。
- Host 收到用户提交后发送：

  ```json
  {"type":"response","id":9223372036854775808,"ok":true,"result":{"action":"confirm","values":{"host":"example.com","username":"alice","password":"secret"}}}
  ```

- 用户点取消或关闭时，Host 发送成功响应但动作是取消：

  ```json
  {"type":"response","id":9223372036854775808,"ok":true,"result":{"action":"cancel","values":{}}}
  ```

  对属于会话操作（`session.choose`、`session.resolve`）的提示，Host 还会向插件发送该 Host 请求的 `cancel`；其他提示只返回 `action:"cancel"`，由插件决定是否结束自己的处理。**插件必须检查 `action`，不能把非 `confirm` 当确认。**
- 提示被 Host 清理时（插件停止/连接断开等）可能改发 `ok:false`（例如 `cancelled`）或直接结束所属操作。
- `id` 使用第 2.3 节建议的高位段；该 id 只属于插件→Host 方向。Rust SDK 只允许在 `RequestContext::ui_request`/`ui_request_with_timeout` 中发送，调用会阻塞到收到 `UiAnswer`、收到取消或超时。

### 4.1 `UiPrompt`

字段（Rust 结构体同名字段都可从 JSON 对应键给出；缺失的数组默认为空）：

| 字段 | 必需 | 约束 |
|---|---|---|
| `title` | 是 | 去空白后非空，≤200 字节 |
| `body` | 否 | ≤16000 字节，可为空 |
| `fields` | 否 | `UiField` 数组，最多 64 项，`id` 不能重复 |
| `items` | 否 | `UiOption` 数组，最多 128 项，`id` 不能重复；选中 id 通过 `UiAnswer.selected` 返回 |
| `confirm_label` | 否 | 若给出则去空白后非空、≤200 字节；空时 Host 用默认文案 |
| `cancel_label` | 否 | 同上 |
| `image_png_base64` | 否 | 标准带填充 base64 的 PNG；解码后 ≤4 MiB（4,194,304 字节），base64 长度必须是 4 的倍数且以 PNG 签名的编码前缀 `iVBORw0KGgo` 开头 |
| `link` | 否 | 仅 `http://` 或 `https://`，≤2048 字节，不含空白/控制字符，必须带主机名 |
| `busy` | 否 | 布尔，默认 `false`；为 `true` 时显示忙碌状态并禁止输入 |

所有长度上限单位都是 **UTF-8 字节数**，不是字符数（中文每字通常 3 字节）。

`UiField`：

```json
{
  "id": "password",
  "label": "密码",
  "description": "留空则在连接时再询问。",
  "kind": "secret",
  "value": "prefill",
  "placeholder": "SSH 密码",
  "options": [],
  "error": ""
}
```

| 字段 | 约束 |
|---|---|
| `id` | 安全 id：1–64 字节，以 ASCII 字母或数字开头，其余只能是 ASCII 字母、数字、`_`、`-`、`.` |
| `label` | 去空白后非空，≤200 字节 |
| `description` | ≤2000 字节 |
| `kind` | `text`、`secret`、`number`、`toggle`、`choice` 之一 |
| `value` | 可选初始值，≤8000 字节，且必须满足 kind 的值规则 |
| `placeholder` | 可选，≤8000 字节 |
| `options` | `kind == "choice"` 时**必须非空**且最多 128 项、id 不重复；其他 kind 必须为空数组/省略 |
| `error` | 可选的内联校验提示，≤200 字节 |

kind 的值规则：`text`/`secret` 只限长度 ≤8000 字节；`toggle` 值只能是字符串 `"true"` 或 `"false"`；`number` 必须是可解析的有限 `f64`（如 `"1.5"`，`NaN`/`Infinity` 不接受）；`choice` 必须是该字段某个 `options[].id`。`secret` 只是渲染成遮蔽输入，值仍然以明文在 loopback 上传输与返回。

`UiOption`（用于字段选项、`items` 以及清单设置选项）：

```json
{"id":"ssh","label":"SSH","description":""}
```

- `id`：安全 id；
- `label`：去空白后非空，≤200 字节；
- `description`：≤2000 字节。

### 4.2 `UiAnswer`

```json
{"action":"confirm","values":{"host":"example.com","username":"alice","password":"secret"},"selected":"ssh"}
```

| 字段 | 约束 |
|---|---|
| `action` | `confirm`、`cancel`、`secondary` 之一。当前 GPUI 提示实际只提交 `confirm` 或 `cancel`；`secondary` 可通过取值校验，界面目前没有提交它的按钮 |
| `values` | object，键是字段 id（安全 id），值是字符串；最多 64 项，值 ≤8000 字节 |
| `selected` | 可选，被选中的 `items[].id`；若给出必须是安全 id，≤64 字节；省略或 `null` 表示没有选中项 |

`action` 不是 `confirm` 时不要按确认处理。返回的 `values` 只应包含提示里声明的字段键；验证器不会拒绝额外键，但 Host 自己的 UI 只会发送已声明字段。

## 5. 错误、能力、取消与超时

### 5.1 `WireError` 与错误码

`error` 对象固定两个字符串字段：`code`（稳定的机器可读码）和 `message`（给人看的说明）。标准码：

| `code` | 含义 |
|---|---|
| `invalid_request` | 请求本身格式不对 |
| `invalid_params` | `params` 不符合方法契约 |
| `unsupported_method` | 插件/Host 没有实现该方法 |
| `permission_denied` | 插件侧表示缺少能力或权限（或凭据） |
| `cancelled` | 操作被取消 |
| `internal` | 插件侧未预期失败 |
| `timeout` | **SDK 扩展**：`ui_request_with_timeout` 等待超时；线协议没有专门的超时码，Host 把未知码当普通插件错误并显示 `message` |

插件也可以返回自定义 `code`。Rust SDK 会把处理函数返回的错误（第 3 节各方法）自动编码为 `response` 的 `ok:false` 与 `WireError`；见 [sdk.md](sdk.md) 的映射表。Host 侧的调用失败可能表现为 `PluginCallError` 的 `Unavailable`/`Disconnected`/`Timeout`/`Cancelled`/`Invalid`/`Protocol`/`Plugin{code,message}`，最终以状态文字或卡片错误呈现。

### 5.2 能力与权限

- **能力是调用门槛，不是安全边界。** Host 只对声明了对应能力的插件发起能力调用：`session.provider` → `session.choose`/`session.resolve`；`key.provider` → `key.list`/`key.sign`；`proxy.provider` → `proxy.open`/`proxy.close`；`panel.provider` → `panel.describe`/`panel.open`/`panel.action`。`settings.apply` 与 `ui.request` 不受能力限制（前者发给所有运行中插件，后者任何运行中插件都可发）。
- **`permissions` 目前不生效。** 清单里它只校验为唯一、非空、无空白/控制字符、≤128 字节的 token。Host 没有授予界面，也不据此拦截文件/网络访问；没有任何沙箱。`permission_denied` 只是插件可用的语义化错误码。
- **插件执行环境是完整用户权限。** 见 [README.md](README.md) 的“安全与边界”。

### 5.3 超时与取消（Host 侧当前实现值）

Host 用后台线程发请求，主循环轮询截止时间。当前各调用的等待上限（实现值，随版本可能调整；插件不应依赖这个表，而应响应 `cancel`）：

| 调用 | Host 等待上限 |
|---|---|
| `session.choose` | 无 Host 截止时间（等待响应或 `cancel`） |
| `session.resolve` | 无 Host 截止时间（等待响应或 `cancel`） |
| `panel.describe` | 10 秒 |
| `panel.open` | 30 秒 |
| `panel.action` | 30 秒 |
| `settings.apply` | 15 秒 |
| `key.list` | 10 秒（运行中刷新目录）；连接时校验为 15 秒 |
| `key.sign` | 30 秒 |
| `proxy.open` | 20 秒 |
| `proxy.close` | 5 秒 |

到期时 Host 会让等待方以超时失败，并向插件发送 `cancel {id}`；此后才到的 `response` 被忽略。别的取消路径（用户取消、停用插件、Host 关闭）也会发 `cancel`。`cancel` 只是通知，**不是协议级强制中断**：插件应尽快停止工作并返回响应；取消后返回的错误建议用 `cancelled`。

插件等待用户输入（`ui.request`）时没有 Host 默认截止时间；Rust SDK 可用 `ui_request_with_timeout` 设本地超时，超时只让插件停止等待并返回 `timeout` 错误，之后 Host 才到的 `response` 被丢弃。取消到达时 SDK 的等待立即返回 `cancelled`，并阻止同一 Host 请求发起新的 `ui_request`。

### 5.4 连接级失败

以下情况 Host 会判当前插件连接失败（`failed`，在途调用失败，随后按自动重启策略处理）：握手失败/超时、`refuse`、非法 JSON、超长帧、意外消息、插件在请求完成前关闭连接或退出进程。Rust SDK 在连接关闭、非法帧、协议不匹配时把错误返回给 `run`/`run_with_args` 的调用者。每个进程只对应一条连接；重新拉起会使用新的端口与 token，插件不得复用旧连接或缓存 token。
