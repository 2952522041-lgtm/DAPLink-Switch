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
  dap restart on|off        设置 Windows 自动重启
  dap cycle                 尝试循环当前主机的 USB 端口，不改 ID
  dap central --cycle       写入后尝试循环该端口，需管理员终端
  dap gui                   图形选择器
  dap --demo central        临时离线演示，不访问 USB

  --serial 序列号, -s       指定唯一主机
  --expect 当前ID           仅当配置仍匹配时执行切换或撤销
  --native, -n              Linux 直接访问已挂载的配置盘
  --json                    非交互 JSON 输出，不触发自动重启授权
  --version, -V             版本
  --help, -h                帮助

请先停止调试、烧录和串口通信。默认手动重新上电。USB 重连无法确认无线目标。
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
    pub native: bool,
    pub command: String,
    json: bool,
    cycle: bool,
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
                "--native" | "-n" => opts.native = true,
                "--json" => opts.json = true,
                "--cycle" => opts.cycle = true,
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
        ensure!(
            !opts.native || !opts.demo,
            "--demo 与 --native 不可同时使用。"
        );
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
        let valid=match opts.command.as_str() {
            "status"|"list"|"undo"|"cycle"=>n==0,
            "menu"|"gui"|"tui"=>n==0 && !opts.json,
            "restart"=>opts.serial.is_none() && n==1 && matches!(opts.values[0].as_str(),"on"|"off"),
            "remove"=>opts.serial.is_none() && n==1,
            "add"=>opts.serial.is_none() && n==2,
            "set"=>n==1,
            "install"|"uninstall"=>anyhow::bail!("请用 cargo install --path . --locked 安装，用 cargo uninstall daplink-switch 卸载。"),
            _=>{
                opts.values.insert(0,command);
                opts.command="set".into();
                n==0
            }
        };
        ensure!(valid, "参数不正确，请用 dap --help 查看。");
        ensure!(
            opts.expected.is_none() || matches!(opts.command.as_str(), "set" | "undo"),
            "--expect 只能用于切换目标或撤销。"
        );
        ensure!(
            !opts.cycle || matches!(opts.command.as_str(), "set" | "undo"),
            "--cycle 只能跟在切换目标或 undo 后面。"
        );
        ensure!(
            !(opts.native || opts.demo) || (!opts.cycle && opts.command != "cycle"),
            "离线演示和 Linux 原生模式不支持端口循环。"
        );
        Ok(opts)
    }

    fn state(&self, e: &Engine) -> Result<State> {
        let mut state = e.state()?;
        if let Some(serial) = &self.serial {
            state.devices.retain(|p| &p.serial == serial);
            ensure!(state.devices.len() == 1, "找不到唯一的匹配序列号。");
        }
        Ok(state)
    }

    fn report(&self, reply: Outcome, state: Option<&State>) -> Result<u8> {
        if self.json {
            println!(
                "{}",
                serde_json::json!({"Ok":true,"Changed":reply.changed,
                "Message":reply.message,"RestartStatus":reply.restart,"RadioVerified":false,"State":state})
            );
        } else if !reply.message.is_empty() {
            println!("{}", clean(&reply.message));
        }
        Ok(reply.code())
    }

    pub fn execute(&self, e: &Engine) -> Result<u8> {
        let cmd = self.command.as_str();
        let args = &self.values;
        if cmd == "tui" {
            return crate::tui::run(crate::tui::Source::Local(e), self.serial.as_deref());
        }
        if matches!(cmd, "add" | "remove" | "restart") {
            #[cfg(windows)]
            let _gate = if !self.demo {
                Some(crate::windows::lock()?)
            } else {
                None
            };
            let note = match cmd {
                "add" => e.edit(&args[0], Some(&args[1]))?,
                "remove" => e.edit(&args[0], None)?,
                _ => e.set_restart(args[0] == "on")?,
            };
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
            "未检测到 Horco V208 主机，请检查 USB 和配置盘。"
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
        if cmd == "cycle" {
            #[cfg(windows)]
            let _gate = crate::windows::lock()?;
            let outcome = e.cycle(d)?;
            return self.report(outcome, None);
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
                    } else if state.auto_restart {
                        "切换前请停止调试，将请求重启"
                    } else {
                        "请先停止调试"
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
                "主机 {}   {} → {}   {}",
                d.serial,
                d.id,
                target,
                if self.cycle {
                    "写入后尝试循环探针的 USB 端口。"
                } else if state.auto_restart {
                    "写入后将请求 Windows 重启此探针。"
                } else {
                    "切换后请重新上电。"
                }
            );
        }
        #[cfg(windows)]
        let _gate = if !self.demo {
            Some(crate::windows::lock()?)
        } else {
            None
        };
        let mut reply = if self.json && !self.cycle {
            e.unattended(d, target, undo)?
        } else {
            e.switch(d, target, undo, self.cycle)?
        };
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
    let note = if label == "离线演示" {
        "不会访问 USB"
    } else if state.auto_restart {
        "切换后请求自动重启"
    } else {
        "手动重新上电"
    };
    println!("DAPLink  ·  {label}  ·  {note}\n");
    if state.devices.is_empty() {
        println!("  暂未发现 Horco V208。请检查主机和配置盘。");
        if cfg!(windows) {
            println!("  若已转发并挂载到 WSL 2，请在 WSL 中用 dap --native status。");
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
