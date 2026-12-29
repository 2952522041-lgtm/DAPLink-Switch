# DAPLink Switch

Horco CMSIS-DAP V208 无线主机地址切换工具，支持 Windows、WSL、Linux 和 macOS。

## 安装

```sh
cargo install --git https://github.com/trident-rm/DAPLink-Switch.git --tag v2.1.0 --locked --config net.git-fetch-with-cli=true
```

- WSL 默认通过 Windows 访问 USB，两端需安装相同版本。
- 卸载命令为 `cargo uninstall daplink-switch`。

## 切换目标

`dap status` 查看当前地址和序列号。连接多支探针时，用 `--serial <序列号>` 指定主机。

| 目标 | 地址 | 命令 | 简写 |
| --- | --- | --- | --- |
| Trident | `1af12ab4` | `dap trident` | `dap 1` |
| Central | `375f0497` | `dap central` | `dap 2` |
| Tele | `1af12ab7` | `dap tele` | `dap 3` |

> 切换前停止调试、烧录和串口通信。命令直接写入 `CONF.TXT` 的 `addr`。**写入后需给主机重新上电**，确认无线目标后再烧录。

## 常用命令

| 命令 | 功能 |
| --- | --- |
| `dap` 或 `dap tui` | 终端界面，方向键选择，回车切换，Tab 换主机 |
| `dap gui` | 图形界面，Windows 可双击 `dap.exe` |
| `dap undo` | 撤销上次地址切换 |
| `dap add 备用 0123abcd` | 保存本地预设 |
| `dap set 备用` | 切换到已保存的预设 |
| `dap remove 备用` | 删除本地预设 |
| `dap status --json` | 输出设备状态，供脚本或 Agent 读取 |
| `dap tui --demo` | 离线演示，不访问 USB |

[命令与平台参考](docs/reference.md) · [Windows 截图](docs/windows-demo.png) · [构建与测试](TEAM.md)
