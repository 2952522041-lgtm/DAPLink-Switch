//! The only accepted target is the physical parent of the selected disk.
use crate::{engine::Host, files::Port};
use anyhow::{ensure, Result};

pub fn parent_serial(id: &str) -> Option<String> {
    let upper = id.to_ascii_uppercase();
    let serial = upper
        .strip_prefix(r"USB\VID_FAED&PID_4874\")
        .or_else(|| upper.strip_prefix(r"USB\VID_FAED&PID_4873\"))?;
    crate::config::serial_ok(serial).then(|| serial.to_owned())
}

pub fn arguments(p: &Port) -> Result<String> {
    ensure!(
        parent_serial(&p.identity).as_ref() == Some(&p.serial),
        "无法确认完整的 USB 父设备实例 ID。"
    );
    Ok(format!("/restart-device \"{}\"", p.identity))
}

pub fn current(host: &dyn Host, old: &Port) -> Result<Option<Port>> {
    let items = host.scan()?;
    let mut it = items.into_iter().filter(|p| p.serial == old.serial);
    let p = it.next();
    ensure!(
        it.next().is_none() && p.as_ref().is_none_or(|p| p.identity == old.identity),
        "USB 身份重复或有变化。"
    );
    Ok(p)
}

pub fn confirm(host: &dyn Host, old: &Port, raw: &[u8]) -> Result<String> {
    let args = arguments(old)?;
    ensure!(current(host, old)?.as_ref() == Some(old), "探针已变化。");
    old.verify_marker()?;
    ensure!(
        old.bytes()? == raw && crate::config::parse(raw)?.mode == "master",
        "配置已变化。"
    );
    Ok(args)
}

pub type Report = (&'static str, String);
pub fn observe(
    host: &dyn Host,
    old: &Port,
    raw: &[u8],
    code: u32,
    mut gone: bool,
    mut pause: impl FnMut(),
) -> Report {
    match code {
        0 => {}
        3010 | 1641 => {
            return (
                "deferred",
                "系统要求重启电脑，工具不会执行。请手动重新插拔探针。".into(),
            )
        }
        1223 | 5 => return ("denied", "未获得重启权限。请手动重新插拔。".into()),
        n => {
            return (
                "failed",
                format!("设备重启失败（Windows {n}），请手动重新插拔。"),
            )
        }
    }
    let mut hits = 0;
    let mut wrong = false;
    for i in 0..49 {
        if i > 0 {
            pause();
        }
        match current(host, old) {
            Ok(None) => {
                gone = true;
                hits = 0;
            }
            Ok(Some(p)) => {
                if old.arrival != 0 && p.arrival > old.arrival {
                    gone = true;
                }
                if p.verify_marker().is_err() {
                    hits = 0;
                    continue;
                }
                match p.bytes() {
                    Ok(actual) if actual == raw => hits += 1,
                    Ok(_) => {
                        hits = 0;
                        wrong = true;
                    }
                    Err(_) => hits = 0,
                }
                if hits >= 3 && gone {
                    return (
                        "reconnected",
                        "USB 已重连，配置回读一致。无线目标尚未确认，仍连旧设备时需重新上电。"
                            .into(),
                    );
                }
                if hits >= 3 && i >= 10 {
                    return ("unconfirmed","Windows 报告成功，回读一致。未观察到断开重连，请核对目标，必要时重新插拔。".into());
                }
            }
            Err(_) => {
                hits = 0;
                wrong = true;
            }
        }
    }
    if wrong {
        (
            "mismatch",
            "重启后未能核对探针或原始配置，请检查设备和本机备份。".into(),
        )
    } else {
        (
            "timeout",
            "等待重新连接超时。请手动重新插拔并核对 ID。".into(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::Demo;
    use std::cell::Cell;
    struct Stub(Port, Cell<u8>);
    impl Host for Stub {
        fn label(&self) -> &'static str {
            "mock"
        }
        fn scan(&self) -> Result<Vec<Port>> {
            let i = self.1.get();
            if i > 0 {
                self.1.set(i - 1);
                Ok(vec![])
            } else {
                Ok(vec![self.0.clone()])
            }
        }
    }
    #[test]
    fn only_exact_physical_instance() {
        for id in [
            r"USB\VID_FAED&PID_4874&MI_00\AABBCCDD",
            r"USBSTOR\VID_FAED&PID_4874\AABBCCDD",
            r"USB\VID_FAED&PID_4872\AABBCCDD",
            r"USB\VID_FAED&PID_4873\*",
            r"USB\VID_FAED&PID_4874\AABBCCDD /reboot",
            r"USB\ROOT_HUB30\AABBCCDD",
        ] {
            assert!(parent_serial(id).is_none());
        }
        let p = Port {
            serial: "AABBCCDD".into(),
            identity: r"USB\VID_FAED&PID_4873\AABBCCDD".into(),
            ..Default::default()
        };
        assert_eq!(
            arguments(&p).unwrap(),
            r#"/restart-device "USB\VID_FAED&PID_4873\AABBCCDD""#
        );
        assert!(arguments(&Port {
            serial: "AAAAAAAA".into(),
            ..p
        })
        .is_err());
    }
    #[test]
    fn restarting_needs_reconnection_and_readback() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let mut p = Demo::create(tmp.path())?.scan()?.remove(0);
        p.identity = r"USB\VID_FAED&PID_4874\0000DEAD".into();
        p.arrival = 1;
        let raw = p.bytes()?;
        let mut stub = Stub(p.clone(), Cell::new(0));
        assert!(confirm(&stub, &p, &raw).is_ok());
        assert!(confirm(&stub, &p, b"bad").is_err());
        assert_eq!(observe(&stub, &p, &raw, 0, false, || {}).0, "unconfirmed");
        stub.1.set(1);
        assert_eq!(observe(&stub, &p, &raw, 0, false, || {}).0, "reconnected");
        stub.0.arrival = 2;
        assert_eq!(observe(&stub, &p, &raw, 0, false, || {}).0, "reconnected");
        assert_eq!(observe(&stub, &p, b"bad", 0, true, || {}).0, "mismatch");
        for (n, label) in [(1223, "denied"), (3010, "deferred"), (1, "failed")] {
            assert_eq!(observe(&stub, &p, &raw, n, false, || {}).0, label);
        }
        stub.1.set(60);
        assert_eq!(observe(&stub, &p, &raw, 0, false, || {}).0, "timeout");
        Ok(())
    }
}
