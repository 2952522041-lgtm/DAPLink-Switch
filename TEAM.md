# 构建与维护

[trident-rm/DAPLink-Switch](https://github.com/trident-rm/DAPLink-Switch) 使用 Rust 开发。安装、切换目标和脚本调用见 [README](README.md)。

```sh
git clone https://github.com/trident-rm/DAPLink-Switch.git
cd DAPLink-Switch
```

若安装后仍运行旧版，用 PowerShell 的 `Get-Command dap -All` 或其他终端的 `type -a dap` 检查命令来源。

- `main` 用于日常开发。团队安装按版本标签固定。WSL 2 使用 Linux 版，用 `dap config` 定位[自定义 profile](docs/reference.md#自定义-profile)。
- 三个内置 profile 由团队维护，速率统一为 `2M`。请勿提交真实设备配置、备份、个人路径或预编译程序。
- 仓库只包含 Rust 工具、文档和测试。旧版应用、VS Code 扩展、硬件设计和探针固件单独维护。

## 构建与审查

推送到 `main` 或向 `main` 提交 PR 时，[ci.yml](.github/workflows/ci.yml) 在 Linux、Windows 和 macOS 上使用稳定版 Rust 运行 Clippy、测试和离线演示。Linux 还检查格式、最低支持版本 Rust 1.85 和发布脚本。Windows 另行验证桌面版。

```sh
cargo fmt --all --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo run --release --locked -- --demo set central --json
cargo run --release --locked -- --demo-multi set trident --busid 1-2 --expect-rate 500K --json
```

在 Linux 上复现其余检查时，使用 rustup 和 uv。发布脚本使用 Python 3.11 及以上版本的标准库，并调用 Git 和 Cargo。

```sh
rustup toolchain install 1.85.0 --profile minimal
cargo +1.85.0 test --locked
uv run --no-project python -B -m unittest discover -s tests
```

自动化测试只使用临时配置和模拟设备。实机测试需确认设备识别、写入和撤销结果，并在手动重新插拔后核对无线目标。WSL 2 中需另行验证 USB 转发和配置盘挂载。

Linux 挂载测试使用临时的 sysfs、挂载表和模拟命令，不会调用 `sudo`。按[配置盘挂载说明](docs/reference.md#linux-和-wsl-2-挂载配置盘)做实机验收时，检查以下场景。

- 未挂载时，`dap status --json` 只给出提示，TUI 可在另一个终端运行 `dap mount` 后按 R 刷新。
- 多支探针用 `--busid`、`--serial` 等条件唯一选择挂载对象。重复挂载应复用现有盘。由其他工具挂载的盘不可由 `dap unmount` 卸载。
- 用 `dap tui --demo-multi` 核对两支同号模拟探针的选择、切换和撤销互不影响。实机验收时，先确认总线位置，分别测试地址变化、速率变化以及 `keep`。核对 `2M` 与 `125K` 互切后的文件长度、其他字段和注释。
- 在同一次 USB 连接中验证 `undo`。重新插拔后检查旧记录不能撤销。WSL 2 需再次转发和挂载后检查。确认配置和各台设备的备份位于当前用户的 `~/.daplink-switch/`。

Windows 上可另行构建无黑框桌面程序。请单独指定输出目录，避免覆盖默认的命令行程序。桌面启动测试只用模拟数据，自动点选 Central、撤销并关闭窗口。

```powershell
cargo build --release --locked --features desktop --target-dir dist/desktop
Copy-Item -LiteralPath dist/desktop/release/dap.exe -Destination dist/DAPLinkSwitch.exe
pwsh -NoProfile -File tests/windows-launch.ps1 -Path dist/DAPLinkSwitch.exe
```

默认 Cargo 构建保留命令行，Windows 资源管理器双击时另行打开图形界面。使用 `--features desktop` 的独立版仅推荐双击使用。

| 模块 | 职责 |
| --- | --- |
| `src/config.rs`、`src/files.rs` | 字节级解析、文件访问、锁和备份 |
| `src/engine.rs`、`src/profiles.rs` | TOML 校验、profile 匹配、应用和撤销 |
| `src/usb.rs` | USB 身份、设备筛选和备份目录命名 |
| `src/windows.rs` | Windows 配置盘与 USB 主机识别、写入互斥 |
| `src/linux.rs`、`src/linux/mount.rs` | Linux 与 WSL 2 的 USB 身份识别、配置盘挂载和卸载 |
| `src/macos.rs` | macOS 挂载盘识别和 IOKit |
| `src/cli/args.rs`、`src/cli.rs`、`src/tui.rs` | clap 参数解析、命令行与 JSON 输出、交互式终端 |
| `src/desktop.rs`、`src/desktop/paint.rs`、`src/picker.rs` | Windows 桌面窗口及系统选择器 |

## 发布流程

**维护者在本地更新版本并推送一个 `vX.Y.Z` 标签，GitHub Actions 自动发布正式版。** 标签可以指向任意分支的提交。请先确认该提交包含两个工作流、发布脚本和要交付的代码。

### 在本地准备并推送标签

以 `3.0.0` 为例，实际操作时替换为要发布的新版本。

1. 将 `Cargo.toml` 中的 `[package].version` 改为 `3.0.0`，运行 `cargo check` 同步 `Cargo.lock`。检查锁文件差异，避免带入无关的依赖升级。
2. 将 [README](README.md) 的 Cargo 安装示例同步到 `--tag v3.0.0`，按需更新升级说明。ZIP 下载链接始终指向最新正式版。完成[本地检查](#构建与审查)并核对改动。
3. 用下列命令预检标签、提交版本变更并对该提交打标签。确认 `git status --short` 输出为空后再推送。

```sh
uv run --no-project scripts/release.py check v3.0.0
git add Cargo.toml Cargo.lock README.md
git commit -m "release: prepare v3.0.0"
git status --short
git tag v3.0.0 HEAD
git push origin refs/tags/v3.0.0
```

### 自动检查与发布

1. [release.yml](.github/workflows/release.yml) 监听 `v*` 标签推送。[发布脚本](scripts/release.py) 检查标签为 `vX.Y.Z`，去掉 `v` 后必须与该提交的 `Cargo.toml` 版本完全一致。格式错误、预发布后缀、构建元数据和版本不符都会使检查失败。
2. 对标签提交复用完整 CI。Windows 任务上传通过离线测试的两个程序。Linux 在两个架构上分别构建并测试静态程序。macOS 合并两个架构的程序，完成临时签名并校验。
3. 打包时检查各平台程序齐全且非空。每个 ZIP 都包含使用说明、平台参考、第三方声明和记录标签及提交号的 `VERSION.txt`。
4. 仅 `publish` 任务获得 `contents: write`。它复核 SHA-256 和远端标签指向，确认没有同名 Release 或草稿后，用仓库自带的 `GITHUB_TOKEN` 创建正式版并自动生成发布说明。

| 发布附件 | 内容 |
| --- | --- |
| `daplink-switch-windows-x64.zip` | 命令行 `dap.exe` 和桌面版 `DAPLinkSwitch.exe`，均未签名 |
| `daplink-switch-linux-x64.zip` | Linux / WSL 2 x86_64 静态程序 |
| `daplink-switch-linux-arm64.zip` | Linux / WSL 2 ARM64 静态程序 |
| `daplink-switch-macos-universal.zip` | Intel 和 Apple 芯片通用版，未经 Apple 公证 |
| `SHA256SUMS.txt` | 以上四个 ZIP 的 SHA-256 |

### 验收与失败处理

- 在 [Actions](https://github.com/trident-rm/DAPLink-Switch/actions/workflows/release.yml) 查看本次运行。发布后核对 [Releases](https://github.com/trident-rm/DAPLink-Switch/releases) 中的标签、五个附件和包内 `VERSION.txt`。下载全部附件到同一目录，Linux 运行 `sha256sum -c SHA256SUMS.txt`，macOS 运行 `shasum -a 256 -c SHA256SUMS.txt`。Windows 可用 `Get-FileHash -Algorithm SHA256 *.zip` 逐项比对。
- 解压对应平台的包，用 `./dap --version` 和 `./dap --demo set central --json` 核对版本和离线切换。Windows 将 `./dap` 换成 `.\dap.exe`。
- 网络或运行器临时故障时，确认标签未移动、没有同名 Release 或草稿，再从 Actions 重跑失败的任务。上传中断若留下草稿，先人工核对并处理草稿。
- 标签写错时推送与版本匹配的新标签。若需修改代码或已经发布，修复后递增版本并推送新标签。保留已发布的标签和附件，工作流不会覆盖它们。

## 2.2.0 验证记录

- Windows x64 通过 14 项单元测试和 5 项命令行测试。两个 EXE 均通过模拟设备的启动、切换、撤销和关闭测试。
- Linux x64 在隔离虚拟机中通过 18 项单元测试和离线命令行测试。WSL 互操作使用模拟辅助程序验证同版本调用和版本不匹配时的拒绝行为。
- Linux ARM64 和 macOS（Apple 芯片与 Intel）已交叉编译。实际 WSL 互操作、Mac 真机和物理探针尚待验证。
