//! Windows owns the USB device unless the user explicitly supplies --native.
//! The helper is a release build of this same package for Windows x64.
use anyhow::{ensure, Context, Result};
use std::path::PathBuf;
use std::{fs, path::Path, process::Command};

pub fn active() -> bool {
    std::env::var_os("WSL_INTEROP").is_some()
        || std::env::var_os("WSL_DISTRO_NAME").is_some()
        || fs::read_to_string("/proc/sys/kernel/osrelease")
            .is_ok_and(|s| s.to_ascii_lowercase().contains("microsoft"))
}

fn invoke(file: &Path, args: &[String], menu: bool) -> Result<u8> {
    ensure!(
        file.is_absolute() && file.is_file(),
        "请将 DAP_WINDOWS_EXE 设为 Windows 版 dap.exe 的绝对 Linux 路径。"
    );
    // A stale Windows helper can perform operations this build no longer offers.
    let version = Command::new(file)
        .arg("--version")
        .output()
        .context("无法检查 Windows 版 dap.exe 的版本。")?;
    ensure!(
        version.status.success()
            && String::from_utf8_lossy(&version.stdout).trim()
                == concat!("daplink-switch ", env!("CARGO_PKG_VERSION"), " (windows)"),
        "Windows 版 dap.exe 版本不匹配，请同步更新。"
    );
    let mut cmd = Command::new(file);
    cmd.args(args);
    // A console inherited across WSL interop may be reported as a pipe.
    if menu && !args.iter().any(|a| a.eq_ignore_ascii_case("menu")) {
        cmd.arg("menu");
    }
    let status=cmd.status().context("Windows 组件无法启动。请检查 WSL 互操作，或用 DAP_WINDOWS_EXE 指定 Windows 版 dap.exe。设备已转发并挂载时请使用 --native。")?;
    let code = status
        .code()
        .context("Windows 组件中断。请先核对配置，勿重复操作。")?;
    ensure!(
        matches!(code, 0 | 2),
        "Windows 组件退出异常（{code}），请先核对配置。"
    );
    Ok(code as u8)
}

fn windows_dir(name: &str) -> Option<PathBuf> {
    // Fixed, read-only query. Never put any user arguments in a shell command.
    let arg = match name {
        "TEMP" => "set TEMP",
        "USERPROFILE" => "set USERPROFILE",
        _ => return None,
    };
    let cmd = Command::new("cmd.exe")
        .args(["/d", "/u", "/c", arg])
        .output()
        .ok()?;
    if !cmd.status.success() || cmd.stdout.len() % 2 != 0 {
        return None;
    }
    let words: Vec<_> = cmd
        .stdout
        .chunks_exact(2)
        .map(|b| u16::from_le_bytes([b[0], b[1]]))
        .collect();
    let text = String::from_utf16(&words).ok()?;
    let (_, temp) = text
        .lines()
        .filter_map(|s| s.split_once('='))
        .find(|(k, _)| k.eq_ignore_ascii_case(name))?;
    if temp.as_bytes().get(1) != Some(&b':') {
        return None;
    }
    let path = Command::new("wslpath").args(["-u", temp]).output().ok()?;
    if !path.status.success() {
        return None;
    }
    let dir = PathBuf::from(std::str::from_utf8(&path.stdout).ok()?.trim_end());
    (dir.is_absolute() && dir.is_dir()).then_some(dir)
}

#[cfg(any(bundled_windows, test))]
fn bundled(tmp: &Path, bytes: &[u8], args: &[String], menu: bool) -> Result<u8> {
    use std::{io::Write, os::unix::fs::OpenOptionsExt};
    let dir = tempfile::Builder::new()
        .prefix("daplink-rust-")
        .tempdir_in(tmp)
        .context("无法创建 WSL 互操作临时目录。")?;
    let exe = dir.path().join("dap.exe");
    {
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o700)
            .open(&exe)?;
        file.write_all(bytes)?;
        file.sync_all()?;
    }
    ensure!(fs::read(&exe)? == bytes, "互操作组件回读不一致，已取消。");
    let result = invoke(&exe, args, menu);
    if let Err(e) = dir.close() {
        eprintln!("未能清理临时组件。{e}");
    }
    result
}

pub fn forward(args: &[String], menu: bool) -> Result<u8> {
    if let Some(exe) = std::env::var_os("DAP_WINDOWS_EXE") {
        return invoke(Path::new(&exe), args, menu);
    }
    #[cfg(bundled_windows)]
    {
        let bytes = include_bytes!("../bridge/dap.exe");
        let dir = windows_dir("TEMP").unwrap_or_else(std::env::temp_dir);
        bundled(&dir, bytes, args, menu)
    }
    #[cfg(not(bundled_windows))]
    {
        let hint="Git 版请在 Windows 也通过 Cargo 安装相同版本，或用 DAP_WINDOWS_EXE 指定其绝对 Linux 路径。若已转发并挂载，请使用 --native。";
        let exe = windows_dir("USERPROFILE")
            .context(hint)?
            .join(".cargo/bin/dap.exe");
        ensure!(exe.is_file(), "{hint}");
        invoke(&exe, args, menu)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn forwarding_is_literal_and_ephemeral() -> Result<()> {
        let tmp = tempfile::Builder::new().prefix("中文 空间").tempdir()?;
        let helper = |body: &str| {
            let version = env!("CARGO_PKG_VERSION");
            format!(
                r#"#!/bin/sh
if test "$1" = --version; then
  echo 'daplink-switch {version} (windows)'
  exit 0
fi
{body}
"#
            )
        };
        let fake = helper(
            r#"test "$#" = 3 && test "$1" = 'add' && test "$2" = 'this is one' && test "$3" = '0123ABCD' || exit 1
exit 2"#,
        );
        assert_eq!(
            bundled(
                tmp.path(),
                fake.as_bytes(),
                &["add".into(), "this is one".into(), "0123ABCD".into()],
                false
            )?,
            2
        );
        let menu = helper(r#"test "$1" = menu"#);
        assert_eq!(bundled(tmp.path(), menu.as_bytes(), &[], true)?, 0);
        let stale = b"#!/bin/sh\necho 'daplink-switch 0.0.0 (windows)'\n";
        assert!(bundled(tmp.path(), stale, &[], false).is_err());
        assert_eq!(fs::read_dir(tmp.path())?.count(), 0);
        Ok(())
    }
    #[cfg(bundled_windows)]
    #[test]
    fn bridge_is_an_x64_pe() {
        let pe = include_bytes!("../bridge/dap.exe");
        assert_eq!(&pe[..2], b"MZ");
        let start = u32::from_le_bytes(pe[60..64].try_into().unwrap()) as usize;
        assert_eq!(&pe[start..start + 6], b"PE\0\0\x64\x86");
    }
}
