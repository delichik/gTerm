# Session Demo 插件示例

用 `yshell-plugin-sdk` 写的可运行示例：提供 `session.provider`（SSH、Telnet、串口表单）和 `panel.provider`（使用说明面板）。

## 构建

在仓库根目录执行：

```powershell
cargo build --offline -p gterm-plugin-example-session --target-dir target
```

产物是 `target\debug\gterm-plugin-example-session.exe`。macOS / Linux 的产物没有 `.exe` 后缀：把它重命名成带 `.exe` 的名字，或把 `plugin.json` 的 `entry` 改成 `gterm-plugin-example-session`。

## 安装

1. 在 yshell 配置目录下创建 `plugins\installed\session-demo\`（目录名必须等于 manifest 的 `id`）。
2. 把本目录的 `plugin.json` 和构建产物复制进去。
3. 重启 yshell，在插件设置里启用 Session Demo。
4. 在新建连接入口选择 Session Demo，填写表单并点“连接”。

## 行为

- `session.choose` 发送表单；取消表单返回 `cancelled`。
- `selection` 是连接参数的 JSON（不含密码）；`session.resolve` 解析它。SSH 密码只在进程内按 selection 缓存，插件重启后会在连接时再询问一次。
- 设置页的值经 `settings.apply` 下发，用来预填默认协议、主机、用户名和密码。
- “使用说明”面板在打开和 `refresh` 动作时返回同一份说明。

示例不内置真实服务器凭据；主机、用户名和密码都由使用者填写。Telnet 与串口使用协议默认项（串口固定 115200 8N1，设备预填 `COM3`，可在表单里改）。
