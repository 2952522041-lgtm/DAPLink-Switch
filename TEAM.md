# 构建与维护

[trident-rm/DAPLink-Switch](https://github.com/trident-rm/DAPLink-Switch) 使用 Rust 开发。安装、切换目标和脚本调用见 [README](README.md)。

```sh
git clone https://github.com/trident-rm/DAPLink-Switch.git
cd DAPLink-Switch
```

若安装后仍运行旧版，用 PowerShell 的 `Get-Command dap -All` 或其他终端的 `type -a dap` 检查命令来源。

- `main` 用于日常开发。团队安装按版本标签固定，升级时将安装命令中的标签换成已验证的新版本。WSL 默认模式需要同步更新两端。
- 三个内置地址来自团队配置。请勿提交真实设备配置、备份、个人路径或预编译的 `bridge/dap.exe`。
- 仓库只包含 Rust 工具、文档和测试。旧版应用、VS Code 扩展、硬件设计和探针固件单独维护。

## 构建与审查

```sh
cargo fmt --all --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo run --locked -- --demo 2 --json
```

自动化测试只使用临时配置和模拟设备。实机测试需确认设备识别、写入和撤销结果，并在手动重新插拔后核对无线目标。

Windows 上可另行构建无黑框桌面程序。请单独指定输出目录，避免覆盖默认的命令行程序。桌面启动测试只用模拟数据，自动点选 Central、撤销并关闭窗口。

```powershell
cargo build --release --locked --features desktop --target-dir dist/desktop
Copy-Item -LiteralPath dist/desktop/release/dap.exe -Destination dist/DAPLinkSwitch.exe
pwsh -NoProfile -File tests/windows-launch.ps1 -Path dist/DAPLinkSwitch.exe
```

默认 Cargo 构建保留命令行，Windows 资源管理器双击时另行打开图形界面。使用 `--features desktop` 的独立版仅推荐双击使用。WSL 的 `bridge/dap.exe` 必须来自默认构建。

| 模块 | 职责 |
| --- | --- |
| `src/config.rs`、`src/files.rs` | 字节级解析、文件访问、锁和备份 |
| `src/engine.rs`、`src/profiles.rs` | 安全检查、切换、撤销、预设 |
| `src/windows.rs` | Windows 配置盘与 USB 主机识别、写入互斥 |
| `src/linux.rs`、`src/macos.rs`、`src/wsl.rs` | 挂载盘身份、macOS IOKit 和 WSL 互操作 |
| `src/cli.rs`、`src/tui.rs` | 纯命令行、JSON 接口、交互式终端 |
| `src/desktop.rs`、`src/desktop/paint.rs`、`src/picker.rs` | Windows 桌面窗口及系统选择器 |

## 制作 WSL 团队包

在 Windows x64 的干净工作区中检出要发布的标签，确保已通过上述测试。从本次提交生成 Windows 程序并放入归档。下面的命令在 PowerShell 中执行，输出目录必须尚未使用，且本机已安装 Git 和 Windows 自带的 tar。

```powershell
$ErrorActionPreference = 'Stop'
$tag = 'v2.2.0'
if ((git rev-parse HEAD) -ne (git rev-parse $tag)) { throw '请先检出目标轻量标签' }
if (git status --porcelain) { throw '请使用干净工作区' }
$out = Join-Path (Get-Location) "dist/daplink-switch-$tag"
New-Item -ItemType Directory -Path $out | Out-Null
git archive --format=tar --output="$out.tar" $tag
if ($LASTEXITCODE -ne 0) { throw '导出源码失败' }
tar -xf "$out.tar" -C $out
if ($LASTEXITCODE -ne 0) { throw '解包失败' }
cargo build --release --locked --target x86_64-pc-windows-msvc --target-dir dist/build
if ($LASTEXITCODE -ne 0) { throw '构建失败' }
New-Item -ItemType Directory -Path "$out/bridge" | Out-Null
Copy-Item -LiteralPath 'dist/build/x86_64-pc-windows-msvc/release/dap.exe' -Destination "$out/bridge/dap.exe"
tar -a -cf "$out.zip" -C dist "daplink-switch-$tag"
if ($LASTEXITCODE -ne 0) { throw '压缩失败' }
Get-FileHash -Algorithm SHA256 -LiteralPath "$out.zip"
```

将压缩包作为标签对应的发布附件，在团队内提供哈希值。队友完整解压后在源码目录执行 `cargo install --path . --locked`。仅从可信发布包使用内置 Windows 组件。自行审计和重编译时可直接克隆 Git 仓库。

## 2.2.0 验证记录

- Windows x64 通过 14 项单元测试和 5 项命令行测试。两个 EXE 均通过模拟设备的启动、切换、撤销和关闭测试。
- Linux x64 在隔离虚拟机中通过 18 项单元测试和离线命令行测试。WSL 互操作使用模拟辅助程序验证同版本调用和版本不匹配时的拒绝行为。
- Linux ARM64 和 macOS（Apple 芯片与 Intel）已交叉编译。实际 WSL 互操作、Mac 真机和物理探针尚待验证。
