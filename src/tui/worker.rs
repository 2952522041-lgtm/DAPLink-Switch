//! All USB I/O, including automatic refresh and post-write readback, happens
//! on the same worker. Commands carry the exact device and profile shown.
use crate::{
    engine::{Action, Device, Engine, State},
    usb::Filter,
};
use anyhow::Result;
use std::{
    sync::mpsc::{Receiver, RecvTimeoutError, SyncSender},
    time::Duration,
};

pub(super) enum Request {
    Refresh,
    Change(Box<(Device, Action)>),
}

pub(super) struct Update {
    pub state: State,
    pub result: Option<Result<String>>,
}

pub(super) fn scan(engine: &Engine, filter: &Filter) -> State {
    let mut state = match engine.state() {
        Ok(state) => state,
        Err(e) => {
            let mut state = engine.local_state();
            state.warning = format!("检测失败。{e:#} {}", state.warning);
            return state;
        }
    };
    if let Err(e) = state.restrict(filter) {
        state.devices.clear();
        state.warning = format!("{e:#}");
    }
    state
}

pub(super) fn change(
    engine: &Engine,
    filter: &Filter,
    (device, action): (Device, Action),
) -> Result<String> {
    Ok(engine.switch(filter, &device, action)?.message)
}

pub(super) fn run(
    engine: Engine,
    filter: &Filter,
    requests: Receiver<Request>,
    updates: SyncSender<Update>,
    interval: Duration,
) {
    // USB enumeration may take a while. Make local profiles available first.
    let mut local = engine.local_state();
    local.warning.push_str("正在检测 Horco V208…");
    if updates
        .send(Update {
            state: local,
            result: None,
        })
        .is_err()
    {
        return;
    }
    let mut request = Request::Refresh;
    loop {
        let result = match request {
            Request::Refresh => None,
            Request::Change(pair) => Some(change(&engine, filter, *pair)),
        };
        let state = scan(&engine, filter);
        if updates.send(Update { state, result }).is_err() {
            break;
        }
        request = match requests.recv_timeout(interval) {
            Ok(request) => request,
            Err(RecvTimeoutError::Timeout) => Request::Refresh,
            Err(RecvTimeoutError::Disconnected) => break,
        };
    }
}
