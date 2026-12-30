//! Terminal interface. Only an explicit Enter or Undo can write to a probe.
use crate::{
    cli::clean,
    engine::{Device, Engine, State},
    profiles,
};
use anyhow::{ensure, Context, Result};
use crossterm::{
    cursor::{Hide, MoveTo, Show},
    event::{self, Event, KeyCode, KeyEventKind, KeyModifiers},
    execute, queue,
    style::{Color, Print, ResetColor, SetBackgroundColor, SetForegroundColor},
    terminal::{self, Clear, ClearType, EnterAlternateScreen, LeaveAlternateScreen},
};
use std::io::{self, IsTerminal, Write};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

pub enum Source<'a> {
    Local(&'a Engine<'a>),
    #[cfg(target_os = "linux")]
    Windows,
}

impl Source<'_> {
    fn label(&self) -> &'static str {
        match self {
            Self::Local(e) => e.host.label(),
            #[cfg(target_os = "linux")]
            Self::Windows => "WSL · Windows USB",
        }
    }
    fn read(&self) -> Result<State> {
        match self {
            Self::Local(e) => e.state(),
            #[cfg(target_os = "linux")]
            Self::Windows => {
                let mut response = interop(&["status"])?;
                Ok(serde_json::from_value(response["State"].take())?)
            }
        }
    }
    fn change(&self, d: &Device, target: &str, undo: bool) -> Result<String> {
        match self {
            Self::Local(e) => {
                #[cfg(windows)]
                let _gate = if !e.host.is_demo() {
                    Some(crate::windows::lock()?)
                } else {
                    None
                };
                Ok(e.switch(d, target, undo)?.message)
            }
            #[cfg(target_os = "linux")]
            Self::Windows => {
                let mut args = vec!["--serial", d.serial.as_str(), "--expect", d.id.as_str()];
                if undo {
                    args.push("undo");
                } else {
                    args.extend(["set", target]);
                }
                let res = interop(&args)?;
                Ok(res["Message"]
                    .as_str()
                    .context("Windows 未返回切换结果。")?
                    .into())
            }
        }
    }
}

// Keep the renderer and raw terminal in Linux. A child performs only the existing
// non-interactive Windows bridge command, with fixed argv and no inherited input.
#[cfg(target_os = "linux")]
fn interop(args: &[&str]) -> Result<serde_json::Value> {
    let child = std::process::Command::new(std::env::current_exe()?)
        .arg("--json")
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()?;
    let obj: serde_json::Value =
        serde_json::from_slice(&child.stdout).context("未收到有效的 Windows JSON 响应。")?;
    ensure!(
        obj["Ok"] == true && child.status.success(),
        "{}",
        obj["Message"].as_str().unwrap_or("Windows 操作失败。")
    );
    Ok(obj)
}

struct Terminal;
impl Terminal {
    fn enter() -> Result<Self> {
        ensure!(
            io::stdin().is_terminal() && io::stdout().is_terminal(),
            "dap tui 需要交互式终端。脚本请使用 dap status --json。"
        );
        terminal::enable_raw_mode()?;
        let guard = Self;
        execute!(io::stdout(), EnterAlternateScreen, Hide)?;
        Ok(guard)
    }
}
impl Drop for Terminal {
    fn drop(&mut self) {
        let _ = execute!(io::stdout(), ResetColor, Show, LeaveAlternateScreen);
        let _ = terminal::disable_raw_mode();
    }
}

struct Menu {
    state: State,
    serial: Option<String>,
    fixed: bool,
    row: usize,
    note: String,
    error: bool,
}
impl Menu {
    fn new(sn: Option<&str>) -> Self {
        Self {
            state: State {
                profiles: profiles::defaults(),
                devices: vec![],
                warning: String::new(),
            },
            serial: sn.map(str::to_owned),
            fixed: sn.is_some(),
            row: 0,
            note: String::new(),
            error: false,
        }
    }
    fn device(&self) -> Option<&Device> {
        let sn = self.serial.as_ref()?;
        let mut ds = self.state.devices.iter().filter(|d| d.serial == *sn);
        let d = ds.next()?;
        ds.next().is_none().then_some(d)
    }
    fn refresh(&mut self, src: &Source, first: bool) {
        self.note.clear();
        self.error = false;
        let state = match src.read() {
            Ok(s) => s,
            Err(e) => {
                self.state.devices.clear();
                self.error = true;
                self.note = format!("{e:#}");
                return;
            }
        };
        self.state = state;
        if !self.fixed && self.device().is_none() {
            self.serial = if self.state.devices.len() == 1 {
                Some(self.state.devices[0].serial.clone())
            } else {
                None
            };
        }
        if first {
            self.row = self
                .device()
                .and_then(|d| self.state.profiles.iter().position(|p| p.id == d.id))
                .unwrap_or(0);
        }
        self.row = self.row.min(self.state.profiles.len().saturating_sub(1));
        if let Some(d) = self.device() {
            self.note = d.issue.clone();
        } else if self.fixed {
            self.note = "未找到唯一匹配的主机。请核对序列号。".into();
        } else if self.state.devices.len() > 1 {
            self.note = "请按 Tab 选择要操作的主机。".into();
        }
        if self.note.is_empty() {
            self.note = self.state.warning.clone();
        }
        self.error = !self.note.is_empty();
    }
    fn next_device(&mut self) {
        if self.fixed || self.state.devices.is_empty() {
            return;
        }
        let list = &self.state.devices;
        let next = list
            .iter()
            .position(|d| self.serial.as_ref() == Some(&d.serial))
            .map_or(0, |i| (i + 1) % list.len());
        self.serial = Some(list[next].serial.clone());
        self.note = self.device().map_or_else(
            || "序列号重复，请仅连接一支主机。".into(),
            |d| d.issue.clone(),
        );
        self.error = !self.note.is_empty();
    }
    fn apply(&self, src: &Source, undo: bool) -> Result<String> {
        let d = self.device().context("请连接并选中唯一主机。")?;
        ensure!(d.ready, "{}", d.issue);
        let target = if undo {
            ensure!(!d.undo_id.is_empty(), "没有匹配的撤销记录。");
            &d.undo_id
        } else {
            &self
                .state
                .profiles
                .get(self.row)
                .context("请先选择预设。")?
                .id
        };
        src.change(d, target, undo)
    }
    fn act(&mut self, src: &Source, undo: bool) {
        let out = self.apply(src, undo);
        self.refresh(src, false);
        match out {
            Ok(s) => {
                self.note = format!("{s} {}", self.note);
            }
            Err(e) => {
                self.note = format!("{e:#}");
                self.error = true;
            }
        }
    }
    fn navigate(&mut self, key: KeyCode) {
        let n = self.state.profiles.len();
        if n == 0 {
            return;
        }
        match key {
            KeyCode::Up | KeyCode::Char('k') => self.row = (self.row + n - 1) % n,
            KeyCode::Down | KeyCode::Char('j') => self.row = (self.row + 1) % n,
            KeyCode::Home => self.row = 0,
            KeyCode::End => self.row = n - 1,
            KeyCode::Char(ch @ '1'..='9') if (ch as usize - 48) <= n => self.row = ch as usize - 49,
            KeyCode::Tab => self.next_device(),
            _ => {}
        }
    }
}

fn clip(text: &str, width: usize) -> String {
    let safe = clean(text);
    if safe.width() <= width {
        return safe;
    }
    let mut free = width.saturating_sub(1);
    let mut out = String::new();
    for c in safe.chars() {
        let w = c.width().unwrap_or(0);
        if w > free {
            break;
        }
        out.push(c);
        free -= w;
    }
    if width > 0 {
        out.push('…');
    }
    out
}
// Keep the confirmation and the next step visible even in a 40-column terminal.
fn status_lines(message: &str, width: usize) -> (&str, &str) {
    let text = message.trim();
    if text.width() > width {
        if let Some(pos) = text.find('。') {
            return text.split_at(pos + '。'.len_utf8());
        }
    }
    (text, "")
}

fn render(m: &Menu, label: &str) -> Result<()> {
    let (cols, rows) = terminal::size()?;
    let mut out = io::stdout().lock();
    let width = (cols.saturating_sub(2) as usize).min(86);
    let x = (cols.saturating_sub(width as u16)) / 2;
    queue!(out, ResetColor, MoveTo(0, 0), Clear(ClearType::All))?;
    let mut line = |y: u16, s: &str, color: Color, sel: bool| -> io::Result<()> {
        let mut t = clip(s, width);
        if sel {
            t.push_str(&" ".repeat(width.saturating_sub(t.width())));
            queue!(out, SetBackgroundColor(Color::Cyan))?;
        }
        queue!(
            out,
            MoveTo(x, y),
            SetForegroundColor(color),
            Print(t),
            ResetColor
        )
    };
    if cols < 40 || rows < 13 {
        line(0, "请放大终端至 40 × 13，Q 退出", Color::Yellow, false)?;
        out.flush()?;
        return Ok(());
    }
    line(
        0,
        &format!("DAPLink   /   无线地址切换    ·    {label}"),
        Color::Cyan,
        false,
    )?;
    let d = m.device();
    let identity = if let Some(d) = d {
        let p = m
            .state
            .profiles
            .iter()
            .find(|p| p.id == d.id)
            .map_or("未命名", |p| &p.name);
        format!("当前配置   {p}  {}    {}  {}", d.id, d.mode, d.rate)
    } else if m.state.devices.is_empty() {
        "未连接   请接入 Horco V208 主机并按 R".into()
    } else {
        format!("检测到 {} 支探针，请按 Tab 选择", m.state.devices.len())
    };
    line(2, &identity, Color::White, false)?;
    if let Some(d) = d {
        let suffix = if label == "离线演示" {
            "模拟主机"
        } else {
            &d.drive
        };
        line(
            3,
            &format!("USB SN     {}    {suffix}", d.serial),
            Color::Grey,
            false,
        )?;
    }
    line(4, &"─".repeat(width), Color::DarkGrey, false)?;
    let count = m.state.profiles.len();
    let visible = rows as usize - 10;
    let first = (m.row + 1).saturating_sub(visible);
    for (i, p) in m
        .state
        .profiles
        .iter()
        .enumerate()
        .skip(first)
        .take(visible)
    {
        let selected = i == m.row;
        let active = d.is_some_and(|d| d.id == p.id);
        let name = clip(&p.name, (width - 26).min(28));
        let pad = " ".repeat((width - 26).min(28).saturating_sub(name.width()));
        let s = format!(
            " {} {:>2}   {name}{pad}  {}  {}",
            if selected { "›" } else { " " },
            i + 1,
            p.id,
            if active { "当前" } else { "" }
        );
        line(
            5 + (i - first) as u16,
            &s,
            if selected {
                Color::Black
            } else if active {
                Color::Green
            } else {
                Color::White
            },
            selected,
        )?;
    }
    let y = 5 + count.min(visible) as u16;
    line(y, &"─".repeat(width), Color::DarkGrey, false)?;
    let msg = if !m.note.is_empty() {
        &m.note[..]
    } else if label == "离线演示" {
        "模拟设备，不会访问 USB。"
    } else {
        "请先停止调试。写入后请手动重新插拔主机。"
    };
    let (first, next) = status_lines(msg, width);
    let color = if m.error { Color::Yellow } else { Color::Green };
    line(y + 1, first, color, false)?;
    if !next.is_empty() {
        line(y + 2, next, color, false)?;
    }
    line(
        y + 3,
        "↑↓ 选择    Enter 切换    U 撤销",
        Color::White,
        false,
    )?;
    line(y + 4, "Tab 换主机    R 刷新    Q 退出", Color::Cyan, false)?;
    out.flush()?;
    Ok(())
}

pub fn run(src: Source, serial: Option<&str>) -> Result<u8> {
    let _terminal = Terminal::enter()?;
    let mut m = Menu::new(serial);
    m.refresh(&src, true);
    loop {
        render(&m, src.label())?;
        match event::read()? {
            Event::Key(key) if key.kind == KeyEventKind::Press => {
                if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
                    break;
                }
                match key.code {
                    KeyCode::Esc | KeyCode::Char('q' | 'Q') => break,
                    KeyCode::Char('r' | 'R') => m.refresh(&src, false),
                    KeyCode::Enter | KeyCode::Char('u' | 'U') => {
                        let (w, h) = terminal::size()?;
                        if w < 40 || h < 13 {
                            continue;
                        }
                        m.note = "正在核对设备及配置，请勿拔出探针…".into();
                        m.error = false;
                        render(&m, src.label())?;
                        m.act(&src, key.code != KeyCode::Enter);
                    }
                    k => m.navigate(k),
                }
            }
            Event::Resize(_, _) => {}
            _ => continue,
        }
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::Demo;
    #[test]
    fn terminal_actions_only_write_on_confirm() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let demo = Demo::create(dir.path())?;
        let engine = Engine {
            home: dir.path().join("cfg"),
            host: &demo,
        };
        let source = Source::Local(&engine);
        let mut m = Menu::new(None);
        m.refresh(&source, true);
        m.navigate(KeyCode::Down);
        assert_eq!(m.row, 1);
        assert_eq!(m.device().unwrap().id, "1af12ab4");
        m.act(&source, false);
        assert_eq!(m.device().unwrap().id, "375f0497");
        m.act(&source, true);
        assert_eq!(m.device().unwrap().id, "1af12ab4");
        m.navigate(KeyCode::Char('3'));
        assert_eq!(m.row, 2);
        m.navigate(KeyCode::Down);
        assert_eq!(m.row, 0);
        m.navigate(KeyCode::Up);
        assert_eq!(m.row, 2);
        Ok(())
    }
    #[test]
    fn width_and_control_characters() {
        assert_eq!(clip("探针 1234", 5), "探针…");
        assert_eq!(clip("ab\x1bcd", 9), "ab�cd");
        let msg = "已写入并校验 375f0497。请先卸载配置盘，再手动重新插拔主机。";
        let (first, next) = status_lines(msg, 38);
        assert_eq!(first, "已写入并校验 375f0497。");
        assert!(next.contains("手动重新插拔") && next.width() <= 38);
        assert_eq!(status_lines(msg, 86), (msg, ""));
    }
}
