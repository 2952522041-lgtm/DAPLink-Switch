//! SetupAPI maps the disk number to its own composite USB parent.
//! Only the validated parent instance is passed to the system PnP utility.
use crate::{engine::Host, files::Port, restart};
mod cycle;
use anyhow::{bail, ensure, Context, Result};
use std::collections::HashMap;
use std::io;
use std::mem::size_of;
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};
use windows_sys::{
    core::w,
    Win32::{
        Devices::{
            DeviceAndDriverInstallation::*,
            Properties::{DEVPKEY_Device_LastArrivalDate, DEVPROP_TYPE_FILETIME},
        },
        Foundation::{
            CloseHandle, GetLastError, ERROR_NO_MORE_ITEMS, HANDLE, INVALID_HANDLE_VALUE,
            WAIT_ABANDONED, WAIT_OBJECT_0, WAIT_TIMEOUT,
        },
        Storage::FileSystem::*,
        System::{
            Ioctl::*, SystemInformation::GetSystemDirectoryW, Threading::*, IO::DeviceIoControl,
        },
        UI::Shell::{
            ShellExecuteExW, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW,
        },
    },
};

pub fn home() -> Result<PathBuf> {
    Ok(
        PathBuf::from(std::env::var_os("LOCALAPPDATA").context("缺少 LOCALAPPDATA。")?)
            .join("DAPLinkSwitch"),
    )
}
pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}
fn text(v: &[u16]) -> String {
    String::from_utf16_lossy(&v[..v.iter().position(|x| *x == 0).unwrap_or(v.len())])
}

struct Handle(HANDLE);
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.0);
        }
    }
}
struct Info(HDEVINFO);
impl Drop for Info {
    fn drop(&mut self) {
        unsafe {
            SetupDiDestroyDeviceInfoList(self.0);
        }
    }
}

// Share the old GUI's session mutex while a real command is mutating state.
pub struct Guard(Handle);
impl Drop for Guard {
    fn drop(&mut self) {
        unsafe {
            ReleaseMutex(self.0 .0);
        }
    }
}
pub fn lock() -> Result<Guard> {
    unsafe {
        let h = CreateMutexW(null(), 0, w!("Local\\Horco.DAPLinkSwitch.v1"));
        if h.is_null() {
            return Err(io::Error::last_os_error().into());
        }
        let guard = Handle(h);
        ensure!(
            matches!(WaitForSingleObject(h, 4000), WAIT_OBJECT_0 | WAIT_ABANDONED),
            "另一窗口正在操作。"
        );
        Ok(Guard(guard))
    }
}

fn disk(path: &[u16]) -> Option<u32> {
    if !path.contains(&0) {
        return None;
    }
    // SAFETY: path is NUL-terminated. IOCTL output is a fixed-size STORAGE_DEVICE_NUMBER.
    unsafe {
        let raw = CreateFileW(
            path.as_ptr(),
            0,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            null(),
            OPEN_EXISTING,
            0,
            null_mut(),
        );
        if raw == INVALID_HANDLE_VALUE {
            return None;
        }
        let handle = Handle(raw);
        let mut n = STORAGE_DEVICE_NUMBER::default();
        let mut count = 0;
        let size = size_of::<STORAGE_DEVICE_NUMBER>() as u32;
        (DeviceIoControl(
            handle.0,
            IOCTL_STORAGE_GET_DEVICE_NUMBER,
            null(),
            0,
            (&mut n as *mut STORAGE_DEVICE_NUMBER).cast(),
            size,
            &mut count,
            null_mut(),
        ) != 0
            && count >= size
            && n.DeviceType == 7)
            .then_some(n.DeviceNumber)
    }
}

fn arrival(dev: u32) -> u64 {
    let mut kind = 0;
    let mut buf = [0u8; 8];
    let mut size = 8;
    // The property may not exist on older Windows versions.
    let status = unsafe {
        CM_Get_DevNode_PropertyW(
            dev,
            &DEVPKEY_Device_LastArrivalDate,
            &mut kind,
            buf.as_mut_ptr(),
            &mut size,
            0,
        )
    };
    if status == 0 && kind == DEVPROP_TYPE_FILETIME && size == 8 {
        u64::from_le_bytes(buf)
    } else {
        0
    }
}

fn parent(mut dev: u32) -> Option<Port> {
    for _ in 0..8 {
        let mut buffer = [0u16; 512];
        if unsafe { CM_Get_Device_IDW(dev, buffer.as_mut_ptr(), 512, 0) } != 0 {
            break;
        }
        let id = text(&buffer).to_ascii_uppercase();
        if let Some(serial) = restart::parent_serial(&id) {
            return Some(Port {
                identity: id,
                serial,
                arrival: arrival(dev),
                ..Default::default()
            });
        }
        let mut next = 0;
        if unsafe { CM_Get_Parent(&mut next, dev, 0) } != 0 {
            break;
        }
        dev = next;
    }
    None
}

fn disks() -> Result<HashMap<u32, Port>> {
    let mut all = HashMap::new();
    // SAFETY: the device info list outlives the interface records. The second
    // detail call uses a DWORD-aligned buffer at least 'required' bytes long.
    unsafe {
        let raw = SetupDiGetClassDevsW(
            &GUID_DEVINTERFACE_DISK,
            null(),
            null_mut(),
            DIGCF_PRESENT | DIGCF_DEVICEINTERFACE,
        );
        if raw == -1 {
            return Err(io::Error::last_os_error()).context("无法枚举磁盘接口。");
        }
        let set = Info(raw);
        for index in 0.. {
            let mut iface = SP_DEVICE_INTERFACE_DATA {
                cbSize: size_of::<SP_DEVICE_INTERFACE_DATA>() as u32,
                ..Default::default()
            };
            if SetupDiEnumDeviceInterfaces(
                set.0,
                null(),
                &GUID_DEVINTERFACE_DISK,
                index,
                &mut iface,
            ) == 0
            {
                if GetLastError() == ERROR_NO_MORE_ITEMS {
                    break;
                }
                return Err(io::Error::last_os_error()).context("枚举设备接口失败。");
            }
            let mut required = 0;
            let mut dev = SP_DEVINFO_DATA {
                cbSize: size_of::<SP_DEVINFO_DATA>() as u32,
                ..Default::default()
            };
            SetupDiGetDeviceInterfaceDetailW(set.0, &iface, null_mut(), 0, &mut required, &mut dev);
            if !(8..=65536).contains(&required) {
                continue;
            }
            let mut buf = vec![0u32; (required as usize).div_ceil(4)];
            buf[0] = size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
            if SetupDiGetDeviceInterfaceDetailW(
                set.0,
                &iface,
                buf.as_mut_ptr().cast(),
                required,
                null_mut(),
                &mut dev,
            ) == 0
            {
                continue;
            }
            let Some(p) = parent(dev.DevInst) else {
                continue;
            };
            // DevicePath starts at byte 4, not at sizeof(the padded struct).
            let path = std::slice::from_raw_parts(
                buf.as_ptr().add(1).cast::<u16>(),
                (required as usize - 4) / 2,
            );
            if let Some(n) = disk(path) {
                ensure!(all.insert(n, p).is_none(), "磁盘号不唯一，请重新检测。");
            }
        }
    }
    Ok(all)
}

pub struct System;
impl Host for System {
    fn label(&self) -> &'static str {
        "Windows USB"
    }
    fn can_restart(&self) -> bool {
        true
    }
    fn plan_cycle(&self, p: &Port) -> Result<()> {
        cycle::preflight(p)
    }
    fn cycle(&self, p: &Port, raw: &[u8]) -> restart::Report {
        cycle::run(self, p, raw)
    }
    fn scan(&self) -> Result<Vec<Port>> {
        let mapped = disks()?;
        let mut ports = vec![];
        if mapped.is_empty() {
            return Ok(ports);
        }
        let drives = unsafe { GetLogicalDrives() };
        ensure!(drives != 0, "Windows 无法读取逻辑盘。");
        for i in 0..26u8 {
            if drives & (1u32 << i) == 0 {
                continue;
            }
            let letter = (b'A' + i) as char;
            let root = format!("{letter}:\\");
            let name = wide(&root);
            if unsafe { GetDriveTypeW(name.as_ptr()) } != 2 {
                continue;
            } // DRIVE_REMOVABLE
            let Some(num) = disk(&wide(&format!(r"\\.\{letter}:"))) else {
                continue;
            };
            let Some(p) = mapped.get(&num) else {
                continue;
            };
            let mut flags = 0;
            let mut fs = [0u16; 32];
            let ok = unsafe {
                GetVolumeInformationW(
                    name.as_ptr(),
                    null_mut(),
                    0,
                    null_mut(),
                    null_mut(),
                    &mut flags,
                    fs.as_mut_ptr(),
                    32,
                )
            };
            if ok == 0
                || !matches!(
                    text(&fs).to_ascii_uppercase().as_str(),
                    "FAT" | "FAT12" | "FAT16" | "FAT32" | "EXFAT"
                )
            {
                continue;
            }
            ports.push(Port {
                root: root.into(),
                readonly: flags & 0x80000 != 0,
                ..p.clone()
            });
        }
        Ok(ports)
    }
    fn after_write(&self, port: &Port, bytes: &[u8]) -> restart::Report {
        let args = match restart::confirm(self, port, bytes) {
            Ok(args) => args,
            Err(e) => return ("skipped", format!("已跳过重启。{e:#} 请核对 ID。")),
        };
        match submit(&args) {
            Err(e)
                if e.downcast_ref::<io::Error>().and_then(|v| v.raw_os_error()) == Some(1223) =>
            {
                (
                    "cancelled",
                    "已取消授权。ID 已保存，请手动重新插拔。".into(),
                )
            }
            Err(e) => (
                "failed",
                format!("未能启动重启请求。{e:#} 请手动重新插拔。"),
            ),
            Ok(handle) => wait(self, handle, port, bytes),
        }
    }
}

fn submit(args: &str) -> Result<Handle> {
    let mut system = vec![0u16; 32768];
    let n = unsafe { GetSystemDirectoryW(system.as_mut_ptr(), system.len() as u32) };
    ensure!(
        n > 0 && (n as usize) < system.len(),
        "无法定位 Windows 系统目录。"
    );
    let file = wide(&format!(r"{}\pnputil.exe", text(&system)));
    let params = wide(args);
    let mut request = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
        lpVerb: w!("runas"),
        lpFile: file.as_ptr(),
        lpDirectory: system.as_ptr(),
        lpParameters: params.as_ptr(),
        nShow: 0,
        ..Default::default()
    };
    // No shell command line or user-supplied executable. Only pnputil is elevated.
    if unsafe { ShellExecuteExW(&mut request) } == 0 {
        return Err(io::Error::last_os_error().into());
    }
    if request.hProcess.is_null() {
        bail!("Windows 未返回进程句柄。");
    }
    Ok(Handle(request.hProcess))
}

fn wait(host: &System, proc: Handle, p: &Port, raw: &[u8]) -> restart::Report {
    let start = Instant::now();
    let mut gone = false;
    loop {
        match unsafe { WaitForSingleObject(proc.0, 150) } {
            WAIT_OBJECT_0 => break,
            WAIT_TIMEOUT if start.elapsed() < Duration::from_secs(30) => {
                if !gone {
                    gone = matches!(restart::current(host, p), Ok(None));
                }
            }
            WAIT_TIMEOUT => {
                return (
                    "pending",
                    "重启请求仍未结束，请稍后核对，不要重复操作。".into(),
                )
            }
            _ => return ("failed", "无法获取重启状态，请核对主机。".into()),
        }
    }
    let mut code = 0;
    if unsafe { GetExitCodeProcess(proc.0, &mut code) } == 0 {
        return ("failed", "未能获取重启结果。".into());
    }
    restart::observe(host, p, raw, code, gone, || {
        std::thread::sleep(Duration::from_millis(250))
    })
}
