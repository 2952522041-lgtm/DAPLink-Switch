# DAPLink Switch

用一条命令在 Trident、Central 和 Tele 之间切换 Horco CMSIS-DAP V208 无线主机的目标地址。支持命令行、交互式终端（TUI）、桌面界面和面向脚本与 Agent 的 JSON 接口。

**Rust · Windows / WSL / Linux / macOS**　[安装](#安装与试用) · [切换地址](#切换地址) · [WSL](#wsl) · [脚本与 Agent](#脚本与-agent) · [构建与测试](TEAM.md)

> [!IMPORTANT]
> **写入成功只表示配置已保存。** 队内的 V208 主机在重新插拔后才连到新目标。操作前请停止调试、烧录和串口通信。写入后给主机重新上电，确认连到正确的板子再烧录。

## 安装与试用

请先安装 Git、Rust 1.85 或更新版本和系统链接器。确认本机 Git 能访问这个私有仓库后，执行下面三行即可安装并打开离线演示。

```sh
cargo install --git https://github.com/trident-rm/DAPLink-Switch.git --tag v2.1.0 --locked --config net.git-fetch-with-cli=true
dap --version
dap tui --demo
```

在演示中按 <kbd>2</kbd> 选中 Central，按 <kbd>Enter</kbd> 切换，再按 <kbd>U</kbd> 撤销、<kbd>Q</kbd> 退出。`--demo` 只操作临时副本，不访问 USB。每次启动演示都从 Trident 开始。

- 已克隆仓库时，在含 `Cargo.toml` 的目录运行 `cargo install --path . --locked`。
- 使用 WSL 且探针由 Windows 管理时，在 Windows 和 WSL 各安装一次相同版本。详见 [WSL](#wsl)。
- 卸载用 `cargo uninstall daplink-switch`。自定义预设和备份会保留。

## 切换地址

先运行 `dap status`，核对主机序列号、当前地址和模式。只连接了一支可写主机时，从下表任选一条命令。**命令行会直接切换，不再二次确认。**

| 目标 | 写入的 `addr` | 按名称 | 按编号 |
| --- | --- | --- | --- |
| Trident | `1af12ab4` | `dap trident` | `dap 1` |
| Central | `375f0497` | `dap central` | `dap 2` |
| Tele | `1af12ab7` | `dap tele` | `dap 3` |

接了多支探针时，用 `dap tui` 按 <kbd>Tab</kbd> 选主机，或在命令末尾加 `--serial 完整序列号`。目标和当前配置相同时，工具会跳过写入和重启。

用 `dap undo` 恢复这支主机上一次切换前的地址，保留后来修改的其他参数。最新备份必须与当前地址匹配。撤销后也要重新上电。

### 自定义预设

将示例中的 `0123abcd` 换成从机的 8 位十六进制 ID。添加和删除只影响本机预设，`set` 才会写入探针。

| 操作 | 命令 |
| --- | --- |
| 添加预设 | `dap add 备用 0123abcd` |
| 查看预设和设备 | `dap list` |
| 切换到已保存的地址 | `dap set 备用` 或 `dap set 0123abcd` |
| 删除自定义预设 | `dap remove 备用` |

## 交互界面

### 终端

在交互终端运行 `dap` 或 `dap tui`，窗口至少需要 40 列、13 行。只想选一次可用 `dap menu`，留空回车即可取消。

| 按键 | 操作 |
| --- | --- |
| ↑ / ↓、`k` / `j` 或 `1`–`9` | 移动选中项，暂不写入 |
| `Enter` / `U` | 切换到选中地址 / 撤销上次切换 |
| `Tab` / `R` | 切换主机 / 重新检测 |
| `Q` 或 `Esc` | 退出 |

### 桌面

运行 `dap gui`。Windows 也支持双击 `dap.exe` 打开窗口，接入探针后点「重新检测」。macOS 使用系统列表，Linux 桌面需要 Zenity。

<details>
<summary>查看 Windows 界面 · 用 <code>dap gui --demo</code> 试用</summary>

<img src="docs/windows-demo.png" width="390" alt="Windows 离线演示，当前配置为 Trident，可选择 Central 或 Tele，底部有撤销和更多操作">

</details>

## 平台说明

v2.1.0 已在 Windows 和 Linux 上完成模拟测试。实际 WSL 互操作、Mac 真机和物理探针尚待验证。详见[验证记录](TEAM.md#210-验证记录)。

### WSL

默认由 Windows 管理 USB，无需转发。Git 源码不附带 EXE。在 Windows 和 WSL 都安装后，直接在 WSL 运行 `dap tui`。按键由 Linux 端处理，Windows 端负责访问配置盘。

- 默认通过 [WSL 互操作](https://learn.microsoft.com/zh-cn/windows/wsl/filesystems) 查找 `%USERPROFILE%\.cargo\bin\dap.exe` 并检查版本。若安装在其他位置，在 WSL 中设置 `export DAP_WINDOWS_EXE=/mnt/d/Tools/dap.exe`，指向可信的同版本 Windows 命令行程序。
- 如果已用 [usbipd 转发](https://learn.microsoft.com/zh-cn/windows/wsl/connect-usb)到 WSL 2，请先在 Linux 内挂载 FAT 配置盘，再用 `dap --native status` 检查，按需用 `dap --native central` 切换。此时 Windows 无法同时访问该探针。

### Linux 和 macOS

Linux 需要挂载 FAT 配置盘，并允许当前用户读写 `CONF.TXT`。macOS 会检查 `/Volumes` 下的 FAT 卷，首次使用时可能需要允许终端访问可移动宗卷。写入后先卸载或弹出配置卷，再给主机重新上电。WSL 原生模式也遵循这个流程。

### Windows 能免插拔吗？

**默认手动重新上电。** Windows 重新识别 USB 设备时，端口可能一直供电。如果配置已变但仍连接旧目标，请重新插拔主机，无需反复写入地址。想免拔线可使用能独立切断端口 5 V 供电的数据集线器。

<details>
<summary>可选的 Windows 设备重启和单端口循环</summary>

| 命令 | 作用 |
| --- | --- |
| `dap restart on` / `dap restart off` | 开关自动设备重启，默认关闭。开启后普通交互切换在写入并校验成功后请求管理员授权 |
| `dap cycle` | 单独尝试循环当前主机的 USB 端口，保留现有配置 |
| `dap central --cycle` | 切换到 Central 后尝试一次端口循环，本次跳过普通自动重启 |

单端口循环是实验功能。请先关闭占用探针的应用，在配置盘以外的目录打开管理员 PowerShell，用 `dap status` 确认主机。多支探针需加 `--serial`。工具只操作核对过的目标端口，不会重启整台电脑。USB 重连无法证明端口已断电。

参考 [PnPUtil 设备重启](https://learn.microsoft.com/windows-hardware/drivers/devtest/pnputil-command-syntax#restart-device) 和 [USB 端口循环](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/usbioctl/ni-usbioctl-ioctl_usb_hub_cycle_port)。

</details>

## 脚本与 Agent

使用显式子命令和 `--json`，无需模拟按键。下面两条命令可以直接在离线环境中试用。

```sh
dap --demo status --json
dap --demo central --serial 0000DEAD --expect 1af12ab4 --json
```

第二条命令返回的 `Changed` 为 `true`，模拟主机的 `Id` 变为 `375f0497`，`UndoId` 为 `1af12ab4`。`RadioVerified` 始终为 `false`，工具无法验证无线链路。

操作实机时按以下顺序调用。

1. 执行 `dap status --json`。从 `State.Devices` 找到指定主机，确认 `Ready` 为 `true`。没有设备或目标不明确时停止。
2. 去掉演示参数 `--demo`，将 `--serial` 和 `--expect` 的值分别换成该主机完整的 `Serial` 和刚读到的 `Id`。当前地址已变时，工具会拒绝写入。`undo` 也支持这两个参数。
3. 检查退出码、`Ok`、`Changed`、`RestartStatus` 和 `Message`。普通 JSON 切换和撤销不会弹出管理员授权，也不会改变自动重启设置。

| 退出码 | 如何处理 |
| --- | --- |
| `0` | 命令已完成。用 `Changed` 判断是否发生写入，查询时还要检查设备列表 |
| `2` | 参数、设备或校验出错。查看 `Message` 并重新核对配置 |
| `3` | 无法确认重启或端口循环结果。地址可能已经写入，请先检查，避免自动重试 |

## 设备识别与备份

若 `dap status` 没有列出可写主机，请检查以下条件，也可参阅[硬件作者的配置说明](https://oshwhub.com/ylj2000/dap_v208_v305_open)。

- USB VID 为 `FAED`，PID 为 `4873` 或 `4874`，并且序列号唯一。
- 配置盘已挂载且可写，`README.TXT` 中有 Horco CMSIS-DAP V208 标识。
- `CONF.TXT` 的 `[base]` 段中有 `mode=master` 和一个有效的 `addr`。

工具先备份并复核原文件，只改 `CONF.TXT` 中 `[base]` 下 `addr` 的 8 个字节，关闭文件后再逐字节回读比对。`rate`、`esp_down`、注释和换行保持原样。备份或校验失败时停止操作。

| 平台 | 本机数据目录 |
| --- | --- |
| Windows / WSL 默认 | `%LOCALAPPDATA%\DAPLinkSwitch\` |
| Linux / WSL 原生 | `~/.local/state/daplink-switch/` |
| macOS | `~/Library/Application Support/DAPLinkSwitch/` |

预设保存在 `favorites.json`，备份按主机放在 `backups/<序列号>/`。请勿将实际配置和个人备份提交到仓库。

构建 Windows 独立桌面版、制作 WSL 团队包以及各平台的验证范围见 [TEAM.md](TEAM.md)。
