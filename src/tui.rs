//! The terminal owns the visible selection. The worker never picks a target.
mod render;
mod view;
mod worker;

use crate::{
    engine::{Engine, Host},
    usb::Filter,
};
use anyhow::{bail, ensure, Result};
use crossterm::{
    cursor::{Hide, Show},
    event::{self, Event, KeyCode, KeyEventKind, KeyModifiers},
    execute,
    style::ResetColor,
    terminal::{self, EnterAlternateScreen, LeaveAlternateScreen},
};
use std::{
    io::{self, IsTerminal},
    path::PathBuf,
    sync::mpsc::{self, Receiver, SyncSender, TryRecvError},
    time::Duration,
};
use view::View;
use worker::{Request, Update};

const REFRESH_INTERVAL: Duration = Duration::from_secs(2);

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
struct Screen {
    view: View,
    notice: Option<Result<String>>,
    writing: bool,
    syncing: bool,
    demo: bool,
}

impl Screen {
    fn receive(&mut self, update: Update) -> bool {
        if update.result.is_none() && update.synced.is_none() && update.state == self.view.state {
            return false;
        }
        if let Some(result) = &update.result {
            self.writing = false;
            if result.is_ok() {
                self.view.clear_preview();
            }
        }
        if update.synced.is_some() {
            self.syncing = false;
        }
        self.view.update(update.state);
        self.notice = update.result.or(update.synced);
        true
    }

    fn key(&mut self, code: KeyCode, requests: &SyncSender<Request>) -> Result<()> {
        self.notice = None;
        match code {
            KeyCode::Char('s' | 'S') if !self.demo && !self.syncing => {
                match requests.try_send(Request::Sync) {
                    Ok(()) => self.syncing = true,
                    Err(mpsc::TrySendError::Full(_)) => {
                        self.notice = Some(Err(anyhow::anyhow!("正在刷新，请稍后重试。")));
                    }
                    Err(mpsc::TrySendError::Disconnected(_)) => bail!("检测任务已停止。"),
                }
            }
            KeyCode::Char('r' | 'R') => {
                // A refresh already waiting in the queue covers repeated R presses.
                if let Err(mpsc::TrySendError::Disconnected(_)) =
                    requests.try_send(Request::Refresh)
                {
                    bail!("检测任务已停止。");
                }
            }
            KeyCode::Enter | KeyCode::Char('u' | 'U') => {
                if !render::fits(terminal::size()?) {
                    return Ok(());
                }
                match self.view.action(code != KeyCode::Enter) {
                    Err(e) => self.notice = Some(Err(e)),
                    Ok(change) => match requests.try_send(Request::Change(Box::new(change))) {
                        Ok(()) => self.writing = true,
                        Err(mpsc::TrySendError::Full(_)) => {
                            self.notice = Some(Err(anyhow::anyhow!("正在刷新，请稍后重试。")));
                        }
                        Err(mpsc::TrySendError::Disconnected(_)) => bail!("检测任务已停止。"),
                    },
                }
            }
            _ => self.view.navigate(code),
        }
        Ok(())
    }
}

fn interact(
    terminal: Terminal,
    host: &dyn Host,
    requests: SyncSender<Request>,
    updates: Receiver<Update>,
) -> Result<u8> {
    let mut screen = Screen {
        demo: host.is_demo(),
        ..Screen::default()
    };
    let mut dirty = false;
    loop {
        match updates.try_recv() {
            Ok(update) => dirty |= screen.receive(update),
            Err(TryRecvError::Empty) => {}
            Err(TryRecvError::Disconnected) => bail!("检测任务已停止。"),
        }
        if dirty {
            render::draw(&screen, host.label(), terminal.colors)?;
            dirty = false;
        }
        if !event::poll(Duration::from_millis(50))? {
            continue;
        }
        match event::read()? {
            Event::Key(key) if key.kind == KeyEventKind::Press && !screen.writing => {
                if matches!(key.code, KeyCode::Esc | KeyCode::Char('q' | 'Q'))
                    || key.modifiers.contains(KeyModifiers::CONTROL)
                        && key.code == KeyCode::Char('c')
                {
                    break;
                }
                screen.key(key.code, &requests)?;
            }
            Event::Resize(_, _) => {}
            _ => continue,
        }
        dirty = true;
    }
    Ok(0)
}

pub fn run(home: PathBuf, host: &(dyn Host + Sync), filter: &Filter) -> Result<u8> {
    let terminal = Terminal::enter()?;
    std::thread::scope(|scope| {
        let (send, requests) = mpsc::sync_channel(1);
        let (publish, updates) = mpsc::sync_channel(1);
        scope.spawn(move || {
            worker::run(
                Engine { home, host },
                filter,
                requests,
                publish,
                REFRESH_INTERVAL,
            )
        });
        interact(terminal, host, send, updates)
    })
}

#[cfg(test)]
mod tests;
