# DAPLink Switch 2.1 · Rust

用 `dap central`、`dap tele` 或 `dap trident` 切换 Horco CMSIS-DAP V208 无线主机。适用于 Windows、WSL、Linux 和 macOS。包名为 `daplink-switch`，安装后的命令为 `dap`。

**先停止调试、烧录和串口通信。** 写入只改变配置盘 `CONF.TXT` 中 `[base]` 的 `addr`。本项目的实测反馈是主机重新上电后才连到新目标。默认采用手动重新上电，继续烧录前请核对实际连接的板子。[硬件作者的配置说明](https://oshwhub.com/ylj2000/dap_v208_v305_open)

## 选择入口

| 使用方式 | 入口 |
| --- | --- |
| Windows 双击 | 便携版 `DAPLinkSwitch.exe`，无控制台，未接探针时仍可重新检测 |
| 终端键盘操作 | `dap tui` 或交互终端中的 `dap` |
| 一条命令 | `dap central`、`dap tele`、`dap trident` |
| Agent 或脚本 | `dap status --json`，确认目标后用 `--serial` 和 `--expect` 限定写入 |

## 安装与卸载

使用 Rust 1.85 或更新版本和系统链接器。解压团队包或克隆仓库后，进入包含 `Cargo.toml` 的目录。首次编译通常需要下载锁文件列出的依赖。

```sh
cargo install --path . --locked
dap --version
dap tui --demo
```

`--demo` 仅在本机临时目录使用模拟配置。每次都从 Trident 开始，退出后自动清除演示副本。安装完成后可移走源码目录。团队从 Git 按版本安装的方法见 [TEAM.md](TEAM.md)。

```sh
cargo uninstall daplink-switch
```

卸载会移除 Cargo 安装的命令，保留用户预设和备份。旧版 Python 启动脚本不受影响。若新版本没有出现在终端，请使用 `type -a dap` 或 PowerShell 的 `Get-Command dap -All` 查看生效的命令。可直接调用 `~/.cargo/bin/dap`，Windows 下使用 `$HOME\.cargo\bin\dap.exe`。

## 选择设备与地址

| 目标 | 地址 | 数字快捷方式 | 按名称切换 |
| --- | --- | --- | --- |
| Trident | `1af12ab4` | `dap 1` | `dap trident` |
| Central | `375f0497` | `dap 2` | `dap central` |
| Tele | `1af12ab7` | `dap 3` | `dap tele` |

- `dap tui` 在终端中用 ↑↓ 或 J/K 移动，1–9 只选择预设，Enter 才写入。Tab 切换主机，U 撤销，R 刷新，Q 或 Esc 退出。最小尺寸为 40 列 × 13 行。非交互环境请用显式命令。传统单次菜单仍可用 `dap menu`，直接回车取消。
- `dap gui` 打开图形界面。Windows 版可直接点击地址、重新检测、撤销或从「更多操作」选择其他预设和重启选项。macOS 使用系统列表，Linux 桌面需要 Zenity。此包不更新旧版应用和 VS Code 扩展。
- `dap status` 和 `dap list` 查看主机、预设、当前配置及可撤销地址。连接多支主机时，用菜单选择或在命令末尾添加 `--serial 完整序列号`。
- `dap add 备用 0123abcd` 添加一个本机预设。请把示例地址换成真实的从机 ID。`dap set 备用` 或 `dap set 0123abcd` 执行切换。`dap remove 备用` 只删除自定义预设。
- `dap undo` 仅在最新备份与当前 ID 匹配时恢复上一次地址，保留之后修改的其他参数。
- `dap status --json` 返回机器可读结果。返回码 0 表示所请求的操作完成，2 表示输入、设备或校验错误，3 表示重启或端口循环结果未确认。3 时请先核对配置，写入可能已完成。`RadioVerified` 始终为 false，工具无法直接确认无线链路。

## Agent 与脚本

使用 `dap` 命令或 Windows 便携包的 `dap.exe`。每次调用都显式指定子命令和 `--json`，不要让程序等待键盘输入。下面是可直接执行的离线示例。

```sh
dap --demo status --json
dap --demo central --serial 0000DEAD --expect 1af12ab4 --json
```

操作实际探针时先用 `dap status --json` 检查 `State.Devices`。在已确定目标的情况下，使用该主机的完整 `Serial` 和当前 `Id` 替换示例值，并去掉 `--demo`。要求 `Ready` 为 true。若在两次调用之间 ID 变化，`--expect` 会阻止写入并以 2 退出。撤销也支持同样的两个参数，目标来自 `UndoId`。

成功时 `Ok` 为 true，`Changed` 表示是否实际写入，`RestartStatus` 描述 USB 操作。失败时读取 `Message`，请先检查配置再决定如何处理。JSON 模式的普通切换和撤销不弹出管理员授权，不改变持久开关。显式端口循环要求当前进程已具备权限。仅有 USB 重连或文件回读成功不能证明无线目标已经切换。

## Windows 和 WSL 默认模式

WSL 使用 [Windows 互操作](https://learn.microsoft.com/zh-cn/windows/wsl/filesystems)。探针留给 Windows 管理，无需转发。普通命令不要求以管理员身份运行。

WSL 的 TUI 在 Linux 终端中接收按键，通过非交互 JSON 命令访问 Windows 主机。TUI 不会跨平台转发终端按键，也不请求 UAC 授权。

- **团队安装包**包含同源 x64 Windows 版 `bridge/dap.exe`。Linux 编译时将其嵌入 `dap`。只在 WSL 默认模式调用，运行时使用独立临时目录，结束后删除。不依赖 Python 或旧版 Windows 程序。
- **纯 Git 安装**不含预编译组件。使用默认 USB 模式时，在 Windows 和 WSL 各安装同一版本。WSL 会检查 Windows 用户默认 Cargo 安装路径下的 `dap.exe` 和版本。自定义位置可以设置 `export DAP_WINDOWS_EXE=/mnt/d/Tools/dap.exe`，请仅指向可信的同版本程序。即使使用团队包，也可用 `--no-default-features` 进行纯源码构建。
- **已用 usbipd 转发时**，确认 WSL 2 中已挂载探针的 FAT 配置盘，运行 `dap --native status` 或 `dap --native central`。[转发期间 Windows 无法访问该探针](https://learn.microsoft.com/zh-cn/windows/wsl/connect-usb)。原生模式不负责挂载、卸载、转发或重启。

## 是否能免插拔

1. **可靠做法**是确认写入后给主机重新上电。如果更换硬件，可选支持数据传输、能独立切断该口 5V 供电的 USB 集线器。按键开关可免拔线，若要全自动，应选择支持程序控制端口供电的型号。部分集线器只能断数据，见 [uhubctl 的供电说明](https://github.com/mvp/uhubctl#faq)。
2. **试验单端口循环**时，先关闭占用探针的应用，在管理员 Windows PowerShell 中运行 `dap status` 核对设备。如果地址已经写好，运行 `dap cycle`，不会再写地址。下次可用 `dap central --cycle` 在切换后尝试一次。多支时用 `--serial`。需从配置盘以外的目录运行。若选择当前地址会跳过写入和重启，需要单独测试时用 `dap cycle`。
3. 工具从磁盘追溯 USB 父设备及其直接上级，按完整实例、端口和驱动标识核对，在独占配置盘并刷新缓存后调用 [IOCTL_USB_HUB_CYCLE_PORT](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/usbioctl/ni-usbioctl-ioctl_usb_hub_cycle_port)。端口校验失败时停止。不会重启整组 USB、批量操作、重启电脑或自动重试。设备重连不能证明 5V 已中断。若仍连接旧从机，请手动重新上电。
4. **普通 Windows 设备重启**仍可用 `dap restart on` 开启，`dap restart off` 关闭。它只为本 Rust 工具设置 [PnPUtil 设备重启](https://learn.microsoft.com/windows-hardware/drivers/devtest/pnputil-command-syntax#restart-device)，默认关闭。开关本身不重启。已开启时只在实际写入并回读成功后请求管理员授权。显式 `--cycle` 会取代这次 PnP 重启。

## 原生 Linux 和 macOS

Linux 会根据挂载表和 sysfs 检查 FAT 配置盘对应的 USB 父设备，需要有读写配置文件的权限。macOS 会用 IOKit 检查挂载在 `/Volumes` 下的 FAT 卷及 USB 父设备，首次使用时可能需要授予终端可移动宗卷访问权限。切换成功后先卸载或弹出配置卷，再给主机重新上电。弹出卷本身不能保证断电。

## 数据与备份

只允许匹配 VID `FAED`、PID `4873` 或 `4874`、唯一序列号、Horco V208 标识及 `mode=master` 的探针。保留 `esp_down`、`rate`、注释、编码和换行。保持原文件大小，只在定位后的八个字节写入。备份、写入前复核和关闭后回读任一环节失败均停止，不会自动再写。

| 环境 | 本机数据目录 |
| --- | --- |
| Windows / WSL 默认 | `%LOCALAPPDATA%\DAPLinkSwitch\` |
| Linux / WSL 原生 | `~/.local/state/daplink-switch/` |
| macOS | `~/Library/Application Support/DAPLinkSwitch/` |

预设文件 `favorites.json` 和 `backups/<序列号>/` 沿用各平台旧版格式。Rust 版单独用 `rust-usb-restart.on` 保存普通重启开关，不修改旧版应用的开关。请勿将个人备份、序列号或真实配置提交到仓库。
