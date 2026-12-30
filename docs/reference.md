# 命令与平台参考

[返回 README](../README.md)

## 设备与地址

`dap status` 和 `dap list` 显示设备、当前地址和预设。可写主机需满足以下条件。

- USB VID `FAED`，PID `4873` 或 `4874`，序列号唯一。
- FAT 配置盘可写，`README.TXT` 包含 `Horco CMSIS-DAP V208`。
- `CONF.TXT` 的 `[base]` 段含 `mode=master` 和 8 位十六进制 `addr`。

切换前备份原文件，只写 `addr` 的 8 个字节，关闭文件后回读校验。目标与当前地址相同时跳过写入。`dap undo` 仅在最新备份与当前地址匹配时恢复原地址。

**切换和撤销写入成功后，都需要手动重新插拔电脑端的 DAPLink。** 烧录前核对实际连接的目标板。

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

`Changed` 表示是否实际写入。`Changed=true` 时请提示操作者手动重新插拔主机，再核对无线目标。工具只校验配置文件，`RadioVerified` 始终为 `false`。

| 退出码 | 含义 |
| --- | --- |
| `0` | 命令完成，查询时设备列表可能为空 |
| `2` | 参数、设备或校验错误，详情见 `Message` |

## USB 与平台

| 环境 | 配置 |
| --- | --- |
| Windows | 写入校验完成后手动重新插拔主机，无需管理员权限 |
| WSL 默认 | Linux 便携包已内置 Windows x64 组件。Cargo 版调用 `%USERPROFILE%\.cargo\bin\dap.exe`。也可用 `export DAP_WINDOWS_EXE=/mnt/d/Tools/dap.exe` 指向同版本的 Windows 命令行程序 |
| WSL 2 原生 | 已用 usbipd 转发并挂载配置盘时，使用 `dap --native status`、`dap --native central` |
| Linux / macOS | 需有配置盘读写权限。macOS 挂载点为 `/Volumes` 下的目录。写入后先卸载或弹出配置盘，再手动重新插拔主机 |

另见[硬件配置说明](https://oshwhub.com/ylj2000/dap_v208_v305_open)。

## 本地数据

`favorites.json` 保存自定义预设，`backups/<序列号>/` 保存配置备份。卸载保留这些数据。

| 平台 | 目录 |
| --- | --- |
| Windows / WSL 默认 | `%LOCALAPPDATA%\DAPLinkSwitch\` |
| Linux / WSL 原生 | `~/.local/state/daplink-switch/` |
| macOS | `~/Library/Application Support/DAPLinkSwitch/` |
