use crate::{
    config,
    files::{self, Port},
    profiles::{self, Profile},
};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{Seek, SeekFrom, Write},
    path::{Path, PathBuf},
};

#[derive(Serialize, Deserialize, Default, Debug, Clone)]
#[serde(rename_all = "PascalCase")]
pub struct Device {
    pub serial: String,
    pub drive: String,
    pub mode: String,
    pub id: String,
    pub rate: String,
    pub ready: bool,
    pub issue: String,
    pub undo_id: String,
    #[serde(skip)]
    pub port: Port,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct State {
    pub profiles: Vec<Profile>,
    pub devices: Vec<Device>,
    pub auto_restart: bool,
    pub warning: String,
}

#[derive(Default, Debug)]
pub struct Outcome {
    pub message: String,
    pub changed: bool,
    pub restart: &'static str,
}
impl Outcome {
    pub fn note(msg: impl Into<String>) -> Self {
        Self {
            message: msg.into(),
            changed: false,
            restart: "none",
        }
    }
    pub fn code(&self) -> u8 {
        if matches!(self.restart, "none" | "manual" | "disabled" | "reconnected") {
            0
        } else {
            3
        }
    }
}

pub trait Host {
    fn scan(&self) -> Result<Vec<Port>>;
    fn label(&self) -> &'static str;
    fn can_restart(&self) -> bool {
        false
    }
    fn plan_cycle(&self, _: &Port) -> Result<()> {
        anyhow::bail!("单端口循环仅在 Windows 管理 USB 时可用。")
    }
    fn cycle(&self, _: &Port, _: &[u8]) -> (&'static str, String) {
        ("skipped", "此平台不支持单端口循环。".into())
    }
    fn after_write(&self, _port: &Port, _bytes: &[u8]) -> (&'static str, String) {
        ("manual", "请先卸载配置盘，再重新插拔探针。".into())
    }
}

pub struct Demo(pub PathBuf);
impl Host for Demo {
    fn scan(&self) -> Result<Vec<Port>> {
        Ok(vec![Port {
            root: self.0.clone(),
            serial: "0000DEAD".into(),
            identity: "demo".into(),
            ..Default::default()
        }])
    }
    fn label(&self) -> &'static str {
        "离线演示"
    }
    fn after_write(&self, _: &Port, _: &[u8]) -> (&'static str, String) {
        ("manual", "仅更新了临时副本，没有访问 USB。".into())
    }
}
impl Demo {
    pub fn create(root: &Path) -> Result<Self> {
        let dir = root.join("Horco V208");
        fs::create_dir(&dir)?;
        fs::write(dir.join("README.TXT"), b"Horco CMSIS-DAP V208\r\n")?;
        fs::write(dir.join("CONF.TXT"),b"[base]\r\nmode=master\r\naddr=1af12ab4\r\n[advance]\r\nrate=2M\r\nesp_down=enable\r\n")?;
        Ok(Self(dir))
    }
}

pub struct Engine<'a> {
    pub home: PathBuf,
    pub host: &'a dyn Host,
}

impl Engine<'_> {
    fn backups(&self, sn: &str) -> PathBuf {
        self.home.join("backups").join(sn)
    }
    fn enabled(&self) -> Result<bool> {
        Ok(self.host.can_restart() && self.home.join("rust-usb-restart.on").try_exists()?)
    }
    pub fn set_restart(&self, on: bool) -> Result<Outcome> {
        ensure!(
            self.host.can_restart(),
            "仅 Windows 管理 USB 时支持自动重启。"
        );
        let _lock = files::session_lock(&self.home)?;
        let path = self.home.join("rust-usb-restart.on");
        if on {
            if !path.try_exists()? {
                fs::File::create_new(path)?.sync_all()?;
            }
            Ok(Outcome::note(
                "已开启 Windows 设备重启，不保证断电或切换无线目标。",
            ))
        } else {
            if path.try_exists()? {
                fs::remove_file(path)?;
            }
            Ok(Outcome::note("已关闭自动重启。切换后请重新插拔。"))
        }
    }
    pub fn edit(&self, name: &str, id: Option<&str>) -> Result<Outcome> {
        let _lock = files::session_lock(&self.home)?;
        profiles::edit(&self.home, name, id)?;
        Ok(Outcome::note(if id.is_some() {
            "已保存本机预设，未修改探针。"
        } else {
            "已删除本机预设，未修改探针。"
        }))
    }

    pub fn state(&self) -> Result<State> {
        let mut warning = String::new();
        let profiles = profiles::load(&self.home).unwrap_or_else(|e| {
            warning = format!("未加载自定义地址，已保留原文件。{e:#}");
            profiles::defaults()
        });
        let ports = self.host.scan()?;
        let mut devices = Vec::new();
        for p in &ports {
            let mut d = Device {
                serial: p.serial.clone(),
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
                ensure!(config::serial_ok(&p.serial), "USB 序列号无效。");
                ensure!(
                    ports.iter().filter(|x| x.serial == p.serial).count() == 1,
                    "发现重复序列号或挂载盘，请只连接一支探针。"
                );
                p.verify_marker()?;
                let cfg = config::parse(&p.bytes()?)?;
                d.mode = cfg.mode;
                d.id = cfg.id;
                d.rate = cfg.rate;
                ensure!(d.mode == "master", "仅无线主机可写，当前为 {}。", d.mode);
                ensure!(!p.readonly, "配置盘为只读。");
                d.undo_id = files::previous(&self.backups(&d.serial), &d.id).unwrap_or_default();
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
            auto_restart: self.enabled()?,
            warning,
        })
    }

    fn confirm(&self, p: &Port) -> Result<()> {
        let ports = self.host.scan()?;
        let mut matches = ports.iter().filter(|x| x.serial == p.serial);
        ensure!(
            matches.next() == Some(p) && matches.next().is_none() && !p.readonly,
            "探针身份或挂载盘已变化，已停止操作。请重新检测。"
        );
        p.verify_marker()
    }

    pub fn cycle(&self, d: &Device) -> Result<Outcome> {
        ensure!(
            d.ready && d.serial == d.port.serial && config::serial_ok(&d.serial),
            "无法确认可写主机。"
        );
        let _lock = files::session_lock(&self.home)?;
        let p = &d.port;
        self.confirm(p)?;
        let raw = p.bytes()?;
        let current = config::parse(&raw)?;
        ensure!(
            current.id == d.id && current.mode == "master",
            "配置已变化，已取消。"
        );
        self.host.plan_cycle(p)?;
        let (restart, message) = self.host.cycle(p, &raw);
        Ok(Outcome {
            changed: false,
            restart,
            message,
        })
    }
    pub fn switch(&self, d: &Device, target: &str, undo: bool, cycle: bool) -> Result<Outcome> {
        self.switch_impl(d, target, undo, cycle, true)
    }
    /// A machine-readable request must never wait for an interactive UAC prompt.
    pub fn unattended(&self, d: &Device, target: &str, undo: bool) -> Result<Outcome> {
        self.switch_impl(d, target, undo, false, false)
    }
    fn switch_impl(
        &self,
        d: &Device,
        target: &str,
        undo: bool,
        cycle: bool,
        prompt: bool,
    ) -> Result<Outcome> {
        let target = config::address(target)?;
        let p = &d.port;
        ensure!(
            d.ready && config::serial_ok(&p.serial) && p.serial == d.serial && !p.readonly,
            "探针当前不可写。{}",
            d.issue
        );
        if d.id == target {
            return Ok(Outcome::note(format!("当前已是 {target}，未写入或重启。")));
        }
        let _lock = files::session_lock(&self.home)?;
        let dir = self.backups(&p.serial);
        if undo {
            ensure!(
                files::previous(&dir, &d.id).as_deref() == Some(&target),
                "撤销记录已变化。"
            );
        } else if !profiles::defaults().iter().any(|x| x.id == target) {
            ensure!(
                profiles::load(&self.home)?.iter().any(|x| x.id == target),
                "该地址尚未保存。"
            );
        }
        let restart = prompt && self.enabled()?;
        self.confirm(p)?;
        if cycle {
            self.host.plan_cycle(p)?;
        }
        let old = p.bytes()?;
        let cfg = config::parse(&old)?;
        ensure!(
            cfg.mode == "master" && cfg.id == d.id,
            "无线模式或当前 ID 已变化，请刷新后再试。"
        );
        let mut expected = old.clone();
        expected[cfg.offset..cfg.offset + 8].copy_from_slice(target.as_bytes());

        let mut file = files::locked_conf(p)?;
        self.confirm(p)?;
        ensure!(files::read_fd(&mut file, 4096)? == old, "配置已变化。");
        let backup = files::backup(&dir, &d.id, &target, &old)?;
        self.confirm(p)?;
        ensure!(
            files::read_fd(&mut file, 4096)? == old,
            "备份后配置发生变化。"
        );
        file.seek(SeekFrom::Start(cfg.offset as u64))?;
        // A single eight-byte write. A partial write is never retried.
        (|| -> Result<()> {
            ensure!(file.write(target.as_bytes())? == 8, "写入长度不足。");
            file.sync_all()?;
            drop(file);
            self.confirm(p)?;
            ensure!(p.bytes()? == expected, "关闭文件后回读不一致。");
            Ok(())
        })()
        .with_context(|| {
            format!(
                "写入后未完成校验，请重新核对 ID。原文件备份在 {}",
                backup.display()
            )
        })?;

        let (status, text) = if cycle {
            self.host.cycle(p, &expected)
        } else if self.host.can_restart() && !restart {
            (
                "disabled",
                "请重新插拔主机使配置生效。无线目标尚未确认。".into(),
            )
        } else {
            self.host.after_write(p, &expected)
        };
        Ok(Outcome {
            changed: true,
            message: format!("已写入并校验 {target}。{text}"),
            restart: status,
        })
    }
}

#[cfg(test)]
mod tests;
