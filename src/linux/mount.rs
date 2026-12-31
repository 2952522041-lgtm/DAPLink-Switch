//! Linux volume management. Discovery and status never invoke sudo.
use super::{block, device_number, mounts, Block, Mount, MOUNTINFO, SYS_BLOCK};
use crate::{
    config,
    engine::Outcome,
    files::Port,
    usb::{Filter, Usb},
};
use anyhow::{bail, ensure, Context, Result};
use std::{
    fs,
    io::{self, IsTerminal},
    os::unix::fs::{FileTypeExt, MetadataExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

const NO_DISK: &str = "未发现匹配的 V208 配置盘。WSL 2 请先用 usbipd 转发设备。";

fn candidates(sys: &Path) -> Result<Vec<Block>> {
    let mut disks = Vec::new();
    for entry in fs::read_dir(sys).context("无法枚举 Linux 块设备。")? {
        let name = entry?.file_name();
        if let Some(disk) = name
            .to_str()
            .and_then(device_number)
            .and_then(|dev| block(sys, dev))
        {
            disks.push(disk);
        }
    }
    // A FAT volume may occupy either a whole disk or a partition, never guess
    // between the parent disk and its partitions.
    let parents: Vec<_> = disks
        .iter()
        .filter_map(|b| b.path.parent().map(Path::to_owned))
        .collect();
    disks.retain(|b| !parents.contains(&b.path));
    disks.sort_by(|a, b| {
        a.usb
            .serial
            .cmp(&b.usb.serial)
            .then(a.usb.bus_id.cmp(&b.usb.bus_id))
    });
    Ok(disks)
}

pub(super) fn hint(sys: &Path, ports: &[Port]) -> String {
    let Ok(disks) = candidates(sys) else {
        return "无法枚举配置盘，请检查 Linux 的 USB 存储支持。".into();
    };
    let missing: Vec<_> = disks
        .iter()
        .filter(|d| !ports.iter().any(|p| p.dev == Some(d.dev)))
        .map(|d| d.usb.to_string())
        .collect();
    match missing.as_slice() {
        [] if ports.is_empty() => NO_DISK.into(),
        [] => String::new(),
        [one] if disks.len() == 1 => format!("请运行 dap mount。未挂载 {one}"),
        _ => format!(
            "请用 dap mount --busid 或 --serial 指定烧录器主机。未挂载 {}",
            missing.join("、")
        ),
    }
}

fn select(disks: &[Block], filter: &Filter) -> Result<Block> {
    let mut choices = disks.iter().filter(|b| filter.matches(&b.usb));
    let first = choices.next().context(NO_DISK)?;
    ensure!(
        choices.next().is_none(),
        "匹配多支探针或多个分区，请用 --busid 等条件唯一指定设备。可选 {}",
        disks
            .iter()
            .map(|b| b.usb.to_string())
            .collect::<Vec<_>>()
            .join("、")
    );
    first.usb.key()?;
    Ok(first.clone())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Mount,
    Unmount,
}

struct Volumes<'a> {
    sys: &'a Path,
    table: &'a Path,
    run: &'a Path,
}

fn system() -> Volumes<'static> {
    Volumes {
        sys: Path::new(SYS_BLOCK),
        table: Path::new(MOUNTINFO),
        run: Path::new("/run"),
    }
}

impl Volumes<'_> {
    fn restart_disk(&self, old: &Port, disks: &[Block]) -> Result<Option<Block>> {
        if !disks.iter().any(|d| d.usb == old.usb) {
            return Ok(None);
        }
        let disk = select(disks, &exact(&old.usb))?;
        if old.connection.is_none()
            || disk.connection.is_none()
            || disk.connection == old.connection
            || self.lookup(&disk, &old.root)?.is_some()
        {
            return Ok(None);
        }
        Ok(Some(disk))
    }

    fn root(&self, usb: &Usb, uid: u32) -> Result<PathBuf> {
        Ok(self
            .run
            .join(format!("daplink-switch-{uid}-{}", usb.key()?)))
    }

    fn lookup(&self, disk: &Block, root: &Path) -> Result<Option<Mount>> {
        let table = fs::read(self.table).context("无法读取 Linux 挂载信息。")?;
        let mut entries = mounts(&table).filter(|m| m.dev == disk.dev || m.root == root);
        let Some(m) = entries.next() else {
            return Ok(None);
        };
        ensure!(
            entries.next().is_none() && m.dev == disk.dev && m.fat_volume,
            "配置盘或挂载点已被占用，无法确认唯一的 FAT 卷。"
        );
        Ok(Some(m))
    }

    fn verify(&self, disk: &Block, volume: &Mount) -> Result<()> {
        let p = volume
            .port(self.sys)
            .context("无法核对挂载盘的 USB 身份。")?;
        ensure!(
            p.usb == disk.usb
                && p.connection == disk.connection
                && Path::new(&p.identity) == disk.path,
            "挂载盘的 USB 身份已变化。"
        );
        p.verify_marker()?;
        config::parse(&p.bytes()?)?;
        ensure!(!p.readonly, "配置盘为只读。");
        Ok(())
    }

    fn change(
        &self,
        action: Action,
        filter: &Filter,
        uid: u32,
        mut run: impl FnMut(Action, &Block, &Path) -> Result<()>,
    ) -> Result<Outcome> {
        let disk = select(&candidates(self.sys)?, filter)?;
        let sn = &disk.usb;
        let root = self.root(&disk.usb, uid)?;
        let current = self.lookup(&disk, &root)?;
        if let Some(m) = current {
            if action == Action::Mount {
                self.verify(&disk, &m)?;
                return Ok(Outcome::note(format!(
                    "{sn} 已挂载到 {}。",
                    m.root.display()
                )));
            }
            ensure!(
                m.root == root,
                "{} 由其他工具挂载，请用原工具卸载。",
                m.root.display()
            );
            self.detach(&disk, &root, &m, &mut run)?;
            return Ok(Outcome {
                changed: true,
                message: format!("已卸载 {sn} 的配置盘。"),
                ..Default::default()
            });
        }
        ensure!(action == Action::Mount, "{sn} 尚未挂载。");
        run(Action::Mount, &disk, &root)?;
        let mounted = self
            .lookup(&disk, &root)
            .with_context(|| format!("挂载后无法确认 {}，请手动核对。", root.display()))?
            .filter(|m| m.root == root)
            .context("未在专用挂载点找到目标盘，请手动核对。")?;
        if let Err(err) = self.verify(&disk, &mounted) {
            match self.detach(&disk, &root, &mounted, &mut run) {
                Ok(()) => bail!("挂载校验失败，已卸载。{err:#}"),
                Err(e) => bail!(
                    "挂载校验失败。{err:#} 未能卸载 {}，请手动核对。{e:#}",
                    root.display()
                ),
            }
        }
        Ok(Outcome {
            changed: true,
            message: format!("已将 {sn} 挂载到 {}。", root.display()),
            ..Default::default()
        })
    }

    fn detach(
        &self,
        disk: &Block,
        root: &Path,
        expected: &Mount,
        run: &mut impl FnMut(Action, &Block, &Path) -> Result<()>,
    ) -> Result<()> {
        ensure!(
            expected.root == root && self.lookup(disk, root)?.as_ref() == Some(expected),
            "挂载点已变化，已取消卸载。"
        );
        run(Action::Unmount, disk, root)?;
        ensure!(
            self.lookup(disk, root)?.is_none(),
            "卸载后仍检测到配置盘，请核对。"
        );
        Ok(())
    }
}

// Only kernel-provided device names and a fixed, root-controlled mount path
// reach the privileged commands. No shell, user paths or filesystem labels.
fn source(disk: &Block) -> Result<PathBuf> {
    let name = disk.path.file_name().context("缺少块设备名称。")?;
    let path = Path::new("/dev").join(name);
    let meta = path
        .symlink_metadata()
        .context("找不到配置盘的设备节点。")?;
    ensure!(
        meta.file_type().is_block_device() && meta.rdev() == disk.dev,
        "块设备身份已变化。"
    );
    Ok(path)
}

fn command(
    action: Action,
    device: &Path,
    root: &Path,
    uid: u32,
    gid: u32,
    interactive: bool,
) -> Command {
    let program = match action {
        Action::Mount => "/usr/bin/mount",
        Action::Unmount => "/usr/bin/umount",
    };
    let mut cmd = if uid == 0 {
        Command::new(program)
    } else {
        let mut sudo = Command::new("/usr/bin/sudo");
        if !interactive {
            sudo.arg("-n");
        }
        sudo.arg("--").arg(program);
        sudo
    };
    cmd.arg("-i"); // Do not delegate to filesystem-specific helpers.
    if action == Action::Mount {
        cmd.args(["--onlyonce", "--mkdir=0755", "-t", "vfat,exfat", "-o"])
            .arg(format!(
                "rw,nosuid,nodev,noexec,uid={uid},gid={gid},umask=077"
            ))
            .arg(device);
    }
    cmd.arg(root);
    cmd
}

pub fn change(action: Action, filter: &Filter, json: bool) -> Result<Outcome> {
    change_checked(action, filter, json, None)
}

fn change_checked(
    action: Action,
    filter: &Filter,
    json: bool,
    expected: Option<&Block>,
) -> Result<Outcome> {
    let volumes = system();
    // SAFETY: these calls only return the calling user's numeric IDs.
    let (uid, gid) = unsafe { (libc::getuid(), libc::getgid()) };
    let interactive = !json
        && io::stdin().is_terminal()
        && io::stdout().is_terminal()
        && io::stderr().is_terminal();
    volumes.change(action, filter, uid, |op, disk, root| {
        ensure!(
            expected.is_none_or(|d| d == disk)
                && block(volumes.sys, disk.dev).as_ref() == Some(disk),
            "设备已变化，请重新检测。"
        );
        let device = source(disk)?;
        if op == Action::Mount {
            match root.symlink_metadata() {
                Ok(meta) => ensure!(
                    meta.is_dir()
                        && meta.uid() == 0
                        && meta.mode() & 0o022 == 0
                        && fs::read_dir(root)?.next().is_none(),
                    "专用挂载点已被占用。"
                ),
                Err(e) if e.kind() == io::ErrorKind::NotFound => (),
                Err(e) => return Err(e).context("无法检查专用挂载点。"),
            }
        }
        let mut cmd = command(op, &device, root, uid, gid, interactive);
        if interactive {
            cmd.stdin(Stdio::inherit()).stderr(Stdio::inherit());
        }
        let out = cmd
            .output()
            .context("无法执行系统挂载命令，请检查 sudo 和 util-linux。")?;
        ensure!(
            out.status.success(),
            "系统{}失败，请检查权限和配置盘。{}",
            if op == Action::Mount {
                "挂载"
            } else {
                "卸载"
            },
            String::from_utf8_lossy(&out.stderr).trim()
        );
        Ok(())
    })
}

fn exact(usb: &Usb) -> Filter {
    Filter {
        vid: Some(usb.vid.clone()),
        pid: Some(usb.pid.clone()),
        serial: Some(usb.serial.clone()),
        bus_id: Some(usb.bus_id.clone()),
    }
}

// A reset removes the storage interface. Release only the verified volume,
// never force an unmount or prompt for credentials inside the TUI.
pub(crate) fn unmount_for_restart(port: &Port) -> Result<()> {
    let volumes = system();
    let filter = exact(&port.usb);
    let disk = select(&candidates(volumes.sys)?, &filter)?;
    let mounted = volumes
        .lookup(&disk, &port.root)?
        .context("配置盘已卸载。")?;
    ensure!(
        mounted.port(volumes.sys).as_ref() == Some(port),
        "配置盘已变化。"
    );
    if port.root == volumes.root(&port.usb, unsafe { libc::getuid() })? {
        change_checked(Action::Unmount, &filter, true, Some(&disk))?;
    } else {
        // Desktop mount. Ask UDisks under the caller's own permissions.
        let output = Command::new("/usr/bin/udisksctl")
            .args(["unmount", "--no-user-interaction", "--block-device"])
            .arg(source(&disk)?)
            .output()
            .context("无法用 udisksctl 卸载桌面配置盘。")?;
        ensure!(
            output.status.success(),
            "无法卸载配置盘，请检查权限和文件占用。"
        );
    }
    ensure!(
        block(volumes.sys, disk.dev).as_ref() == Some(&disk)
            && volumes.lookup(&disk, &port.root)?.is_none(),
        "卸载后无法确认 USB 连接或配置盘状态。"
    );
    Ok(())
}

// The desktop handles its own automounts. A dedicated dap mount needs to be
// restored explicitly, only once a new USB connection has a usable block node.
pub(crate) fn restore_after_restart(old: &Port) -> Result<()> {
    let volumes = system();
    if old.root != volumes.root(&old.usb, unsafe { libc::getuid() })? {
        return Ok(());
    }
    let Some(disk) = volumes.restart_disk(old, &candidates(volumes.sys)?)? else {
        return Ok(());
    };
    if source(&disk).is_err() {
        return Ok(());
    }
    let parent = super::usb_parent(&disk.path).context("无法确认重启后的 USB 父设备。")?;
    let info = nusb::DeviceInfo::from_sysfs_path(parent)?;
    ensure!(
        crate::control::matches_firmware(
            old,
            info.vendor_id(),
            info.product_id(),
            info.device_version()
        ),
        "重启后未识别到配套固件，已取消自动挂载。"
    );
    change_checked(Action::Mount, &exact(&old.usb), true, Some(&disk))
        .context("重启后未能恢复挂载，请运行 dap mount 并核对配置。")?;
    Ok(())
}

#[cfg(test)]
mod tests;
