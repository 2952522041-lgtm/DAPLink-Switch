# 命令与平台参考

[返回 README](../README.md)

## 帮助与终端输出

`dap --help` 列出可用命令，`dap set --help` 或 `dap help set` 查看某条命令的用法。不指定子命令时，交互终端打开 TUI，重定向输入或输出以及指定 `--json` 时查询状态。

`dap status` 用青色标出 USB 位置，绿色表示当前匹配的 profile，黄色表示未匹配或需要注意的情况。关闭颜色后仍能通过文字和 TUI 里的 `›` 光标辨认当前状态和选择。

| 选项 | 效果 |
| --- | --- |
| `--color auto` | 默认按终端能力着色，管道和重定向默认输出纯文本。设置非空环境变量 `NO_COLOR` 可关闭自动着色 |
| `--color never` | 关闭帮助、状态、TUI 和错误提示的颜色 |
| `--color always` | 强制着色，例如 `dap --demo-multi status --color always` |

`--json` 的结果和错误始终为纯 JSON。`dap config` 输出的路径始终不带颜色。

## 共享同步

默认订阅 [trident-rm/DAPLink-Switch#1](https://github.com/trident-rm/DAPLink-Switch/issues/1)。使用公开 GitHub Issue，无需登录、Git 或 GitHub CLI。维护者应确认能编辑正文的成员都有权发布配置。正文保留一个标记为 `toml` 的围栏代码块，内容使用下节的 `[[profiles]]` 格式。评论和其他说明不会导入。

| 操作 | 效果 |
| --- | --- |
| `dap sync --dry-run` | 联网预览新增、删除和修改，不写入本地文件 |
| `dap sync` 或 TUI 按 S | 联网获取并校验完整清单，直接替换共享缓存，远端移除的条目随之删除 |
| `dap sync --stdin` 或 TUI 按 P | [手动导入](#手动导入)完整共享清单，全程离线 |
| `dap sync --stdin --dry-run` | 从标准输入校验并预览变更，不修改本地文件 |
| `dap sync --rollback` | 离线恢复上一版共享清单，消耗这份回滚备份。设备上的写入请用 `dap undo` 撤销 |

其他命令、启动 TUI 和按 R 均不联网。同步无需连接设备，不会自动写入探针。网络错误、GitHub 限流、PR 编号、缺失或多个 TOML 块、空清单和字段错误都会停止更新。再次同步相同内容时，保留已有回滚版本。

用 `dap config` 查看完整路径、各文件用途、订阅源、更新方式、UTC 更新时间和条目数。首次执行会创建主配置与本地清单的注释模板。Windows 上 `~` 对应 `%USERPROFILE%`，WSL 使用当前发行版内的用户目录。

要订阅另一篇公开 Issue，在 `~/.daplink-switch/config.toml` 中设置仓库和正整数编号，以下为示例。

```toml
[sync]
repo = "example-team/daplink-profiles"
issue = 42
```

更换来源后，首次成功同步前仍使用旧缓存。用 `dap config` 核对订阅源和当前缓存来源。成功换源会清除旧来源的回滚记录。

### 手动导入

**请复制完整清单。** 导入通过校验后会直接替换 `profiles/shared.toml`，不会合并条目，也不会修改 `profiles/local.toml` 或写入探针。导入沿用当前订阅源的备份和回滚规则。下次成功从 GitHub 同步时，远端清单会覆盖手动导入的版本。

1. 在 TUI 按 **P**。按 S 遇到断网、超时或限流时会自动进入同一页，显示失败原因和当前 Issue 的网页链接。
2. 用浏览器打开链接，找到「共享 Profile」下的 TOML 代码块，点击右上角的复制按钮。
3. 回到引导页，用终端的粘贴快捷键或菜单粘贴。支持整段粘贴的终端会自动导入。若显示已接收的字节数，粘贴完毕后按 **F2**。输入中的换行会保留。
4. 成功后用 ↑↓ 查看变更，按 Enter 返回。校验失败可重新粘贴，等待输入时按 Esc 取消。

`dap sync` 遇到网络错误时输出链接和操作说明，返回退出码 2。只有 TUI 接受交互式粘贴。`--stdin` 从管道或重定向文件读到 EOF，连接交互终端时立即报错退出。可以提供 UTF-8 纯 TOML、单个 `toml` 围栏代码块，或包含唯一一个该代码块的 Issue 正文。输入最多 1 MiB，其中 TOML 清单最多 64 KiB、100 项。

在 Linux、WSL 或 macOS 中可以先预览文件，再导入。

```sh
dap sync --stdin --dry-run < profiles.toml
dap sync --stdin < profiles.toml
```

在 PowerShell 中可将剪贴板内容传入程序。第一行确保传给外部命令的中文使用 UTF-8。

```powershell
$OutputEncoding = [System.Text.UTF8Encoding]::new($false)
Get-Clipboard -Raw | dap sync --stdin --dry-run
Get-Clipboard -Raw | dap sync --stdin
```

## 自定义 profile

用 UTF-8 编辑 `~/.daplink-switch/profiles/local.toml`。每个自定义项使用一段 `[[profiles]]`，所有主机共用一份列表。例如下列两项指向同一地址，分别用于保留当前速率和显式设置 `125K`。

```toml
[[profiles]]
id = "bench"
name = "调试台"
description = "沿用主机速率"
address = "0123abcd"
rate = "keep"

[[profiles]]
id = "bench-slow"
name = "调试台低速"
description = "对端设为 125K 时使用"
address = "0123abcd"
rate = "125K"
```

| 字段 | 规则 |
| --- | --- |
| `id` | 用于 `dap set <ID>`。英文字母开头，限 1–32 位英文字母、数字、下划线和短横线。忽略大小写，允许重名 |
| `name` | 显示名，1–40 个字符，可使用中文 |
| `description` | 单行说明，可省略或留空，最多 200 个字符 |
| `address` | 8 位十六进制无线地址，按字符串填写，保留前导零 |
| `rate` | [V208 无线速率](https://oshwhub.com/ylj2000/dap_v208_v305_open)可选 `2M`、`1M`、`500K`、`125K`。`keep` 表示保留设备速率，只改地址 |

本地和共享清单各限 100 项、64 KiB。允许重复记录，保留各文件内的顺序和数量。地址相同且速率匹配或指定 `keep` 的所有项同时标为「当前」。例如设备的实读值为 `0123abcd` 和 `125K` 时，以上两项都匹配。改为 `2M` 后只匹配 `bench`。

`dap set bench` 需在两份清单中唯一命中。可用 `dap set local/bench` 或 `dap set shared/bench` 限定来源。若仍重名，命令列出候选项并停止，请用 TUI 逐行选择。来源和序号由程序生成，无需写入 TOML。

保存后运行 `dap list` 检查。TUI 会自动重读文件，也可以按 R 立即刷新。修改文件、刷新和连接设备均不会自动写入。TOML 解析或校验失败时，暂停应用所有 profile，仍能查询设备和撤销。修复文件后，下一次刷新会恢复列表。

## 设备识别与筛选

`dap status` 和 `dap list` 列出当前设备和全部 profile。每台设备单独显示盘符或挂载点、实读地址、速率和匹配的 profile。多台主机可共用同一 profile，也可以分别应用不同的 profile。

| 参数 | 示例 | 含义 |
| --- | --- | --- |
| `--serial` 或 `-s` | `0000DEAD` | 探针上报的完整 USB 序列号，8–32 位十六进制 |
| `--busid` | `1-2` | 当前系统中的 USB 位置。Linux 和 WSL 2 使用本地 USB 路径，Windows 使用 Hub-Port，macOS 使用 8 位十六进制 locationID |
| `--vid` | `FAED` | 4 位十六进制厂商 ID |
| `--pid` | `4873` | 4 位十六进制产品 ID，支持 `4873` 和 `4874` |

条件可组合，必须同时匹配唯一设备。筛选和写入校验参数可放在子命令前或后，每个参数只能指定一次。指定条件后，匹配零台或多台都报错。未指定时，查询列出所有设备，交互界面可逐台选择，直接切换或撤销要求只有一台。即使只有一台可写，其他匹配项仍计入总数。

USB 位置以 `dap status` 在本机显示的值为准，WSL 内的位置可能与 Windows 上 `usbipd list` 中的 BUSID 不同。设备可具有相同的序列号，用位置进一步区分。四项组合仍重复或位置不可用时，仅允许查看。

```sh
dap status
dap set central --vid FAED --pid 4873 --busid 1-1
dap set tele --busid 1-2
dap undo --busid 1-1
```

## 写入与撤销

工具仅写入具有 Horco CMSIS-DAP V208 标识、FAT 配置盘可写、`[base] mode=master` 的主机。先核对设备和当前配置，备份原始 `CONF.TXT`，再修改 `[base] addr` 和需要更新的 `[advance] rate`。即使地址相同，速率有变化也会写入。无需变更则跳过备份和写入。完成后关闭文件并逐字节回读，核对注释、换行、`esp_down` 等其余内容均未改变。

速率字段缺失或值未知时只允许应用 `keep`。重复的 `rate`、`[advance]` 等歧义会阻止写入。无线对端的速率需自行核对，工具只操作选中的主机。

`dap undo` 仅在**同一次 USB 连接中**可用。固定速率操作要求当前地址和速率均与最近写入结果一致，撤销后恢复原地址与速率。`keep` 操作只核对和恢复地址。原 profile 被删除或修改后，仍可按备份撤销。重新插拔、换口或无法辨认连接时，保留原始备份供手动检查，停用对应的撤销记录。

**切换或撤销成功后，先按平台要求卸载或弹出配置盘，再手动重新插拔电脑端的 DAPLink。** 烧录前核对实际连接的目标板。

## 交互界面

运行 `dap tui`，或在交互式终端直接运行 `dap`。Windows 也可双击 `dap.exe`。推荐使用 80 列 × 24 行或更大的窗口。较矮的窗口会缩小行距，低于 40 列 × 13 行时暂停写入。

- 上方每台主机占一行。`›` 标出选中的主机。用方向键选择配置后，在该主机下方对照「当前」与「目标」的地址和速率。目标为 `keep` 时显示设备原速率和「保持」。
- 下方列出共享与本地 profile。「当前」标出所有实读匹配项，`›` 标出正在浏览的一行。`2 / 12` 表示光标位于 12 项中的第 2 项。长列表随光标滚动。
- 底部显示操作结果和快捷键。彩色模式下，亮青色突出选中行和建议的下一步，绿色标出当前值。关闭颜色后仍可通过文字和光标核对。

| 按键 | 操作 |
| --- | --- |
| Tab | 在主机之间切换，保留各台的预览 |
| ↑ / ↓ 或 k / j | 浏览上一个或下一个 profile。选中主机后可预览地址和速率变化 |
| Home / End | 选择第一个或最后一个 profile |
| Enter | 将明确选过的 profile 应用到选中的主机 |
| U | 撤销选中主机在本次连接中的最近一次写入 |
| S | 在后台同步共享清单，下载时仍可浏览当前列表。演示模式禁用 |
| P | 打开粘贴导入页。演示模式只更新临时清单 |
| R | 立即重新检测设备和配置文件 |
| Q / Esc | 退出 |

界面约每 2 秒在后台检测一次。没有设备、扫描失败或 USB 筛选未唯一命中时，可以继续浏览本地 profile，查看提示并等待重试。显式筛选始终有效。检测到只读盘或非主机时，界面显示原因并阻止写入。

第一次检测到主机时，只有一台就自动选中，多台则按 Tab 选择。离线浏览的选择不会带到新设备。选中设备断开或换插后，要按 Tab 重新选择。即使只剩一台，也不会接替断开设备的选择。

选中主机后，默认显示当前匹配项。未匹配时，根据实读地址和速率选择目标。应用前请核对预览中的原值和目标值。`keep` 保留设备速率。修改或删除正在预览的 profile 会取消对应预览，按方向键重新选择后才能应用。

`dap tui --demo` 模拟一台主机，`dap tui --demo-multi` 模拟两台序列号相同、USB 位置不同的主机。演示只使用临时模拟清单，退出后清除。

## 脚本与 Agent

```sh
dap --demo-multi status --json
dap --demo-multi set central --busid 1-2 --expect 1af12ab4 --expect-rate 500K --json
```

实机调用时先检查 `dap status --json` 的 `State.Warning`，从 `State.Devices` 中选择 `Ready=true` 的主机。建议将返回的四项 USB 信息作为筛选条件传给 `set` 或 `undo`。`--expect` 核对当前地址，`--expect-rate` 核对当前速率，任一不符即停止。

- `State.Profiles` 每项包含 `Id`、`Name`、`Description`、`Address`、`Rate`、`Source` 和 `Index`。`Source` 取 `local` 或 `shared`，替代旧版 `BuiltIn`。`Index` 是从 1 开始的文件内位置，只在本次读取中有效。
- `State.Devices` 每项包含 `Vid`、`Pid`、`Serial`、`BusId`、`Drive`、`Mode`、`ProfileMatches`、`Address`、`Rate`、`Ready`、`Issue`、`UndoAddress`、`UndoRate`。`ProfileMatches` 数组替代旧版 `ProfileId`，每项包含 `Source`、`Id` 和 `Index`，无匹配时为 `[]`。`UndoAddress` 为 `null` 时不可撤销，有地址但 `UndoRate` 为 `null` 时只撤销地址。
- `set` 和 `undo` 的 `Changed` 表示是否实际写入。`Changed=true` 时请提示操作者卸载配置盘、重新插拔并核对目标。`RadioVerified` 始终为 `false`。
- Linux 和 WSL 2 仅在 `State.Devices` 中列出已挂载配置盘，未挂载的设备信息见 `State.Warning`。`mount` 和 `unmount` 的 `Changed` 表示挂载状态是否改变。
- `dap config --json` 返回主配置 `Path`、各目录及用途 `Paths`、`Subscription`、`CacheSource`、`UpdateMethod`、`SyncedAt`、`LocalCount`、`SharedCount`。`Changed` 表示是否创建或迁移了文件。
- `UpdateMethod` 区分 `github` 和 `manual`，`SyncedAt` 保存最近一次成功更新的 UTC 时间。没有更新记录时两者均为 `null`。`dap status --json` 的 `State` 也包含这两项。
- `dap sync --json` 成功时返回 `Source`、`UpdateMethod`、`Changes` 和 `DryRun`。`Changed` 表示共享清单内容或订阅源有变更且已保存，预览时恒为 `false`。遇到网络错误时返回 `IssueUrl` 和 `Hint`。配置、同步和挂载命令的 `State` 为 `null`。

| 退出码 | 含义 |
| --- | --- |
| `0` | 命令完成，无筛选查询的设备列表可能为空 |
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
2. 用 `dap status` 核对主机。TUI 已打开时可以在另一个终端挂载，等待自动检测或按 R 刷新。停止调试、烧录和串口通信后再切换。
3. 看到「已写入并校验」后运行 `dap unmount`，成功后手动重新插拔主机。由桌面环境或其他工具挂载的盘，使用原工具卸载。卸载失败时检查是否有进程正在使用配置盘。

`mount` 和 `unmount` 使用[同一组筛选条件](#设备识别与筛选)，候选范围包含已挂载和未挂载的配置盘。以下用 `1-2` 举例，请替换为本机的实际 Bus ID。

```sh
dap mount --busid 1-2
dap status --busid 1-2
dap set central --busid 1-2
dap unmount --busid 1-2
```

挂载命令要求唯一的整盘或分区。专用挂载点是 `/run/daplink-switch-<UID>-<VID>-<PID>-<序列号>-<Bus ID>`。挂载后重新核对 USB 身份、`README.TXT` 标识和 `CONF.TXT`。校验失败会尝试卸载刚挂载的盘。无法确认挂载点归属时停止，请人工检查。`dap unmount` 仅处理当前用户在专用位置挂载的匹配设备。

**故障排查**

- `lsusb` 有探针，`lsblk` 看不到配置盘时，检查 Linux 内核是否支持 USB 大容量存储，以及设备是否提供配置盘。挂载命令需要 Linux 能识别块设备。
- 普通用户执行挂载和卸载时，程序只通过 `sudo` 调用系统的 [mount](https://man7.org/linux/man-pages/man8/mount.8.html) 和 [umount](https://man7.org/linux/man-pages/man8/umount.8.html)。使用 `--json` 或重定向标准流时，程序使用 [sudo -n](https://man7.org/linux/man-pages/man8/sudo.8.html)，需要密码就立即失败。可先在交互终端运行 `dap mount`，再执行脚本。
- 如果发行版的 util-linux 缺少 `--onlyonce`、`--mkdir` 等选项，可用系统工具手动挂载 FAT 卷，确保当前用户有读写权限。再次运行 `dap status` 核对设备。

## 本地数据

- `~/.daplink-switch/config.toml` 保存订阅设置。升级时，旧版手写清单自动备份到同目录的 `config.toml.bak` 并迁入 `profiles/local.toml`。若目标或备份已存在，程序会保留文件并提示手动迁移。
- `~/.daplink-switch/profiles/local.toml` 保存本地 profile，`shared.toml` 保存共享缓存，`profiles/backups/shared.toml` 仅保留上一个可回滚版本。
- `~/.daplink-switch/backups/<VID>-<PID>-<序列号>-<Bus ID>/` 保存写入前的原始 `CONF.TXT`。文件名包含备份顺序、连接标记和操作前后的配置。

Windows、各 WSL 发行版和其他系统使用各自的用户目录。卸载程序会保留这些文件。
