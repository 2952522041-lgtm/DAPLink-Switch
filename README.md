<h1 align="center">
  <img src="docs/icon.png" width="64" height="64" alt=""><br>
  DAPLink Switch
</h1>

<p align="center">
  用 Rust 编写的 Horco CMSIS-DAP V208 无线主机地址切换工具<br>
  <code>Windows</code>　<code>WSL 2</code>　<code>Linux</code>　<code>macOS</code>
</p>

## 安装

> [!NOTE]
> 下面的 ZIP 和 `--tag v2.2.0` 安装的是[已发布版本](https://github.com/trident-rm/DAPLink-Switch/blob/v2.2.0/docs/reference.md#usb-与平台)，该版本在 WSL 中默认调用 Windows 程序。下面的挂载命令需要当前源码。新版统一将预设和备份保存在 `~/.daplink-switch/`，升级时请按需[手动迁移数据](docs/reference.md#本地数据)。

### 方法一

从 [Release](https://github.com/trident-rm/DAPLink-Switch/releases/latest) 下载对应平台的 ZIP，按同页的 `SHA256SUMS.txt` 核对文件后完整解压。Windows 可双击 `DAPLinkSwitch.exe`，终端用 `dap.exe`。Linux、WSL 2 和 macOS 在解压目录运行 `./dap tui`。

### 方法二

也可以用 Cargo 安装。

```sh
cargo install --git https://github.com/trident-rm/DAPLink-Switch.git --tag v2.2.0 --locked --config net.git-fetch-with-cli=true
```

### 方法三

从当前源码安装。克隆本仓库到本地后签出到需要的版本，在仓库根目录运行 `cargo install --path . --locked`。

### 卸载

```sh
cargo uninstall daplink-switch
```

## Linux 和 WSL 2

WSL 2 只需安装 Linux 版。先在 Windows 用 `usbipd` [转发 USB 设备](docs/reference.md#wsl-2-转发-usb-设备)，再在 WSL 中操作。普通 Linux 直接接入设备即可。

1. 运行 `dap status`。若配置盘尚未挂载，运行 `dap mount`，再用 `dap status` 核对序列号。
2. 停止调试、烧录和串口通信，运行 `dap tui` 选择目标。
3. 确认写入成功后，退出界面。用 `dap unmount` 卸载由 `dap` 挂载的盘，其他挂载点用原工具卸载。卸载成功后再手动重新插拔主机。

重新插拔后，在 WSL 中使用前需重新转发。多支探针和挂载权限问题见[配置盘挂载说明](docs/reference.md#linux-和-wsl-2-挂载配置盘)。

## 切换目标

切换前停止调试、烧录和串口通信。用 `dap status` 查看当前地址和序列号。连接多支探针时，用 `--serial <序列号>` 指定主机。

| 目标        | 无线地址   | 切换命令      | 简写    |
| :---------- | :--------- | :------------ | :------ |
| **Trident** | `1af12ab4` | `dap trident` | `dap 1` |
| **Central** | `375f0497` | `dap central` | `dap 2` |
| **Tele**    | `1af12ab7` | `dap tele`    | `dap 3` |

> [!IMPORTANT]
> **切换或撤销后，看到「已写入并校验」再手动重新插拔电脑端的 DAPLink。** Linux、macOS 和 WSL 2 中，先卸载或弹出配置盘。
>
> `dap status` 显示的是配置文件中保存的地址。队内实测，V208 主机重新上电后才连到新目标。地址已更新时无需重复写入，烧录前请核对实际连接的板卡。

切换时会先备份 `CONF.TXT`，只修改 `[base]` 下的 `addr`，保留 `rate`、`esp_down` 等参数。

## 常用命令

| 命令                    | 功能                                       |
| ----------------------- | ------------------------------------------ |
| `dap` 或 `dap tui`      | 打开终端界面                               |
| `dap gui`               | 打开图形界面，Windows 也可双击 `dap.exe`   |
| `dap tui --demo`        | 离线演示，不访问 USB                       |
| `dap list`              | 查看设备与全部预设                         |
| `dap undo`              | 恢复上一次切换前的地址，完成后手动重新插拔 |
| `dap add 备用 0123abcd` | 保存本地预设，地址为 8 位十六进制 ID       |
| `dap set 备用`          | 切换到已保存的预设                         |
| `dap remove 备用`       | 删除本地预设                               |
| `dap status --json`     | 输出设备状态，供脚本或 Agent 读取          |

**终端快捷键**　<kbd>↑</kbd> <kbd>↓</kbd> 选择　<kbd>Enter</kbd> 切换　<kbd>Tab</kbd> 换主机　<kbd>U</kbd> 撤销　<kbd>R</kbd> 刷新　<kbd>Q</kbd> 退出

<details>
<summary>Windows 界面预览</summary>

<p align="center">
  <img src="docs/windows-demo.png" width="360" alt="Windows 离线演示，当前配置为 Trident，可切换到 Central 或 Tele">
</p>

</details>

---

[命令与平台参考](docs/reference.md) · [脚本与 Agent](docs/reference.md#脚本与-agent) · [构建与测试](TEAM.md#构建与审查) · [发布流程](TEAM.md#发布流程)
