//! Resolve each mounted FAT volume's BSD name in IOKit and walk its own parents.
use crate::{config, engine::Host, files::Port, usb::Usb};
use anyhow::{ensure, Result};
use std::{
    ffi::{c_void, CStr, CString, OsString},
    os::unix::{ffi::OsStringExt, fs::MetadataExt},
    path::PathBuf,
    ptr::{null, null_mut},
};

type Ref = *const c_void;
#[link(name = "IOKit", kind = "framework")]
extern "C" {
    fn IOBSDNameMatching(main: u32, options: u32, name: *const libc::c_char) -> Ref;
    fn IOServiceGetMatchingService(main: u32, matching: Ref) -> u32;
    fn IORegistryEntryGetParentEntry(
        entry: u32,
        plane: *const libc::c_char,
        parent: *mut u32,
    ) -> i32;
    fn IORegistryEntryCreateCFProperty(entry: u32, key: Ref, alloc: Ref, options: u32) -> Ref;
    fn IORegistryEntryGetRegistryEntryID(entry: u32, id: *mut u64) -> i32;
    fn IOObjectRelease(item: u32) -> i32;
}
#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFRelease(value: Ref);
    fn CFGetTypeID(value: Ref) -> usize;
    fn CFStringCreateWithCString(alloc: Ref, s: *const libc::c_char, encoding: u32) -> Ref;
    fn CFStringGetTypeID() -> usize;
    fn CFStringGetCString(s: Ref, buf: *mut libc::c_char, n: isize, encoding: u32) -> bool;
    fn CFNumberGetTypeID() -> usize;
    fn CFNumberGetValue(value: Ref, kind: isize, target: *mut c_void) -> bool;
}

struct Node(u32);
struct Property(Ref);
impl Drop for Node {
    fn drop(&mut self) {
        unsafe {
            IOObjectRelease(self.0);
        }
    }
}
impl Drop for Property {
    fn drop(&mut self) {
        unsafe {
            CFRelease(self.0);
        }
    }
}
const UTF8: u32 = 0x08000100;

impl Node {
    fn prop(&self, k: &CStr) -> Option<Property> {
        // SAFETY: CF Create functions return owned references; only wrap non-null results.
        unsafe {
            let raw = CFStringCreateWithCString(null(), k.as_ptr(), UTF8);
            if raw.is_null() {
                return None;
            }
            let key = Property(raw);
            let value = IORegistryEntryCreateCFProperty(self.0, key.0, null(), 0);
            if value.is_null() {
                None
            } else {
                Some(Property(value))
            }
        }
    }
    fn number(&self, key: &CStr) -> Option<i32> {
        let val = self.prop(key)?;
        let mut n = 0i32;
        unsafe {
            (CFGetTypeID(val.0) == CFNumberGetTypeID()
                && CFNumberGetValue(val.0, 3, (&mut n as *mut i32).cast()))
            .then_some(n)
        }
    }
    fn serial(&self) -> Option<String> {
        let val = self
            .prop(c"USB Serial Number")
            .or_else(|| self.prop(c"kUSBSerialNumberString"))?;
        let mut buf = [0i8; 128];
        unsafe {
            if CFGetTypeID(val.0) != CFStringGetTypeID()
                || !CFStringGetCString(val.0, buf.as_mut_ptr(), 128, UTF8)
            {
                return None;
            }
            let serial = CStr::from_ptr(buf.as_ptr())
                .to_str()
                .ok()?
                .to_ascii_uppercase();
            config::serial_ok(&serial).then_some(serial)
        }
    }
    fn parent(&self) -> Option<Node> {
        let mut p = 0;
        if unsafe { IORegistryEntryGetParentEntry(self.0, c"IOService".as_ptr(), &mut p) } != 0
            || p == 0
        {
            return None;
        }
        Some(Node(p))
    }
}

fn boot_session() -> Option<String> {
    let mut data = [0u8; 64];
    let mut len = data.len();
    // SAFETY: sysctl writes at most len bytes to the supplied buffer.
    let rc = unsafe {
        libc::sysctlbyname(
            c"kern.bootsessionuuid".as_ptr(),
            data.as_mut_ptr().cast(),
            &mut len,
            null_mut(),
            0,
        )
    };
    if rc != 0 {
        return None;
    }
    let uuid = CStr::from_bytes_until_nul(&data).ok()?.to_str().ok()?;
    (uuid.len() == 36).then(|| uuid.to_string())
}

fn identity(bsd: &[u8]) -> Option<(Usb, u64)> {
    if !bsd.starts_with(b"/dev/disk") {
        return None;
    }
    let name = CString::new(&bsd[5..]).ok()?;
    let query = unsafe { IOBSDNameMatching(0, 0, name.as_ptr()) };
    if query.is_null() {
        return None;
    }
    // IOServiceGetMatchingService consumes the matching dictionary.
    let raw = unsafe { IOServiceGetMatchingService(0, query) };
    if raw == 0 {
        return None;
    }
    let mut node = Node(raw);
    for _ in 0..24 {
        if let (Some(v), Some(p)) = (node.number(c"idVendor"), node.number(c"idProduct")) {
            if v != 0xfaed || !matches!(p, 0x4873 | 0x4874) {
                return None;
            }
            if let Some(sn) = node.serial() {
                let mut id = 0;
                if unsafe { IORegistryEntryGetRegistryEntryID(node.0, &mut id) } != 0 {
                    return None;
                }
                let location = node
                    .number(c"locationID")
                    .filter(|n| *n != 0)
                    .map(|n| format!("{:08x}", n as u32))
                    .unwrap_or_default();
                let usb = Usb::probe("FAED", &format!("{p:04x}"), &sn, &location)?;
                return Some((usb, id));
            }
        }
        node = node.parent()?;
    }
    None
}
fn bytes(arr: &[libc::c_char]) -> Vec<u8> {
    arr.iter()
        .take_while(|x| **x != 0)
        .map(|x| *x as u8)
        .collect()
}

pub struct System;
impl Host for System {
    fn label(&self) -> &'static str {
        "macOS USB"
    }
    fn scan(&self) -> Result<Vec<Port>> {
        let mut ptr = null_mut();
        // Single-threaded command. Copy all needed fields before the next getmntinfo call.
        let n = unsafe { libc::getmntinfo(&mut ptr, libc::MNT_NOWAIT) };
        ensure!(n > 0 && !ptr.is_null(), "macOS 无法枚举已挂载宗卷。");
        let mounts = unsafe { std::slice::from_raw_parts(ptr, n as usize) };
        let mut ports = Vec::new();
        for v in mounts {
            let root = bytes(&v.f_mntonname);
            if !root.starts_with(b"/Volumes/")
                || !matches!(bytes(&v.f_fstypename).as_slice(), b"msdos" | b"exfat")
            {
                continue;
            }
            let bsd = bytes(&v.f_mntfromname);
            let Some((usb, arrival)) = identity(&bsd) else {
                continue;
            };
            let root = PathBuf::from(OsString::from_vec(root));
            let Ok(meta) = root.symlink_metadata() else {
                continue;
            };
            if !meta.is_dir() {
                continue;
            }
            ports.push(Port {
                root,
                usb,
                connection: boot_session().map(|boot| format!("{boot}-{arrival}")),
                identity: String::from_utf8_lossy(&bsd).into_owned(),
                arrival,
                dev: Some(meta.dev()),
                readonly: v.f_flags & libc::MNT_RDONLY as u32 != 0,
            });
        }
        Ok(ports)
    }
}
