//! All USB I/O, including automatic refresh and post-write readback, happens
//! on the same worker. Commands carry the exact device and profile shown.
use crate::{
    engine::{Action, Device, Engine, Outcome, State},
    files::Port,
    profiles::{sync, Store, Subscription},
    usb::Filter,
};
use anyhow::Result;
use std::{
    sync::mpsc::{Receiver, RecvTimeoutError, SyncSender},
    time::Duration,
};

pub(super) enum Request {
    Refresh,
    Sync,
    Import { source: Subscription, text: String },
    Change(Box<(Device, Action)>),
}

pub(super) struct Update {
    pub state: State,
    pub result: Option<Result<(Port, Outcome)>>,
    pub synced: Option<Result<sync::Report>>,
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
) -> Result<(Port, Outcome)> {
    let outcome = engine.switch(filter, &device, action)?;
    Ok((device.port, outcome))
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
            synced: None,
        })
        .is_err()
    {
        return;
    }
    let mut request = Request::Refresh;
    let mut download = None;
    let store = Store::new(&engine.home);
    loop {
        let mut synced = None;
        let result = match request {
            Request::Refresh => None,
            Request::Sync => {
                if !engine.host.is_demo() && download.is_none() {
                    let home = engine.home.clone();
                    // Only the read-only download can outlive the TUI. Publish on
                    // this worker so an explicit write can never race the commit.
                    download = Some(std::thread::spawn(move || sync::download(&home)));
                }
                None
            }
            Request::Import { source, text } => {
                synced = Some(sync::import(&store, source, &text, false));
                None
            }
            Request::Change(pair) => Some(change(&engine, filter, *pair)),
        };
        if result.is_none()
            && synced.is_none()
            && download.as_ref().is_some_and(|job| job.is_finished())
        {
            let response = download
                .take()
                .unwrap()
                .join()
                .unwrap_or_else(|_| Err(anyhow::anyhow!("下载任务异常退出。")));
            synced = Some(response.and_then(|data| sync::apply(&store, data, false)));
        }
        let state = scan(&engine, filter);
        if updates
            .send(Update {
                state,
                result,
                synced,
            })
            .is_err()
        {
            break;
        }
        request = match requests.recv_timeout(interval) {
            Ok(request) => request,
            Err(RecvTimeoutError::Timeout) => Request::Refresh,
            Err(RecvTimeoutError::Disconnected) => break,
        };
    }
}
