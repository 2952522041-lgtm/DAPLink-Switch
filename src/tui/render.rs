use super::{Screen, View};
use crate::{cli::clean, config};
use crossterm::{
    cursor::MoveTo,
    queue,
    style::{Color, Print, ResetColor, SetBackgroundColor, SetForegroundColor},
    terminal::{self, Clear, ClearType},
};
use std::io::{self, Write};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

pub(super) fn fits((cols, rows): (u16, u16)) -> bool {
    cols >= 40 && rows >= 13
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

fn preview(view: &View) -> String {
    if view.state.profiles.is_empty() {
        return "按 S 同步或编辑 profiles/local.toml".into();
    }
    let Some(d) = view.device() else {
        return if view.state.devices.is_empty() {
            "仅浏览 · 连接主机后可应用".into()
        } else {
            "仅浏览 · 按 Tab 选择主机".into()
        };
    };
    if !d.ready {
        return "暂不可写 · 仅浏览".into();
    }
    let Some(p) = view.preview() else {
        return d.undo_label().map_or_else(
            || "用 ↑↓ 选择 profile 后预览变更".into(),
            |target| format!("U 撤销至 {target}"),
        );
    };
    if p.fixed_rate().is_some() && !config::known_rate(&d.rate) {
        return "速率未知，只能应用 keep".into();
    }
    let rate = if d.rate.is_empty() { "?" } else { &d.rate };
    let target = p.fixed_rate().unwrap_or(rate);
    if d.address == p.address && rate == target {
        return "当前配置已匹配，无需写入".into();
    }
    format!("预览  {} {rate} → {} {target}", d.address, p.address)
}

fn status(screen: &Screen) -> (String, Color) {
    let v = &screen.view;
    if screen.writing {
        return ("正在核对设备及配置，请勿拔出探针…".into(), Color::Yellow);
    }
    if let Some(result) = &screen.notice {
        return match result {
            Ok(s) => (s.clone(), Color::Green),
            Err(e) => (format!("{e:#}"), Color::Yellow),
        };
    }
    if screen.syncing {
        return ("正在从 GitHub 同步共享配置…".into(), Color::Cyan);
    }
    if let Some(d) = v.device().filter(|d| !d.ready) {
        return (d.issue.clone(), Color::Yellow);
    }
    if !v.state.warning.is_empty() {
        return (v.state.warning.clone(), Color::Yellow);
    }
    if v.state
        .devices
        .iter()
        .any(|d| v.state.device(Some(&d.usb)).is_none())
    {
        return ("USB 身份重复，无法选择对应设备。".into(), Color::Yellow);
    }
    let msg = if screen.demo {
        "模拟设备，不会访问 USB。"
    } else if v.state.devices.is_empty() {
        "请检查 USB 连接和配置盘。"
    } else {
        "请先停止调试。写入后请手动重新插拔主机。"
    };
    (msg.into(), Color::Grey)
}

struct Line {
    text: String,
    color: Color,
    selected: bool,
}

impl Line {
    fn new(text: impl Into<String>, color: Color) -> Self {
        Self {
            text: text.into(),
            color,
            selected: false,
        }
    }
}

// Wrap long descriptions and diagnostics into spare rows without moving the
// keyboard shortcuts off the bottom of the terminal.
fn wrap(text: &str, width: usize, rows: usize) -> Vec<String> {
    let text = clean(text.trim());
    let mut rest = text.as_str();
    let mut lines = Vec::new();
    while lines.len() + 1 < rows && rest.width() > width {
        let mut used = 0;
        let end = rest
            .char_indices()
            .find_map(|(i, c)| {
                used += c.width().unwrap_or(0);
                (used > width).then_some(i)
            })
            .unwrap_or(rest.len());
        let split = rest[..end].rfind('。').map_or(end, |i| i + '。'.len_utf8());
        lines.push(rest[..split].to_owned());
        rest = rest[split..].trim_start();
    }
    lines.push(clip(rest, width));
    lines
}

fn layout(screen: &Screen, label: &str, width: usize, height: usize) -> Vec<Line> {
    let v = &screen.view;
    let devices = &v.state.devices;
    let profiles = &v.state.profiles;
    let selected = v.device();
    let row = v.row();
    let mut lines = vec![Line::new(
        format!("DAPLink  /  {label}  ·  自动检测 2s"),
        Color::Cyan,
    )];

    // Reserve space for the title, device detail, divider, preview and keys.
    let (msg, color) = status(screen);
    let notes = wrap(&msg, width, (height - 9).min(6));
    let detail = row
        .map(|i| {
            let p = &profiles[i];
            format!(
                "[{}]  {} #{}  {}",
                p.id,
                p.source.label(),
                p.index,
                p.description
            )
        })
        .unwrap_or_default();
    let details = wrap(&detail, width, (height - 8 - notes.len()).min(4));
    let available = height - 6 - notes.len() - details.len();
    let n = devices.len().min(available - 1).max(1);
    let active = |d: &crate::engine::Device| selected.is_some_and(|s| s.usb == d.usb);
    let start = devices
        .iter()
        .position(active)
        .map_or(0, |i| (i + 1).saturating_sub(n));
    if devices.is_empty() {
        lines.push(Line::new("未检测到可用的 Horco V208 主机", Color::Yellow));
    }
    for dev in devices.iter().skip(start).take(n) {
        let prefix = if active(dev) { "›" } else { " " };
        let id = match &dev.profile_matches[..] {
            [] => "未匹配".to_string(),
            [one] => one.id.clone(),
            many => format!("匹配 {} 项", many.len()),
        };
        let mut text = format!(
            "{prefix} {}  {id}  {} {}",
            dev.usb.bus_id, dev.address, dev.rate
        );
        if width >= 56 {
            text.push_str(&format!("  SN {}", dev.usb.serial));
            if !screen.demo {
                text.push_str(&format!("  {}", dev.drive));
            }
        }
        lines.push(Line::new(
            text,
            if active(dev) {
                Color::Cyan
            } else {
                Color::White
            },
        ));
    }
    let device_detail = match selected {
        Some(d) if screen.demo => d.usb.to_string(),
        Some(d) => format!("{}  {}", d.usb, d.drive),
        None if devices.is_empty() => "可浏览本地 profile，R 重新检测".into(),
        None => format!("共 {} 台，Tab 选择主机", devices.len()),
    };
    lines.push(Line::new(device_detail, Color::Grey));
    let title = match (screen.demo, &v.state.synced_at) {
        (true, _) => "── Profile · 离线演示 ".to_owned(),
        (false, Some(stamp)) => format!("── Profile · 同步 {stamp}"),
        (false, None) => "── Profile · 尚未同步 ".to_owned(),
    };
    lines.push(Line::new(
        format!("{title}{}", "─".repeat(width.saturating_sub(title.width()))),
        Color::Grey,
    ));

    let visible = available - n;
    let first = (row.unwrap_or(0) + 1).saturating_sub(visible);
    let name_width = (width - 27).min(22);
    if profiles.is_empty() {
        lines.push(Line::new("暂无可用的 profile", Color::Grey));
    }
    for (i, p) in profiles.iter().enumerate().skip(first).take(visible) {
        let cursor = Some(i) == row;
        let current = selected.is_some_and(|d| p.matches(&d.address, &d.rate));
        let name = clip(&p.name, name_width);
        let pad = " ".repeat(name_width.saturating_sub(name.width()));
        let mut text = format!(
            "{} {name}{pad} {} {:4} {} {}",
            if cursor { "›" } else { " " },
            p.address,
            p.rate,
            p.source.label(),
            if current { "当前" } else { "    " },
        );
        if text.width() + 2 + p.id.len() <= width {
            text.push_str(&format!("  {}", p.id));
        }
        lines.push(Line {
            text,
            color: if cursor {
                Color::Black
            } else if current {
                Color::Green
            } else {
                Color::White
            },
            selected: cursor,
        });
    }
    lines.extend(details.into_iter().map(|s| Line::new(s, Color::Grey)));
    lines.push(Line::new(preview(v), Color::Cyan));
    lines.extend(notes.into_iter().map(|s| Line::new(s, color)));
    lines.push(Line::new("↑↓ 预览    Enter 应用    U 撤销", Color::White));
    let keys = if screen.demo {
        "Tab 换主机    R 刷新    Q 退出"
    } else {
        "Tab 换主机  S 同步  R 刷新  Q 退出"
    };
    lines.push(Line::new(keys, Color::Cyan));
    lines
}

pub(super) fn draw(screen: &Screen, label: &str, colors: bool) -> io::Result<()> {
    let (cols, rows) = terminal::size()?;
    let width = (cols.saturating_sub(2) as usize).min(96);
    let x = (cols.saturating_sub(width as u16)) / 2;
    let lines = if fits((cols, rows)) {
        layout(screen, label, width, rows.into())
    } else {
        vec![Line::new("请放大终端至 40 × 13，Q 退出", Color::Yellow)]
    };
    let mut out = io::stdout().lock();
    queue!(out, MoveTo(0, 0), Clear(ClearType::All))?;
    for (y, line) in lines.into_iter().enumerate() {
        let mut text = clip(&line.text, width);
        queue!(out, MoveTo(x, y as u16))?;
        if colors {
            if line.selected {
                text.push_str(&" ".repeat(width.saturating_sub(text.width())));
                queue!(out, SetBackgroundColor(Color::Cyan))?;
            }
            queue!(out, SetForegroundColor(line.color), Print(text), ResetColor)?;
        } else {
            queue!(out, Print(text))?;
        }
    }
    out.flush()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::{Demo, Engine};
    use crossterm::event::KeyCode;

    #[test]
    fn widths_controls_and_long_diagnostics() {
        assert_eq!(clip("探针 1234", 5), "探针…");
        assert_eq!(clip("ab\x1bcd", 9), "ab�cd");
        let text = "已写入并校验 375f0497。请先卸载配置盘，再手动重新插拔主机。";
        assert_eq!(
            wrap(text, 38, 2),
            [
                "已写入并校验 375f0497。",
                "请先卸载配置盘，再手动重新插拔主机。"
            ]
        );
        assert_eq!(wrap(text, 86, 2), [text]);
        assert!(wrap(&"长".repeat(150), 39, 3)
            .iter()
            .all(|s| s.width() <= 39));
    }

    #[test]
    fn first_run_and_all_current_rows_fit_the_terminal() -> anyhow::Result<()> {
        let mut screen = Screen::default();
        let lines = layout(&screen, "Linux", 38, 13);
        assert!(lines.iter().any(|l| l.text.contains("暂无可用的 profile")));
        assert!(lines.iter().any(|l| l.text.contains("S 同步")));
        assert!(lines.iter().all(|l| l.text.width() <= 38));

        let dir = tempfile::tempdir()?;
        let demo = Demo::create(dir.path())?;
        let engine = Engine {
            home: dir.path().join("state"),
            host: &demo,
        };
        let local = crate::profiles::Store::new(&engine.home).local;
        std::fs::write(
            local,
            format!(
                "{}{}",
                crate::profiles::DEMO,
                crate::profiles::DEMO.replace("2M", "keep")
            ),
        )?;
        let mut state = engine.state()?;
        state.synced_at = Some("2026-12-30T12:00:00Z".into());
        screen.view.update(state);
        let lines = layout(&screen, "Linux", 88, 24);
        let current: Vec<_> = lines.iter().filter(|l| l.text.contains("当前")).collect();
        assert_eq!(current.len(), 3);
        assert!(current[0].text.contains("共享"));
        assert!(current[1].text.contains("本地"));
        assert!(current[2].text.contains("keep"));
        assert!(lines
            .iter()
            .any(|l| l.text.contains("同步 2026-12-30T12:00:00Z")));
        assert_eq!(lines.iter().filter(|l| l.selected).count(), 1);
        assert!(screen.view.action(false).is_err());
        Ok(())
    }

    #[test]
    fn narrow_screen_shows_rate_only_change_and_keep() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let demo = Demo::multiple(dir.path())?;
        let engine = Engine {
            home: dir.path().join("state"),
            host: &demo,
        };
        let mut state = engine.state()?;
        state.profiles[2].rate = "keep".into();
        state.profiles[2].description = "很长的说明".repeat(40);
        state.warning = "很长的诊断信息".repeat(60);
        let mut screen = Screen::default();
        screen.view.update(state);
        let v = &mut screen.view;
        v.navigate(KeyCode::Tab);
        v.navigate(KeyCode::Tab);
        v.navigate(KeyCode::Home);
        assert_eq!(preview(v), "预览  1af12ab4 500K → 1af12ab4 2M");
        v.navigate(KeyCode::Up);
        assert_eq!(preview(v), "预览  1af12ab4 500K → 1af12ab7 500K");
        assert!(fits((40, 13)));
        assert!(!fits((40, 12)));
        assert!(!fits((39, 13)));
        for height in 13..=32 {
            let lines = layout(&screen, "Windows USB", 38, height);
            assert!(lines.len() <= height);
            assert!(lines.iter().any(|l| l.selected && l.text.contains("Tele")));
            assert!(lines.iter().any(|l| l.text.contains("1-2")));
            assert!(lines.last().unwrap().text.contains("Q 退出"));
        }
        Ok(())
    }
}
