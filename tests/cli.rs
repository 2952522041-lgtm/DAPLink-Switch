//! Every invocation explicitly selects --demo, --help or --version.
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
fn version_matches_the_wsl_helper_contract() {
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
        &["--native", "1"][..],
        &["undo"],
        &["status", "--serial", "abcdef99"],
        &["--serial", "--demo"],
        &["set", "bbbbbbbb"],
        &["add", "a", "xy"],
        &["add", "two", "375f0497"],
        &["remove", "tele"],
        &["menu"],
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
