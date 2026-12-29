use anyhow::{ensure, Context, Result};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Port {
    pub root: PathBuf,
    pub serial: String,
    pub identity: String,
    pub arrival: u64,
    pub dev: Option<u64>,
    pub readonly: bool,
}

impl Port {
    pub fn verify_marker(&self) -> Result<()> {
        let data = read(&self.root.join("README.TXT"), self.dev, 4096)?;
        ensure!(
            crate::config::marker(&data),
            "未读到 Horco CMSIS-DAP V208 标识。"
        );
        Ok(())
    }
    pub fn path(&self) -> PathBuf {
        self.root.join("CONF.TXT")
    }
    pub fn bytes(&self) -> Result<Vec<u8>> {
        read(&self.path(), self.dev, 4096)
    }
}

// A write handle never creates or truncates the probe's CONF.TXT.
fn open(path: &Path, write: bool, create_lock: bool, dev: Option<u64>) -> Result<File> {
    let mut opt = OpenOptions::new();
    opt.read(true).write(write).create(create_lock);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opt.mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::{
            FILE_FLAG_OPEN_REPARSE_POINT, FILE_FLAG_WRITE_THROUGH,
        };
        opt.custom_flags(
            FILE_FLAG_OPEN_REPARSE_POINT | if write { FILE_FLAG_WRITE_THROUGH } else { 0 },
        );
        if write {
            opt.share_mode(0);
        }
    }
    let file = opt
        .open(path)
        .with_context(|| format!("无法打开 {}", path.display()))?;
    let meta = file.metadata()?;
    ensure!(meta.is_file(), "仅允许访问普通文件。");
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        ensure!(
            meta.file_attributes() & 0x400 == 0 && dev.is_none(),
            "不允许重解析点。"
        );
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        ensure!(dev.is_none_or(|id| meta.dev() == id), "挂载卷已变化。");
        if write {
            // SAFETY: the descriptor is borrowed for this call and closed by File.
            use std::os::fd::AsRawFd;
            let rc = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
            if rc != 0 {
                return Err(std::io::Error::last_os_error())
                    .context("文件无法锁定，请检查是否有其他操作。");
            }
        }
    }
    Ok(file)
}

pub fn locked_conf(p: &Port) -> Result<File> {
    open(&p.path(), true, false, p.dev)
}
pub fn session_lock(home: &Path) -> Result<File> {
    fs::create_dir_all(home)?;
    let name = if cfg!(target_os = "macos") {
        "session.lock"
    } else {
        "switch.lock"
    };
    open(&home.join(name), true, true, None).context("另一窗口可能正在操作，请稍后再试。")
}

pub fn read_fd(f: &mut File, limit: usize) -> Result<Vec<u8>> {
    let size = f.metadata()?.len();
    ensure!((1..=limit as u64).contains(&size), "文件长度异常。");
    f.rewind()?;
    let mut data = Vec::with_capacity(size as usize);
    f.take(size + 1).read_to_end(&mut data)?;
    ensure!(
        data.len() as u64 == size && f.metadata()?.len() == size,
        "文件长度变化或读取不完整。"
    );
    Ok(data)
}

pub fn read(path: &Path, dev: Option<u64>, limit: usize) -> Result<Vec<u8>> {
    read_fd(&mut open(path, false, false, dev)?, limit)
}

pub fn save(path: &Path, data: &[u8], replace: bool) -> Result<()> {
    let dir = path.parent().context("缺少本机目录。")?;
    fs::create_dir_all(dir)?;
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    tmp.write_all(data)?;
    tmp.as_file().sync_all()?;
    ensure!(
        read_fd(tmp.as_file_mut(), 65536)? == data,
        "本机文件校验失败。"
    );
    if replace {
        tmp.persist(path)?;
    } else {
        tmp.persist_noclobber(path)?;
    }
    ensure!(read(path, None, 65536)? == data, "本机文件回读不一致。");
    Ok(())
}

// Keep each platform's previous filename order for the other clients' Undo action.
fn stamp() -> Result<String> {
    let now = SystemTime::now().duration_since(UNIX_EPOCH)?;
    #[cfg(windows)]
    {
        // SAFETY: GetLocalTime writes a complete SYSTEMTIME.
        let mut local = Default::default();
        unsafe {
            windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut local);
        }
        Ok(format!(
            "{:04}{:02}{:02}-{:02}{:02}{:02}-{:03}{:04}",
            local.wYear,
            local.wMonth,
            local.wDay,
            local.wHour,
            local.wMinute,
            local.wSecond,
            local.wMilliseconds,
            (now.subsec_nanos() / 100) % 10000
        ))
    }
    #[cfg(target_os = "macos")]
    {
        Ok(format!("{:012}-{:06}", now.as_secs(), now.subsec_micros()))
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        Ok(format!("{:020}", now.as_nanos()))
    }
}

fn latest(dir: &Path) -> Result<Option<PathBuf>> {
    if !dir.try_exists()? {
        return Ok(None);
    }
    let mut last = None;
    for item in fs::read_dir(dir)? {
        let path = item?.path();
        if path.extension().is_some_and(|x| x == "txt") && last.as_ref().is_none_or(|x| &path > x) {
            last = Some(path);
        }
    }
    Ok(last)
}

pub fn previous(dir: &Path, current: &str) -> Option<String> {
    let path = latest(dir).ok()??;
    let name = path.file_name()?.to_str()?;
    if !name.ends_with(&format!("_to_{current}.txt")) {
        return None;
    }
    let cfg = crate::config::parse(&read(&path, None, 4096).ok()?).ok()?;
    (cfg.mode == "master"
        && cfg.id != current
        && name.ends_with(&format!("_{}_to_{current}.txt", cfg.id)))
    .then_some(cfg.id)
}

pub fn backup(dir: &Path, old: &str, new: &str, data: &[u8]) -> Result<PathBuf> {
    let path = dir.join(format!("{}_{old}_to_{new}.txt", stamp()?));
    if let Some(prev) = latest(dir)? {
        ensure!(prev < path, "备份顺序异常，请核对系统时间和备份目录。");
    }
    save(&path, data, false).context("备份失败，已停止切换。")?;
    Ok(path)
}
