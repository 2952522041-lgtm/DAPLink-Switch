//! A highlighted profile can be the probe's current value or an explicit
//! preview. Only the latter is a request the user can apply with Enter.
use crate::{
    engine::{Action, Device, State},
    profiles::{self, Profile, ProfileMatch},
    usb::Usb,
};
use anyhow::{ensure, Context, Result};
use crossterm::event::KeyCode;
use std::collections::HashMap;

#[derive(Default)]
pub(super) struct View {
    pub state: State,
    selected: Option<Usb>,
    seen_devices: bool,
    previews: HashMap<Usb, Profile>,
    browsing: Option<ProfileMatch>,
}

impl View {
    pub fn device(&self) -> Option<&Device> {
        self.state.device(self.selected.as_ref())
    }

    pub fn update(&mut self, state: State) {
        let same_connection = |usb: &Usb| {
            let old = self.state.device(Some(usb))?;
            let new = state.device(Some(usb))?;
            (old.port == new.port).then_some((old, new))
        };
        self.previews.retain(|usb, profile| {
            same_connection(usb).is_some_and(|(old, new)| {
                old.ready == new.ready && old.address == new.address && old.rate == new.rate
            }) && state.profiles.contains(profile)
        });
        if self
            .selected
            .as_ref()
            .is_some_and(|usb| same_connection(usb).is_none())
        {
            self.selected = None;
        }
        // Only the first non-empty scan may choose a device on the user's behalf.
        if !self.seen_devices && state.devices.len() == 1 {
            self.selected = Some(state.devices[0].usb.clone());
        }
        self.seen_devices |= !state.devices.is_empty();
        self.state = state;
    }

    pub fn clear_preview(&mut self) {
        if let Some(usb) = &self.selected {
            self.previews.remove(usb);
        }
    }

    pub fn row(&self) -> Option<usize> {
        let profiles = &self.state.profiles;
        if let Some(d) = self.device() {
            if let Some(preview) = self.previews.get(&d.usb) {
                return profiles.iter().position(|p| p == preview);
            }
            profiles.iter().position(|p| p.matches(&d.address, &d.rate))
        } else {
            self.browsing
                .as_ref()
                .and_then(|key| profiles.iter().position(|p| key.identifies(p)))
                .or_else(|| (!profiles.is_empty()).then_some(0))
        }
    }

    pub fn preview(&self) -> Option<&Profile> {
        self.previews.get(self.selected.as_ref()?)
    }

    pub fn navigate(&mut self, key: KeyCode) {
        let devices = &self.state.devices;
        if key == KeyCode::Tab && !devices.is_empty() {
            let start = devices
                .iter()
                .position(|d| Some(&d.usb) == self.selected.as_ref())
                .map_or(0, |i| i + 1);
            self.selected = (0..devices.len())
                .map(|i| &devices[(start + i) % devices.len()].usb)
                .find(|usb| self.state.device(Some(usb)).is_some())
                .cloned();
            return;
        }
        let n = self.state.profiles.len();
        if n == 0 {
            return;
        }
        let row = match key {
            KeyCode::Up | KeyCode::Char('k') => (self.row().unwrap_or(0) + n - 1) % n,
            KeyCode::Down | KeyCode::Char('j') => self.row().map_or(0, |i| (i + 1) % n),
            KeyCode::Home => 0,
            KeyCode::End => n - 1,
            _ => return,
        };
        let profile = &self.state.profiles[row];
        if let Some(usb) = &self.selected {
            self.previews.insert(usb.clone(), profile.clone());
        } else {
            self.browsing = Some(profile.key());
        }
    }

    pub fn action(&self, undo: bool) -> Result<(Device, Action)> {
        let d = self.device().context("请先连接设备并按 Tab 选择主机。")?;
        ensure!(d.ready, "{}", d.issue);
        let action = if undo {
            ensure!(d.undo.address.is_some(), "本次连接没有匹配的撤销记录。");
            Action::Undo
        } else {
            ensure!(
                !self.state.profiles.is_empty(),
                "{} {}",
                profiles::EMPTY,
                self.state.warning
            );
            let p = self.preview().context("请先用 ↑↓ 选择要应用的 profile。")?;
            Action::Set(p.clone())
        };
        Ok((d.clone(), action))
    }
}
