//! Native owner-drawn buttons retain Win32's keyboard and accessibility behavior.
use super::*;
use std::cell::Cell;
use windows_sys::Win32::{
    Graphics::Gdi::*,
    UI::Controls::{ODS_FOCUS, ODS_SELECTED},
};

thread_local! {
    pub(super) static DPI:Cell<i32>=const{Cell::new(96)};
    static ICON:Cell<HICON>=const{Cell::new(null_mut())};
}
const BG: u32 = 0xf4f7fa;
const INK: u32 = 0x16283d;
const TEAL: u32 = 0x007d70;
const HINT: u32 = 0x526982;
const EDGE: u32 = 0xd7e1eb;
const WHITE: u32 = 0xffffff;
const DIM: u32 = 0x8a9caf;
pub(super) fn px(x: i32) -> i32 {
    (x * DPI.get() + 48) / 96
}
fn rgb(c: u32) -> u32 {
    (c & 255) << 16 | (c & 0xff00) | ((c >> 16) & 255)
}
fn rect(x: i32, y: i32, w: i32, h: i32) -> RECT {
    RECT {
        left: px(x),
        top: px(y),
        right: px(x + w),
        bottom: px(y + h),
    }
}

pub(super) fn icon() -> HICON {
    const ICO: &[u8] = include_bytes!("../app.ico");
    // Use the largest image in our multi-size icon directory.
    let entry = 6 + (u16::from_le_bytes([ICO[4], ICO[5]]) as usize - 1) * 16;
    let start = u32::from_le_bytes(ICO[entry + 12..entry + 16].try_into().unwrap()) as usize;
    let bytes = &ICO[start..];
    let h = unsafe {
        CreateIconFromResourceEx(
            bytes.as_ptr(),
            bytes.len() as u32,
            1,
            0x30000,
            px(40),
            px(40),
            0,
        )
    };
    ICON.set(h);
    h
}

struct Canvas(HDC);
impl Canvas {
    unsafe fn card(&self, r: RECT, rad: i32, fill: u32, edge: u32) {
        let brush = CreateSolidBrush(rgb(fill));
        let pen = CreatePen(PS_SOLID, px(1), rgb(edge));
        let old_brush = SelectObject(self.0, brush);
        let old_pen = SelectObject(self.0, pen);
        RoundRect(
            self.0,
            r.left,
            r.top,
            r.right,
            r.bottom,
            px(rad * 2),
            px(rad * 2),
        );
        SelectObject(self.0, old_brush);
        SelectObject(self.0, old_pen);
        DeleteObject(brush);
        DeleteObject(pen);
    }

    unsafe fn text(
        &self,
        mut r: RECT,
        content: &str,
        sz: i32,
        weight: i32,
        color: u32,
        flags: u32,
    ) {
        let face = if content.is_ascii()
            && content.len() == 8
            && content.bytes().all(|x| x.is_ascii_hexdigit())
        {
            w!("Consolas")
        } else if content.is_ascii() {
            w!("Segoe UI")
        } else {
            w!("Microsoft YaHei UI")
        };
        let font = CreateFontW(
            -px(sz),
            0,
            0,
            0,
            weight,
            0,
            0,
            0,
            DEFAULT_CHARSET as u32,
            0,
            0,
            CLEARTYPE_QUALITY as u32,
            0,
            face,
        );
        let old = SelectObject(self.0, font);
        SetBkMode(self.0, TRANSPARENT as i32);
        SetTextColor(self.0, rgb(color));
        let align = if flags & DT_WORDBREAK == 0 {
            DT_SINGLELINE | DT_VCENTER
        } else {
            0
        };
        DrawTextW(
            self.0,
            wide(content).as_ptr(),
            -1,
            &mut r,
            DT_NOPREFIX | DT_END_ELLIPSIS | align | flags,
        );
        SelectObject(self.0, old);
        DeleteObject(font);
    }

    unsafe fn panel(&self, v: &View) {
        DrawIconEx(
            self.0,
            px(22),
            px(17),
            ICON.get(),
            px(38),
            px(38),
            0,
            null_mut(),
            DI_NORMAL,
        );
        self.text(rect(71, 13, 106, 42), "DAPLink", 24, 700, INK, 0);
        self.text(
            rect(172, 17, 197, 38),
            if v.demo {
                "离线演示"
            } else {
                "无线地址切换"
            },
            15,
            400,
            HINT,
            0,
        );

        self.card(rect(22, 71, 460, 113), 14, INK, INK);
        let d = v.selected();
        let multi = v.state.devices.len() > 1;
        let (badge, heading, detail, accent) = if v.busy && !v.writing {
            (
                "检测中",
                "正在检测探针".to_owned(),
                "正在读取 Horco V208 的设备信息".to_owned(),
                0xf7c672,
            )
        } else if let Some(d) = d {
            let name = v
                .state
                .profiles
                .iter()
                .find(|p| p.id == d.id)
                .map(|p| p.name.as_str())
                .unwrap_or("未命名");
            let name = if !d.id.is_empty() {
                format!("{name}    {}", d.id)
            } else {
                "配置不可用".into()
            };
            let sn = if v.demo {
                "模拟设备".into()
            } else {
                d.drive.clone()
            };
            (
                if d.ready {
                    "当前配置"
                } else {
                    "暂不可写"
                },
                name,
                format!("{sn}    ·    SN  {}    ·    {}", d.serial, d.rate),
                if d.ready { 0x5ee5c5 } else { 0xffba78 },
            )
        } else if multi {
            (
                "多支主机",
                "请选择主机".into(),
                "使用右上角的按钮选择要切换的探针".into(),
                0xffcf67,
            )
        } else if v.error {
            (
                "检测异常",
                "暂时无法读取设备".into(),
                "请检查设备连接，关闭占用程序后重新检测".into(),
                0xffbb80,
            )
        } else {
            (
                "未连接",
                "等待接入探针".into(),
                "连接 Horco V208 无线主机后，点击「重新检测」".into(),
                0x9eafc3,
            )
        };
        self.card(rect(41, 91, 8, 8), 4, accent, accent);
        self.text(rect(57, 81, 260, 27), badge, 13, 400, 0xd6e2ef, 0);
        if !multi || v.pinned {
            self.text(
                rect(277, 81, 185, 27),
                "Horco  /  V208",
                13,
                400,
                0xc3d2e3,
                DT_RIGHT,
            );
        }
        self.text(rect(40, 106, 420, 39), &heading, 24, 700, WHITE, 0);
        self.text(rect(41, 143, 418, 30), &detail, 13, 400, 0xc3d2e3, 0);
        self.text(rect(23, 187, 165, 36), "目标地址", 15, 700, INK, 0);
        let hint = if v.demo {
            "仅修改临时副本"
        } else if v.state.auto_restart {
            "写入后请求 USB 重启"
        } else {
            "写入后需重新上电"
        };
        self.text(rect(194, 187, 286, 36), hint, 12, 400, HINT, DT_RIGHT);

        let msg = if v.writing {
            "正在操作，请勿拔出探针…"
        } else if !v.note.is_empty() {
            v.note.trim()
        } else if v.demo {
            "演示模式不会访问真实设备。可试用切换和撤销。"
        } else {
            "切换前请停止调试、烧录和串口通信。工具会备份原始配置。"
        };
        let (bg, fg) = if v.error {
            (0xffeddc, 0x903900)
        } else if !v.note.is_empty() {
            (0xddf4ed, 0x036154)
        } else {
            (0xe7edf4, 0x425974)
        };
        self.card(rect(22, 413, 460, 45), 8, bg, bg);
        if msg.chars().count() <= 32 {
            self.text(rect(34, 413, 435, 45), msg, 13, 400, fg, 0);
        } else {
            self.text(rect(34, 418, 435, 36), msg, 12, 400, fg, DT_WORDBREAK);
        }
    }
    unsafe fn control(&self, v: &View, button: &DRAWITEMSTRUCT) {
        let id = button.CtlID as usize;
        let enabled = v.enabled(id);
        let down = button.itemState & ODS_SELECTED != 0;
        let r = button.rcItem;
        let fg = if enabled { TEAL } else { DIM };
        if (FIRST..=203).contains(&id) {
            let i = id - FIRST;
            let Some(p) = v.state.profiles.get(i) else {
                return;
            };
            let active = v.selected().is_some_and(|d| d.id == p.id);
            let (fill, edge) = if active {
                (0xe4f7f1, 0x72cabb)
            } else if down {
                (0xdff2ed, TEAL)
            } else {
                (WHITE, EDGE)
            };
            self.card(r, 10, fill, edge);
            let (tint, ink) = [
                (0xe7f0ff, 0x2462af),
                (0xefeafe, 0x7650c2),
                (0xdaf5ef, 0x007d70),
            ][i];
            self.card(rect(14, 11, 33, 33), 8, tint, tint);
            self.text(
                rect(14, 10, 33, 33),
                &format!("0{}", i + 1),
                14,
                700,
                ink,
                DT_CENTER,
            );
            self.text(rect(59, 0, 153, 54), &p.name, 17, 600, INK, 0);
            self.text(rect(216, 1, 124, 54), &p.id, 17, 400, HINT, 0);
            let status = if active {
                "当前配置"
            } else if enabled {
                "切换  ›"
            } else {
                "—"
            };
            self.text(
                rect(339, 0, 102, 54),
                status,
                13,
                600,
                if active { TEAL } else { fg },
                DT_RIGHT,
            );
        } else {
            let title = match id {
                SCAN => "重新检测".to_string(),
                PICK => "选择主机".to_string(),
                UNDO => {
                    if let Some(d) = v.selected().filter(|d| !d.undo_id.is_empty()) {
                        let prev = v
                            .state
                            .profiles
                            .iter()
                            .find(|p| p.id == d.undo_id)
                            .map(|p| &p.name)
                            .unwrap_or(&d.undo_id);
                        format!("撤销至 {prev}")
                    } else {
                        "撤销上次切换".into()
                    }
                }
                _ => "更多操作  ···".into(),
            };
            let (bg, border, text) = if id == SCAN && enabled {
                let c = if down { 0x005c51 } else { TEAL };
                (c, c, WHITE)
            } else if id == PICK {
                (0x30445b, 0x51677f, WHITE)
            } else {
                (
                    if down { 0xdbebe9 } else { WHITE },
                    EDGE,
                    if enabled { INK } else { DIM },
                )
            };
            self.card(r, 8, bg, border);
            self.text(
                RECT {
                    left: px(6),
                    right: r.right - px(6),
                    ..r
                },
                &title,
                13,
                500,
                text,
                DT_CENTER,
            );
        }
        if button.itemState & ODS_FOCUS != 0 {
            DrawFocusRect(
                self.0,
                &RECT {
                    left: px(4),
                    top: px(4),
                    right: r.right - px(4),
                    bottom: r.bottom - px(4),
                },
            );
        }
    }
}

unsafe fn buffer(dc: HDC, r: RECT, bg: u32, draw: impl FnOnce(&Canvas)) {
    let mem = CreateCompatibleDC(dc);
    let bitmap = CreateCompatibleBitmap(dc, r.right, r.bottom);
    let prev = SelectObject(mem, bitmap);
    let brush = CreateSolidBrush(rgb(bg));
    FillRect(mem, &r, brush);
    draw(&Canvas(mem));
    BitBlt(dc, 0, 0, r.right, r.bottom, mem, 0, 0, SRCCOPY);
    SelectObject(mem, prev);
    DeleteObject(bitmap);
    DeleteObject(brush);
    DeleteDC(mem);
}

pub(super) unsafe fn button(_hwnd: HWND, button: &DRAWITEMSTRUCT) {
    let bg = if button.CtlID as usize == PICK {
        INK
    } else {
        BG
    };
    buffer(button.hDC, button.rcItem, bg, |c| {
        VIEW.with_borrow(|v| c.control(v, button))
    });
}
pub(super) unsafe fn client(hwnd: HWND, dc: HDC) {
    let mut r = RECT::default();
    GetClientRect(hwnd, &mut r);
    buffer(dc, r, BG, |c| VIEW.with_borrow(|v| c.panel(v)));
}
pub(super) unsafe fn window(hwnd: HWND) {
    let mut ps = PAINTSTRUCT::default();
    let dc = BeginPaint(hwnd, &mut ps);
    client(hwnd, dc);
    EndPaint(hwnd, &ps);
}
