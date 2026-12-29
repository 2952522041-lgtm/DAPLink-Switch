use super::*;
use std::cell::Cell;

#[derive(Default)]
struct Fake {
    ports: Vec<Port>,
    calls: Cell<usize>,
    restarts: Cell<usize>,
    cycles: Cell<usize>,
    cycle_supported: bool,
    change_at: usize,
    break_at: usize,
}
impl Host for Fake {
    fn label(&self) -> &'static str {
        "测试"
    }
    fn can_restart(&self) -> bool {
        true
    }
    fn plan_cycle(&self, _: &Port) -> Result<()> {
        ensure!(self.cycle_supported, "不支持该端口");
        Ok(())
    }
    fn cycle(&self, p: &Port, raw: &[u8]) -> (&'static str, String) {
        assert!(self.cycle_supported);
        assert_eq!(p.bytes().unwrap(), raw);
        self.cycles.set(self.cycles.get() + 1);
        ("unconfirmed", "模拟端口循环".into())
    }
    fn scan(&self) -> Result<Vec<Port>> {
        self.calls.set(self.calls.get() + 1);
        let mut ps = self.ports.clone();
        if self.calls.get() == self.change_at {
            ps[0].arrival += 1;
        }
        if self.calls.get() == self.break_at {
            ps.clear();
        }
        Ok(ps)
    }
    fn after_write(&self, p: &Port, data: &[u8]) -> (&'static str, String) {
        assert_eq!(p.bytes().unwrap(), data);
        self.restarts.set(self.restarts.get() + 1);
        ("cancelled", "模拟取消".into())
    }
}
fn setup() -> Result<(tempfile::TempDir, Fake)> {
    let tmp = tempfile::tempdir()?;
    let demo = Demo::create(tmp.path())?;
    Ok((
        tmp,
        Fake {
            ports: demo.scan()?,
            ..Default::default()
        },
    ))
}

#[test]
fn explicit_cycle_is_independent_of_pnp_and_does_not_rewrite() -> Result<()> {
    let (tmp, mut h) = setup()?;
    h.cycle_supported = true;
    let e = Engine {
        home: tmp.path().join("local"),
        host: &h,
    };
    e.set_restart(true)?;
    let d = e.state()?.devices.remove(0);
    let old = d.port.bytes()?;
    let status = e.cycle(&d)?;
    assert!(!status.changed);
    assert_eq!(status.code(), 3);
    assert_eq!(d.port.bytes()?, old);
    assert!(!e.backups(&d.serial).exists());
    assert_eq!(h.cycles.get(), 1);
    assert!(!e.switch(&d, &d.id, false, true)?.changed);
    assert_eq!(h.cycles.get(), 1);
    let res = e.switch(&d, "375f0497", false, true)?;
    assert!(res.changed);
    assert_eq!(res.code(), 3);
    assert_eq!(h.cycles.get(), 2);
    assert_eq!(h.restarts.get(), 0);
    assert!(e.cycle(&d).is_err());
    assert_eq!(h.cycles.get(), 2);
    Ok(())
}

#[test]
fn switch_backup_preserve_and_undo() -> Result<()> {
    let (tmp, fake) = setup()?;
    let e = Engine {
        home: tmp.path().join("测试 空间"),
        host: &fake,
    };
    let d = &e.state()?.devices.remove(0);
    let orig = d.port.bytes()?;
    assert!(d.ready);
    assert!(!e.switch(d, &d.id, false, false)?.changed);
    assert!(!e.home.exists());
    assert!(!e.state()?.auto_restart);
    e.set_restart(true)?;
    let out = e.switch(d, "375f0497", false, false)?;
    assert!(out.changed);
    assert_eq!(out.code(), 3);
    assert_eq!(fake.restarts.get(), 1);
    let dir = e.backups(&d.serial);
    let path = fs::read_dir(&dir)?.next().unwrap()?.path();
    assert_eq!(fs::read(path)?, orig);
    let now = String::from_utf8(d.port.bytes()?)?;
    assert_eq!(
        now,
        String::from_utf8(orig.clone())?.replace("1af12ab4", "375f0497")
    );
    assert!(e.switch(d, "1af12ab7", false, false).is_err());
    assert_eq!(fake.restarts.get(), 1);
    e.set_restart(false)?;
    let after = &e.state()?.devices.remove(0);
    assert_eq!(after.undo_id, d.id);
    fs::write(d.port.path(), now.replace("rate=2M", "rate=1M"))?;
    assert_eq!(
        e.switch(after, &after.undo_id, true, false)?.restart,
        "disabled"
    );
    assert_eq!(fake.restarts.get(), 1);
    assert_eq!(
        String::from_utf8(d.port.bytes()?)?,
        String::from_utf8(orig)?.replace("rate=2M", "rate=1M")
    );
    assert_eq!(e.state()?.devices[0].undo_id, "375f0497");
    e.set_restart(true)?;
    assert!(e.state()?.auto_restart);
    Ok(())
}

#[test]
fn no_probe_for_profile_edits_or_preferences() -> Result<()> {
    let (tmp, h) = setup()?;
    let e = Engine {
        home: tmp.path().join("state"),
        host: &h,
    };
    e.edit("自定义", Some("FFFFFFFF"))?;
    e.edit("自定义", None)?;
    e.set_restart(false)?;
    e.set_restart(true)?;
    assert_eq!(h.calls.get(), 0);
    Ok(())
}

#[test]
fn machine_mode_never_launches_uac() -> Result<()> {
    let (tmp, h) = setup()?;
    let e = Engine {
        home: tmp.path().join("state"),
        host: &h,
    };
    e.set_restart(true)?;
    let d = e.state()?.devices.remove(0);
    let out = e.unattended(&d, "375f0497", false)?;
    assert_eq!(out.restart, "disabled");
    assert!(out.changed);
    assert_eq!(h.restarts.get(), 0);
    assert!(e.state()?.auto_restart);
    Ok(())
}

#[test]
fn deny_duplicate_slave_wired_readonly_invalid_marker() -> Result<()> {
    let (tmp, mut h) = setup()?;
    let home = tmp.path().join("store");
    let f = h.ports[0].path();
    h.ports.push(h.ports[0].clone());
    assert!(Engine {
        host: &h,
        home: home.clone()
    }
    .state()?
    .devices
    .iter()
    .all(|d| !d.ready));
    h.ports.pop();
    h.ports[0].readonly = true;
    assert!(
        !Engine {
            host: &h,
            home: home.clone()
        }
        .state()?
        .devices[0]
            .ready
    );
    h.ports[0].readonly = false;
    let orig = fs::read(&f)?;
    let e = Engine { home, host: &h };
    for mode in ["slave", "usb", "bad"] {
        let data = format!("[base]\naddr=12345678\nmode={mode}\n");
        fs::write(&f, &data)?;
        let d = e.state()?.devices.remove(0);
        assert!(e.switch(&d, "375f0497", false, false).is_err());
        assert_eq!(fs::read(&f)?, data.as_bytes());
    }
    fs::write(&f, orig)?;
    fs::write(h.ports[0].root.join("README.TXT"), "other")?;
    assert!(!e.state()?.devices[0].ready);
    assert_eq!(h.restarts.get(), 0);
    Ok(())
}

#[test]
fn fail_closed_at_every_recheck() -> Result<()> {
    for step in 2..=5 {
        let (tmp, mut h) = setup()?;
        h.change_at = step;
        let e = Engine {
            home: tmp.path().join("state"),
            host: &h,
        };
        let d = &e.state()?.devices.remove(0);
        let before = d.port.bytes()?;
        let err = e.switch(d, "1af12ab7", false, false).unwrap_err();
        if step < 5 {
            assert_eq!(d.port.bytes()?, before);
        } else {
            assert!(err.to_string().contains("备份"));
            assert_eq!(
                files::previous(&e.backups(&d.serial), "1af12ab7"),
                Some("1af12ab4".into())
            );
        }
        assert_eq!(h.restarts.get(), 0);
    }
    Ok(())
}

#[test]
fn block_unsaved_target_failed_backup_and_parallel_writer() -> Result<()> {
    let (tmp, h) = setup()?;
    let e = Engine {
        home: tmp.path().join("state"),
        host: &h,
    };
    let d = &e.state()?.devices.remove(0);
    let old = d.port.bytes()?;
    assert!(e.switch(d, "11223344", false, false).is_err());
    assert!(e.switch(d, "375f0497", false, true).is_err());
    assert!(e.cycle(d).is_err());
    assert!(e.switch(d, "375f0497", true, false).is_err());
    {
        let _held = files::session_lock(&e.home)?;
        assert!(e.switch(d, "1af12ab7", false, false).is_err());
    }
    fs::write(e.home.join("backups"), "unavailable")?;
    assert!(e.switch(d, "1af12ab7", false, false).is_err());
    assert_eq!(d.port.bytes()?, old);
    assert_eq!(h.restarts.get(), 0);
    Ok(())
}
