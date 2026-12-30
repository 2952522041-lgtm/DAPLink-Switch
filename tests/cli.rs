//! Only local configuration and argument validation run outside demo mode.
use serde_json::Value;
use std::io::Write;
use std::process::{Command, Stdio};

fn cli(args: &[&str], code: i32) -> Value {
    demo("--demo", args, code)
}

fn demo(mode: &str, args: &[&str], code: i32) -> Value {
    let output = Command::new(env!("CARGO_BIN_EXE_dap"))
        .args([mode, "--json"])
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
fn help_matches_each_command() {
    let help = |args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_dap"))
            .args(args)
            .env("NO_COLOR", "1")
            .output()
            .unwrap();
        assert!(out.status.success() && out.stderr.is_empty());
        assert!(!out.stdout.contains(&0x1b));
        String::from_utf8(out.stdout).unwrap()
    };
    let root = help(&["--help"]);
    assert!(root.contains("DAPLink Switch") && root.contains("--color"));
    assert_eq!(root.contains("unmount"), cfg!(target_os = "linux"));
    let set = help(&["set", "--help"]);
    assert!(set.contains("<ID>") && set.contains("--expect-rate") && set.contains("--busid"));
    assert!(help(&["help", "undo"]).contains("--expect"));
    assert!(!help(&["status", "-h"]).contains("--expect"));
    assert!(!help(&["tui", "-h"]).contains("--json"));
    let config = help(&["config", "--help"]);
    assert!(config.contains("--json") && !config.contains("--demo") && !config.contains("--vid"));
}

#[test]
fn terminal_color_controls_apply_to_help_status_and_errors() {
    for (args, code) in [
        (&["--help"][..], 0),
        (&["--demo-multi", "status"], 0),
        (&["--demo", "set", "central"], 0),
        (&["--demo", "set"], 2),
        (&["--demo", "set", "missing"], 2),
    ] {
        for (color, styled) in [("auto", false), ("never", false), ("always", true)] {
            let out = Command::new(env!("CARGO_BIN_EXE_dap"))
                .env_remove("CLICOLOR_FORCE")
                .env_remove("NO_COLOR")
                .args(["--color", color])
                .args(args)
                .output()
                .unwrap();
            assert_eq!(out.status.code(), Some(code));
            let bytes = if code == 0 { &out.stdout } else { &out.stderr };
            assert!(!bytes.is_empty());
            assert_eq!(bytes.contains(&0x1b), styled, "{args:?} {color}");
        }
    }
}

#[test]
fn json_stays_plain_even_for_clap_errors_and_forced_color() {
    for (args, code) in [
        (&["--demo", "status"][..], 0),
        (&["--demo", "set"], 2),
        (&["--invalid"], 2),
        (&["--demo", "undo"], 2),
    ] {
        let out = Command::new(env!("CARGO_BIN_EXE_dap"))
            .arg("--color=always")
            .args(args)
            .arg("--json")
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(code));
        assert!(out.stderr.is_empty());
        let reply: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(reply["Ok"], code == 0);
        assert!(!reply["Message"].as_str().unwrap().contains('\x1b'));
    }
}

#[test]
fn options_on_both_sides_never_override_a_selector_or_precondition() {
    let out = demo(
        "--demo-multi",
        &[
            "-s0000DEAD",
            "--expect-rate=500K",
            "set",
            "trident",
            "--busid=1-2",
        ],
        0,
    );
    assert_eq!(out["State"]["Devices"][0]["BusId"], "1-2");
    assert_eq!(out["Changed"], true);
    for args in [
        &["--busid=1-2", "set", "central", "--busid=1-1"][..],
        &["-s0000DEAD", "list", "--serial=0000dead"],
        &["--expect=00000000", "set", "tele", "--expect=1af12ab4"],
        &["--expect-rate=1M", "set", "tele", "--expect-rate=2M"],
        &["--demo-multi", "status"],
        &["status", "--demo-multi"],
        &["status", "--demo"],
        &["--color=invalid", "status"],
    ] {
        assert_eq!(cli(args, 2)["Ok"], false, "{args:?}");
    }
    assert_eq!(cli(&["list"], 0)["Ok"], true);
    assert_eq!(cli(&[], 0)["Ok"], true);
}

#[test]
fn config_prints_the_path_creates_a_template_and_never_overwrites() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("测试 用户");
    let path = home.join(".daplink-switch/config.toml");
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_dap"));
    cmd.env(if cfg!(windows) { "USERPROFILE" } else { "HOME" }, &home)
        .env("WSL_INTEROP", "/run/WSL/test")
        .arg("config");
    let out = cmd.output().unwrap();
    assert!(out.status.success(), "{out:?}");
    assert_eq!(
        String::from_utf8(out.stdout).unwrap().trim(),
        path.to_str().unwrap()
    );
    assert!(std::fs::read_to_string(&path)
        .unwrap()
        .contains("# [[profiles]]"));
    std::fs::write(&path, "invalid TOML").unwrap();
    let out = cmd.arg("--json").output().unwrap();
    let reply: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(reply["Path"], path.to_str().unwrap());
    assert_eq!(reply["Changed"], false);
    assert_eq!(std::fs::read_to_string(path).unwrap(), "invalid TOML");
}

#[test]
fn set_uses_profile_id_only() {
    for (id, address) in [
        ("trident", "1af12ab4"),
        ("central", "375f0497"),
        ("tele", "1af12ab7"),
    ] {
        let out = cli(&["set", id], 0);
        let d = &out["State"]["Devices"][0];
        assert_eq!(d["Address"], address);
        assert_eq!(d["ProfileId"], id);
        assert_eq!(d["Rate"], "2M");
        assert!(d.get("Id").is_none() && d.get("UndoId").is_none());
        assert_eq!(out["Changed"], id != "trident");
        if id != "trident" {
            assert_eq!(d["UndoAddress"], "1af12ab4");
            assert_eq!(d["UndoRate"], "2M");
        }
    }
    let state = cli(&["status"], 0);
    assert_eq!(
        state["State"]["Profiles"][0],
        serde_json::json!({
            "Id":"trident","Name":"Trident","Description":"","Address":"1af12ab4","Rate":"2M","BuiltIn":true
        })
    );
}

#[test]
fn same_serial_select_by_bus_and_change_rate_only() {
    let run = |args: &[&str], code| demo("--demo-multi", args, code);
    let state = run(&["status"], 0);
    let devices = state["State"]["Devices"].as_array().unwrap();
    assert_eq!(devices.len(), 2);
    assert_eq!(devices[0]["Serial"], devices[1]["Serial"]);
    assert_eq!(devices[0]["BusId"], "1-1");
    assert_eq!(devices[1]["BusId"], "1-2");
    assert!(devices[1]["ProfileId"].is_null());
    for args in [
        &["set", "central"][..],
        &["status", "--pid", "4873"],
        &["set", "tele", "--serial", "0000DEAD"],
        &["undo", "--vid", "FAED"],
        &["status", "--busid", "1-2", "--pid", "4874"],
        &["set", "tele", "--busid", "1-9"],
    ] {
        assert_eq!(run(args, 2)["Ok"], false);
    }
    let result = run(
        &[
            "set",
            "trident",
            "--vid",
            "faed",
            "--pid",
            "4873",
            "--busid",
            "1-2",
            "--serial",
            "0000dead",
            "--expect",
            "1AF12AB4",
            "--expect-rate",
            "500K",
        ],
        0,
    );
    assert_eq!(result["Changed"], true);
    let device = &result["State"]["Devices"][0];
    assert_eq!(device["ProfileId"], "trident");
    assert_eq!(device["UndoAddress"], device["Address"]);
    assert_eq!(device["UndoRate"], "500K");
    assert_eq!(device["Rate"], "2M");
}

#[test]
fn reject_invalid_inputs_and_stale_values() {
    for input in [
        &["undo"][..],
        &["status", "--serial", "abcdef99"],
        &["--serial", "--demo"],
        &["central"],
        &["2"],
        &["set", "2"],
        &["set", "375f0497"],
        &["set", "bbbbbbbb"],
        &["add", "custom", "0123abcd"],
        &["remove", "tele"],
        &["menu"],
        &["mount"],
        &["unmount"],
        &["--native"],
        &["-n"],
        &["--bad"],
        &["--vid", "123"],
        &["--busid", "/dev/sdb"],
        &["--pid", "4873", "--pid", "4873"],
        &["--expect-rate", "keep", "undo"],
        &["status", "--expect-rate", "2M"],
        &["set", "central", "--expect-rate", "1M"],
    ] {
        assert_eq!(cli(input, 2)["Ok"], false);
    }
}

#[test]
fn selecting_and_cancelling_in_terminal() {
    for (answer, expected) in [("\n", false), ("central\n", true)] {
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
    cli(&["set", "central"], 0);
    let s = cli(&["status"], 0);
    assert_eq!(s["State"]["Profiles"].as_array().unwrap().len(), 3);
    assert_eq!(s["State"]["Devices"][0]["Serial"], "0000DEAD");
    assert_eq!(s["State"]["Devices"][0]["ProfileId"], "trident");
    assert_eq!(s["Changed"], false);
    assert_eq!(s["RadioVerified"], false);
}

#[test]
fn agent_calls_never_enter_the_interactive_ui() {
    let good = cli(
        &[
            "--serial", "0000DEAD", "--expect", "1AF12AB4", "set", "central",
        ],
        0,
    );
    assert_eq!(good["Changed"], true);
    assert!(good["Message"].as_str().unwrap().contains("临时副本"));
    assert_eq!(good["RadioVerified"], false);
    assert_eq!(good["State"]["Devices"][0]["Address"], "375f0497");
    let stale = cli(&["--expect", "1af12ab7", "set", "central"], 2);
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
