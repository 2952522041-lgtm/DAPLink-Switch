//! This page consumes every input event, including keys that would otherwise
//! apply a profile, undo a change or leave the TUI.
use super::Request;
use crate::profiles::{sync, Subscription};
use anyhow::{bail, Result};
use crossterm::event::{Event, KeyCode, KeyEventKind, KeyModifiers};
use std::sync::mpsc::{SyncSender, TrySendError};

pub(super) enum Stage {
    Waiting(String),
    TooLong,
    Saving,
    Done(sync::Report),
}

pub(super) struct Page {
    pub source: Subscription,
    pub problem: Option<String>,
    pub stage: Stage,
    pub scroll: usize,
}

impl Page {
    pub fn new(source: Subscription, problem: Option<String>) -> Self {
        Self {
            source,
            problem,
            stage: Stage::Waiting(String::new()),
            scroll: 0,
        }
    }

    pub fn finish(&mut self, result: Result<sync::Report>) {
        self.scroll = 0;
        match result {
            Ok(report) => self.stage = Stage::Done(report),
            Err(e) => {
                self.problem = Some(format!("导入失败，请重新粘贴。{e:#}"));
                self.stage = Stage::Waiting(String::new());
            }
        }
    }

    fn submit(&mut self, text: String, requests: &SyncSender<Request>) -> Result<()> {
        if text.len() > sync::MAX_INPUT {
            self.finish(Err(anyhow::anyhow!("导入内容超过 1 MiB。")));
            return Ok(());
        }
        let request = Request::Import {
            source: self.source.clone(),
            text,
        };
        match requests.try_send(request) {
            Ok(()) => self.stage = Stage::Saving,
            Err(TrySendError::Full(_)) => {
                self.finish(Err(anyhow::anyhow!("正在刷新，请稍后重试。")));
            }
            Err(TrySendError::Disconnected(_)) => bail!("检测任务已停止。"),
        }
        Ok(())
    }

    // Return true only when the user explicitly leaves this page.
    pub fn handle(&mut self, event: Event, requests: &SyncSender<Request>) -> Result<bool> {
        if matches!(self.stage, Stage::Saving) {
            return Ok(false);
        }
        let key = match event {
            Event::Paste(text) if !matches!(self.stage, Stage::Done(_)) => {
                self.submit(text, requests)?;
                return Ok(false);
            }
            Event::Key(key) if key.kind != KeyEventKind::Release => key,
            _ => return Ok(false),
        };
        match key.code {
            KeyCode::Esc => return Ok(true),
            KeyCode::Enter if matches!(self.stage, Stage::Done(_)) => return Ok(true),
            KeyCode::Up => self.scroll = self.scroll.saturating_sub(1),
            KeyCode::Down => self.scroll = self.scroll.saturating_add(1),
            KeyCode::F(2) => match &mut self.stage {
                Stage::Waiting(input) => {
                    let text = std::mem::take(input);
                    self.submit(text, requests)?;
                }
                Stage::TooLong => self.finish(Err(anyhow::anyhow!("导入内容超过 1 MiB。"))),
                _ => {}
            },
            _ => {
                // Native Windows consoles and older terminals send individual
                // keys. Newlines belong to the list, only F2 ends this input.
                let Stage::Waiting(input) = &mut self.stage else {
                    return Ok(false);
                };
                let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
                match key.code {
                    KeyCode::Enter => input.push('\r'),
                    KeyCode::Char('j') if ctrl => input.push('\n'),
                    KeyCode::Char(c) if !ctrl => input.push(c),
                    KeyCode::Tab => input.push('\t'),
                    KeyCode::Backspace => {
                        input.pop();
                    }
                    _ => {}
                }
                if input.len() > sync::MAX_INPUT {
                    // Discard the rest of this paste too, never import a prefix.
                    self.stage = Stage::TooLong;
                }
            }
        }
        Ok(false)
    }
}
