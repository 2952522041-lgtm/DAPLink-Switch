# 在团队内用 Git 分发

建议使用一个团队私有仓库，默认分支为 `main`。三组内置地址属于团队配置，准备开源时先确认是否需要替换，并在发布前自行选定许可证。这个独立的 Rust 命令行项目不包含探针固件、第三方硬件设计文件、旧版图形应用或 VS Code 扩展。

## 维护者第一次推送

先在 Git 托管服务上新建空的私有仓库，授予队友读取权限。以下命令适用于已初始化并带有 `v2.1.0` 标签的本地仓库。将 `REPO_URL` 替换为实际克隆地址。推送前请检查提交内容和 Git 作者邮箱。

```sh
git status
git log -1 --format=fuller
git ls-files
git remote -v
git tag --list
git remote add origin REPO_URL
git push -u origin main
git push origin v2.1.0
```

如果收到的是不含历史的 ZIP，请先进入解压目录并执行以下命令，再按上面的步骤关联远端。若使用已有的本地仓库可跳过这一步。

```sh
git init -b main
git add .gitignore .gitattributes Cargo.toml Cargo.lock build.rs src tests README.md TEAM.md
git commit -m "Release DAPLink Switch 2.1.0"
git tag v2.1.0
```

## 队友安装

```sh
cargo install --git REPO_URL --tag v2.1.0 --locked
dap --version
dap --demo central
```

私有仓库请使用自己的 Git 凭据，不要把令牌写入 URL 或提交到配置文件。若 Git 客户端已经能克隆、Cargo 内置 Git 却无法认证，可临时设置 `CARGO_NET_GIT_FETCH_WITH_CLI=true`，让 Cargo 使用本机 Git 客户端。更多用法见 [Cargo 的安装说明](https://doc.rust-lang.org/cargo/commands/cargo-install.html)。

- WSL 用户希望由 Windows 管理探针时，可在 Windows 和 WSL 中各执行一遍上述安装命令，或选择下文的团队包，只在 WSL 安装一次。
- 升级时将标签换成团队已验证的新版本，重新执行安装命令。切勿让旧版和新版同时操作同一支探针。
- 卸载用 `cargo uninstall daplink-switch`，保留本机备份和自定义预设。如果 Windows 和 WSL 分别安装过，需要分别卸载。

终端键盘界面通过 `dap tui` 启动。脚本或 Agent 使用 `dap status --json` 读取状态，按序列号和预期 ID 限制写入。详见 [非交互调用示例](README.md#agent-与脚本)。

## 构建与审查

```sh
cargo fmt --all --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo run --locked -- --demo 2 --json
```

自动化测试只使用临时配置、模拟设备及模拟重启流程。完整验证还需在各系统确认实际枚举、USB 权限、无线目标和重新上电后的状态。端口循环是可选实验功能，请勿把真实设备命令加入 CI。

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
| `src/windows.rs`、`src/windows/cycle.rs`、`src/restart.rs` | Windows 设备识别、单端口循环、PnP 重启与结果核对 |
| `src/linux.rs`、`src/macos.rs`、`src/wsl.rs` | 挂载盘身份、macOS IOKit 和 WSL 互操作 |
| `src/cli.rs`、`src/tui.rs` | 纯命令行、JSON 接口、交互式终端 |
| `src/desktop.rs`、`src/desktop/paint.rs`、`src/picker.rs` | Windows 桌面窗口及系统选择器 |

## 制作 WSL 团队包

在 Windows x64 的干净工作区中检出要发布的标签，确保已通过上述测试。从本次提交生成 Windows 程序并放入归档。下面的命令在 PowerShell 中执行，输出目录必须尚未使用，且本机已安装 Git 和 Windows 自带的 tar。

```powershell
$ErrorActionPreference = 'Stop'
$tag = 'v2.1.0'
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

## 2.1.0 验证记录

- Windows x64 通过 17 项单元测试和 5 项命令行测试。通过模拟探针验证了两个 EXE 的打开、切换、撤销与关闭，另用模拟空设备列表及读取错误验证窗口持续显示。终端已试用方向键、回车、撤销、刷新和退出。
- Linux x64 隔离虚拟机通过 20 项单元测试。另在伪终端验证选择、切换、撤销、正常退出及终端恢复，并用模拟 Windows 程序核对 WSL 的 JSON 调用。Linux ARM64、macOS Apple 芯片与 Intel 已交叉编译。
- 没有在真实 WSL 互操作、Mac 或物理探针上测试本版本。无法确认任何具体电脑的内置 USB 端口能否切断 5V，也无法从主机配置推断无线链路已切换。
