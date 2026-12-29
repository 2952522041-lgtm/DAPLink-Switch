# 命令与平台参考

[返回 README](../README.md)

## 设备与地址

`dap status` 和 `dap list` 显示设备、当前地址和预设。可写主机需满足以下条件。

- USB VID `FAED`，PID `4873` 或 `4874`，序列号唯一。
- FAT 配置盘可写，`README.TXT` 包含 `Horco CMSIS-DAP V208`。
- `CONF.TXT` 的 `[base]` 段含 `mode=master` 和 8 位十六进制 `addr`。

切换前备份原文件，只写 `addr` 的 8 个字节，关闭文件后回读校验。目标与当前地址相同时跳过写入和重启。`dap undo` 仅在最新备份与当前地址匹配时恢复原地址。

## 交互界面

| 入口 | 操作 |
| --- | --- |
| `dap tui` | ↑↓、`j` / `k` 或数字选中预设，Enter 写入，U 撤销，Tab 换主机，R 刷新，Q / Esc 退出 |
| `dap menu` | 单次选择，留空回车取消 |
| `dap gui` | Windows 原生窗口、macOS 系统列表、Linux Zenity |

TUI 最小尺寸为 40 列 × 13 行。`--demo` 使用临时配置，每次从 Trident 开始。

## 脚本与 Agent

```sh
dap --demo status --json
dap --demo central --serial 0000DEAD --expect 1af12ab4 --json
```

实机调用时，从 `dap status --json` 的 `State.Devices` 中选取 `Ready=true` 的主机。`--serial` 指定完整 `Serial`，`--expect` 校验当前 `Id`。切换和撤销都支持这两个参数，任一不匹配即停止。

`Changed` 表示是否写入，`RestartStatus` 表示 USB 操作结果。工具无法验证无线链路，`RadioVerified` 始终为 `false`。普通 JSON 切换和撤销不触发自动重启授权。

| 退出码 | 含义 |
| --- | --- |
| `0` | 命令完成，查询时设备列表可能为空 |
| `2` | 参数、设备或校验错误，详情见 `Message` |
| `3` | 重启或端口循环结果未确认，地址可能已写入，重试前先核对配置 |

## USB 与平台

| 环境 | 配置 |
| --- | --- |
| Windows | `dap restart on` / `dap restart off` 控制写入后的设备重启，默认关闭 |
| WSL 默认 | 通过 Windows 互操作调用 `%USERPROFILE%\.cargo\bin\dap.exe`。自定义路径用 `export DAP_WINDOWS_EXE=/mnt/d/Tools/dap.exe` |
| WSL 2 原生 | 已用 usbipd 转发并挂载配置盘时，使用 `dap --native status`、`dap --native central` |
| Linux / macOS | 需有配置盘读写权限。macOS 挂载点为 `/Volumes` 下的目录。写入后先卸载或弹出配置盘，再重新上电 |

Windows 管理员终端支持实验性的单端口循环。`dap cycle` 仅操作 USB 端口，`dap central --cycle` 在地址变更后执行一次。USB 重连不能保证断电，仍连接旧目标时需重新插拔。参见[硬件配置说明](https://oshwhub.com/ylj2000/dap_v208_v305_open)。

## 本地数据

`favorites.json` 保存自定义预设，`backups/<序列号>/` 保存配置备份。卸载保留这些数据。

| 平台 | 目录 |
| --- | --- |
| Windows / WSL 默认 | `%LOCALAPPDATA%\DAPLinkSwitch\` |
| Linux / WSL 原生 | `~/.local/state/daplink-switch/` |
| macOS | `~/Library/Application Support/DAPLinkSwitch/` |
