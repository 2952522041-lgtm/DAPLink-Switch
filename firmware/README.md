# 方案 B · Windows 主机无线热切换

适用于这里三份特定 Horco 固件。还没有实机验证。先在可恢复的备用烧录器上试，保留原厂固件、配置文件及可用的外部下载工具。此包不自动刷机。目标板和无线从机无需升级。

## 使用

1. 先退出调试器、下载程序和串口工具，备份电脑端探针的 `CONF.TXT`。按板上芯片确认版本，不能只看产品名。不要把这些文件烧到目标 MCU。
2. 按[硬件作者的固件下载说明](https://oshwhub.com/ylj2000/dap_v208_v305_open)升级主机。FS 和 Mini FS 只使用 `V208_IAP_APP.bin`，按原板方式用 WCHISPTool 下载。HS 用 WCH-Link 和 WCH-LinkUtility，给 CH32V208 下载 `V208_IAP_APP.bin`，给 CH32V305 下载同一目录的 `V305_APP.bin`。整片镜像从对应芯片的 Flash 起始位置下载。只更新 HS 的一颗芯片无法完成握手。
3. `V208_APP.bin` 是去掉 8192 字节 IAP 的应用镜像，不能作为整片镜像下载。不要把升级文件留在探针配置盘上。首次升级后重新接入，确认配置及其他设备使用正常。
4. 在当前目录双击 `dap.exe`，选择目标后按 Enter。也可运行 `.\dap.exe status` 后执行 `.\dap.exe set <ID> --busid <位置>`。使用原有的用户配置和备份。Windows 需有探针自带的 WinUSB 接口并可独占调试通信。
5. 写入回读一致后，若主机当前运行配置与写入前文件匹配，模式保持 master、速率不变且只换地址，程序会请求热切换，等待对应的事务回执。热切换不主动断开 USB，仍可在本次连接内撤销。模式或速率变化、运行配置与旧文件不一致时会自动使用方案 A 的软件重启。若射频重配置返回失败，固件也会请求重启。重启后复核设备身份、配置盘和运行参数，旧连接的撤销失效。文件已匹配时不重复发送。
6. 原厂版本、版本不匹配、调试器占用或通信失败时，按界面提示手动重新插拔。若没有确认新目标，请勿烧录。JSON 的 `Changed` 只表示文件已写入，`ReplugRequired` 表示还需手动操作，`RadioVerified` 始终为 false。先只读核对目标板唯一 ID，再使用下载功能。

如需恢复，使用原厂同名整片固件重新下载，恢复备份的配置。HS 两颗芯片都要恢复。

## 构建和验证

在本仓库根目录执行。需要支持 RISC-V 的 Clang、LLD 或 Rust 自带的 rust-lld、uv 和 Windows Rust 工具链。

```powershell
uv run --no-project --python 3.12 --with pyelftools python -B firmware/build.py
uv run --no-project --python 3.12 --with unicorn==2.1.4 python -B firmware/check.py data/B
cargo test --locked
cargo build --release --locked
Copy-Item target/release/dap.exe data/B/
Copy-Item firmware/README.md data/B/
```

输入默认是 `refrence/固件`，可以用 `--input` 指定。产物在 `data/B`，两个目录均不提交。构建检查三份完整 SHA-256、被替换的每处指令、镜像上界与 IAP 一致性。版本仅对应这些输入。测试运行生成的 RV32 二进制，模拟 USB 请求分发、DMA 队列交接、计时器、射频寄存器和 PFIC 复位寄存器。未模拟物理 USB、SPI 布线、真实复位、电源与空中通信。

## 工作机制

Windows 按配置盘父设备和位置打开 MI_00，校验 bcdDevice 为 0x4102。管理使用 WinUSB 端点零的厂商请求，读状态为 0xC1，提交为 0x41。请求号 0xD7，wValue 0x5344，wIndex 0。16 字节消息包含四字节标识、版本、操作、模式、速率、32 位小端地址和事务号。普通 CMSIS-DAP 数据不承担管理功能。

热切换时 V208 停止当前射频操作，清理旧队列，重新应用原厂 RF 参数，核对两处地址副本，重建跳频表并重启接收。HS 由 V305 核对 V208 回执后更新自身缓存。主机最多等待约 3 秒确认热切换。回执只表示主机配置已生效，无法确认实际连接了哪块目标板。

主循环处理请求，USB 中断不直接复位。FS 主机延迟约 120 ms 发起 PFIC 系统复位。HS 由 V305 等待 V208 启动报告，配置一致后才允许提交。V208 回复事务号后定时复位，V305 收到对应回复后再定时复位，利用原启动流程发送新配置。若应答丢失或重连超时，不自动重试。保持正常启动方式，勿按住配对或 ISP 按键。

实机验收建议两块不同 UID 的目标板同时上电，反复 A→B→A 并逐次读 UID，再测换速率、从 usb 切到 master、双探针同号、拔掉目标板、串口占用和断线超时。
