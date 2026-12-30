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
| `dap gui` | Windows 原生窗口、macOS 系统列表、Linux 和 WSL 2 上的 Zenity（需图形环境） |

TUI 最小尺寸为 40 列 × 13 行。`--demo` 使用临时配置，每次从 Trident 开始。

## 脚本与 Agent

```sh
dap --demo status --json
dap --demo central --serial 0000DEAD --expect 1af12ab4 --json
```

实机调用时，从 `dap status --json` 的 `State.Devices` 中选取 `Ready=true` 的主机。`--serial` 指定完整 `Serial`，`--expect` 校验当前 `Id`。切换和撤销都支持这两个参数，任一不匹配即停止。

切换和撤销返回的 `Changed` 表示是否实际写入配置。`Changed=true` 时请提示操作者按平台要求卸载配置盘，手动重新插拔主机，再核对无线目标。工具只校验配置文件，`RadioVerified` 始终为 `false`。

Linux 和 WSL 2 的 `status --json` 只在 `State.Devices` 中列出已挂载的盘。检查 `State.Warning` 可了解未挂载的设备和序列号。`mount` 和 `unmount` 也支持 `--serial` 和 `--json`，其 `Changed` 表示挂载状态是否改变，`State` 为 `null`。再次查询状态请运行 `dap status --json`。

| 退出码 | 含义 |
| --- | --- |
| `0` | 命令完成，查询时设备列表可能为空 |
| `2` | 参数、设备或校验错误，详情见 `Message` |

## USB 与平台

| 环境 | 配置 |
| --- | --- |
| Windows | 写入校验完成后手动重新插拔主机，无需管理员权限 |
| WSL 2 | 安装 Linux 版，先转发 USB，再检查配置盘。设备仍归 Windows 使用时，可在 Windows 中直接运行 `dap.exe` |
| Linux | 接入设备，检查 FAT 配置盘是否已挂载并可读写 |
| macOS | 配置盘需挂载到 `/Volumes` 下并可读写。完成写入后先弹出配置盘，再手动重新插拔主机 |

另见[硬件配置说明](https://oshwhub.com/ylj2000/dap_v208_v305_open)。

### WSL 2 转发 USB 设备

按[微软的 USB 连接指南](https://learn.microsoft.com/zh-cn/windows/wsl/connect-usb)安装 usbipd-win，保持 WSL 2 终端打开。在 Windows PowerShell 中运行 `usbipd list`，按 VID 和 PID 找到探针。以下以 BUSID `4-4` 为例，请替换为实际值。

首次共享时在管理员 PowerShell 执行 `usbipd bind --busid 4-4`。已显示为 Shared 的设备可以跳过这一步。接下来在普通 PowerShell 执行转发。

```powershell
usbipd attach --wsl --busid 4-4
usbipd list
```

在 WSL 中运行 `lsusb` 核对 `faed:4873` 或 `faed:4874`，再用 `lsblk -o NAME,FSTYPE,MOUNTPOINTS` 检查配置盘。USB 转发和文件系统挂载是两个步骤。仅能通过 Windows 盘符访问文件时，Linux 无法核对 USB 身份。

转发期间 Windows 无法同时使用该设备。重新插拔或重启 WSL 后请重新核对 BUSID 并执行 `attach`。若需要将设备交回 Windows，先在 WSL 卸载配置盘，再在 PowerShell 执行 `usbipd detach --busid 4-4`。详见 [usbipd-win 的 WSL 使用说明](https://github.com/dorssel/usbipd-win/wiki/WSL-support)。

### Linux 和 WSL 2 挂载配置盘

以下命令在 Linux 终端执行。使用便携包时将 `dap` 换成 `./dap`。请以普通用户运行，避免将预设和备份写到 root 的用户目录。

1. 用 `dap status` 查看设备。若已挂载，直接使用。若尚未挂载，运行 `dap mount`。查询、TUI 刷新和切换都不会自动挂载或提权。
2. 用 `dap status` 核对主机。TUI 已打开时可以在另一个终端挂载，再按 R 刷新。停止调试、烧录和串口通信后再切换。
3. 看到「已写入并校验」后运行 `dap unmount`，成功后手动重新插拔主机。由桌面环境或其他工具挂载的盘，使用原工具卸载。卸载失败时检查是否有进程正在使用配置盘。

连接多支探针时，请使用完整 USB 序列号。下例中的 `0000DEAD` 需替换为实际序列号。

```sh
dap mount --serial 0000DEAD
dap status --serial 0000DEAD
dap central --serial 0000DEAD
dap unmount --serial 0000DEAD
```

挂载命令根据 USB 身份选择唯一的整盘或分区，拒绝同一序列号对应多个候选盘的情况。专用挂载点是 `/run/daplink-switch-<UID>-<序列号>`。挂载后会重新核对设备、`README.TXT` 标识和 `CONF.TXT`。校验失败会尝试卸载刚挂载的盘。无法确认挂载点归属时停止，请人工检查。`dap unmount` 仅处理当前用户在专用位置挂载的匹配设备。

**故障排查**

- `lsusb` 有探针，`lsblk` 看不到配置盘时，检查 Linux 内核是否支持 USB 大容量存储，以及设备是否提供配置盘。挂载命令需要 Linux 能识别块设备。
- 普通用户执行挂载和卸载时，程序只通过 `sudo` 调用系统的 [mount](https://man7.org/linux/man-pages/man8/mount.8.html) 和 [umount](https://man7.org/linux/man-pages/man8/umount.8.html)。使用 `--json` 或重定向标准流时，程序使用 [sudo -n](https://man7.org/linux/man-pages/man8/sudo.8.html)，需要密码就立即失败。可先在交互终端运行 `dap mount`，再执行脚本。
- 如果发行版的 util-linux 缺少 `--onlyonce`、`--mkdir` 等选项，可用系统工具手动挂载 FAT 卷，确保当前用户有读写权限。再次运行 `dap status` 核对设备。

从旧版升级时，请从命令中删除 `--native` 或 `-n`。新版 WSL 2 和 Linux 共用同一套代码，不再读取 `DAP_WINDOWS_EXE`。

## 本地数据

各平台都使用当前用户的 `~/.daplink-switch/`，Windows 上对应 `%USERPROFILE%\.daplink-switch\`。`favorites.json` 保存自定义预设，`backups/<序列号>/` 保存配置备份。卸载程序会保留这些数据。Windows 与各 WSL 发行版使用各自的用户目录。

从 v2.2.0 升级时，新版不会自动读取或修改下列旧目录。

| 旧版运行环境 | 旧数据目录 |
| --- | --- |
| Windows、使用默认模式的 WSL | `%LOCALAPPDATA%\DAPLinkSwitch\` |
| Linux、直接访问 Linux 配置盘的 WSL | `~/.local/state/daplink-switch/` |
| macOS | `~/Library/Application Support/DAPLinkSwitch/` |

关闭新旧程序后，在同一平台可将旧目录的 `favorites.json` 和 `backups/` 复制到空的 `~/.daplink-switch/`。保留备份文件名和目录结构，跳过锁文件。如果新目录已有数据，请用 `dap add` 补录缺少的预设，避免覆盖已有文件。

从 Windows 切到 WSL 时只复制预设。各平台备份名的时间格式不同，混合备份可能破坏撤销顺序。需要撤销旧操作时，请先在原平台完成撤销。
