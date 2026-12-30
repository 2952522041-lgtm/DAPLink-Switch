//! Terminal interface. Only an explicit Enter or Undo can write to a probe.
use crate::{
    cli::clean,
    engine::{Action, Device, Engine, State},
    usb::{Filter, Usb},
};
use anyhow::{ensure, Context, Result};
use crossterm::{
    cursor::{Hide, MoveTo, Show},
    event::{self, Event, KeyCode, KeyEventKind, KeyModifiers},
    execute, queue,
    style::{Color, Print, ResetColor, SetBackgroundColor, SetForegroundColor},
    terminal::{self, Clear, ClearType, EnterAlternateScreen, LeaveAlternateScreen},
};
use std::collections::HashMap;
use std::io::{self, IsTerminal, Write};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

struct Terminal {
    colors: bool,
}
impl Terminal {
    fn enter() -> Result<Self> {
        ensure!(
            io::stdin().is_terminal() && io::stdout().is_terminal(),
            "dap tui 需要交互式终端。脚本请使用 dap status --json。"
        );
        terminal::enable_raw_mode()?;
        let guard = Self {
            colors: anstream::AutoStream::choice(&io::stdout()) != anstream::ColorChoice::Never,
        };
        // Use the same explicit --color override as clap, even with NO_COLOR set.
        crossterm::style::force_color_output(guard.colors);
        execute!(io::stdout(), EnterAlternateScreen, Hide)?;
        Ok(guard)
    }
}
impl Drop for Terminal {
    fn drop(&mut self) {
        if self.colors {
            let _ = execute!(io::stdout(), ResetColor);
        }
        let _ = execute!(io::stdout(), Show, LeaveAlternateScreen);
        let _ = terminal::disable_raw_mode();
    }
}

#[derive(Default)]
struct Menu {
    state: State,
    selected: Option<Usb>,
    cursors: HashMap<Usb, String>,
    row: usize,
    note: String,
    error: bool,
}
impl Menu {
    fn device(&self) -> Option<&Device> {
        self.state.device(self.selected.as_ref())
    }

    fn focus(&mut self) {
        self.row = self
            .device()
            .and_then(|d| self.cursors.get(&d.usb).or(d.profile_id.as_ref()))
            .and_then(|id| self.state.profiles.iter().position(|p| p.id == *id))
            .unwrap_or(0);
        self.note = if let Some(d) = self.device() {
            d.issue.clone()
        } else if !self.state.devices.is_empty() {
            "请按 Tab 选择要操作的主机。".into()
        } else {
            String::new()
        };
        if !self.state.warning.is_empty() {
            self.note = format!("{} {}", self.state.warning, self.note);
        }
        self.error = !self.note.is_empty();
    }

    fn refresh(&mut self, engine: &Engine, filter: &Filter) {
        let state = match engine.state().and_then(|s| s.select(filter)) {
            Ok(s) => s,
            Err(e) => {
                self.state = State::default();
                self.selected = None;
                self.error = true;
                self.note = format!("{e:#}");
                return;
            }
        };
        self.cursors.retain(|usb, _| {
            self.state
                .device(Some(usb))
                .is_some_and(|old| state.device(Some(usb)).is_some_and(|d| d.port == old.port))
        });
        let initial = self.state.devices.is_empty();
        self.state = state;
        if self.device().is_none() {
            self.selected = if (initial || filter.active()) && self.state.devices.len() == 1 {
                Some(self.state.devices[0].usb.clone())
            } else {
                None
            };
        }
        self.focus();
    }
    fn next_device(&mut self) {
        let list = &self.state.devices;
        if list.is_empty() {
            return;
        }
        let next = list
            .iter()
            .position(|d| self.selected.as_ref() == Some(&d.usb))
            .map_or(0, |i| (i + 1) % list.len());
        self.selected = (0..list.len())
            .map(|i| &list[(next + i) % list.len()].usb)
            .find(|usb| self.state.device(Some(usb)).is_some())
            .cloned();
        self.focus();
        if self.selected.is_none() {
            self.note = "USB 身份重复，无法选择。".into();
        }
    }
    fn apply(&self, engine: &Engine, undo: bool) -> Result<String> {
        let d = self.device().context("请连接并选中唯一主机。")?;
        let action = if undo {
            Action::Undo
        } else {
            Action::Set(
                self.state
                    .profiles
                    .get(self.row)
                    .context("没有可用的 profile，请检查配置。")?
                    .clone(),
            )
        };
        #[cfg(windows)]
        let _gate = if !engine.host.is_demo() {
            Some(crate::windows::lock()?)
        } else {
            None
        };
        Ok(engine.switch(d, action)?.message)
    }
    fn act(&mut self, engine: &Engine, filter: &Filter, undo: bool) {
        let out = self.apply(engine, undo);
        if out.is_ok() {
            if let Some(usb) = &self.selected {
                self.cursors.remove(usb);
            }
        }
        self.refresh(engine, filter);
        match out {
            Ok(s) => self.note = format!("{s} {}", self.note),
            Err(e) => {
                self.note = format!("{e:#}");
                self.error = true;
            }
        }
    }
    fn navigate(&mut self, key: KeyCode) {
        if key == KeyCode::Tab {
            return self.next_device();
        }
        let n = self.state.profiles.len();
        if n == 0 || self.device().is_none() && !self.state.devices.is_empty() {
            return;
        }
        match key {
            KeyCode::Up | KeyCode::Char('k') => self.row = (self.row + n - 1) % n,
            KeyCode::Down | KeyCode::Char('j') => self.row = (self.row + 1) % n,
            KeyCode::Home => self.row = 0,
            KeyCode::End => self.row = n - 1,
            _ => return,
        }
        if let Some(usb) = &self.selected {
            self.cursors
                .insert(usb.clone(), self.state.profiles[self.row].id.clone());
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

fn render(m: &Menu, label: &str, colors: bool) -> Result<()> {
    let (cols, rows) = terminal::size()?;
    let mut out = io::stdout().lock();
    let width = (cols.saturating_sub(2) as usize).min(86);
    let x = (cols.saturating_sub(width as u16)) / 2;
    queue!(out, MoveTo(0, 0), Clear(ClearType::All))?;
    let mut line = |y: u16, s: &str, color: Color, sel: bool| -> io::Result<()> {
        let mut t = clip(s, width);
        if !colors {
            return queue!(out, MoveTo(x, y), Print(t));
        }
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
        &format!("DAPLink   /   无线配置切换    ·    {label}"),
        Color::Cyan,
        false,
    )?;
    let devices = &m.state.devices;
    let d = m.device();
    let available = rows as usize - 10;
    let n = devices.len().min(available - 1).max(1);
    let start = devices
        .iter()
        .position(|d| Some(&d.usb) == m.selected.as_ref())
        .map_or(0, |i| (i + 1).saturating_sub(n));
    if devices.is_empty() {
        let msg = if cfg!(target_os = "linux") {
            "请运行 dap mount，按 R 刷新"
        } else {
            "未连接主机，接入后按 R"
        };
        line(1, msg, Color::Yellow, false)?;
    }
    for (i, dev) in devices.iter().enumerate().skip(start).take(n) {
        let active = Some(&dev.usb) == m.selected.as_ref();
        let prefix = if active { "›" } else { " " };
        let id = dev.profile_id.as_deref().unwrap_or("未匹配");
        let text = format!(
            "{prefix} {}  {id}  {} {}  {}  {}",
            dev.usb.bus_id, dev.address, dev.rate, dev.usb.serial, dev.drive
        );
        line(
            (1 + i - start) as u16,
            &text,
            if active { Color::Cyan } else { Color::White },
            false,
        )?;
    }
    let y = n as u16 + 1;
    if let Some(d) = d {
        line(y, &format!("{}  {}", d.usb, d.drive), Color::Grey, false)?;
    } else if !devices.is_empty() {
        line(
            y,
            &format!("共 {} 台，Tab 选择主机", devices.len()),
            Color::Yellow,
            false,
        )?;
    }
    line(y + 1, &"─".repeat(width), Color::DarkGrey, false)?;
    let count = m.state.profiles.len();
    let visible = available - n;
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
        let active = d.is_some_and(|d| d.profile_id.as_ref() == Some(&p.id));
        let name = clip(&p.name, (width - 23).min(22));
        let pad = " ".repeat((width - 23).min(22).saturating_sub(name.width()));
        let s = format!(
            "{} {name}{pad} {} {:4} {}  {}",
            if selected { "›" } else { " " },
            p.address,
            p.rate,
            if active { "当前" } else { "    " },
            p.id
        );
        line(
            y + 2 + (i - first) as u16,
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
    let y = y + 2 + count.min(visible) as u16;
    if let Some(p) = m.state.profiles.get(m.row) {
        line(
            y,
            &format!("[{}]  {}", p.id, p.description),
            Color::Grey,
            false,
        )?;
    }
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

pub fn run(engine: &Engine, filter: &Filter) -> Result<u8> {
    let terminal = Terminal::enter()?;
    let mut m = Menu::default();
    m.refresh(engine, filter);
    loop {
        render(&m, engine.host.label(), terminal.colors)?;
        match event::read()? {
            Event::Key(key) if key.kind == KeyEventKind::Press => {
                if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
                    break;
                }
                match key.code {
                    KeyCode::Esc | KeyCode::Char('q' | 'Q') => break,
                    KeyCode::Char('r' | 'R') => m.refresh(engine, filter),
                    KeyCode::Enter | KeyCode::Char('u' | 'U') => {
                        let (w, h) = terminal::size()?;
                        if w < 40 || h < 13 {
                            continue;
                        }
                        m.note = "正在核对设备及配置，请勿拔出探针…".into();
                        m.error = false;
                        render(&m, engine.host.label(), terminal.colors)?;
                        m.act(engine, filter, key.code != KeyCode::Enter);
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
        let mut m = Menu::default();
        let filter = Filter::default();
        m.refresh(&engine, &filter);
        m.navigate(KeyCode::Down);
        assert_eq!(m.row, 1);
        assert_eq!(m.device().unwrap().address, "1af12ab4");
        m.act(&engine, &filter, false);
        assert_eq!(m.device().unwrap().address, "375f0497");
        m.act(&engine, &filter, true);
        assert_eq!(m.device().unwrap().address, "1af12ab4");
        m.navigate(KeyCode::End);
        assert_eq!(m.row, 2);
        m.navigate(KeyCode::Down);
        assert_eq!(m.row, 0);
        m.navigate(KeyCode::Up);
        assert_eq!(m.row, 2);
        Ok(())
    }
    #[test]
    fn multiple_devices_keep_independent_selection_and_undo() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let demo = Demo::multiple(dir.path())?;
        let engine = Engine {
            home: dir.path().join("cfg"),
            host: &demo,
        };
        let mut m = Menu::default();
        let filter = Filter::default();
        m.refresh(&engine, &filter);
        assert!(m.device().is_none());
        assert!(m.apply(&engine, false).is_err());
        m.navigate(KeyCode::Tab);
        m.navigate(KeyCode::Down);
        m.navigate(KeyCode::Tab);
        assert_eq!(m.row, 0);
        m.navigate(KeyCode::End);
        m.navigate(KeyCode::Tab);
        assert_eq!(m.row, 1);
        m.act(&engine, &filter, false);
        assert_eq!(m.device().unwrap().address, "375f0497");
        m.navigate(KeyCode::Tab);
        assert_eq!(m.row, 2);
        assert_eq!(m.device().unwrap().rate, "500K");
        m.act(&engine, &filter, false);
        assert_eq!(m.device().unwrap().address, "1af12ab7");
        m.act(&engine, &filter, true);
        assert_eq!(m.device().unwrap().rate, "500K");
        m.navigate(KeyCode::Tab);
        assert_eq!(m.device().unwrap().address, "375f0497");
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
