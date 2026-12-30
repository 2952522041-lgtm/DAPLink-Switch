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

#[derive(clap::Args, Debug, Default, PartialEq)]
#[command(next_help_heading = "USB 筛选")]
pub struct Filter {
    /// 完整 USB 序列号，8–32 位十六进制
    #[arg(short, long, value_parser = parse_serial)]
    pub serial: Option<String>,
    /// 本机 USB 位置，见 dap status
    #[arg(long = "busid", value_name = "BUSID", value_parser = parse_bus_id)]
    pub bus_id: Option<String>,
    /// 厂商 ID，4 位十六进制
    #[arg(long, value_parser = parse_id)]
    pub vid: Option<String>,
    /// 产品 ID，4 位十六进制
    #[arg(long, value_parser = parse_id)]
    pub pid: Option<String>,
}

fn parse_serial(value: &str) -> Result<String> {
    ensure!(config::serial_ok(value), "序列号必须是 8–32 位十六进制数。");
    Ok(value.to_owned())
}

fn parse_bus_id(value: &str) -> Result<String> {
    ensure!(valid_bus_id(value), "USB 位置无效，请用 dap status 核对。");
    Ok(value.to_owned())
}

fn parse_id(value: &str) -> Result<String> {
    ensure!(
        value.len() == 4 && value.bytes().all(|b| b.is_ascii_hexdigit()),
        "USB ID 必须是 4 位十六进制数。"
    );
    Ok(value.to_owned())
}

impl Filter {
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
        let f = Filter {
            serial: Some("aabbccdd".into()),
            vid: Some("faed".into()),
            pid: Some("4874".into()),
            bus_id: Some("5-2".into()),
        };
        assert!(f.matches(&usb));
        for bus in ["1-2.1", "00100000", ""] {
            let other = Usb::probe("FAED", "4874", "AABBCCDD", bus).unwrap();
            assert!(!f.matches(&other));
        }
        for bad in ["", "../etc", "12/3", "."] {
            assert!(parse_bus_id(bad).is_err());
            assert!(Usb::probe("faed", "4873", "ABCDEF01", bad)
                .unwrap()
                .key()
                .is_err());
        }
    }
}
