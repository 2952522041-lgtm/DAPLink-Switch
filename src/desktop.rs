//! Windows desktop entry. UI and device I/O are deliberately on different threads.
use crate::{
    engine::{Device, Engine, Host, Outcome, State},
    profiles, windows,
    windows::wide,
};
use anyhow::{ensure, Result};
use std::{
    cell::RefCell,
    path::PathBuf,
    ptr::{null, null_mut},
    sync::mpsc,
};
use windows_sys::{
    core::w,
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM},
        Graphics::Gdi::{InvalidateRect, UpdateWindow},
        System::{
            Console::{FreeConsole, GetConsoleProcessList},
            LibraryLoader::GetModuleHandleW,
        },
        UI::{
            Controls::DRAWITEMSTRUCT, HiDpi::*, Input::KeyboardAndMouse::EnableWindow,
            WindowsAndMessaging::*,
        },
    },
};
mod paint;
const W: i32 = 504;
const H: i32 = 524;
const ACTION: u32 = WM_APP + 1;
const FINISH: u32 = WM_APP + 2;
const SCAN: usize = 101;
const PICK: usize = 102;
const FIRST: usize = 201;
const UNDO: usize = 301;
const MORE: usize = 302;
const CLASS: *const u16 = w!("DapLinkSwitch.Desktop");

pub fn launch_args(mut args: Vec<String>) -> (Vec<String>, bool) {
    // A double click creates a private console. Never detach a shared terminal.
    let plain = args.is_empty() || args == ["--demo"];
    let mut list = [0u32; 2];
    let own = plain && unsafe { GetConsoleProcessList(list.as_mut_ptr(), 2) } == 1;
    if plain && (cfg!(feature = "desktop") || own) {
        if own {
            unsafe {
                FreeConsole();
            }
        }
        args.push("gui".into());
    }
    let gui =
        args.iter().any(|x| x.eq_ignore_ascii_case("gui")) && !args.iter().any(|x| x == "--json");
    (args, gui)
}

pub fn startup_error(message: &str) {
    unsafe {
        MessageBoxW(
            null_mut(),
            wide(message).as_ptr(),
            w!("DAPLink Switch"),
            MB_OK | MB_ICONERROR,
        );
    }
}

enum Job {
    Scan,
    Change(Device, String, bool),
    Cycle(Device),
    Restart(bool),
}

fn perform(engine: &Engine, job: Job, demo: bool) -> Result<Outcome> {
    if matches!(job, Job::Scan) {
        return Ok(Outcome::note(""));
    }
    let _gate = if demo { None } else { Some(windows::lock()?) };
    match job {
        Job::Change(d, target, undo) => engine.switch(&d, &target, undo, false),
        Job::Cycle(d) => engine.cycle(&d),
        Job::Restart(on) => engine.set_restart(on),
        Job::Scan => unreachable!(),
    }
}

struct View {
    state: State,
    selected: Option<String>,
    pinned: bool,
    demo: bool,
    busy: bool,
    writing: bool,
    error: bool,
    note: String,
}
impl View {
    fn new() -> Self {
        Self {
            state: State {
                profiles: profiles::defaults(),
                devices: Vec::new(),
                auto_restart: false,
                warning: String::new(),
            },
            selected: None,
            pinned: false,
            demo: false,
            busy: false,
            writing: false,
            error: false,
            note: String::new(),
        }
    }
    fn selected(&self) -> Option<&Device> {
        let serial = self.selected.as_ref()?;
        self.state.devices.iter().find(|d| &d.serial == serial)
    }
    fn enabled(&self, id: usize) -> bool {
        if self.busy {
            return false;
        }
        match id {
            SCAN | MORE => true,
            PICK => self.state.devices.len() > 1 && !self.pinned,
            _ => self.selected().is_some_and(|d| {
                d.ready
                    && match id {
                        UNDO => !d.undo_id.is_empty(),
                        FIRST..=203 => self
                            .state
                            .profiles
                            .get(id - FIRST)
                            .is_some_and(|p| p.id != d.id),
                        _ => false,
                    }
            }),
        }
    }
    fn update(&mut self, reply: Result<Outcome>, state: Result<State>) {
        self.busy = false;
        self.writing = false;
        self.error = false;
        self.note = match reply {
            Ok(out) => {
                self.error = out.code() != 0;
                out.message
            }
            Err(e) => {
                self.error = true;
                format!("{e:#}")
            }
        };
        match state {
            Err(e) => {
                self.state.devices.clear();
                self.error = true;
                self.note.push_str(&format!(" 检测失败。{e:#}"));
            }
            Ok(mut state) => {
                if self.pinned {
                    state
                        .devices
                        .retain(|p| Some(&p.serial) == self.selected.as_ref());
                }
                if !self.pinned
                    && !state
                        .devices
                        .iter()
                        .any(|d| Some(&d.serial) == self.selected.as_ref())
                {
                    self.selected = if state.devices.len() == 1 {
                        Some(state.devices[0].serial.clone())
                    } else {
                        None
                    };
                }
                self.state = state;
            }
        }
        if self.note.is_empty() {
            if let Some(d) = self.selected().filter(|d| !d.ready) {
                self.note = d.issue.clone();
                self.error = true;
            } else if !self.state.warning.is_empty() {
                self.error = true;
                self.note = self.state.warning.clone();
            }
        }
    }
}
thread_local! {static VIEW:RefCell<View>=RefCell::new(View::new());}

const CONTROLS: &[(usize, &str, i32, i32, i32, i32)] = &[
    (SCAN, "重新检测", 382, 19, 100, 34),
    (PICK, "选择主机", 383, 87, 83, 28),
    (201, "Trident 1af12ab4", 22, 225, 460, 55),
    (202, "Central 375f0497", 22, 286, 460, 55),
    (203, "Tele 1af12ab7", 22, 347, 460, 55),
    (UNDO, "撤销上次切换", 22, 469, 188, 34),
    (MORE, "更多操作", 368, 469, 114, 34),
];

fn repaint(hwnd: HWND) {
    VIEW.with_borrow(|v| unsafe {
        for &(id, ..) in CONTROLS {
            let b = GetDlgItem(hwnd, id as i32);
            if id == PICK {
                ShowWindow(
                    b,
                    if v.state.devices.len() > 1 && !v.pinned {
                        SW_SHOWNA
                    } else {
                        SW_HIDE
                    },
                );
            }
            EnableWindow(b, v.enabled(id) as i32);
            InvalidateRect(b, null(), 0);
        }
        InvalidateRect(hwnd, null(), 0);
        UpdateWindow(hwnd);
    });
}

fn ask(parent: HWND, message: &str) -> bool {
    unsafe {
        MessageBoxW(
            parent,
            wide(message).as_ptr(),
            w!("DAPLink Switch"),
            MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2,
        ) == IDYES
    }
}

fn action(hwnd: HWND, id: usize) -> Option<Job> {
    let allowed = VIEW.with_borrow(|v| v.enabled(id));
    if !allowed {
        return None;
    }
    if id == SCAN {
        return Some(Job::Scan);
    }
    if id == PICK {
        let ports = VIEW.with_borrow(|v| {
            v.state
                .devices
                .iter()
                .map(|d| format!("{}    {}    {}", d.serial, d.drive, d.id))
                .collect::<Vec<_>>()
        });
        if let Ok(Some(index)) = crate::picker::choose("选择主机", &ports) {
            VIEW.with_borrow_mut(|v| {
                v.selected = v.state.devices.get(index).map(|d| d.serial.clone());
            });
            return Some(Job::Scan);
        }
        return None;
    }
    let device = VIEW.with_borrow(|v| v.selected().filter(|d| d.ready).cloned());
    if id == MORE {
        let (mut items, extra, auto, demo, note) = VIEW.with_borrow(|v| {
            let mut entries = Vec::new();
            let mut addresses = Vec::new();
            for p in v.state.profiles.iter().skip(3).filter(|_| device.is_some()) {
                entries.push(format!("切换到 {}    {}", p.name, p.id));
                addresses.push(p.id.clone());
            }
            (
                entries,
                addresses,
                v.state.auto_restart,
                v.demo,
                v.note.clone(),
            )
        });
        let details = items.len();
        items.push("查看状态与帮助".to_string());
        if !demo {
            items.push(
                if auto {
                    "关闭切换后自动重启"
                } else {
                    "开启切换后自动重启"
                }
                .into(),
            );
            if device.is_some() {
                items.push("尝试循环当前 USB 端口…".into());
            }
        }
        let i = crate::picker::choose("更多操作", &items).ok()??;
        if let Some(addr) = extra.get(i) {
            return Some(Job::Change(device?, addr.clone(), false));
        }
        if i == details {
            let msg=format!("{}\n\n切换前请停止调试、烧录和串口通信。写入后请重新插拔主机，并核对实际连接的目标板。\n\n在终端用 dap add 名称 8位ID 添加预设，刷新后在更多操作中选择。\n\nDAPLink Switch {}",note.trim(),env!("CARGO_PKG_VERSION"));
            unsafe {
                MessageBoxW(
                    hwnd,
                    wide(msg.trim()).as_ptr(),
                    w!("DAPLink Switch"),
                    MB_OK | MB_ICONINFORMATION,
                );
            }
        } else if i == details + 1 && !demo {
            if auto || ask(hwnd,"开启后，切换或撤销会请求管理员授权来重启探针。USB 重启不能保证重新上电。确定开启吗？") {
                return Some(Job::Restart(!auto));
            }
        } else if !demo {
            let d = device?;
            if ask(hwnd,&format!("确认已停止调试、烧录和串口通信？\n\n将尝试断开并重新连接 {}，不会改写 ID。此操作需要管理员权限，无法保证切断 5V 供电。",d.serial)){
                return Some(Job::Cycle(d));
            }
        }
        return None;
    }
    let d = device?;
    let target = if id == UNDO {
        d.undo_id.clone()
    } else {
        VIEW.with_borrow(|v| v.state.profiles.get(id - FIRST).map(|p| p.id.clone()))?
    };
    Some(Job::Change(d, target, id == UNDO))
}

// WM_COMMAND is posted back to the outer event loop. No mutable view borrow
// is held across native calls, which can synchronously re-enter this callback.
unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            paint::window(hwnd);
            0
        }
        WM_PRINTCLIENT => {
            paint::client(hwnd, wp as _);
            0
        }
        WM_DRAWITEM if lp != 0 => {
            paint::button(hwnd, &*(lp as *const DRAWITEMSTRUCT));
            1
        }
        WM_COMMAND => {
            if wp >> 16 == BN_CLICKED as usize && lp != 0 {
                PostMessageW(hwnd, ACTION, wp & 0xffff, 0);
            }
            0
        }
        WM_DEVICECHANGE => {
            if VIEW.with_borrow(|v| !v.demo && !v.busy) {
                SetTimer(hwnd, 9, 850, None);
            }
            0
        }
        WM_TIMER if wp == 9 => {
            KillTimer(hwnd, 9);
            PostMessageW(hwnd, ACTION, SCAN, 0);
            0
        }
        WM_CLOSE => {
            if !VIEW.with_borrow(|v| v.writing) {
                DestroyWindow(hwnd);
            }
            0
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

fn create() -> Result<HWND> {
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_SYSTEM_AWARE);
        let dpi = GetDpiForSystem() as i32;
        paint::DPI.set(dpi);
        let instance = GetModuleHandleW(null());
        let icon = paint::icon();
        let class = WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            hInstance: instance,
            lpszClassName: CLASS,
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hIcon: icon,
            ..Default::default()
        };
        ensure!(
            RegisterClassW(&class) != 0,
            "无法注册窗口。{}",
            std::io::Error::last_os_error()
        );
        let style = WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_CLIPCHILDREN;
        let mut frame = RECT {
            left: 0,
            top: 0,
            right: paint::px(W),
            bottom: paint::px(H),
        };
        AdjustWindowRectEx(&mut frame, style, 0, 0);
        let width = frame.right - frame.left;
        let height = frame.bottom - frame.top;
        let mut area = RECT::default();
        SystemParametersInfoW(SPI_GETWORKAREA, 0, (&mut area as *mut RECT).cast(), 0);
        let title = wide(concat!(
            "DAPLink Switch ",
            env!("CARGO_PKG_VERSION"),
            "  ·  无线地址切换"
        ));
        let hwnd = CreateWindowExW(
            0,
            CLASS,
            title.as_ptr(),
            style,
            area.left + ((area.right - area.left - width) / 2).max(0),
            area.top + ((area.bottom - area.top - height) / 2).max(0),
            width,
            height,
            null_mut(),
            null_mut(),
            instance,
            null(),
        );
        ensure!(
            !hwnd.is_null(),
            "无法创建 DAPLink 窗口。{}",
            std::io::Error::last_os_error()
        );
        for &(id, name, x, y, width, height) in CONTROLS {
            let style = WS_CHILD
                | WS_TABSTOP
                | BS_OWNERDRAW as u32
                | if id == PICK { 0 } else { WS_VISIBLE };
            let button = CreateWindowExW(
                0,
                w!("BUTTON"),
                wide(name).as_ptr(),
                style,
                paint::px(x),
                paint::px(y),
                paint::px(width),
                paint::px(height),
                hwnd,
                id as HMENU,
                instance,
                null(),
            );
            ensure!(!button.is_null(), "无法创建操作按钮。");
        }
        ShowWindow(hwnd, SW_SHOWNORMAL);
        UpdateWindow(hwnd);
        Ok(hwnd)
    }
}

pub fn run(
    home: PathBuf,
    host: &(dyn Host + Sync),
    serial: Option<String>,
    demo: bool,
) -> Result<u8> {
    VIEW.with_borrow_mut(|v| {
        v.demo = demo;
        v.pinned = serial.is_some();
        v.selected = serial;
        v.busy = true;
    });
    let hwnd = create()?;
    let handle = hwnd as usize;
    std::thread::scope(|scope| -> Result<u8> {
        let (send, receive) = mpsc::channel::<Job>();
        let (publish, results) = mpsc::channel();
        scope.spawn(move || {
            let engine = Engine { home, host };
            while let Ok(job) = receive.recv() {
                let outcome = perform(&engine, job, demo);
                let state = engine.state();
                if publish.send((outcome, state)).is_err() {
                    break;
                }
                unsafe {
                    PostMessageW(handle as HWND, FINISH, 0, 0);
                }
            }
        });
        let submit = |job: Job| -> Result<()> {
            VIEW.with_borrow_mut(|v| {
                v.busy = true;
                v.writing = !matches!(job, Job::Scan);
                v.error = false;
                v.note.clear();
            });
            repaint(hwnd);
            send.send(job)
                .map_err(|_| anyhow::anyhow!("设备任务已停止。"))
        };
        submit(Job::Scan)?;
        unsafe {
            let mut event = MSG::default();
            loop {
                let result = GetMessageW(&mut event, null_mut(), 0, 0);
                ensure!(result >= 0, "无法读取窗口消息。");
                if result == 0 {
                    break;
                }
                if event.hwnd == hwnd && event.message == FINISH {
                    if let Ok((reply, state)) = results.try_recv() {
                        VIEW.with_borrow_mut(|v| v.update(reply, state));
                        repaint(hwnd);
                    }
                } else if event.hwnd == hwnd && event.message == ACTION {
                    if let Some(job) = action(hwnd, event.wParam) {
                        submit(job)?;
                    }
                } else if IsDialogMessageW(hwnd, &event) == 0 {
                    TranslateMessage(&event);
                    DispatchMessageW(&event);
                }
            }
        }
        drop(send);
        Ok(0)
    })
}
