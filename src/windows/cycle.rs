//! Explicit, one-shot IOCTL_USB_HUB_CYCLE_PORT. No user-provided hub or port.
use super::*;
use std::ffi::c_void;
use windows_sys::Win32::{
    Devices::{
        Properties::{
            DEVPKEY_Device_Address, DEVPKEY_Device_Driver, DEVPROP_TYPE_STRING, DEVPROP_TYPE_UINT32,
        },
        Usb::{
            GUID_DEVINTERFACE_USB_HUB, IOCTL_USB_GET_NODE_CONNECTION_DRIVERKEY_NAME,
            IOCTL_USB_HUB_CYCLE_PORT, USB_CYCLE_PORT_PARAMS,
        },
    },
    Foundation::{GENERIC_READ, GENERIC_WRITE},
    UI::Shell::IsUserAnAdmin,
};

#[derive(Debug, PartialEq)]
struct Route {
    hub: Vec<u16>,
    index: u32,
    driver: String,
}

fn port_number(index: u32) -> Result<u32> {
    ensure!((1..=255).contains(&index), "无法确认唯一的 USB 端口编号。");
    Ok(index)
}

fn check_driver(response: &[u16], expected: &str) -> Result<()> {
    let end = response
        .iter()
        .position(|c| *c == 0)
        .context("端口信息不完整。")?;
    ensure!(
        end > 0
            && !expected.is_empty()
            && String::from_utf16(&response[..end])?.eq_ignore_ascii_case(expected),
        "该端口与探针的驱动标识不一致，已取消操作。"
    );
    Ok(())
}

fn route(p: &Port) -> Result<Route> {
    ensure!(
        restart::parent_serial(&p.identity).as_ref() == Some(&p.serial),
        "USB 父设备不匹配。"
    );
    let mut dev = 0;
    let mut parent = 0;
    let mut name = [0u16; 512];
    let mut key = [0u16; 1024];
    let mut index = 0u32;
    let mut kind = 0;
    let mut size = 4;
    // All IDs come from the selected disk. Config Manager returns an address on
    // the parent bus; independently match the driver key at that port below.
    unsafe {
        ensure!(
            CM_Locate_DevNodeW(&mut dev, wide(&p.identity).as_ptr(), 0) == 0
                && CM_Get_Parent(&mut parent, dev, 0) == 0
                && CM_Get_Device_IDW(parent, name.as_mut_ptr(), 512, 0) == 0,
            "无法定位该探针的上级 USB 集线器。"
        );
        ensure!(
            p.arrival == 0 || arrival(dev) == p.arrival,
            "设备已重新连接，请刷新。"
        );
        ensure!(
            CM_Get_DevNode_PropertyW(
                dev,
                &DEVPKEY_Device_Address,
                &mut kind,
                (&mut index as *mut u32).cast(),
                &mut size,
                0
            ) == 0
                && size == 4
                && kind == DEVPROP_TYPE_UINT32,
            "无法读取 USB 端口地址。"
        );
        port_number(index)?;
        size = std::mem::size_of_val(&key) as u32;
        ensure!(
            CM_Get_DevNode_PropertyW(
                dev,
                &DEVPKEY_Device_Driver,
                &mut kind,
                key.as_mut_ptr().cast(),
                &mut size,
                0
            ) == 0
                && kind == DEVPROP_TYPE_STRING
                && size > 2,
            "无法读取探针的驱动标识。"
        );
        let mut n = 0;
        ensure!(
            CM_Get_Device_Interface_List_SizeW(
                &mut n,
                &GUID_DEVINTERFACE_USB_HUB,
                name.as_ptr(),
                0
            ) == 0
                && (3..=32768).contains(&n),
            "上级设备没有可用的集线器接口。"
        );
        let mut hub = vec![0u16; n as usize];
        ensure!(
            CM_Get_Device_Interface_ListW(
                &GUID_DEVINTERFACE_USB_HUB,
                name.as_ptr(),
                hub.as_mut_ptr(),
                n,
                0
            ) == 0,
            "无法读取集线器路径。"
        );
        let end = hub
            .iter()
            .position(|c| *c == 0)
            .context("集线器路径不完整。")?;
        ensure!(
            end > 0 && end + 1 < hub.len() && hub[end..].iter().all(|b| *b == 0),
            "集线器接口不唯一。"
        );
        Ok(Route {
            hub,
            index,
            driver: text(&key),
        })
    }
}

fn device(path: &[u16], access: u32) -> Result<Handle> {
    ensure!(path.last() == Some(&0), "设备路径无效。");
    let h = unsafe {
        CreateFileW(
            path.as_ptr(),
            access,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            null(),
            OPEN_EXISTING,
            0,
            null_mut(),
        )
    };
    if h == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error().into());
    }
    Ok(Handle(h))
}

fn verify(hub: &Handle, r: &Route) -> Result<()> {
    let mut buf = [0u32; 1024];
    buf[0] = port_number(r.index)?;
    let len = std::mem::size_of_val(&buf) as u32;
    let mut returned = 0;
    let ptr = buf.as_mut_ptr().cast();
    // Buffered IOCTL, two leading DWORDs followed by a variable WCHAR array.
    if unsafe {
        DeviceIoControl(
            hub.0,
            IOCTL_USB_GET_NODE_CONNECTION_DRIVERKEY_NAME,
            ptr,
            len,
            ptr,
            len,
            &mut returned,
            null_mut(),
        )
    } == 0
    {
        return Err(io::Error::last_os_error()).context("集线器不支持核对目标端口。");
    }
    ensure!(
        (10..=len).contains(&returned) && buf[0] == r.index && (10..=len).contains(&buf[1]),
        "端口返回信息异常。"
    );
    let key = unsafe {
        std::slice::from_raw_parts(
            buf.as_ptr().add(2).cast::<u16>(),
            (returned as usize - 8) / 2,
        )
    };
    check_driver(key, &r.driver)
}

fn lock_volume(p: &Port) -> Result<Handle> {
    let root = p.root.to_str().context("配置盘路径无效。")?.as_bytes();
    ensure!(
        root.len() == 3 && root[0].is_ascii_uppercase() && &root[1..] == b":\\",
        "未检测到独立的盘符。"
    );
    let h = device(
        &wide(&format!(r"\\.\{}:", root[0] as char)),
        GENERIC_READ | GENERIC_WRITE,
    )?;
    let mut count = 0;
    // FSCTL_LOCK_VOLUME flushes cached data and fails if any file is still open.
    // Closing h releases the lock even when a subsequent check fails.
    if unsafe {
        DeviceIoControl(
            h.0,
            FSCTL_LOCK_VOLUME,
            null(),
            0,
            null_mut(),
            0,
            &mut count,
            null_mut(),
        )
    } == 0
    {
        return Err(io::Error::last_os_error()).context("无法独占配置盘，请关闭使用它的程序。");
    }
    Ok(h)
}

pub fn preflight(p: &Port) -> Result<()> {
    ensure!(
        unsafe { IsUserAnAdmin() } != 0,
        "端口循环需要以管理员身份打开 Windows 终端。请使用管理员 PowerShell 运行 dap cycle。"
    );
    let r = route(p)?;
    let hub = device(&r.hub, GENERIC_WRITE)?;
    verify(&hub, &r)?;
    let _guard = lock_volume(p)?;
    Ok(())
}

fn submit(host: &System, p: &Port, raw: &[u8]) -> Result<()> {
    let r = route(p)?;
    let hub = device(&r.hub, GENERIC_WRITE)?;
    restart::confirm(host, p, raw)?;
    let _guard = lock_volume(p)?;
    ensure!(route(p)? == r, "端口映射发生变化。");
    verify(&hub, &r)?;
    // The checked hub and volume lock stay alive through this one request.
    issue_cycle(r.index, |input, input_len, output, output_len| {
        let mut count = 0;
        if unsafe {
            DeviceIoControl(
                hub.0,
                IOCTL_USB_HUB_CYCLE_PORT,
                input,
                input_len,
                output,
                output_len,
                &mut count,
                null_mut(),
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(count)
    })
}

fn issue_cycle(
    index: u32,
    send: impl FnOnce(*const c_void, u32, *mut c_void, u32) -> io::Result<u32>,
) -> Result<()> {
    let mut request = USB_CYCLE_PORT_PARAMS {
        ConnectionIndex: port_number(index)?,
        StatusReturned: 0,
    };
    // usbioctl.h marks StatusReturned as output. Some hub drivers reject
    // zero output capacity (ERROR_INSUFFICIENT_BUFFER) even for this buffered IOCTL.
    let buf = (&raw mut request).cast::<c_void>();
    let size = size_of::<USB_CYCLE_PORT_PARAMS>() as u32;
    let count = send(buf, size, buf, size)?;
    // A driver may acknowledge the request without returning data. Actual
    // re-enumeration and configuration readback are checked by restart::observe.
    ensure!(
        count == 0 || count == size,
        "端口返回数据长度异常（{count} 字节）。"
    );
    let status = request.StatusReturned;
    ensure!(status == 0, "USB 集线器返回错误状态 0x{status:08X}。");
    Ok(())
}

pub fn run(host: &System, p: &Port, raw: &[u8]) -> restart::Report {
    if let Err(err) = submit(host, p, raw) {
        return (
            "failed",
            format!("未能完成端口循环。{err:#} 请手动重新上电。"),
        );
    }
    let (code, note) = restart::observe(host, p, raw, 0, false, || {
        std::thread::sleep(Duration::from_millis(250))
    });
    (
        code,
        format!("已请求单端口循环。{note} USB 重连不能证明供电中断或无线目标已切换。"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cycle_supplies_room_for_hub_status() -> Result<()> {
        assert_eq!(size_of::<USB_CYCLE_PORT_PARAMS>(), 8);
        issue_cycle(5, |input, input_len, output, output_len| {
            // Model a hub that rejects a missing or short status buffer with Win32 122.
            assert_eq!(input_len, 8);
            assert!(!input.is_null());
            let params = unsafe { input.cast::<USB_CYCLE_PORT_PARAMS>().read_unaligned() };
            let (port, status) = (params.ConnectionIndex, params.StatusReturned);
            assert_eq!((port, status), (5, 0));
            if output.is_null() || output_len < 8 {
                return Err(io::Error::from_raw_os_error(
                    windows_sys::Win32::Foundation::ERROR_INSUFFICIENT_BUFFER as i32,
                ));
            }
            assert_eq!(output_len, 8);
            unsafe {
                output
                    .cast::<USB_CYCLE_PORT_PARAMS>()
                    .write_unaligned(params)
            };
            Ok(8)
        })
    }

    #[test]
    fn cycle_checks_status_even_after_successful_ioctl() {
        let err = issue_cycle(5, |_, _, output, len| {
            assert!(!output.is_null());
            assert_eq!(len as usize, size_of::<USB_CYCLE_PORT_PARAMS>());
            let response = USB_CYCLE_PORT_PARAMS {
                ConnectionIndex: 5,
                StatusReturned: 0xc0000001,
            };
            unsafe {
                output
                    .cast::<USB_CYCLE_PORT_PARAMS>()
                    .write_unaligned(response)
            };
            Ok(len)
        })
        .unwrap_err();
        assert!(err.to_string().contains("0xC0000001"));
        assert!(issue_cycle(5, |_, _, _, _| Ok(0)).is_ok());
        for bytes in [4, 9] {
            assert!(issue_cycle(5, |_, _, _, _| Ok(bytes)).is_err());
        }
        assert!(issue_cycle(0, |_, _, _, _| panic!("invalid port submitted")).is_err());
    }

    #[test]
    fn cycle_rejects_invalid_ports_and_driver_mismatch() {
        assert!(port_number(0).is_err());
        assert!(port_number(256).is_err());
        assert!(port_number(2).is_ok());
        assert!(check_driver(&wide("A\\01"), "a\\01").is_ok());
        assert!(check_driver(&wide("A\\01"), "A\\02").is_err());
        assert!(check_driver(&[65], "A").is_err());
        assert!(check_driver(&[0], "").is_err());
    }
}
