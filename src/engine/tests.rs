use super::*;
use std::cell::Cell;

#[derive(Default)]
struct Fake {
    ports: Vec<Port>,
    calls: Cell<usize>,
    change_at: usize,
    break_at: usize,
}
impl Host for Fake {
    fn label(&self) -> &'static str {
        "测试"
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
fn switch_backup_preserve_and_undo() -> Result<()> {
    let (tmp, fake) = setup()?;
    let e = Engine {
        home: tmp.path().join("测试 空间"),
        host: &fake,
    };
    let d = &e.state()?.devices.remove(0);
    let orig = d.port.bytes()?;
    assert!(d.ready);
    assert!(!e.switch(d, &d.id, false)?.changed);
    assert!(!e.home.exists());
    let out = e.switch(d, "375f0497", false)?;
    assert!(out.changed);
    assert!(out.message.contains("手动重新插拔"));
    let dir = e.backups(&d.serial);
    let path = fs::read_dir(&dir)?.next().unwrap()?.path();
    assert_eq!(fs::read(path)?, orig);
    let now = String::from_utf8(d.port.bytes()?)?;
    assert_eq!(
        now,
        String::from_utf8(orig.clone())?.replace("1af12ab4", "375f0497")
    );
    assert!(e.switch(d, "1af12ab7", false).is_err());
    let after = &e.state()?.devices.remove(0);
    assert_eq!(after.undo_id, d.id);
    fs::write(d.port.path(), now.replace("rate=2M", "rate=1M"))?;
    let reverted = e.switch(after, &after.undo_id, true)?;
    assert!(reverted.changed);
    assert!(reverted.message.contains("手动重新插拔"));
    assert_eq!(
        String::from_utf8(d.port.bytes()?)?,
        String::from_utf8(orig)?.replace("rate=2M", "rate=1M")
    );
    assert_eq!(e.state()?.devices[0].undo_id, "375f0497");
    Ok(())
}

#[test]
fn no_probe_for_profile_edits() -> Result<()> {
    let (tmp, h) = setup()?;
    let e = Engine {
        home: tmp.path().join("state"),
        host: &h,
    };
    e.edit("自定义", Some("FFFFFFFF"))?;
    e.edit("自定义", None)?;
    assert_eq!(h.calls.get(), 0);
    Ok(())
}

#[test]
fn disconnect_after_backup_blocks_write() -> Result<()> {
    let (tmp, mut h) = setup()?;
    h.break_at = 4;
    let e = Engine {
        home: tmp.path().join("state"),
        host: &h,
    };
    let d = e.state()?.devices.remove(0);
    let before = d.port.bytes()?;
    assert!(e.switch(&d, "375f0497", false).is_err());
    assert_eq!(d.port.bytes()?, before);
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
        assert!(e.switch(&d, "375f0497", false).is_err());
        assert_eq!(fs::read(&f)?, data.as_bytes());
    }
    fs::write(&f, orig)?;
    fs::write(h.ports[0].root.join("README.TXT"), "other")?;
    assert!(!e.state()?.devices[0].ready);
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
        let err = e.switch(d, "1af12ab7", false).unwrap_err();
        if step < 5 {
            assert_eq!(d.port.bytes()?, before);
        } else {
            assert!(err.to_string().contains("备份"));
            assert_eq!(
                files::previous(&e.backups(&d.serial), "1af12ab7"),
                Some("1af12ab4".into())
            );
        }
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
    assert!(e.switch(d, "11223344", false).is_err());
    assert!(e.switch(d, "375f0497", true).is_err());
    {
        let _held = files::session_lock(&e.home)?;
        assert!(e.switch(d, "1af12ab7", false).is_err());
    }
    fs::write(e.home.join("backups"), "unavailable")?;
    assert!(e.switch(d, "1af12ab7", false).is_err());
    assert_eq!(d.port.bytes()?, old);
    Ok(())
}
