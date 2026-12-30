//! Local EP0 management. Never send a DAP packet to a radio peer.
use super::*;
use crate::config;
use anyhow::{bail, Context};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use windows_sys::{
    core::GUID,
    Win32::{
        Devices::Usb::*,
        Foundation::{GENERIC_READ, GENERIC_WRITE},
    },
};

const DAP_GUID: GUID = GUID::from_u128(0xcdb3b5ad_293b_4663_aa36_1aae46463776);
const VERSION: u8 = 2;
const RESTART: u8 = 1;
const HOT: u8 = 2;
const FAILED: u8 = 3;
const BUSY: u8 = 4;
type Packet = [u8; 16];

struct Channel {
    usb: WINUSB_INTERFACE_HANDLE,
    _file: Handle,
}
impl Drop for Channel {
    fn drop(&mut self) {
        unsafe {
            WinUsb_Free(self.usb);
        }
    }
}

// Filter on the OS-enumerated parent of the selected disk, including its
// arrival stamp. Never enumerate by VID or choose the first serial match.
fn interface_path(port: &Port) -> Result<Vec<u16>> {
    let mut paths = Vec::new();
    let mut dev = 0;
    let mut child = 0;
    let mut id = [0u16; 512];
    let mi = format!(r"USB\VID_FAED&PID_{}&MI_00\", port.usb.pid);
    // SAFETY: CM receives NUL-terminated instance IDs and counts in WCHARs.
    unsafe {
        ensure!(
            port.arrival != 0
                && CM_Locate_DevNodeW(&mut dev, wide(&port.identity).as_ptr(), 0) == 0
                && arrival(dev) == port.arrival
                && Usb::windows(&port.identity, &location(dev)).as_ref() == Some(&port.usb)
                && CM_Get_Child(&mut child, dev, 0) == 0,
            "USB 连接已变化或无法定位。"
        );
        loop {
            ensure!(
                CM_Get_Device_IDW(child, id.as_mut_ptr(), 512, 0) == 0,
                "无法读取 USB 接口。"
            );
            if text(&id).to_ascii_uppercase().starts_with(&mi) {
                let mut n = 0;
                ensure!(
                    CM_Get_Device_Interface_List_SizeW(&mut n, &DAP_GUID, id.as_ptr(), 0) == 0
                        && (1..=32768).contains(&n),
                    "读取 WinUSB 接口长度失败。"
                );
                let mut buf = vec![0u16; n as usize];
                ensure!(
                    CM_Get_Device_Interface_ListW(&DAP_GUID, id.as_ptr(), buf.as_mut_ptr(), n, 0)
                        == 0,
                    "读取 WinUSB 接口失败。"
                );
                for path in buf.split(|v| *v == 0).filter(|v| !v.is_empty()) {
                    let mut path = path.to_vec();
                    path.push(0);
                    paths.push(path);
                }
            }
            let mut next = 0;
            if CM_Get_Sibling(&mut next, child, 0) != 0 {
                break;
            }
            child = next;
        }
    }
    ensure!(paths.len() == 1, "未找到唯一的本机管理接口。");
    Ok(paths.remove(0))
}

impl Channel {
    fn open(port: &Port) -> Result<Self> {
        let path = interface_path(port)?;
        // SAFETY: file outlives WinUSB; all transfers are synchronous and
        // buffers remain allocated until the corresponding call returns.
        unsafe {
            let raw = CreateFileW(
                path.as_ptr(),
                GENERIC_READ | GENERIC_WRITE,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                null(),
                OPEN_EXISTING,
                FILE_FLAG_OVERLAPPED,
                null_mut(),
            );
            if raw == INVALID_HANDLE_VALUE {
                return Err(io::Error::last_os_error().into());
            }
            let file = Handle(raw);
            let mut usb = null_mut();
            if WinUsb_Initialize(file.0, &mut usb) == 0 {
                return Err(io::Error::last_os_error().into());
            }
            let channel = Self { usb, _file: file };
            let mut desc = [0u8; 18];
            let mut count = 0;
            ensure!(
                WinUsb_GetDescriptor(usb, 1, 0, 0, desc.as_mut_ptr(), 18, &mut count) != 0
                    && count == 18
                    && desc[8..10] == [0xed, 0xfa]
                    && format!("{:04x}", u16::from_le_bytes([desc[10], desc[11]])) == port.usb.pid
                    && desc[12..14] == [VERSION, 0x41],
                "未识别到配套固件。"
            );
            Ok(channel)
        }
    }

    fn transfer(&self, direction: u8, packet: &mut Packet) -> Result<()> {
        let mut count = 0;
        let setup = WINUSB_SETUP_PACKET {
            RequestType: direction,
            Request: 0xd7,
            Value: 0x5344,
            Index: 0,
            Length: 16,
        };
        // SAFETY: initialized handle; null OVERLAPPED means synchronous completion.
        let ok = unsafe {
            WinUsb_ControlTransfer(self.usb, setup, packet.as_mut_ptr(), 16, &mut count, null())
        };
        if ok == 0 {
            return Err(io::Error::last_os_error().into());
        }
        ensure!(count == 16, "管理响应长度异常。");
        Ok(())
    }

    fn status(&self) -> Result<Packet> {
        let mut reply = [0; 16];
        self.transfer(0xc1, &mut reply)?;
        ensure!(
            reply[..5] == [0x9d, b'D', b'S', b'2', VERSION],
            "管理固件未就绪。"
        );
        Ok(reply)
    }
}

fn command(cfg: &config::Config, token: u32) -> Result<Packet> {
    let mut packet = [0; 16];
    packet[..5].copy_from_slice(&[0x9d, b'D', b'S', b'1', VERSION]);
    packet[5] = RESTART;
    packet[6] = match cfg.mode.as_str() {
        "usb" => 1,
        "master" => 2,
        "slave" => 3,
        _ => bail!("未知模式。"),
    };
    packet[7] = match cfg.rate.as_str() {
        "2M" => 0x10,
        "1M" => 0,
        "500K" => 0x30,
        "125K" => 0x20,
        _ => bail!("无法核对运行速率。"),
    };
    let addr = u32::from_str_radix(&cfg.address, 16)?;
    ensure!(addr != 0 && token != 0, "不能激活零地址或空事务。");
    packet[8..12].copy_from_slice(&addr.to_le_bytes());
    packet[12..].copy_from_slice(&token.to_le_bytes());
    Ok(packet)
}

fn current(old: &Port) -> Result<Option<Port>> {
    let mut ports = System.scan()?.into_iter().filter(|p| p.usb == old.usb);
    let port = ports.next();
    ensure!(
        ports.next().is_none() && port.as_ref().is_none_or(|p| p.identity == old.identity),
        "探针身份不唯一或已变化。"
    );
    Ok(port)
}

fn check(port: &Port, expected: &[u8]) -> Result<()> {
    port.verify_marker()?;
    ensure!(port.bytes()? == expected, "探针配置文件已变化。");
    Ok(())
}

fn restarted(old: &Port, expected: &[u8], sent: &Packet) -> Result<String> {
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(12) {
        std::thread::sleep(Duration::from_millis(200));
        let Some(port) = current(old)? else { continue };
        if port.arrival <= old.arrival {
            continue;
        }
        let Ok(status) = Channel::open(&port).and_then(|c| c.status()) else {
            continue;
        };
        if status[5] != 0 {
            continue;
        }
        ensure!(status[6..12] == sent[6..12], "重启后运行配置不匹配。");
        check(&port, expected)?;
        return Ok("主机已重启，运行配置一致。请核对无线目标。".into());
    }
    bail!("等待重启及运行配置超时。")
}

fn choose_action(before: &Packet, previous: &config::Config, goal: &Packet) -> u8 {
    // Check the actual running config as well as the file preview. A pending
    // mode/rate change or stale file must take the full boot path.
    if matches!(before[5], 0 | HOT)
        && previous.mode == "master"
        && before[6] == 2
        && before[6..8] == goal[6..8]
        && before[8..12] != goal[8..12]
        && command(previous, 1).is_ok_and(|p| p[6..12] == before[6..12])
    {
        HOT
    } else {
        RESTART
    }
}

fn confirmed(reply: &Packet, sent: &Packet) -> bool {
    reply[5] == HOT && reply[6..] == sent[6..]
}

fn wait_hot(channel: Channel, port: &Port, expected: &[u8], sent: &Packet) -> Result<String> {
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(3) {
        std::thread::sleep(Duration::from_millis(25));
        let status = channel.status()?;
        if status[5] == BUSY || status[12..] != sent[12..] {
            continue;
        }
        if status[5] == RESTART {
            // The MCU armed its own fallback. Never submit another request.
            drop(channel);
            return restarted(port, expected, sent);
        }
        ensure!(confirmed(&status, sent), "热切换失败或运行地址不匹配。");
        ensure!(current(port)?.as_ref() == Some(port), "连接已变化。");
        check(port, expected)?;
        return Ok("主机已热切换，运行地址一致。请核对无线目标。".into());
    }
    bail!("热切换未收到匹配的事务回执。")
}

pub(super) fn activate(
    port: &Port,
    previous: &config::Config,
    expected: &[u8],
) -> Result<Option<String>> {
    // Stock probes keep the manual workflow. No vendor request is sent until
    // the device descriptor identifies this exact firmware release.
    let Ok(channel) = Channel::open(port) else {
        return Ok(None);
    };
    let before = channel.status().context("读取主机状态失败。")?;
    ensure!(
        matches!(before[5], 0 | HOT | FAILED),
        "主机正在处理其他操作。"
    );
    let token = (SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos() as u32).max(1);
    let mut packet = command(&config::parse(expected)?, token)?;
    packet[5] = choose_action(&before, previous, &packet);
    ensure!(current(port)?.as_ref() == Some(port), "设备已变化。");
    check(port, expected)?;
    channel
        .transfer(0x41, &mut packet)
        .context("发送生效请求失败。")?;
    if packet[5] == HOT {
        return wait_hot(channel, port, expected, &packet).map(Some);
    }
    drop(channel);
    restarted(port, expected, &packet).map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_hot_switch_a_matching_running_master() {
        let cfg =
            config::parse(b"[base]\nmode=master\naddr=11223344\n[advance]\nrate=500K\n").unwrap();
        let mut before = command(&cfg, 15).unwrap();
        before[5] = 0;
        let mut goal = command(&cfg, 16).unwrap();
        assert_eq!(choose_action(&before, &cfg, &goal), RESTART);
        goal[8] ^= 1;
        assert_eq!(choose_action(&before, &cfg, &goal), HOT);
        for index in [6, 7, 8] {
            let mut stale = before;
            stale[index] ^= 1;
            assert_eq!(choose_action(&stale, &cfg, &goal), RESTART);
        }
        for index in [6, 7] {
            let mut changed = goal;
            changed[index] ^= 1;
            assert_eq!(choose_action(&before, &cfg, &changed), RESTART);
        }
        before[5] = FAILED;
        assert_eq!(choose_action(&before, &cfg, &goal), RESTART);
        goal[5] = HOT;
        let mut reply = goal;
        reply[3] = b'2';
        assert!(confirmed(&reply, &goal));
        for index in 5..16 {
            let mut wrong = reply;
            wrong[index] ^= 1;
            assert!(!confirmed(&wrong, &goal));
        }
    }

    #[test]
    fn management_frame_matches_firmware() {
        let mut cfg =
            config::parse(b"[base]\nmode=master\naddr=12345678\n[advance]\nrate=500K\n").unwrap();
        assert_eq!(
            command(&cfg, 1).unwrap(),
            [0x9d, 68, 83, 49, VERSION, 1, 2, 0x30, 0x78, 0x56, 0x34, 0x12, 1, 0, 0, 0]
        );
        cfg.address = "00000000".into();
        assert!(command(&cfg, 1).is_err());
    }
}
