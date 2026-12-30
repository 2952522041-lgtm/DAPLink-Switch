//! A compact, native target picker. The engine still validates every selection.
use anyhow::{ensure, Result};

#[cfg(windows)]
pub fn choose(title: &str, items: &[String]) -> Result<Option<usize>> {
    use crate::windows::wide;
    use std::ptr::{null, null_mut};
    use windows_sys::{
        core::w,
        Win32::{
            Foundation::{HWND, POINT},
            UI::WindowsAndMessaging::*,
        },
    };
    struct Popup(HWND, HMENU);
    impl Drop for Popup {
        fn drop(&mut self) {
            unsafe {
                DestroyMenu(self.1);
                DestroyWindow(self.0);
            }
        }
    }
    // No callback or borrowed pointers survive the synchronous popup.
    unsafe {
        let owner = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            w!("STATIC"),
            w!("DAPLink"),
            WS_POPUP,
            0,
            0,
            0,
            0,
            null_mut(),
            null_mut(),
            null_mut(),
            null(),
        );
        ensure!(!owner.is_null(), "无法创建图形选择器，请使用 dap menu。");
        let view = Popup(owner, CreatePopupMenu());
        ensure!(
            !view.1.is_null()
                && AppendMenuW(view.1, MF_STRING | MF_GRAYED, 0, wide(title).as_ptr()) != 0,
            "无法打开菜单。"
        );
        AppendMenuW(view.1, MF_SEPARATOR, 0, null());
        for (i, item) in items.iter().enumerate() {
            ensure!(
                AppendMenuW(
                    view.1,
                    MF_STRING,
                    i + 1,
                    wide(&item.replace('&', "&&")).as_ptr()
                ) != 0,
                "无法添加菜单项。"
            );
        }
        AppendMenuW(view.1, MF_SEPARATOR, 0, null());
        AppendMenuW(view.1, MF_STRING, 0, w!("取消"));
        let mut point = POINT::default();
        GetCursorPos(&mut point);
        SetForegroundWindow(owner);
        let picked = TrackPopupMenu(
            view.1,
            TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON,
            point.x,
            point.y,
            0,
            owner,
            null(),
        );
        ensure!(
            picked >= 0 && picked as usize <= items.len(),
            "菜单选择异常。"
        );
        Ok((picked as usize).checked_sub(1))
    }
}

#[cfg(unix)]
pub fn choose(title: &str, items: &[String]) -> Result<Option<usize>> {
    use anyhow::Context;
    use std::process::Command;
    let labels: Vec<_> = items
        .iter()
        .enumerate()
        .map(|(i, s)| format!("{}   {s}", i + 1))
        .collect();
    #[cfg(target_os = "linux")]
    let child = Command::new("zenity")
        .args([
            "--list",
            "--title=DAPLink",
            "--width=760",
            "--height=360",
            "--column=目标",
            "--text",
            title,
        ])
        .args(&labels)
        .output()
        .context("Linux 图形选择器需要 Zenity。也可直接运行 dap menu。")?;
    #[cfg(target_os="macos")]
    let child=Command::new("/usr/bin/osascript").args(["-e",r#"on run argv
set ans to choose from list (items 2 thru -1 of argv) with title "DAPLink" with prompt (item 1 of argv)
if ans is false then return ""
return item 1 of ans
end run"#,title]).args(&labels).output().context("图形选择器不可用，请运行 dap menu。")?;
    if !child.status.success() && child.stderr.is_empty() && child.status.code() == Some(1) {
        return Ok(None);
    }
    ensure!(
        child.status.success(),
        "无法打开图形菜单，请运行 dap menu。"
    );
    let text = std::str::from_utf8(&child.stdout)?.trim_end();
    if text.is_empty() {
        return Ok(None);
    }
    Ok(Some(
        labels
            .iter()
            .position(|s| s == text)
            .context("图形菜单选择异常。")?,
    ))
}
