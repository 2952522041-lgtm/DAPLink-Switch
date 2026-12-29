//! Only accept actual FAT block devices. Walk from major:minor to the nearest USB parent.
use crate::{config, engine::Host, files::Port};
use anyhow::{Context, Result};
use std::{
    fs,
    os::unix::ffi::OsStringExt,
    path::{Path, PathBuf},
};

pub struct System;
impl Host for System {
    fn label(&self) -> &'static str {
        "Linux USB"
    }
    fn scan(&self) -> Result<Vec<Port>> {
        scan(
            &fs::read("/proc/self/mountinfo").context("无法读取 Linux 挂载信息。")?,
            Path::new("/sys/dev/block"),
        )
    }
}
pub fn home() -> Result<PathBuf> {
    Ok(
        PathBuf::from(std::env::var_os("HOME").context("缺少 HOME。")?)
            .join(".local/state/daplink-switch"),
    )
}

fn decode(bytes: &[u8]) -> Option<PathBuf> {
    let mut buf = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\' {
            let oct = std::str::from_utf8(bytes.get(i + 1..i + 4)?).ok()?;
            buf.push(u8::from_str_radix(oct, 8).ok()?);
            i += 4;
        } else {
            buf.push(bytes[i]);
            i += 1;
        }
    }
    let path = PathBuf::from(std::ffi::OsString::from_vec(buf));
    path.is_absolute().then_some(path)
}

fn from_mount(line: &[u8], sys: &Path) -> Option<Port> {
    let f: Vec<_> = line.split(|b| *b == b' ').collect();
    let sep = f.iter().position(|v| *v == b"-")?;
    if sep < 6
        || f.len() < sep + 4
        || f[3] != b"/"
        || !matches!(f[sep + 1], b"vfat" | b"msdos" | b"exfat")
    {
        return None;
    }
    let key = std::str::from_utf8(f[2]).ok()?;
    let (major, minor) = key.split_once(':')?;
    let dev = libc::makedev(major.parse().ok()?, minor.parse().ok()?);
    let block = fs::canonicalize(sys.join(key)).ok()?;
    let usb = block.ancestors().find(|d| d.join("idVendor").is_file())?;
    let field = |name: &str| {
        fs::read_to_string(usb.join(name))
            .ok()
            .map(|s| s.trim().to_ascii_lowercase())
    };
    if field("idVendor")? != "faed" || !matches!(field("idProduct")?.as_str(), "4873" | "4874") {
        return None;
    }
    let serial = field("serial")?.to_ascii_uppercase();
    if !config::serial_ok(&serial) {
        return None;
    }
    let ro = |x: &[u8]| x.split(|b| *b == b',').any(|v| v == b"ro");
    Some(Port {
        root: decode(f[4])?,
        serial,
        identity: block.to_string_lossy().into_owned(),
        arrival: std::str::from_utf8(f[0]).ok()?.parse().ok()?,
        dev: Some(dev as u64),
        readonly: ro(f[5]) || ro(f[sep + 3]),
    })
}

fn scan(mounts: &[u8], sys: &Path) -> Result<Vec<Port>> {
    anyhow::ensure!(
        sys.is_dir(),
        "找不到 sysfs 块设备目录。请检查 Linux 的 USB 存储支持。"
    );
    Ok(mounts
        .split(|b| *b == b'\n')
        .filter_map(|line| from_mount(line, sys))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::{Demo, Engine};
    use std::os::unix::{fs::symlink, fs::MetadataExt};
    #[test]
    fn mount_identity_and_volume_device_guard() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let sys = tmp.path().join("sys");
        let usb = tmp.path().join("usb");
        let block = usb.join("host/block/sdb/sdb1");
        fs::create_dir_all(&block)?;
        fs::create_dir(&sys)?;
        fs::write(usb.join("idVendor"), "FAED\n")?;
        fs::write(usb.join("idProduct"), "4874\n")?;
        fs::write(usb.join("serial"), "0000DeAf\n")?;
        let demo = Demo::create(tmp.path())?;
        let dev = demo.0.metadata()?.dev();
        let num = format!("{}:{}", libc::major(dev), libc::minor(dev));
        symlink(&block, sys.join(&num))?;
        let mount = demo.0.to_str().unwrap().replace(' ', r"\040");
        let m = format!("52 2 {num} / {mount} rw,nosuid,nodev shared:3 - vfat /dev/sdb1 rw\n");
        let ps = scan(m.as_bytes(), &sys)?;
        assert_eq!(ps.len(), 1);
        assert_eq!(ps[0].serial, "0000DEAF");
        assert_eq!(ps[0].root, demo.0);
        let mut p = ps[0].clone();
        p.verify_marker()?;
        p.dev = Some(dev + 1);
        assert!(p.bytes().is_err());
        assert!(scan(m.replace("vfat", "ext4").as_bytes(), &sys)?.is_empty());
        assert!(scan(m.replace("rw,", "ro,").as_bytes(), &sys)?[0].readonly);
        assert!(scan(m.replace(" / ", " /dir ").as_bytes(), &sys)?.is_empty());
        struct Fake<'a>(&'a str, &'a Path);
        impl Host for Fake<'_> {
            fn label(&self) -> &'static str {
                "fake"
            }
            fn scan(&self) -> Result<Vec<Port>> {
                scan(self.0.as_bytes(), self.1)
            }
        }
        let h = Fake(&m, &sys);
        let e = Engine {
            home: tmp.path().join("local"),
            host: &h,
        };
        let state = e.state()?;
        e.switch(&state.devices[0], "1af12ab7", false, false)?;
        assert_eq!(e.state()?.devices[0].id, "1af12ab7");
        fs::write(usb.join("idVendor"), "abcd")?;
        assert!(scan(m.as_bytes(), &sys)?.is_empty());
        Ok(())
    }
    #[test]
    fn symlinks_are_never_opened() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let demo = Demo::create(tmp.path())?;
        let p = demo.scan()?.remove(0);
        fs::rename(p.path(), demo.0.join("real"))?;
        symlink("real", p.path())?;
        assert!(p.bytes().is_err());
        assert!(crate::files::locked_conf(&p).is_err());
        Ok(())
    }
}
