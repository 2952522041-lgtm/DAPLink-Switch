use crate::{
    config,
    files::{self, Port},
    profiles::{self, Profile},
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

#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct State {
    pub profiles: Vec<Profile>,
    pub devices: Vec<Device>,
    pub warning: String,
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
    fn is_demo(&self) -> bool {
        true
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
        warning.push_str(&self.host.mount_hint(&ports));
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

    pub fn switch(&self, d: &Device, target: &str, undo: bool) -> Result<Outcome> {
        let target = config::address(target)?;
        let p = &d.port;
        ensure!(
            d.ready && config::serial_ok(&p.serial) && p.serial == d.serial && !p.readonly,
            "探针当前不可写。{}",
            d.issue
        );
        if d.id == target {
            return Ok(Outcome::note(format!(
                "当前配置已是 {target}，未重复写入。"
            )));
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
        self.confirm(p)?;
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

        let text = if self.host.is_demo() {
            "仅更新了临时副本，没有访问 USB。"
        } else if cfg!(windows) {
            "请手动重新插拔主机，再核对目标板。"
        } else {
            "请先卸载配置盘，再手动重新插拔主机。"
        };
        Ok(Outcome {
            changed: true,
            message: format!("已写入并校验 {target}。{text}"),
        })
    }
}

#[cfg(test)]
mod tests;
