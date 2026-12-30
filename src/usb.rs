//! USB identity comes only from enumeration. User filters never supply a path.
use crate::config;
use anyhow::{ensure, Result};
use serde::Serialize;
use std::fmt;

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct Usb {
    pub serial: String,
    pub vid: String,
    pub pid: String,
    pub bus_id: String,
}

impl Usb {
    pub fn probe(vid: &str, pid: &str, serial: &str, bus_id: &str) -> Option<Self> {
        if !vid.eq_ignore_ascii_case("faed")
            || !matches!(pid, "4873" | "4874")
            || !config::serial_ok(serial)
        {
            return None;
        }
        Some(Self {
            serial: serial.to_ascii_uppercase(),
            vid: "FAED".into(),
            pid: pid.into(),
            bus_id: bus_id.to_ascii_lowercase(),
        })
    }

    // The same four components isolate backups and Linux mount points.
    pub fn key(&self) -> Result<String> {
        ensure!(
            Self::probe(&self.vid, &self.pid, &self.serial, &self.bus_id).as_ref() == Some(self)
                && valid_bus_id(&self.bus_id),
            "无法确认 USB 身份或位置，请检查 Bus ID。"
        );
        Ok(format!(
            "{}-{}-{}-{}",
            self.vid, self.pid, self.serial, self.bus_id
        ))
    }

    #[cfg(any(windows, test))]
    pub fn windows(parent: &str, location: &str) -> Option<Self> {
        let id = parent.to_ascii_uppercase();
        let (pid, serial) = id.strip_prefix(r"USB\VID_FAED&PID_")?.split_once('\\')?;
        let location = location.to_ascii_lowercase();
        let bus_id = location
            .strip_prefix("port_#")
            .and_then(|s| s.split_once(".hub_#"))
            .and_then(|(port, hub)| {
                let port = port.parse::<u16>().ok()?;
                let hub = hub.parse::<u16>().ok()?;
                (port != 0 && hub != 0).then(|| format!("{hub}-{port}"))
            })
            .unwrap_or_default();
        Self::probe("faed", pid, serial, &bus_id)
    }
}

impl fmt::Display for Usb {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let bus = if self.bus_id.is_empty() {
            "?"
        } else {
            &self.bus_id
        };
        write!(
            f,
            "{}:{}  SN {}  Bus {}",
            self.vid, self.pid, self.serial, bus
        )
    }
}

fn valid_bus_id(s: &str) -> bool {
    (1..=48).contains(&s.len())
        && s.bytes()
            .all(|c| c.is_ascii_hexdigit() || matches!(c, b'-' | b'.'))
        && s.as_bytes()[0].is_ascii_hexdigit()
        && s.as_bytes()[s.len() - 1].is_ascii_hexdigit()
}

#[derive(Debug, Default, PartialEq)]
pub struct Filter {
    serial: Option<String>,
    vid: Option<String>,
    pid: Option<String>,
    bus_id: Option<String>,
}

impl Filter {
    pub fn set(&mut self, option: &str, value: &str) -> Result<()> {
        let (slot, valid) = match option {
            "--serial" | "-s" => (&mut self.serial, config::serial_ok(value)),
            "--busid" => (&mut self.bus_id, valid_bus_id(value)),
            "--vid" | "--pid" => (
                if option == "--vid" {
                    &mut self.vid
                } else {
                    &mut self.pid
                },
                value.len() == 4 && value.bytes().all(|b| b.is_ascii_hexdigit()),
            ),
            _ => anyhow::bail!("未知 USB 选项。"),
        };
        ensure!(slot.is_none() && valid, "{option} 参数无效或重复。");
        *slot = Some(value.to_owned());
        Ok(())
    }

    pub fn active(&self) -> bool {
        self != &Self::default()
    }

    pub fn matches(&self, usb: &Usb) -> bool {
        [
            (&self.serial, &usb.serial),
            (&self.vid, &usb.vid),
            (&self.pid, &usb.pid),
            (&self.bus_id, &usb.bus_id),
        ]
        .into_iter()
        .all(|(want, actual)| want.as_ref().is_none_or(|s| s.eq_ignore_ascii_case(actual)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn usb_locations_and_filters() {
        let usb = Usb::windows(r"usb\vid_faed&pid_4874\aabbccdd", "Port_#0002.Hub_#0005").unwrap();
        assert_eq!(usb.key().unwrap(), "FAED-4874-AABBCCDD-5-2");
        assert!(Usb::windows(r"USB\VID_FAED&PID_4873\AABBCCDD", "")
            .unwrap()
            .key()
            .is_err());
        let mut f = Filter::default();
        for (opt, value) in [
            ("--serial", "aabbccdd"),
            ("--pid", "4874"),
            ("--vid", "faed"),
            ("--busid", "5-2"),
        ] {
            f.set(opt, value).unwrap();
            assert!(f.matches(&usb));
            assert!(f.set(opt, value).is_err());
        }
        for bus in ["1-2.1", "00100000", ""] {
            let other = Usb::probe("FAED", "4874", "AABBCCDD", bus).unwrap();
            assert!(!f.matches(&other));
        }
        for bad in ["", "../etc", "12/3", "."] {
            assert!(Filter::default().set("--busid", bad).is_err());
            assert!(Usb::probe("faed", "4873", "ABCDEF01", bad)
                .unwrap()
                .key()
                .is_err());
        }
    }
}
