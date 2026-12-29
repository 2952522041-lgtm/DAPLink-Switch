#![cfg_attr(all(windows, feature = "desktop"), windows_subsystem = "windows")]

mod cli;
mod config;
#[cfg(windows)]
mod desktop;
mod engine;
mod files;
mod picker;
mod profiles;
#[cfg(any(windows, test))]
mod restart;
mod tui;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as platform;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
use macos as platform;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
use linux as platform;
#[cfg(target_os = "linux")]
mod wsl;
#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
compile_error!("Supported platforms: Windows, Linux/WSL, macOS.");

use anyhow::{ensure, Result};
use engine::{Demo, Engine};
use std::{env, process::ExitCode};

fn run(args: Vec<String>) -> Result<u8> {
    if args.iter().any(|s| s == "--version" || s == "-V") || args == ["version"] {
        println!(
            "daplink-switch {} ({})",
            env!("CARGO_PKG_VERSION"),
            env::consts::OS
        );
        return Ok(0);
    }
    if args.iter().any(|s| s == "--help" || s == "-h") || args == ["help"] {
        print!("{}", cli::HELP);
        return Ok(0);
    }
    let opts = cli::Options::parse(&args)?;
    if opts.demo {
        let temp = tempfile::Builder::new().prefix("dap-demo-").tempdir()?;
        let demo = Demo::create(temp.path())?;
        #[cfg(windows)]
        if opts.command == "gui" {
            return desktop::run(temp.path().join("state"), &demo, opts.serial, true);
        }
        let e = Engine {
            home: temp.path().join("state"),
            host: &demo,
        };
        return opts.execute(&e);
    }
    ensure!(
        !opts.native || cfg!(target_os = "linux"),
        "--native 仅适用于 Linux 或 WSL。"
    );
    #[cfg(target_os = "linux")]
    if !opts.native && wsl::active() {
        if opts.command == "tui" {
            return tui::run(tui::Source::Windows, opts.serial.as_deref());
        }
        return wsl::forward(&args, opts.command == "menu");
    }
    let home = platform::home()?;
    ensure!(home.is_absolute(), "配置目录必须是绝对路径。");
    #[cfg(windows)]
    if opts.command == "gui" {
        return desktop::run(home, &platform::System, opts.serial, false);
    }
    let e = Engine {
        home,
        host: &platform::System,
    };
    opts.execute(&e)
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    #[cfg(windows)]
    let (args, show_error) = desktop::launch_args(args);
    let json = args.iter().any(|s| s == "--json");
    match run(args) {
        Ok(code) => ExitCode::from(code),
        Err(e) => {
            let msg = format!("{e:#}");
            #[cfg(windows)]
            if show_error {
                desktop::startup_error(&msg);
                return ExitCode::from(2);
            }
            if json {
                println!("{}", serde_json::json!({"Ok":false,"Message":msg}));
            } else {
                eprintln!("DAPLink · {}", cli::clean(&msg));
            }
            ExitCode::from(2)
        }
    }
}
