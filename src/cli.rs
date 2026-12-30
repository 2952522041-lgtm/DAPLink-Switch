use crate::{
    config,
    engine::{Device, Engine, Outcome, State},
    profiles,
};
use anyhow::{ensure, Context, Result};
use std::io::{self, IsTerminal, Write};

pub const HELP: &str = concat!(
    "DAPLink Switch ",
    env!("CARGO_PKG_VERSION"),
    " · Horco V208

  dap tui                   终端界面，用方向键选择，回车切换，Q 退出
  dap menu                  单次文本菜单，回车取消
  dap 1 | dap trident       Trident   1af12ab4
  dap 2 | dap central       Central   375f0497
  dap 3 | dap tele          Tele      1af12ab7
  dap list | dap status     查看预设、ID 和序列号
  dap add 名称 8位ID        保存本机预设
  dap set 名称              按名称、序号或已保存的 ID 切换
  dap remove 名称           删除自定义预设
  dap undo                  撤销最近一次切换，只改地址
  dap mount | dap unmount   Linux / WSL 2 挂载或卸载配置盘
  dap gui                   图形选择器
  dap --demo central        临时离线演示，不访问 USB

  --serial 序列号, -s       指定唯一主机
  --expect 当前ID           仅当配置仍匹配时执行切换或撤销
  --json                    非交互 JSON 输出
  --version, -V             版本
  --help, -h                帮助

请先停止调试、烧录和串口通信。写入后 Linux 和 macOS 先卸载配置盘，再手动重新插拔主机并核对目标板。
安装  cargo install --path . --locked
卸载  cargo uninstall daplink-switch
"
);

pub fn clean(s: &str) -> String {
    s.chars()
        .map(|x| {
            if x.is_control() || matches!(x,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}') {
                '�'
            } else {
                x
            }
        })
        .collect()
}

#[derive(Default)]
pub struct Options {
    pub demo: bool,
    pub command: String,
    json: bool,
    expected: Option<String>,
    pub(crate) serial: Option<String>,
    values: Vec<String>,
}

impl Options {
    pub fn parse(args: &[String]) -> Result<Self> {
        let mut opts = Self::default();
        let mut args = args.iter();
        while let Some(word) = args.next() {
            match word.as_str() {
                "--demo" => opts.demo = true,
                "--json" => opts.json = true,
                "--expect" => {
                    ensure!(opts.expected.is_none(), "--expect 请只指定一次。");
                    opts.expected = Some(config::address(args.next().context("缺少预期 ID。")?)?);
                }
                "--serial" | "-s" => {
                    let serial = args.next().context("缺少序列号。")?;
                    ensure!(
                        config::serial_ok(serial) && opts.serial.is_none(),
                        "请指定一个完整 USB 序列号。"
                    );
                    opts.serial = Some(serial.to_ascii_uppercase());
                }
                opt if opt.starts_with('-') => {
                    anyhow::bail!("未知选项 {opt}，请用 dap --help 查看。")
                }
                _ => opts.values.push(word.clone()),
            }
        }
        let command = if opts.values.is_empty() {
            if !opts.json && io::stdin().is_terminal() && io::stdout().is_terminal() {
                "tui".into()
            } else {
                "status".into()
            }
        } else {
            opts.values.remove(0)
        };
        opts.command = command.to_ascii_lowercase();
        let n = opts.values.len();
        let valid = match opts.command.as_str() {
            "status" | "list" | "undo" => n == 0,
            "mount" | "unmount" => {
                ensure!(cfg!(target_os = "linux"), "挂载命令仅适用于 Linux 和 WSL 2。");
                ensure!(!opts.demo, "离线演示不支持挂载或卸载。");
                n == 0
            }
            "menu" | "gui" | "tui" => n == 0 && !opts.json,
            "remove" => opts.serial.is_none() && n == 1,
            "add" => opts.serial.is_none() && n == 2,
            "set" => n == 1,
            "install" | "uninstall" => anyhow::bail!(
                "请用 cargo install --path . --locked 安装，用 cargo uninstall daplink-switch 卸载。"
            ),
            _ => {
                opts.values.insert(0, command);
                opts.command = "set".into();
                n == 0
            }
        };
        ensure!(valid, "参数不正确，请用 dap --help 查看。");
        ensure!(
            opts.expected.is_none() || matches!(opts.command.as_str(), "set" | "undo"),
            "--expect 只能用于切换目标或撤销。"
        );
        Ok(opts)
    }

    fn state(&self, e: &Engine) -> Result<State> {
        let mut state = e.state()?;
        if let Some(serial) = &self.serial {
            state.devices.retain(|p| &p.serial == serial);
            ensure!(
                state.devices.len() == 1,
                "找不到唯一的匹配序列号。{}",
                state.warning
            );
        }
        Ok(state)
    }

    fn report(&self, reply: Outcome, state: Option<&State>) -> Result<u8> {
        if self.json {
            println!(
                "{}",
                serde_json::json!({"Ok":true,"Changed":reply.changed,
                "Message":reply.message,"RadioVerified":false,"State":state})
            );
        } else if !reply.message.is_empty() {
            println!("{}", clean(&reply.message));
        }
        Ok(0)
    }

    pub fn execute(&self, e: &Engine) -> Result<u8> {
        let cmd = self.command.as_str();
        let args = &self.values;
        if cmd == "tui" {
            return crate::tui::run(e, self.serial.as_deref());
        }
        #[cfg(target_os = "linux")]
        if matches!(cmd, "mount" | "unmount") {
            use crate::linux::mount::{change, Action};
            let action = if cmd == "mount" {
                Action::Mount
            } else {
                Action::Unmount
            };
            let _lock = crate::files::session_lock(&e.home)?;
            return self.report(change(action, self.serial.as_deref(), self.json)?, None);
        }
        if matches!(cmd, "add" | "remove") {
            #[cfg(windows)]
            let _gate = if !self.demo {
                Some(crate::windows::lock()?)
            } else {
                None
            };
            let note = e.edit(&args[0], args.get(1).map(String::as_str))?;
            // A local-only edit never starts a USB scan, even with --json.
            return self.report(note, None);
        }
        let state = self.state(e)?;
        let menu = matches!(cmd, "menu" | "gui");
        let gui = cmd == "gui";
        if menu && !gui || matches!(cmd, "status" | "list") && !self.json {
            show(e, &state);
        }
        if matches!(cmd, "status" | "list") {
            return self.report(Outcome::note(""), Some(&state));
        }
        ensure!(
            !state.devices.is_empty(),
            "未检测到 Horco V208 主机，请检查 USB 和配置盘。{}",
            state.warning
        );
        let d = if state.devices.len() == 1 {
            &state.devices[0]
        } else {
            ensure!(
                menu,
                "发现多支探针，请先用 dap status 核对，再用 --serial 指定序列号。"
            );
            let items: Vec<_> = state
                .devices
                .iter()
                .map(|d| format!("{}   {}   {}   {}", d.serial, clean(&d.drive), d.mode, d.id))
                .collect();
            let index = if gui {
                crate::picker::choose("选择探针", &items)?
            } else {
                for (i, name) in items.iter().enumerate() {
                    println!("  {}   {name}", i + 1);
                }
                let sn = ask("选择探针编号，回车退出")?;
                if sn.is_empty() {
                    return Ok(0);
                }
                Some(
                    sn.parse::<usize>()?
                        .checked_sub(1)
                        .context("序号从 1 开始。")?,
                )
            };
            let Some(n) = index else { return Ok(0) };
            state.devices.get(n).context("探针序号不存在。")?
        };
        ensure!(d.ready, "{}", d.issue);
        if let Some(expected) = &self.expected {
            ensure!(
                &d.id == expected,
                "当前 ID 为 {}，与预期 {} 不符，已取消。",
                d.id,
                expected
            );
        }
        let text = if menu {
            if gui {
                let mut items: Vec<_> = state
                    .profiles
                    .iter()
                    .map(|p| {
                        format!(
                            "{}    {}{}",
                            clean(&p.name),
                            p.id,
                            if p.id == d.id { "    当前" } else { "" }
                        )
                    })
                    .collect();
                if !d.undo_id.is_empty() {
                    items.push(format!("撤销至    {}", d.undo_id));
                }
                let prompt = format!(
                    "{} · {} · {}",
                    d.serial,
                    d.id,
                    if self.demo {
                        "离线演示"
                    } else {
                        "请先停止调试，写入后手动重新插拔主机"
                    }
                );
                let Some(i) = crate::picker::choose(&prompt, &items)? else {
                    return Ok(0);
                };
                if i == state.profiles.len() {
                    "undo".into()
                } else {
                    (i + 1).to_string()
                }
            } else {
                println!("\n已选主机 {}   当前 {}", d.serial, d.id);
                if !self.demo {
                    println!("请先停止调试、烧录和串口通信。");
                }
                if !d.undo_id.is_empty() {
                    println!("   u   撤销至 {}", d.undo_id);
                }
                let s = ask("选择序号或名称，回车退出")?;
                if s.is_empty() || matches!(s.to_ascii_lowercase().as_str(), "q" | "quit") {
                    return Ok(0);
                }
                s
            }
        } else if cmd == "undo" {
            "undo".into()
        } else {
            args[0].clone()
        };
        let undo =
            cmd == "undo" || menu && matches!(text.to_ascii_lowercase().as_str(), "u" | "undo");
        let target = target(&state, d, &text, undo)?;
        if !self.demo && !self.json && d.id != target && io::stderr().is_terminal() {
            eprintln!(
                "主机 {}   {} → {}   写入后请手动重新插拔主机。",
                d.serial, d.id, target
            );
        }
        #[cfg(windows)]
        let _gate = if !self.demo {
            Some(crate::windows::lock()?)
        } else {
            None
        };
        let mut reply = e.switch(d, target, undo)?;
        let updated = if self.json {
            match self.state(e) {
                Ok(s) => Some(s),
                Err(err) => {
                    reply.message.push_str(&format!(" 未能刷新状态。{err:#}"));
                    None
                }
            }
        } else {
            None
        };
        self.report(reply, updated.as_ref())
    }
}

fn target<'a>(state: &'a State, d: &'a Device, text: &str, undo: bool) -> Result<&'a str> {
    if undo {
        ensure!(!d.undo_id.is_empty(), "没有与当前 ID 匹配的撤销记录。");
        Ok(&d.undo_id)
    } else {
        Ok(&profiles::choose(&state.profiles, text)?.id)
    }
}

fn ask(prompt: &str) -> Result<String> {
    print!("{prompt} > ");
    io::stdout().flush()?;
    let mut s = String::new();
    io::stdin().read_line(&mut s)?;
    Ok(s.trim().to_string())
}

fn show(e: &Engine, state: &State) {
    let label = e.host.label();
    let note = if e.host.is_demo() {
        "不会访问 USB"
    } else {
        "写入后请手动重新插拔主机"
    };
    println!("DAPLink  ·  {label}  ·  {note}\n");
    if state.devices.is_empty() && state.warning.is_empty() {
        println!("  暂未发现 Horco V208。请检查主机和配置盘。");
        if cfg!(windows) {
            println!("  若已转发到 WSL 2，请在 WSL 中运行 dap status。");
        }
    }
    for d in &state.devices {
        let name = state
            .profiles
            .iter()
            .find(|p| p.id == d.id)
            .map_or("未命名", |p| p.name.as_str());
        println!(
            "  {}   {}   {}   {}   {}   {}",
            d.serial,
            clean(&d.drive),
            d.mode,
            d.rate,
            clean(name),
            d.id
        );
        if !d.issue.is_empty() {
            println!("  {}", clean(&d.issue));
        }
        if !d.undo_id.is_empty() {
            println!("  可撤销至 {}", d.undo_id);
        }
    }
    if !state.warning.is_empty() {
        println!("  {}", clean(&state.warning));
    }
    println!();
    for (i, p) in state.profiles.iter().enumerate() {
        let active = state.devices.len() == 1 && state.devices[0].id == p.id;
        println!(
            "  {:>2}   {:<14}   {}{}",
            i + 1,
            clean(&p.name),
            p.id,
            if active { "    ← 当前" } else { "" }
        );
    }
}

#[cfg(all(test, target_os = "linux"))]
#[test]
fn mount_commands_accept_only_a_serial_and_output_mode() {
    for name in ["mount", "unmount"] {
        let args = [name, "--serial", "abcd1234", "--json"].map(String::from);
        let opts = Options::parse(&args).unwrap();
        assert_eq!(opts.command, name);
        assert_eq!(opts.serial.as_deref(), Some("ABCD1234"));
        assert!(opts.json);
        for invalid in [
            vec![name, "--demo"],
            vec![name, "/dev/sda"],
            vec![name, "--expect", "12345678"],
            vec![name, "-s", "../bad"],
        ] {
            let args: Vec<_> = invalid.into_iter().map(String::from).collect();
            assert!(Options::parse(&args).is_err());
        }
    }
}
