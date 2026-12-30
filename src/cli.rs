use crate::{
    config,
    engine::{Action, Device, Engine, Outcome, State},
    profiles,
    usb::Filter,
};
use anyhow::{ensure, Context, Result};
use std::io::{self, IsTerminal, Write};

pub const HELP: &str = concat!(
    "DAPLink Switch ",
    env!("CARGO_PKG_VERSION"),
    " · Horco V208

  dap config                打印配置文件路径，首次创建带注释的 TOML 示例
  dap list | dap status     查看主机、当前配置和 profile 列表
  dap set <ID>              按 profile ID 切换，例如 dap set central
  dap undo                  撤销该主机本次连接中的最近一次切换
  dap tui                   终端界面，Tab 换主机，↑↓ 选择，Enter 应用
  dap menu                  单次文本菜单，回车取消
  dap gui                   图形选择器
  dap mount | dap unmount   Linux / WSL 2 挂载或卸载配置盘

  --serial 序列号, -s       完整 USB 序列号
  --busid 位置              当前系统的 USB 位置，见 dap status
  --vid 厂商号 --pid 产品号  各为 4 位十六进制，可单用或与其他条件组合
  --expect 当前地址          切换或撤销前核对 8 位十六进制地址
  --expect-rate 当前速率     切换或撤销前核对 2M、1M、500K 或 125K
  --demo | --demo-multi     单台或双台离线演示，不访问 USB
  --json                    非交互 JSON 输出
  --version, -V             版本
  --help, -h                帮助

内置 profile 为 trident、central、tele，速率均为 2M。自定义项可用 keep 保持原速率。
筛选条件须同时命中唯一设备。请先停止调试、烧录和串口通信。
写入后 Linux 和 macOS 先卸载配置盘，再手动重新插拔主机并核对目标板。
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
    pub multi: bool,
    pub command: String,
    json: bool,
    expected: Option<String>,
    expected_rate: Option<String>,
    pub filter: Filter,
    profile: Option<String>,
}

impl Options {
    pub fn parse(args: &[String]) -> Result<Self> {
        let mut opts = Self::default();
        let mut args = args.iter();
        let mut words = Vec::new();
        while let Some(word) = args.next() {
            match word.as_str() {
                "--demo" | "--demo-multi" => {
                    ensure!(!opts.demo, "只能指定一种演示模式。");
                    opts.demo = true;
                    opts.multi = word == "--demo-multi";
                }
                "--json" => opts.json = true,
                "--expect" => {
                    ensure!(opts.expected.is_none(), "--expect 请只指定一次。");
                    opts.expected = Some(config::address(args.next().context("缺少预期地址。")?)?);
                }
                "--expect-rate" => {
                    let value = args.next().context("缺少预期速率。")?;
                    ensure!(
                        opts.expected_rate.is_none() && config::known_rate(value),
                        "--expect-rate 仅可指定一次，支持 2M、1M、500K 或 125K。"
                    );
                    opts.expected_rate = Some(value.clone());
                }
                "--serial" | "-s" | "--vid" | "--pid" | "--busid" => {
                    opts.filter
                        .set(word, args.next().context("缺少 USB 筛选值。")?)?;
                }
                opt if opt.starts_with('-') => {
                    anyhow::bail!("未知选项 {opt}，请用 dap --help 查看。")
                }
                _ => words.push(word),
            }
        }
        opts.command = words.first().map_or_else(
            || {
                if !opts.json && io::stdin().is_terminal() && io::stdout().is_terminal() {
                    "tui".into()
                } else {
                    "status".into()
                }
            },
            |s| s.to_ascii_lowercase(),
        );
        let valid = match opts.command.as_str() {
            "status" | "list" | "undo" => words.len() <= 1,
            "mount" | "unmount" => {
                ensure!(
                    cfg!(target_os = "linux"),
                    "挂载命令仅适用于 Linux 和 WSL 2。"
                );
                ensure!(!opts.demo, "离线演示不支持挂载或卸载。");
                words.len() == 1
            }
            "menu" | "gui" | "tui" => words.len() <= 1 && !opts.json,
            "config" => !opts.filter.active() && !opts.demo && words.len() == 1,
            "set" => {
                opts.profile = words.get(1).copied().cloned();
                words.len() == 2
            }
            _ => anyhow::bail!("未知命令，请用 dap set <ID> 切换，或用 dap --help 查看帮助。"),
        };
        ensure!(valid, "参数不正确，请用 dap --help 查看。");
        ensure!(
            (opts.expected.is_none() && opts.expected_rate.is_none())
                || matches!(opts.command.as_str(), "set" | "undo"),
            "--expect 和 --expect-rate 只能用于切换或撤销。"
        );
        Ok(opts)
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
        if cmd == "config" {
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
            return Ok(0);
        }
        if cmd == "tui" {
            return crate::tui::run(e, &self.filter);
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
            return self.report(change(action, &self.filter, self.json)?, None);
        }
        let state = e.state()?.select(&self.filter)?;
        let gui = cmd == "gui";
        let menu = matches!(cmd, "menu" | "gui");
        if cmd == "menu" || matches!(cmd, "status" | "list") && !self.json {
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
                "发现多支探针，请先用 dap status 核对，再用 --busid、--serial 等条件指定一台。"
            );
            let index = if gui {
                let items = state
                    .devices
                    .iter()
                    .map(|d| clean(&d.label()))
                    .collect::<Vec<_>>();
                let Some(index) = crate::picker::choose("选择主机", &items)? else {
                    return Ok(0);
                };
                index
            } else {
                let input = ask("选择主机编号，回车退出")?;
                if input.is_empty() {
                    return Ok(0);
                }
                input
                    .parse::<usize>()?
                    .checked_sub(1)
                    .context("编号从 1 开始。")?
            };
            state.devices.get(index).context("主机编号不存在。")?
        };
        ensure!(d.ready, "{}", d.issue);
        if let Some(expected) = &self.expected {
            ensure!(
                &d.address == expected,
                "当前地址为 {}，与预期 {} 不符，已取消。",
                d.address,
                expected
            );
        }
        if let Some(rate) = &self.expected_rate {
            ensure!(
                &d.rate == rate,
                "当前速率为 {}，与预期 {} 不符，已取消。",
                d.rate,
                rate
            );
        }
        let action = if menu {
            let Some(action) = self.pick(&state, d, gui)? else {
                return Ok(0);
            };
            action
        } else if let Some(id) = &self.profile {
            ensure!(!state.profiles.is_empty(), "{}", state.warning);
            Action::Set(profiles::choose(&state.profiles, id)?.clone())
        } else {
            Action::Undo
        };
        #[cfg(windows)]
        let _gate = if !self.demo {
            Some(crate::windows::lock()?)
        } else {
            None
        };
        let mut reply = e.switch(d, action)?;
        let updated = if self.json {
            match e.state().and_then(|s| s.select(&self.filter)) {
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
        println!("\n已选主机  {prompt}");
        if let Some(undo) = d.undo_label() {
            println!("  :undo  撤销至 {undo}");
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
    print!("{prompt} > ");
    io::stdout().flush()?;
    let mut s = String::new();
    io::stdin().read_line(&mut s)?;
    Ok(s.trim().to_string())
}

fn show(e: &Engine, state: &State) {
    let note = if e.host.is_demo() {
        "不会访问 USB"
    } else {
        "写入后请手动重新插拔主机"
    };
    println!("DAPLink  ·  {}  ·  {note}\n", e.host.label());
    if state.devices.is_empty() && state.warning.is_empty() {
        println!("  暂未发现 Horco V208。请检查主机和配置盘。");
    }
    for (i, d) in state.devices.iter().enumerate() {
        println!("  {}  {}  {}", i + 1, clean(&d.label()), d.mode);
        if !d.issue.is_empty() {
            println!("  {}", clean(&d.issue));
        }
        if let Some(undo) = d.undo_label() {
            println!("  可撤销至 {undo}");
        }
    }
    if !state.warning.is_empty() {
        println!("  {}", clean(&state.warning));
    }
    if !state.profiles.is_empty() {
        println!("\n  Profile  ·  名称 [ID]  地址  速率  说明");
        for p in &state.profiles {
            println!("  {}", p.label());
        }
    }
}
