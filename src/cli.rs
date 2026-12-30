mod args;

use crate::{
    engine::{Action, Demo, Device, Engine, Host, Outcome, State},
    profiles,
    usb::Filter,
};
use anyhow::{ensure, Context, Result};
pub use args::Cli;
use args::{Command, Options};
use clap::{
    builder::styling::{AnsiColor, Style},
    CommandFactory,
};
use std::{
    io::{self, Write},
    path::PathBuf,
};

const ACCENT: Style = AnsiColor::Cyan.on_default();
const HEADING: Style = ACCENT.bold();
const SUCCESS: Style = AnsiColor::Green.on_default();
const WARNING: Style = AnsiColor::Yellow.on_default();
const ERROR: Style = AnsiColor::Red.on_default().bold();

pub fn print_error(message: &str) {
    anstream::eprintln!("{ERROR}DAPLink{ERROR:#} · {}", clean(message));
}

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

impl Cli {
    pub fn run(self) -> Result<u8> {
        let (opts, command) = self.resolve()?;
        if matches!(command, Command::Version) {
            print!("{}", Self::command().render_version());
            return Ok(0);
        }
        if opts.demo {
            let temp = tempfile::Builder::new().prefix("dap-demo-").tempdir()?;
            let demo = if opts.multi {
                Demo::multiple(temp.path())?
            } else {
                Demo::create(temp.path())?
            };
            opts.execute(command, temp.path().join("state"), &demo)
        } else {
            opts.execute(command, crate::data_dir()?, &crate::platform::System)
        }
    }
}

impl Options {
    fn report(&self, reply: Outcome, state: Option<&State>) -> Result<u8> {
        if self.json {
            println!(
                "{}",
                serde_json::json!({"Ok":true,"Changed":reply.changed,
                "Message":reply.message,"RadioVerified":false,"State":state})
            );
        } else if !reply.message.is_empty() {
            let style = if reply.changed { SUCCESS } else { ACCENT };
            anstream::println!("{style}{}{style:#}", clean(&reply.message));
        }
        Ok(0)
    }

    fn execute(&self, command: Command, home: PathBuf, host: &(dyn Host + Sync)) -> Result<u8> {
        #[cfg(windows)]
        if let Command::Gui(target) = command {
            return crate::desktop::run(home, host, target.filter, self.demo);
        }
        let e = &Engine { home, host };
        match command {
            Command::Version => {
                unreachable!("version is printed before opening the device backend")
            }
            Command::Config(_) => {
                let (path, created) = profiles::init(&e.home)?;
                if self.json {
                    println!(
                        "{}",
                        serde_json::json!({"Ok":true,"Changed":created,"Path":path,
                        "RadioVerified":false,"State":null})
                    );
                } else {
                    println!("{}", path.display());
                }
                Ok(0)
            }
            Command::Tui(target) => crate::tui::run(e, &target.filter),
            #[cfg(target_os = "linux")]
            Command::Mount(ref m) | Command::Unmount(ref m) => {
                use crate::linux::mount::{change, Action};
                let action = if matches!(command, Command::Mount(_)) {
                    Action::Mount
                } else {
                    Action::Unmount
                };
                let _lock = crate::files::session_lock(&e.home)?;
                self.report(change(action, &m.filter, self.json)?, None)
            }
            Command::Status(query) => {
                let state = e.state()?.select(&query.filter)?;
                if !self.json {
                    show(e, &state);
                }
                self.report(Outcome::note(""), Some(&state))
            }
            Command::Menu(ref target) | Command::Gui(ref target) => {
                let filter = &target.filter;
                let gui = matches!(command, Command::Gui(_));
                let state = e.state()?.select(filter)?;
                if !gui {
                    show(e, &state);
                }
                let Some(d) = select_device(&state, true, gui)? else {
                    return Ok(0);
                };
                let Some(action) = self.pick(&state, d, gui)? else {
                    return Ok(0);
                };
                self.switch(e, filter, d, action)
            }
            Command::Set { id, args } => self.write(e, args, Some(id)),
            Command::Undo(args) => self.write(e, args, None),
        }
    }

    fn write(&self, e: &Engine, args: args::WriteArgs, id: Option<String>) -> Result<u8> {
        let filter = &args.query.filter;
        let state = e.state()?.select(filter)?;
        let d = select_device(&state, false, false)?.context("未选择主机。")?;
        if let Some(expected) = args.expect {
            ensure!(
                d.address == expected,
                "当前地址为 {}，与预期 {} 不符，已取消。",
                d.address,
                expected
            );
        }
        if let Some(rate) = args.expect_rate {
            ensure!(
                d.rate == rate,
                "当前速率为 {}，与预期 {} 不符，已取消。",
                d.rate,
                rate
            );
        }
        let action = if let Some(id) = id {
            ensure!(!state.profiles.is_empty(), "{}", state.warning);
            Action::Set(profiles::choose(&state.profiles, &id)?.clone())
        } else {
            Action::Undo
        };
        self.switch(e, filter, d, action)
    }

    fn switch(&self, e: &Engine, filter: &Filter, d: &Device, action: Action) -> Result<u8> {
        #[cfg(windows)]
        let _gate = if !self.demo {
            Some(crate::windows::lock()?)
        } else {
            None
        };
        let mut reply = e.switch(d, action)?;
        let updated = if self.json {
            match e.state().and_then(|s| s.select(filter)) {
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

    fn pick(&self, state: &State, d: &Device, gui: bool) -> Result<Option<Action>> {
        let prompt = format!(
            "{} · {}",
            clean(&d.label()),
            if self.demo {
                "离线演示"
            } else {
                "请先停止调试，写入后手动重新插拔主机"
            }
        );
        if gui {
            let mut items = state
                .profiles
                .iter()
                .map(|p| {
                    let marker = if d.profile_id.as_ref() == Some(&p.id) {
                        "当前  "
                    } else {
                        ""
                    };
                    format!("{marker}{}", p.label())
                })
                .collect::<Vec<_>>();
            if let Some(undo) = d.undo_label() {
                items.push(format!("撤销至  {undo}"));
            }
            ensure!(!items.is_empty(), "{}", state.warning);
            let Some(i) = crate::picker::choose(&prompt, &items)? else {
                return Ok(None);
            };
            return Ok(Some(match state.profiles.get(i) {
                Some(p) => Action::Set(p.clone()),
                None => Action::Undo,
            }));
        }
        anstream::println!("\n{HEADING}已选主机{HEADING:#}  {prompt}");
        if let Some(undo) = d.undo_label() {
            anstream::println!("  {ACCENT}:undo{ACCENT:#}  撤销至 {undo}");
        }
        let id = ask("输入 profile ID，回车退出")?;
        match id.as_str() {
            "" => Ok(None),
            ":undo" => Ok(Some(Action::Undo)),
            _ => Ok(Some(Action::Set(
                profiles::choose(&state.profiles, &id)?.clone(),
            ))),
        }
    }
}

fn ask(prompt: &str) -> Result<String> {
    anstream::print!("{HEADING}{prompt} >{HEADING:#} ");
    io::stdout().flush()?;
    let mut s = String::new();
    io::stdin().read_line(&mut s)?;
    Ok(s.trim().to_string())
}

fn select_device(state: &State, menu: bool, gui: bool) -> Result<Option<&Device>> {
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
            "发现多支探针，请先用 dap status 核对，再用 --busid、--serial 等条件指定一台。"
        );
        let index = if gui {
            let items = state
                .devices
                .iter()
                .map(|d| clean(&d.label()))
                .collect::<Vec<_>>();
            let Some(index) = crate::picker::choose("选择主机", &items)? else {
                return Ok(None);
            };
            index
        } else {
            let input = ask("选择主机编号，回车退出")?;
            if input.is_empty() {
                return Ok(None);
            }
            input
                .parse::<usize>()?
                .checked_sub(1)
                .context("编号从 1 开始。")?
        };
        state.devices.get(index).context("主机编号不存在。")?
    };
    ensure!(d.ready, "{}", d.issue);
    Ok(Some(d))
}

fn show(e: &Engine, state: &State) {
    use anstream::println;
    let note = if e.host.is_demo() {
        "不会访问 USB"
    } else {
        "写入后请手动重新插拔主机"
    };
    println!(
        "{HEADING}DAPLink{HEADING:#}  ·  {}  ·  {note}\n",
        e.host.label()
    );
    if state.devices.is_empty() && state.warning.is_empty() {
        println!("  {WARNING}暂未发现 Horco V208。请检查主机和配置盘。{WARNING:#}");
    }
    for (i, d) in state.devices.iter().enumerate() {
        let (id, style) = match &d.profile_id {
            Some(id) => (id.as_str(), SUCCESS),
            None => ("未匹配", WARNING),
        };
        let bus = if d.usb.bus_id.is_empty() {
            "?"
        } else {
            &d.usb.bus_id
        };
        println!(
            "  {HEADING}{}  Bus {}{HEADING:#}  {style}{id}{style:#}  {}  {}  {}",
            i + 1,
            clean(bus),
            clean(&d.address),
            clean(&d.rate),
            clean(&d.mode)
        );
        println!(
            "     {}:{}  SN {}  {}",
            d.usb.vid,
            d.usb.pid,
            d.usb.serial,
            clean(&d.drive)
        );
        if !d.issue.is_empty() {
            println!("     {WARNING}{}{WARNING:#}", clean(&d.issue));
        }
        if let Some(undo) = d.undo_label() {
            println!("     {ACCENT}可撤销至{ACCENT:#} {undo}");
        }
    }
    if !state.warning.is_empty() {
        println!("  {WARNING}{}{WARNING:#}", clean(&state.warning));
    }
    if !state.profiles.is_empty() {
        // IDs are ASCII. Pad the text before adding any terminal styling.
        let heading = "Profile ID";
        let width = state
            .profiles
            .iter()
            .map(|p| p.id.len())
            .max()
            .unwrap_or_default()
            .max(heading.len());
        println!("\n  {HEADING}{heading:width$}  无线地址  速率  名称与说明{HEADING:#}");
        for p in &state.profiles {
            let current = state
                .devices
                .iter()
                .any(|d| d.profile_id.as_ref() == Some(&p.id));
            let style = if current { SUCCESS } else { ACCENT };
            let rate = p.fixed_rate().unwrap_or("keep");
            let description = if p.description.is_empty() {
                String::new()
            } else {
                format!("  ·  {}", p.description)
            };
            println!(
                "  {style}{:width$}{style:#}  {}  {rate:<4}  {}{description}",
                p.id, p.address, p.name
            );
        }
    }
}
