use crate::{
    config,
    files::{self, Port, Undo},
    profiles::{self, Profile},
    usb::{Filter, Usb},
};
use anyhow::{ensure, Context, Result};
use serde::Serialize;
use std::{
    fs,
    io::{Seek, SeekFrom, Write},
    path::{Path, PathBuf},
};

#[derive(Serialize, Default, Debug, Clone)]
#[serde(rename_all = "PascalCase")]
pub struct Device {
    #[serde(flatten)]
    pub usb: Usb,
    pub drive: String,
    pub mode: String,
    pub profile_id: Option<String>,
    pub address: String,
    pub rate: String,
    pub ready: bool,
    pub issue: String,
    #[serde(flatten)]
    pub undo: Undo,
    #[serde(skip)]
    pub port: Port,
}

impl Device {
    pub fn label(&self) -> String {
        let id = self.profile_id.as_deref().unwrap_or("未匹配");
        format!(
            "{}  {}  {id}  {}  {}",
            self.usb, self.drive, self.address, self.rate
        )
    }
    pub fn undo_label(&self) -> Option<String> {
        Some(format!(
            "{}  {}",
            self.undo.address.as_ref()?,
            self.undo.rate.as_deref().unwrap_or("保持原速率")
        ))
    }
}

#[derive(Serialize, Default)]
#[serde(rename_all = "PascalCase")]
pub struct State {
    pub profiles: Vec<Profile>,
    pub devices: Vec<Device>,
    pub warning: String,
}

impl State {
    pub fn select(mut self, filter: &Filter) -> Result<Self> {
        if filter.active() {
            self.devices.retain(|d| filter.matches(&d.usb));
            ensure!(
                self.devices.len() == 1,
                "USB 筛选条件匹配 {} 台，请核对 dap status 并唯一指定设备。{}",
                self.devices.len(),
                self.warning
            );
        }
        Ok(self)
    }

    pub fn device(&self, selected: Option<&Usb>) -> Option<&Device> {
        let usb = selected?;
        let mut matches = self.devices.iter().filter(|d| &d.usb == usb);
        let device = matches.next()?;
        matches.next().is_none().then_some(device)
    }
}

#[derive(Default, Debug)]
pub struct Outcome {
    pub message: String,
    pub changed: bool,
}
impl Outcome {
    pub fn note(msg: impl Into<String>) -> Self {
        Self {
            message: msg.into(),
            changed: false,
        }
    }
}

pub enum Action {
    Set(Profile),
    Undo,
}

pub trait Host {
    fn scan(&self) -> Result<Vec<Port>>;
    fn label(&self) -> &'static str;
    fn mount_hint(&self, _ports: &[Port]) -> String {
        String::new()
    }
    fn is_demo(&self) -> bool {
        false
    }
}

pub struct Demo(pub PathBuf, Option<PathBuf>);
impl Host for Demo {
    fn scan(&self) -> Result<Vec<Port>> {
        Ok(std::iter::once(&self.0)
            .chain(self.1.iter())
            .enumerate()
            .map(|(i, root)| {
                let bus_id = format!("1-{}", i + 1);
                Port {
                    root: root.clone(),
                    usb: Usb::probe("FAED", "4873", "0000DEAD", &bus_id).unwrap(),
                    connection: Some(format!("demo-{i}")),
                    identity: "demo".into(),
                    ..Default::default()
                }
            })
            .collect())
    }
    fn label(&self) -> &'static str {
        "离线演示"
    }
    fn is_demo(&self) -> bool {
        true
    }
}
impl Demo {
    pub fn create(root: &Path) -> Result<Self> {
        Ok(Self(Self::volume(root.join("Horco V208"), "2M")?, None))
    }
    pub fn multiple(root: &Path) -> Result<Self> {
        let mut demo = Self::create(root)?;
        demo.1 = Some(Self::volume(root.join("Horco V208 B"), "500K")?);
        Ok(demo)
    }
    fn volume(dir: PathBuf, rate: &str) -> Result<PathBuf> {
        fs::create_dir(&dir)?;
        fs::write(dir.join("README.TXT"), b"Horco CMSIS-DAP V208\r\n")?;
        fs::write(dir.join("CONF.TXT"), format!("[base]\r\nmode=master\r\naddr=1af12ab4\r\n[advance]\r\nrate={rate}\r\nesp_down=enable\r\n"))?;
        Ok(dir)
    }
}

pub struct Engine<'a> {
    pub home: PathBuf,
    pub host: &'a dyn Host,
}

impl Engine<'_> {
    fn backups(&self, usb: &Usb) -> Result<PathBuf> {
        Ok(self.home.join("backups").join(usb.key()?))
    }

    pub fn state(&self) -> Result<State> {
        let mut warning = String::new();
        let profiles = profiles::load(&self.home).unwrap_or_else(|e| {
            warning = format!("配置错误，已暂停应用 profile。{e:#} ");
            Vec::new()
        });
        let ports = self.host.scan()?;
        warning.push_str(&self.host.mount_hint(&ports));
        let mut devices = Vec::new();
        for p in &ports {
            let mut d = Device {
                usb: p.usb.clone(),
                drive: p
                    .root
                    .display()
                    .to_string()
                    .trim_end_matches('\\')
                    .to_string(),
                port: p.clone(),
                ..Default::default()
            };
            let inspect = (|| -> Result<()> {
                p.verify_marker()?;
                let cfg = config::parse(&p.bytes()?)?;
                d.mode.clone_from(&cfg.mode);
                d.address.clone_from(&cfg.address);
                d.rate.clone_from(&cfg.rate);
                d.profile_id =
                    profiles::current(&profiles, &d.address, &d.rate).map(|p| p.id.clone());
                let dir = self.backups(&p.usb)?;
                ensure!(
                    ports.iter().filter(|x| x.usb == p.usb).count() == 1,
                    "相同 USB 身份对应多个设备或挂载盘，已停止操作。"
                );
                ensure!(d.mode == "master", "仅无线主机可写，当前为 {}。", d.mode);
                ensure!(!p.readonly, "配置盘为只读。");
                d.undo = files::previous(&dir, p.connection.as_deref(), &cfg).unwrap_or_default();
                d.ready = true;
                Ok(())
            })();
            if let Err(e) = inspect {
                d.issue = format!("{e:#}");
            }
            devices.push(d);
        }
        Ok(State {
            profiles,
            devices,
            warning,
        })
    }

    fn confirm(&self, p: &Port) -> Result<()> {
        let ports = self.host.scan()?;
        let mut matches = ports.iter().filter(|x| x.usb == p.usb);
        ensure!(
            matches.next() == Some(p) && matches.next().is_none() && !p.readonly,
            "探针身份或挂载盘已变化，已停止操作。请重新检测。"
        );
        p.verify_marker()
    }

    pub fn switch(&self, d: &Device, action: Action) -> Result<Outcome> {
        let p = &d.port;
        ensure!(
            d.ready && p.usb == d.usb && !p.readonly,
            "探针当前不可写。{}",
            d.issue
        );
        let dir = self.backups(&p.usb)?;
        let _lock = files::session_lock(&self.home)?;
        self.confirm(p)?;
        let old = p.bytes()?;
        let cfg = config::parse(&old)?;
        ensure!(
            cfg.mode == "master" && cfg.address == d.address && cfg.rate == d.rate,
            "无线模式、地址或速率已变化，请刷新后再试。"
        );
        let connection = p.connection.as_deref();
        let (address, rate) = match &action {
            Action::Undo => {
                let address = d
                    .undo
                    .address
                    .as_deref()
                    .context("本次连接没有匹配的撤销记录。")?;
                ensure!(
                    files::previous(&dir, connection, &cfg).as_ref() == Some(&d.undo),
                    "撤销记录已变化。"
                );
                (address, d.undo.rate.as_deref())
            }
            Action::Set(profile) => {
                let profiles = profiles::load(&self.home)?;
                ensure!(
                    profiles::choose(&profiles, &profile.id)? == profile,
                    "profile 已变化，请刷新后再试。"
                );
                (profile.address.as_str(), profile.fixed_rate())
            }
        };
        let expected = cfg.patched(&old, address, rate)?;
        if old == expected {
            return Ok(Outcome::note(format!(
                "当前配置已匹配 {address}，未重复写入。"
            )));
        }
        let mut file = files::locked_conf(p)?;
        self.confirm(p)?;
        ensure!(files::read_fd(&mut file, 4096)? == old, "配置已变化。");
        let backup = files::backup(&dir, connection, &cfg, address, rate, &old)?;
        self.confirm(p)?;
        ensure!(
            files::read_fd(&mut file, 4096)? == old,
            "备份后配置发生变化。"
        );

        // Rewrite one contiguous span. A length change shifts all following bytes.
        let start = old
            .iter()
            .zip(&expected)
            .take_while(|(a, b)| a == b)
            .count();
        let end = if old.len() == expected.len() {
            old.iter()
                .zip(&expected)
                .rposition(|(a, b)| a != b)
                .unwrap()
                + 1
        } else {
            expected.len()
        };
        file.seek(SeekFrom::Start(start as u64))?;
        (|| -> Result<()> {
            ensure!(
                file.write(&expected[start..end])? == end - start,
                "写入长度不足。"
            );
            if expected.len() < old.len() {
                file.set_len(expected.len() as u64)?;
            }
            file.sync_all()?;
            drop(file);
            self.confirm(p)?;
            ensure!(p.bytes()? == expected, "关闭文件后回读不一致。");
            Ok(())
        })()
        .with_context(|| {
            format!(
                "写入后未完成校验，请重新核对配置。原文件备份在 {}",
                backup.display()
            )
        })?;

        let text = if self.host.is_demo() {
            "仅更新了临时副本，没有访问 USB。"
        } else if cfg!(windows) {
            "请手动重新插拔主机，再核对目标板。"
        } else {
            "请先卸载配置盘，再手动重新插拔主机。"
        };
        let rate = rate.unwrap_or("保持原速率");
        let note = if connection.is_none() {
            "无法识别本次连接，已备份但无法撤销。"
        } else {
            ""
        };
        Ok(Outcome {
            changed: true,
            message: format!("已写入并校验 {address} {rate}。{text}{note}"),
        })
    }
}

#[cfg(test)]
mod tests;
