//! Synthetic sysfs and mountinfo only. No real block nodes or sudo calls.
use super::*;
use crate::engine::Demo;
use std::os::unix::fs::symlink;

const SN: &str = "0123ABCD";
const UID: u32 = 1000;

struct Fixture {
    tmp: tempfile::TempDir,
    sys: PathBuf,
    table: PathBuf,
    dev: u64,
}

impl Fixture {
    fn new() -> Result<Self> {
        let tmp = tempfile::tempdir()?;
        let sys = tmp.path().join("sys");
        let table = tmp.path().join("mountinfo");
        fs::create_dir(&sys)?;
        fs::write(&table, "")?;
        let dev = tmp.path().metadata()?.dev();
        let f = Self {
            tmp,
            sys,
            table,
            dev,
        };
        f.add("1-1", "sda", dev, SN)?;
        Ok(f)
    }

    fn add(&self, usb: &str, node: &str, dev: u64, serial: &str) -> Result<()> {
        let parent = self.tmp.path().join(usb);
        let path = parent.join("host/block").join(node);
        fs::create_dir_all(&path)?;
        fs::write(parent.join("idVendor"), "faed")?;
        fs::write(parent.join("idProduct"), "4873")?;
        fs::write(parent.join("serial"), serial)?;
        symlink(path, self.sys.join(key(dev)))?;
        Ok(())
    }

    fn volumes(&self) -> Volumes<'_> {
        Volumes {
            sys: &self.sys,
            table: &self.table,
            run: self.tmp.path(),
        }
    }

    fn managed(&self) -> PathBuf {
        self.tmp
            .path()
            .join("daplink-switch-1000-FAED-4873-0123ABCD-1-1")
    }

    fn mounted(&self, root: &Path) -> Result<()> {
        let demo = Demo::create(self.tmp.path())?;
        fs::rename(demo.0, root)?;
        fs::write(
            &self.table,
            format!(
                "52 2 {} / {} rw - vfat /dev/sda rw\n",
                key(self.dev),
                root.display()
            ),
        )?;
        Ok(())
    }
}

fn serial(sn: &str) -> Filter {
    Filter {
        serial: Some(sn.into()),
        ..Filter::default()
    }
}

#[test]
fn same_serial_different_ports_have_separate_mounts() -> Result<()> {
    let f = Fixture::new()?;
    f.add("1-2", "sdb", f.dev + 1, SN)?;
    let disks = candidates(&f.sys)?;
    assert!(select(&disks, &serial(SN)).is_err());
    let filter = Filter {
        bus_id: Some("1-2".into()),
        vid: Some("faed".into()),
        pid: Some("4873".into()),
        ..serial(SN)
    };
    assert_eq!(select(&disks, &filter)?.dev, f.dev + 1);
    assert_ne!(disks[0].usb.key()?, disks[1].usb.key()?);
    Ok(())
}

fn key(dev: u64) -> String {
    format!("{}:{}", libc::major(dev), libc::minor(dev))
}

#[test]
fn restart_only_restores_a_unique_unmounted_new_connection() -> Result<()> {
    let f = Fixture::new()?;
    f.add("1-2", "sdb", f.dev + 1, SN)?;
    let v = f.volumes();
    let mut disks = candidates(&f.sys)?;
    let old = Port {
        usb: disks[0].usb.clone(),
        connection: Some("before".into()),
        root: f.managed(),
        ..Default::default()
    };
    assert_eq!(v.root(&old.usb, UID)?, old.root);
    assert_ne!(v.root(&old.usb, UID + 1)?, old.root);
    disks[1].connection = Some("other port".into());
    assert_eq!(v.restart_disk(&old, &disks[1..])?, None);
    assert_eq!(v.restart_disk(&old, &disks)?, None);
    disks[0].connection = old.connection.clone();
    assert_eq!(v.restart_disk(&old, &disks)?, None);
    disks[0].connection = Some("after".into());
    assert_eq!(v.restart_disk(&old, &disks)?, Some(disks[0].clone()));
    disks.push(disks[0].clone());
    assert!(v.restart_disk(&old, &disks).is_err());
    disks.pop();
    f.mounted(&old.root)?;
    assert_eq!(v.restart_disk(&old, &disks)?, None);
    Ok(())
}

#[test]
fn select_whole_disk_or_unique_partition_by_usb_serial() -> Result<()> {
    let f = Fixture::new()?;
    assert_eq!(select(&candidates(&f.sys)?, &Filter::default())?.dev, f.dev);
    f.add("1-1", "sda/sda1", f.dev + 1, SN)?;
    let disks = candidates(&f.sys)?;
    assert_eq!(select(&disks, &Filter::default())?.dev, f.dev + 1);
    f.add("1-2", "sdb", f.dev + 2, "12345678")?;
    let disks = candidates(&f.sys)?;
    assert!(select(&disks, &Filter::default()).is_err());
    assert!(select(&disks, &serial("00000000")).is_err());
    assert_eq!(select(&disks, &serial(SN))?.dev, f.dev + 1);
    let msg = hint(&f.sys, &[]);
    assert!(msg.contains("--serial") && msg.contains(SN) && msg.contains("12345678"));
    f.add("1-1", "sda/sda2", f.dev + 3, SN)?;
    assert!(select(&candidates(&f.sys)?, &serial(SN)).is_err());
    fs::write(f.tmp.path().join("1-1/idProduct"), "1234")?;
    assert_eq!(
        select(&candidates(&f.sys)?, &Filter::default())?.usb.serial,
        "12345678"
    );
    fs::write(f.tmp.path().join("1-2/serial"), "../../oops")?;
    assert!(candidates(&f.sys)?.is_empty());
    assert!(hint(&f.sys, &[]).contains("usbipd"));
    Ok(())
}

#[test]
fn mount_reuse_and_unmount_only_the_dedicated_volume() -> Result<()> {
    let f = Fixture::new()?;
    let v = f.volumes();
    assert!(hint(&f.sys, &[]).contains("dap mount"));
    let result = v.change(Action::Mount, &serial(SN), UID, |op, b, root| {
        assert_eq!(op, Action::Mount);
        assert_eq!(b.dev, f.dev);
        assert_eq!(root, f.managed());
        f.mounted(root)
    })?;
    assert!(result.changed);
    let ports = super::super::scan(&fs::read(&f.table)?, &f.sys)?;
    assert_eq!(ports.len(), 1);
    assert!(hint(&f.sys, &ports).is_empty());
    let reused = v.change(Action::Mount, &Filter::default(), UID, |_, _, _| {
        panic!("already mounted")
    })?;
    assert!(!reused.changed);
    assert!(v
        .change(
            Action::Unmount,
            &Filter::default(),
            UID + 1,
            |_, _, _| panic!("other user")
        )
        .is_err());
    let result = v.change(Action::Unmount, &Filter::default(), UID, |op, _, root| {
        assert_eq!(op, Action::Unmount);
        assert_eq!(root, f.managed());
        fs::write(&f.table, "")?;
        Ok(())
    })?;
    assert!(result.changed);
    assert!(v
        .change(Action::Unmount, &Filter::default(), UID, |_, _, _| panic!(
            "already detached"
        ))
        .is_err());
    Ok(())
}

#[test]
fn mount_accepts_all_supported_modes_and_rejects_unknown_ones() -> Result<()> {
    let f = Fixture::new()?;
    let root = f.managed();
    f.mounted(&root)?;
    for mode in ["usb", "slave", "master", "unknown"] {
        fs::write(
            root.join("CONF.TXT"),
            format!("[base]\nmode={mode}\naddr=12345678\n"),
        )?;
        let result = f
            .volumes()
            .change(Action::Mount, &Filter::default(), UID, |_, _, _| {
                panic!("volume is already mounted")
            });
        assert_eq!(result.is_ok(), mode != "unknown", "{mode}");
    }
    Ok(())
}

#[test]
fn never_detach_external_or_replaced_mounts() -> Result<()> {
    let f = Fixture::new()?;
    let v = f.volumes();
    let external = f.tmp.path().join("external");
    f.mounted(&external)?;
    assert!(
        !v.change(Action::Mount, &Filter::default(), UID, |_, _, _| panic!(
            "external"
        ))
        .unwrap()
        .changed
    );
    assert!(v
        .change(Action::Unmount, &Filter::default(), UID, |_, _, _| panic!(
            "external"
        ))
        .is_err());
    fs::write(&f.table, "")?;
    let err = v
        .change(Action::Mount, &Filter::default(), UID, |op, _, root| {
            assert_eq!(op, Action::Mount, "replacement must not be detached");
            fs::write(
                &f.table,
                format!(
                    "73 2 {} / {} rw - vfat /dev/sdb rw\n",
                    key(f.dev + 1),
                    root.display()
                ),
            )?;
            Ok(())
        })
        .unwrap_err();
    assert!(err.to_string().contains("手动核对"));
    Ok(())
}

#[test]
fn invalid_new_mount_rolls_back_and_reports_cleanup_errors() -> Result<()> {
    for fail_cleanup in [false, true] {
        let f = Fixture::new()?;
        let mut calls = Vec::new();
        let err = f
            .volumes()
            .change(Action::Mount, &Filter::default(), UID, |op, _, root| {
                calls.push(op);
                match op {
                    Action::Mount => {
                        f.mounted(root)?;
                        fs::write(root.join("CONF.TXT"), "invalid")?;
                    }
                    Action::Unmount if fail_cleanup => bail!("busy"),
                    Action::Unmount => fs::write(&f.table, "")?,
                }
                Ok(())
            })
            .unwrap_err();
        assert_eq!(calls, [Action::Mount, Action::Unmount]);
        let msg = err.to_string();
        assert_eq!(msg.contains("已卸载"), !fail_cleanup);
        assert_eq!(msg.contains("busy"), fail_cleanup);
    }
    Ok(())
}

#[test]
fn privileged_arguments_are_bounded_and_scripts_never_prompt() {
    let device = Path::new("/dev/sda1");
    let target = Path::new("/run/daplink-switch-1000-FAED-4873-0123ABCD-1-1");
    let cmd = command(Action::Mount, device, target, UID, 1200, false);
    assert_eq!(cmd.get_program(), "/usr/bin/sudo");
    let args = cmd.get_args().collect::<Vec<_>>();
    assert_eq!(args[0], "-n");
    assert!(args.contains(&"/usr/bin/mount".as_ref()));
    assert!(args.contains(&"vfat,exfat".as_ref()));
    assert!(args.contains(&"rw,nosuid,nodev,noexec,uid=1000,gid=1200,umask=077".as_ref()));
    assert_eq!(
        args[args.len() - 2..],
        [device.as_os_str(), target.as_os_str()]
    );
    let cmd = command(Action::Unmount, device, target, UID, 1200, true);
    assert_eq!(
        cmd.get_args().collect::<Vec<_>>(),
        ["--", "/usr/bin/umount", "-i", target.to_str().unwrap()]
    );
}
