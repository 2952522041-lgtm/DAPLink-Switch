#![cfg_attr(all(windows, feature = "desktop"), windows_subsystem = "windows")]

mod cli;
mod config;
#[cfg(windows)]
mod desktop;
mod engine;
mod files;
mod picker;
mod profiles;
mod tui;
mod usb;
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
#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
compile_error!("Supported platforms: Windows, Linux/WSL, macOS.");

use anyhow::{ensure, Context, Result};
use engine::{Demo, Engine};
use std::{env, path::PathBuf, process::ExitCode};

fn data_dir() -> Result<PathBuf> {
    let key = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    let home = PathBuf::from(env::var_os(key).with_context(|| format!("缺少 {key}。"))?);
    ensure!(home.is_absolute(), "{key} 必须是绝对路径。");
    Ok(home.join(".daplink-switch"))
}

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
        let demo = if opts.multi {
            Demo::multiple(temp.path())?
        } else {
            Demo::create(temp.path())?
        };
        #[cfg(windows)]
        if opts.command == "gui" {
            return desktop::run(temp.path().join("state"), &demo, opts.filter, true);
        }
        let e = Engine {
            home: temp.path().join("state"),
            host: &demo,
        };
        return opts.execute(&e);
    }
    let home = data_dir()?;
    #[cfg(windows)]
    if opts.command == "gui" {
        return desktop::run(home, &platform::System, opts.filter, false);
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
