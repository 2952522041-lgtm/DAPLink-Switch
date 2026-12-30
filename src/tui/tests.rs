use super::*;
use crate::{engine::Demo, files::Port, profiles};
use std::{cell::RefCell, fs};

#[derive(Default)]
struct Probes(RefCell<Option<Vec<Port>>>);
impl Host for Probes {
    fn label(&self) -> &'static str {
        "测试"
    }
    fn scan(&self) -> Result<Vec<Port>> {
        self.0
            .borrow()
            .clone()
            .ok_or_else(|| anyhow::anyhow!("模拟扫描错误"))
    }
    fn is_demo(&self) -> bool {
        true
    }
}

fn custom(address: &str) -> String {
    format!(
        r#"[[profiles]]
id = "bench"
name = "调试台"
description = "保持速率"
address = "{address}"
rate = "keep"
"#
    )
}

#[test]
fn offline_scan_failure_and_filter_errors_keep_local_profiles() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let probes = Probes::default();
    let engine = Engine {
        home: dir.path().join("home"),
        host: &probes,
    };
    let (path, _) = profiles::init(&engine.home)?;
    fs::write(path, custom("12345678"))?;
    let filter = Filter {
        serial: Some("0000DEAD".into()),
        ..Default::default()
    };
    let demo = Demo::multiple(dir.path())?;
    let mut view = View::default();
    view.update(worker::scan(&engine, &filter));
    assert!(view.state.warning.contains("模拟扫描错误"));
    view.navigate(KeyCode::End);
    assert_eq!(view.row(), Some(3));
    for ports in [vec![], demo.scan()?] {
        probes.0.replace(Some(ports));
        view.update(worker::scan(&engine, &filter));
        assert!(view.state.warning.contains("筛选"));
        assert_eq!(view.row(), Some(3));
        assert!(view.device().is_none());
        assert!(view.action(false).is_err());
        assert!(view.action(true).is_err());
    }
    probes.0.replace(Some(vec![]));
    view.update(worker::scan(&engine, &Filter::default()));
    assert!(view.state.warning.is_empty());
    assert_eq!(view.row(), Some(3));
    probes.0.replace(Some(demo.scan()?[..1].to_vec()));
    view.update(worker::scan(&engine, &filter));
    assert!(view.device().is_some());
    assert_eq!(view.row(), Some(0));
    assert!(view.action(false).is_err());
    view.navigate(KeyCode::End);
    let pending = view.action(false)?;
    probes.0.replace(Some(demo.scan()?));
    assert!(worker::change(&engine, &filter, pending).is_err());
    assert!(!engine.home.join("backups").exists());
    Ok(())
}

#[test]
fn selection_never_follows_a_replacement_or_remaining_device() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let probes = Probes::default();
    let engine = Engine {
        home: dir.path().join("home"),
        host: &probes,
    };
    let ports = Demo::multiple(dir.path())?.scan()?;
    let mut view = View::default();
    probes.0.replace(Some(ports[..1].to_vec()));
    view.update(engine.state()?);
    view.navigate(KeyCode::Down);
    probes.0.replace(Some(ports.clone()));
    view.update(engine.state()?);
    assert_eq!(view.preview().unwrap().id, "central");
    probes.0.replace(Some(ports[1..].to_vec()));
    view.update(engine.state()?);
    assert!(view.device().is_none());
    assert!(view.action(false).is_err());
    view.navigate(KeyCode::Tab);
    assert_eq!(view.device().unwrap().usb.bus_id, "1-2");
    assert_eq!(view.row(), None);
    view.navigate(KeyCode::Down);
    assert_eq!(view.row(), Some(0));
    let mut new_probe = ports[1].clone();
    new_probe.connection = Some("new-connection".into());
    probes.0.replace(Some(vec![new_probe]));
    view.update(engine.state()?);
    assert!(view.device().is_none());
    view.navigate(KeyCode::Tab);
    assert!(view.action(false).is_err());
    probes.0.replace(Some(vec![]));
    view.update(engine.state()?);
    probes.0.replace(Some(ports[..1].to_vec()));
    view.update(engine.state()?);
    assert!(view.device().is_none());
    view.navigate(KeyCode::Tab);
    assert!(view.preview().is_none());
    Ok(())
}

#[test]
fn profile_changes_require_fresh_selection_but_do_not_block_undo() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let demo = Demo::create(dir.path())?;
    let engine = Engine {
        home: dir.path().join("home"),
        host: &demo,
    };
    let (path, _) = profiles::init(&engine.home)?;
    let mut view = View::default();
    fs::write(&path, custom("01234567"))?;
    view.update(engine.state()?);
    view.navigate(KeyCode::End);
    let filter = Filter::default();
    let stale = view.action(false)?;
    fs::write(&path, custom("12345678"))?;
    assert!(worker::change(&engine, &filter, stale).is_err());
    view.update(engine.state()?);
    assert!(view.action(false).is_err());
    view.navigate(KeyCode::End);
    fs::write(&path, "")?;
    view.update(engine.state()?);
    assert!(view.action(false).is_err());
    view.navigate(KeyCode::Down);
    worker::change(&engine, &filter, view.action(false)?)?;
    fs::write(&path, "invalid")?;
    view.update(engine.state()?);
    assert!(view.action(false).is_err());
    assert!(view.state.warning.contains("config.toml"));
    assert_eq!(view.device().unwrap().address, "375f0497");
    worker::change(&engine, &filter, view.action(true)?)?;
    fs::write(&path, "")?;
    view.update(engine.state()?);
    assert_eq!(view.row(), Some(0));
    assert_eq!(view.device().unwrap().address, "1af12ab4");
    Ok(())
}

#[test]
fn multiple_devices_keep_independent_previews_and_undo() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let demo = Demo::multiple(dir.path())?;
    let engine = Engine {
        home: dir.path().join("home"),
        host: &demo,
    };
    let mut view = View::default();
    let filter = Filter::default();
    view.update(engine.state()?);
    assert!(view.device().is_none());
    view.navigate(KeyCode::Tab);
    view.navigate(KeyCode::Down);
    view.navigate(KeyCode::Tab);
    assert_eq!(view.row(), None);
    assert!(view.action(false).is_err());
    view.navigate(KeyCode::End);
    view.navigate(KeyCode::Tab);
    assert_eq!(view.row(), Some(1));
    assert!(!engine.home.exists());
    worker::change(&engine, &filter, view.action(false)?)?;
    view.update(engine.state()?);
    assert_eq!(view.device().unwrap().address, "375f0497");
    view.navigate(KeyCode::Tab);
    assert_eq!(view.row(), Some(2));
    worker::change(&engine, &filter, view.action(false)?)?;
    view.update(engine.state()?);
    assert_eq!(view.device().unwrap().address, "1af12ab7");
    worker::change(&engine, &filter, view.action(true)?)?;
    view.update(engine.state()?);
    assert_eq!(view.device().unwrap().rate, "500K");
    view.navigate(KeyCode::Tab);
    assert_eq!(view.device().unwrap().address, "375f0497");
    Ok(())
}

#[test]
fn worker_refreshes_without_input_then_processes_explicit_writes() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let demo = Demo::create(dir.path())?;
    let home = dir.path().join("home");
    let (path, _) = profiles::init(&home)?;
    let (send, requests) = mpsc::sync_channel(1);
    let (publish, updates) = mpsc::sync_channel(1);
    let mut screen = Screen::default();
    std::thread::scope(|scope| -> Result<()> {
        scope.spawn(move || {
            worker::run(
                Engine { home, host: &demo },
                &Filter::default(),
                requests,
                publish,
                Duration::from_millis(20),
            )
        });
        // Drop both endpoints before the scoped join, including on failure.
        let (send, updates) = (send, updates);
        let wait = |screen: &mut Screen, ready: fn(&Screen) -> bool| -> Result<()> {
            for _ in 0..20 {
                screen.receive(updates.recv_timeout(Duration::from_secs(3))?);
                if ready(screen) {
                    return Ok(());
                }
            }
            bail!("timed out waiting for worker");
        };
        wait(&mut screen, |s| s.view.device().is_some())?;
        fs::write(path, custom("12345678"))?;
        wait(&mut screen, |s| s.view.state.profiles.len() == 4)?;
        screen.view.navigate(KeyCode::End);
        for (undo, expected) in [(false, "12345678"), (true, "1af12ab4")] {
            send.send(Request::Change(Box::new(screen.view.action(undo)?)))?;
            screen.writing = true;
            wait(&mut screen, |s| !s.writing)?;
            assert_eq!(screen.view.device().unwrap().address, expected);
            assert_eq!(screen.view.device().unwrap().rate, "2M");
            assert!(screen.view.preview().is_none());
            assert!(screen.notice.as_ref().unwrap().is_ok());
            send.send(Request::Refresh)?;
            assert!(!screen.receive(updates.recv_timeout(Duration::from_secs(3))?));
            assert!(screen.notice.as_ref().unwrap().is_ok());
        }
        Ok(())
    })
}
