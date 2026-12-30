//! Only local edits and argument validation run outside demo mode.
use serde_json::Value;
use std::io::Write;
use std::process::{Command, Stdio};

fn cli(args: &[&str], code: i32) -> Value {
    let output = Command::new(env!("CARGO_BIN_EXE_dap"))
        .args(["--demo", "--json"])
        .args(args)
        .output()
        .unwrap();
    assert_eq!(
        output.status.code(),
        Some(code),
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
    assert!(output.stderr.is_empty());
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn version_includes_package_version_and_os() {
    let output = Command::new(env!("CARGO_BIN_EXE_dap"))
        .arg("--version")
        .output()
        .unwrap();
    assert!(output.status.success());
    assert!(output.stderr.is_empty());
    assert_eq!(
        String::from_utf8(output.stdout).unwrap().trim(),
        format!(
            "daplink-switch {} ({})",
            env!("CARGO_PKG_VERSION"),
            std::env::consts::OS
        )
    );
}

#[test]
fn local_edits_use_the_current_user_home_even_in_wsl() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("测试 用户");
    let data = home.join(".daplink-switch");
    let previous = if cfg!(windows) {
        tmp.path().join("AppData/DAPLinkSwitch")
    } else if cfg!(target_os = "macos") {
        home.join("Library/Application Support/DAPLinkSwitch")
    } else {
        home.join(".local/state/daplink-switch")
    };
    std::fs::create_dir_all(&previous).unwrap();
    let old = previous.join("favorites.json");
    std::fs::write(&old, "untouched").unwrap();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_dap"));
    cmd.env(if cfg!(windows) { "USERPROFILE" } else { "HOME" }, &home)
        .env("LOCALAPPDATA", tmp.path().join("AppData"))
        .env("WSL_INTEROP", "/run/WSL/test")
        .env("WSL_DISTRO_NAME", "Test")
        .env("DAP_WINDOWS_EXE", tmp.path().join("missing.exe"))
        .args(["--json", "add", "备用", "0123abcd"]);
    let out = cmd.output().unwrap();
    assert!(out.status.success(), "{out:?}");
    assert_eq!(
        serde_json::from_slice::<Value>(&out.stdout).unwrap()["Ok"],
        true
    );
    let profiles: Value =
        serde_json::from_slice(&std::fs::read(data.join("favorites.json")).unwrap()).unwrap();
    assert_eq!(profiles[0]["Name"], "备用");
    assert_eq!(profiles[0]["Id"], "0123abcd");
    assert_eq!(std::fs::read_to_string(old).unwrap(), "untouched");
    assert!(!data.join("backups").exists());
}

#[test]
fn removed_native_options_are_rejected() {
    for flag in ["--native", "-n"] {
        let output = Command::new(env!("CARGO_BIN_EXE_dap"))
            .args(["--json", flag, "add", "备用", "0123abcd"])
            .env("HOME", "relative")
            .env("USERPROFILE", "relative")
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2));
        let reply: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert!(reply["Message"].as_str().unwrap().contains("未知选项"));
    }
}

#[test]
fn numeric_named_and_direct_id() {
    for (arg, id) in [
        ("1", "1af12ab4"),
        ("central", "375f0497"),
        ("3", "1af12ab7"),
        ("375F0497", "375f0497"),
        ("Tele", "1af12ab7"),
    ] {
        let out = cli(&[arg], 0);
        let d = &out["State"]["Devices"][0];
        assert_eq!(d["Id"], id);
        assert_eq!(out["Changed"], arg != "1");
        if arg != "1" {
            assert_eq!(d["UndoId"], "1af12ab4");
        }
    }
}

#[test]
fn reject_invalid_inputs_and_stale_serial() {
    for input in [
        &["undo"][..],
        &["status", "--serial", "abcdef99"],
        &["--serial", "--demo"],
        &["set", "bbbbbbbb"],
        &["add", "a", "xy"],
        &["add", "two", "375f0497"],
        &["remove", "tele"],
        &["menu"],
        &["mount"],
        &["unmount"],
        &["add", "mount", "0123abcd"],
        &["add", "unmount", "0123abcd"],
        &["--bad"],
    ] {
        assert_eq!(cli(input, 2)["Ok"], false);
    }
    assert_eq!(cli(&["-s", "0000dead", "2"], 0)["Changed"], true);
}

#[test]
fn selecting_and_cancelling_in_terminal() {
    for (answer, expected) in [("\n", false), ("2\n", true)] {
        let mut child = Command::new(env!("CARGO_BIN_EXE_dap"))
            .args(["--demo", "menu"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(answer.as_bytes())
            .unwrap();
        let output = child.wait_with_output().unwrap();
        assert!(output.status.success());
        let text = String::from_utf8(output.stdout).unwrap();
        assert_eq!(text.contains("已写入并校验 375f0497"), expected);
    }
}

#[test]
fn status_is_a_fresh_demo_each_time() {
    cli(&["add", "云台 A", "0123abcd"], 0);
    let s = cli(&["status"], 0);
    assert_eq!(s["State"]["Profiles"].as_array().unwrap().len(), 3);
    assert_eq!(s["State"]["Devices"][0]["Serial"], "0000DEAD");
    assert_eq!(s["Changed"], false);
    assert_eq!(s["RadioVerified"], false);
}

#[test]
fn agent_calls_never_enter_the_interactive_ui() {
    let good = cli(
        &["--serial", "0000DEAD", "--expect", "1AF12AB4", "central"],
        0,
    );
    assert_eq!(good["Changed"], true);
    assert!(good["Message"].as_str().unwrap().contains("临时副本"));
    assert_eq!(good["RadioVerified"], false);
    assert_eq!(good["State"]["Devices"][0]["Id"], "375f0497");
    let stale = cli(&["--expect", "1af12ab7", "central"], 2);
    assert_eq!(stale["Ok"], false);
    assert!(stale["Message"].as_str().unwrap().contains("预期"));
    assert_eq!(cli(&["tui"], 2)["Ok"], false);
    let piped = Command::new(env!("CARGO_BIN_EXE_dap"))
        .args(["--demo", "tui"])
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert_eq!(piped.status.code(), Some(2));
    assert!(piped.stdout.is_empty());
}
