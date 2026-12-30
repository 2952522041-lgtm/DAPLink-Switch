<h1 align="center">
  <img src="docs/icon.png" width="64" height="64" alt=""><br>
  DAPLink Switch
</h1>

<p align="center">
  用 Rust 编写的 Horco CMSIS-DAP V208 无线主机配置切换工具<br>
  <code>Windows</code>　<code>WSL 2</code>　<code>Linux</code>　<code>macOS</code>
</p>

## 安装

> [!NOTE]
> 本文介绍当前源码。v3.0.1 及更早的发行包没有共享同步功能，运行 `dap sync --help` 可检查支持情况。WSL 2 使用 Linux 版，先[转发 USB 设备](docs/reference.md#wsl-2-转发-usb-设备)。各平台共用同一种 [TOML 配置格式](docs/reference.md#自定义-profile)。

### 方法一

从 [Release](https://github.com/trident-rm/DAPLink-Switch/releases/latest) 下载对应平台的 ZIP，按同页的 `SHA256SUMS.txt` 核对文件后完整解压。Windows 可双击 `dap.exe` 进入终端界面，或在 PowerShell 中运行 `.\dap.exe tui`。Linux、WSL 2 和 macOS 在解压目录运行 `./dap tui`。

### 方法二

也可以用 Cargo 按版本安装。以下命令固定到已发布的 v3.0.1。如需试用当前的同步功能，使用方法三。

```sh
cargo install --git https://github.com/trident-rm/DAPLink-Switch.git --tag v3.0.1 --locked --config net.git-fetch-with-cli=true
```

### 方法三

从当前源码安装。克隆本仓库到本地后签出到需要的版本，在仓库根目录运行 `cargo install --path . --locked`。

### 卸载

通过 Cargo 安装的版本可运行 `cargo uninstall daplink-switch` 卸载。便携版直接删除解压目录即可。两种方式都会保留[本地配置和备份](docs/reference.md#本地数据)。

## 首次获取团队配置

运行 `dap sync` 或在 TUI 按 **S**，即可从 [DAPLink 共享配置 #1](https://github.com/trident-rm/DAPLink-Switch/issues/1) 获取清单。无需登录 GitHub 或连接探针。正常使用时没有内置项，升级后原有的手写项会[自动迁移](docs/reference.md#本地数据)，团队清单需要首次同步。

```sh
dap sync --dry-run
dap sync
dap list
```

**连不上 GitHub 或遇到限流时**，TUI 会显示订阅的 Issue 链接。打开链接，点击「共享 Profile」下方 TOML 代码块右上角的复制按钮，回到引导页粘贴即可。未自动导入时按 **F2**。也可在 TUI 主界面按 **P** 直接进入引导页。

命令行可用 `dap sync --stdin < profiles.toml` [离线导入](docs/reference.md#手动导入)。同步和导入都会替换整份共享清单，不写入探针。断网时仍可使用上次保存的清单。用 `dap sync --rollback` 恢复上一版，`dap config` 查看订阅源、更新方式、时间和各文件用途。

## 试用终端界面

在终端运行 `dap` 或 `dap tui`。**没有连接 Horco 时也可以浏览本地 profile。** 界面约每 2 秒检测设备并重读配置，按 R 可立即刷新。只要配置盘已挂载，接入设备后无需重启程序。

想先试一遍切换和撤销，可以运行 `dap tui --demo-multi`。按 Tab 选中第一台模拟主机，再按 ↓ 预览 Central。此时还没有写入。

```text
DAPLink  /  离线演示  ·  自动检测 2s
› 1-1  trident  1af12ab4 2M  SN 0000DEAD
  1-2  未匹配  1af12ab4 500K  SN 0000DEAD
FAED:4873  SN 0000DEAD  Bus 1-1
── Profile · 离线演示 ───────────────────────────────────────
  Trident                1af12ab4 2M   共享 当前  trident
› Central                375f0497 2M   共享       central
  Tele                   1af12ab7 2M   共享       tele
[central]  共享 #2
预览  1af12ab4 2M → 375f0497 2M
模拟设备，不会访问 USB。
↑↓ 预览    Enter 应用    U 撤销
Tab 换主机  P 导入  R 刷新  Q 退出
```

按 Enter 应用，再按 U 撤销。演示只修改临时副本，不访问真实 USB 设备。更多按键见[交互界面](docs/reference.md#交互界面)。

## Linux 和 WSL 2

WSL 2 只需安装 Linux 版。先在 Windows 用 `usbipd` [转发 USB 设备](docs/reference.md#wsl-2-转发-usb-设备)，再在 WSL 中操作。普通 Linux 直接接入设备即可。

1. 运行 `dap status`。若配置盘尚未挂载，运行 `dap mount`，再用 `dap status` 核对 USB 位置和序列号。
2. 停止调试、烧录和串口通信，运行 `dap tui` 选择目标。
3. 确认写入成功后，退出界面。用 `dap unmount` 卸载由 `dap` 挂载的盘，其他挂载点用原工具卸载。卸载成功后再手动重新插拔主机。

重新插拔后，在 WSL 中使用前需重新转发。多支探针和挂载权限问题见[配置盘挂载说明](docs/reference.md#linux-和-wsl-2-挂载配置盘)。

## 应用 profile

一份 profile 指定目标地址和无线速率。先停止调试、烧录和串口通信，运行 `dap status` 查看当前配置和各项来源。只有一台主机且 ID 唯一时，可直接运行 `dap set central`。同名时用 `dap set shared/central` 或 `dap set local/central` 限定来源。同一来源仍有重名时，在 TUI 中逐行选择。

> [!IMPORTANT]
> **即使地址相同，应用固定速率的 profile 也可能改写速率。** 请先核对无线对端的设置。需要保持原速率时，使用 `rate = "keep"` 的自定义项。
>
> 看到「已写入并校验」后，手动重新插拔电脑端的 DAPLink。Linux、macOS 和 WSL 2 先卸载或弹出配置盘。`dap status` 反映配置文件内容，重新上电后仍需核对实际连接的目标板。

### 多台设备分别选择

首次只检测到一台主机时，TUI 自动选中它。多台时按 Tab 选择主机，↑↓ 预览 profile，核对地址和速率后按 Enter，只写入当前主机。再次按 Tab 即可操作另一台，每台独立保留预览。

选中的主机断开后，TUI 会清空选择。即使只剩一台或在原位置重新插入，也要按 Tab 重选主机。预览中的 profile 被编辑或删除时，需要重新用方向键选择。

命令行使用 `dap status` 显示的本机 Bus ID。以下示例分别给两台设备应用不同的 profile，请替换为实际位置。

```sh
dap status
dap set central --busid 1-1
dap set tele --busid 1-2
```

也可以组合 `--serial`、`--busid`、`--vid` 和 `--pid`，条件必须同时匹配唯一设备。详见[设备识别与筛选](docs/reference.md#设备识别与筛选)。

### 自定义 profile

运行 `dap config` 获取文件路径和说明。在 `~/.daplink-switch/profiles/local.toml` 中加入下面的内容，将示例地址和速率替换为目标板的实际设置。

```toml
[[profiles]]
id = "bench"
name = "调试台"
description = "实验室备用板"
address = "0123abcd"
rate = "500K"
```

保存后用 `dap list` 查看，运行 `dap set bench` 应用。配置文件由所有探针共用，编辑文件或插入设备都不会触发写入。字段规则见[自定义 profile](docs/reference.md#自定义-profile)。

## 常用命令

用 `dap --help` 查看全部命令，`dap set --help` 查看切换参数。终端默认用颜色标出当前 profile、提示和错误，可用 `--color never` 关闭。脚本请用 `--json`。

| 命令                   | 功能                                                |
| ---------------------- | --------------------------------------------------- |
| `dap` 或 `dap tui`     | 打开终端界面                                        |
| `dap tui --demo-multi` | 用两台模拟主机离线练习                              |
| `dap list`             | 查看设备与全部 profile                              |
| `dap config`           | 显示目录用途、订阅源和同步信息                      |
| `dap sync`             | 从 GitHub Issue 更新共享清单                         |
| `dap sync --stdin`     | 从管道或文件重定向离线导入共享清单                  |
| `dap sync --dry-run`   | 预览共享清单变更                                     |
| `dap sync --rollback`  | 离线恢复上一版共享清单                               |
| `dap set <ID>`         | 用 profile ID 切换配置                              |
| `dap undo`             | 在重新插拔前撤销该主机最近一次写入                  |
| `dap status --json`    | 输出设备状态，供脚本或 Agent 读取                   |

---

[命令与平台参考](docs/reference.md) · [脚本与 Agent](docs/reference.md#脚本与-agent) · [构建与测试](TEAM.md#构建与审查) · [发布流程](TEAM.md#发布流程)
